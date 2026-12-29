//! Solid arrays and the affine subset of list comprehensions and folds.
use super::{
    Binary, CardinalAxis, Expr, ExprKind, Formula, Key, Kind, Lower, Node, Parameters,
    PlannedDirection, Resolved, Series, Span, Statement, Target, Value, axis_step, bare, expand,
};
use crate::{
    check::{InputKind, ProgramInput},
    host::Registry,
    syntax::For,
};
use feruscad::{Angle, Axis, Fault, FaultCode, Length, Move, Point3, Solid, degrees};
use feruscad_files::parametric::{
    Boolean, FormulaError, MAX_PATTERN_INSTANCES, Operand, PatternLayout, PatternOp,
    PlannedPattern, Work,
};
use feruscad_units::Quantity;

const MAX: i64 = MAX_PATTERN_INSTANCES as i64;

// Evaluate through the SDK independently of IR rebuild.
fn copies(
    seed: Solid,
    cols: i64,
    rows: i64,
    by: impl Fn(f64, f64) -> Move,
) -> feruscad::Result<Solid> {
    if !(1..=MAX).contains(&cols) || !(1..=MAX / cols).contains(&rows) {
        return Err(Fault::new(
            FaultCode::BadCount,
            "pattern",
            format!("use positive counts and at most {MAX} copies"),
        ));
    }
    let mut all = Vec::new();
    for j in 0..rows {
        for i in 0..cols {
            all.push(seed.moved(by(i as f64, j as f64))?);
        }
    }
    Solid::join_all(&all)
}

pub(crate) fn register(all: &mut Registry) {
    let offset = |n: i64, centered: Option<bool>| {
        if centered.unwrap_or(false) {
            (n as f64 - 1.) / 2.
        } else {
            0.
        }
    };
    all.function(
        "row",
        "join copies of a solid along a step, optionally centered on the original",
        ["solid", "!count", "!step", "centered"],
        move |solid: Solid, count: i64, step: Point3, centered: Option<bool>| {
            copies(solid, count, 1, |i, _| {
                Move::shift(step * (i - offset(count, centered)))
            })
        },
    );
    all.function(
        "grid",
        "join rows of copies with two step vectors and an optional extra X shift on odd rows",
        [
            "solid",
            "!cols",
            "!rows",
            "!step_x",
            "!step_y",
            "centered",
            "row_stagger",
        ],
        move |solid: Solid,
              cols: i64,
              rows: i64,
              step_x: Point3,
              step_y: Point3,
              centered: Option<bool>,
              row_stagger: Option<Length>| {
            copies(solid, cols, rows, |i, j| {
                let stagger = row_stagger.unwrap_or(Length::ZERO) * (j % 2.);
                Move::shift(
                    step_y * (j - offset(rows, centered))
                        + Point3::new(stagger, Length::ZERO, Length::ZERO)
                        + step_x * (i - offset(cols, centered)),
                )
            })
        },
    );
    all.function(
        "circle",
        "join copies turned around an axis, by default spaced evenly over one turn",
        ["solid", "!count", "!around", "start_angle", "step_angle"],
        |solid: Solid,
         count: i64,
         around: Axis,
         start_angle: Option<Angle>,
         step_angle: Option<Angle>| {
            copies(solid, count, 1, |i, _| {
                Move::turn(
                    start_angle.unwrap_or(degrees(0.))
                        + step_angle.unwrap_or_else(|| degrees(360. / count as f64)) * i,
                    around,
                )
            })
        },
    );
}

#[derive(Default)]
pub(super) struct Integers(Vec<(Key, std::ops::RangeInclusive<i32>)>);

impl Integers {
    pub(super) fn input(&mut self, input: &ProgramInput, key: &Key) -> Option<[Quantity; 3]> {
        let InputKind::Whole(lo, hi) = input.kind else {
            return None;
        };
        if input.refinement.is_some() {
            return None;
        }
        let values = [
            input.default.parse().ok()?,
            i32::try_from(lo).ok()?,
            i32::try_from(hi).ok()?,
        ];
        self.0.push((key.clone(), values[1]..=values[2]));
        Some(values.map(|v| Quantity::number(v.into())))
    }
    pub(super) fn parameters(self, mut p: Parameters) -> Result<Parameters, FormulaError> {
        for (key, bounds) in self.0 {
            if p.value(&key).is_ok() {
                p = p.with_integer(&key, bounds)?;
            }
        }
        Ok(p)
    }
}

type Bounds = [i64; 2];

impl Node {
    fn bounds(&self) -> Option<Bounds> {
        match self.kind {
            Kind::Whole(n) => Some([n, n]),
            Kind::Integer(_, range) => Some(range),
            _ => None,
        }
    }

    fn count(&self) -> Option<(Formula, i64)> {
        let [lo, hi] = self.bounds()?;
        (lo >= 1 && hi <= MAX).then_some((self.scalar()?, hi))
    }

    fn layout(&self) -> Option<&PatternLayout> {
        let Kind::Layout(layout) = &self.arg(1)?.kind else {
            return None;
        };
        Some(layout)
    }

    pub(super) fn boolean_work(&self, op: Boolean, tool: Operand) -> Option<Work> {
        if self.call() != "pattern" || op == Boolean::Common {
            return Some(Work::Boolean { op, tool });
        }
        self.pattern_work(if op == Boolean::Cut {
            PatternOp::Cut(tool)
        } else {
            PatternOp::Join(tool)
        })
    }

    pub(super) fn pattern_work(&self, op: PatternOp) -> Option<Work> {
        Some(Work::Pattern(PlannedPattern::new(
            self.layout()?.clone(),
            op,
        )))
    }
}

// Bounds prove both exact integer arithmetic in f64 and the placement budget.
fn arithmetic(a: Bounds, op: Binary, b: Bounds) -> Option<Bounds> {
    let mut range = [i64::MAX, i64::MIN];
    for x in a {
        for y in b {
            let z = match op {
                Binary::Add => x.checked_add(y)?,
                Binary::Subtract => x.checked_sub(y)?,
                Binary::Multiply => x.checked_mul(y)?,
                _ => return None,
            };
            if z.unsigned_abs() > 1 << 53 {
                return None;
            }
            range = [range[0].min(z), range[1].max(z)];
        }
    }
    Some(range)
}

fn axis(node: &Node) -> Option<([Formula; 3], PlannedDirection)> {
    if node.call() == "axis" {
        Some((node.arg(0)?.coords()?, node.arg(1)?.direction()?))
    } else {
        Some((zero(), node.direction()?))
    }
}
fn zero() -> [Formula; 3] {
    std::array::from_fn(|_| Formula::mm(0.))
}

fn explicit(node: &Node) -> Option<PatternLayout> {
    let (count, max) = node.arg(1)?.count()?;
    let centered = |i| match node.arg(i) {
        None => Some(false),
        Some(v) => v.truth(),
    };
    Some(match node.call() {
        "row" => PatternLayout::Linear {
            count,
            step: node.arg(2)?.coords()?,
            centered: centered(3)?,
        },
        "grid" => {
            let (rows, n) = node.arg(2)?.count()?;
            if max * n > MAX {
                return None;
            }
            PatternLayout::Grid {
                cols: count,
                rows,
                step_x: node.arg(3)?.coords()?,
                step_y: node.arg(4)?.coords()?,
                centered: centered(5)?,
                row_stagger: match node.arg(6) {
                    Some(v) => Some(v.length()?),
                    None => None,
                },
            }
        }
        "circle" => {
            let (origin, axis) = axis(node.arg(2)?)?;
            PatternLayout::Circular {
                count,
                origin,
                axis,
                start_angle: match node.arg(3) {
                    None => Formula::degrees(0.),
                    Some(v) => v.scalar()?,
                },
                step_angle: match node.arg(4) {
                    None => None,
                    Some(v) => Some(v.scalar()?),
                },
            }
        }
        _ => return None,
    })
}

pub(super) fn call(name: &'static str, values: impl IntoIterator<Item = Value>) -> Kind {
    Kind::Call(
        name,
        values
            .into_iter()
            .map(|value| {
                Some(Resolved {
                    written: value.span,
                    value,
                })
            })
            .collect(),
    )
}

impl Lower<'_> {
    pub(super) fn array(
        &mut self,
        span: Span,
        name: &'static str,
        seed: Value,
        layout: PatternLayout,
    ) -> Value {
        let layout = self.node(span, Kind::Layout(Box::new(layout)));
        self.node(span, call(name, [seed, layout]))
    }
    pub(super) fn explicit_pattern(&mut self, node: &Node) -> Option<Value> {
        Some(self.array(
            node.span,
            "pattern",
            node.argument(0)?.value.clone(),
            explicit(node)?,
        ))
    }
    pub(super) fn pattern_list(&mut self, node: &Node) -> Option<Value> {
        let list = node.arg(1).or_else(|| node.arg(0))?;
        if list.call() == "alternating" && node.call() == "join_all" && node.arg(1).is_none() {
            return Some(self.node(
                node.span,
                call(
                    "join",
                    [
                        list.argument(0)?.value.clone(),
                        list.argument(1)?.value.clone(),
                    ],
                ),
            ));
        }
        if list.call() != "copies" {
            return None;
        }
        let body = self.array(
            node.span,
            "pattern",
            list.argument(0)?.value.clone(),
            list.layout()?.clone(),
        );
        if node.arg(1).is_none() {
            return (node.call() == "join_all").then_some(body);
        }
        let op = if node.call() == "cut_all" {
            "cut"
        } else {
            "join"
        };
        Some(self.node(node.span, call(op, [node.argument(0)?.value.clone(), body])))
    }
}

// A loop index is deliberately not a scalar. Only placement extraction may
// consume these terms, so a varying radius or a product of indices fails closed.
#[derive(Clone, PartialEq)]
pub(super) struct Affine {
    base: Formula,
    delta: [Option<Formula>; 2],
    bounds: Option<Bounds>,
}

impl Affine {
    fn of(n: &Node) -> Option<Self> {
        if let Kind::Affine(a) = &n.kind {
            return Some((**a).clone());
        }
        Some(Self {
            base: n.scalar()?,
            delta: [None, None],
            bounds: n.bounds(),
        })
    }
    fn varies(&self) -> bool {
        self.delta.iter().any(Option::is_some)
    }
    fn combine(self, op: Binary, b: Self) -> Option<Self> {
        let bounds = match (self.bounds, b.bounds) {
            (Some(x), Some(y)) if op != Binary::Divide => Some(arithmetic(x, op, y)?),
            _ => None,
        };
        let mut delta = [None, None];
        for (i, d) in delta.iter_mut().enumerate() {
            let x = self.delta[i].clone();
            let y = b.delta[i].clone();
            *d = match op {
                Binary::Add | Binary::Subtract => {
                    let y = if op == Binary::Subtract {
                        y.map(|v| -v)
                    } else {
                        y
                    };
                    match (x, y) {
                        (Some(a), Some(b)) => Some(a + b),
                        (a, b) => a.or(b),
                    }
                }
                Binary::Multiply if !b.varies() => x.map(|v| v * b.base.clone()),
                Binary::Multiply if !self.varies() => y.map(|v| self.base.clone() * v),
                Binary::Divide if !b.varies() => x.map(|v| v / b.base.clone()),
                _ => return None,
            };
        }
        let base = match op {
            Binary::Add => self.base + b.base,
            Binary::Subtract => self.base - b.base,
            Binary::Multiply => self.base * b.base,
            Binary::Divide => self.base / b.base,
            _ => return None,
        };
        (expand::fits(&base) && delta.iter().flatten().all(expand::fits)).then_some(Self {
            base,
            delta,
            bounds,
        })
    }
}

// Keep cardinal shifts symbolic until the containing solid is recognized.
fn directed(dir: &Node, len: &Node) -> Option<Kind> {
    let PlannedDirection::Cardinal(axis) = dir.direction()? else {
        return None;
    };
    let Kind::Affine(a) = &len.kind else {
        return None;
    };
    let base = axis_step(axis, a.base.clone());
    let steps = a.delta.clone().map(|d| d.map(|f| axis_step(axis, f)));
    Some(Kind::Items(
        base.into_iter()
            .enumerate()
            .map(|(i, base)| {
                let delta = steps.each_ref().map(|v| v.as_ref().map(|s| s[i].clone()));
                Value::new(Node {
                    instance: 0,
                    span: len.span,
                    kind: Kind::Affine(Box::new(Affine {
                        base,
                        delta,
                        bounds: None,
                    })),
                })
            })
            .collect(),
    ))
}

pub(super) fn binary(a: &Node, op: Binary, b: &Node) -> Option<Kind> {
    if op == Binary::Remainder
        && b.integer() == Some(2)
        && let Kind::Affine(index) = &a.kind
        && index.bounds.is_some()
        && index.delta == [Some(Formula::number(2.)), None]
    {
        for i in 0..=1 {
            if index.base == Formula::number(i as f64) {
                return Some(Kind::Whole(i));
            }
        }
    }
    if op == Binary::Multiply {
        if let Some(dir) = directed(a, b).or_else(|| directed(b, a)) {
            return Some(dir);
        }
        for (wave, r) in [(a, b), (b, a)] {
            if let Kind::Wave(sin, angle, None) = &wave.kind {
                return Some(Kind::Wave(*sin, angle.clone(), Some(r.length()?)));
            }
        }
    }
    if matches!(a.kind, Kind::Affine(_))
        || matches!(b.kind, Kind::Affine(_))
        || (op != Binary::Divide && a.bounds().is_some() && b.bounds().is_some())
    {
        return Some(match Affine::of(a)?.combine(op, Affine::of(b)?) {
            Some(v) if v.varies() => Kind::Affine(Box::new(v)),
            Some(v) => Kind::Integer(v.base, v.bounds?),
            None => Kind::Unknown,
        });
    }
    None
}

pub(super) fn negate(value: &Node) -> Option<Kind> {
    if matches!(value.kind, Kind::Whole(_)) {
        return None;
    }
    let one = Node {
        instance: 0,
        span: value.span,
        kind: Kind::Whole(-1),
    };
    binary(value, Binary::Multiply, &one)
}

pub(super) fn builtin(name: &str, arg: &Node) -> Option<Kind> {
    match (&arg.kind, name) {
        (Kind::Affine(a), "sin" | "cos") => Some(Kind::Wave(name == "sin", a.clone(), None)),
        (Kind::Call("pattern_rows", _), "flat") => Some(call(
            "copies",
            [
                arg.argument(0)?.value.clone(),
                arg.argument(1)?.value.clone(),
            ],
        )),
        _ => None,
    }
}

#[derive(Clone)]
struct Range {
    start: Formula,
    bounds: Bounds,
    count: Formula,
    max: i64,
}

impl Range {
    fn new(start: &Node, end: &Node, inclusive: bool) -> Option<Self> {
        let from = start.bounds()?;
        let to = end.bounds()?;
        let extra = i64::from(inclusive);
        let span = arithmetic(to, Binary::Subtract, from)?;
        let [min, max] = arithmetic(span, Binary::Add, [extra; 2])?;
        if min < 1 || max > MAX {
            return None;
        }
        let mut count = end.scalar()?;
        if start.integer() != Some(0) {
            count = count - start.scalar()?;
        }
        if inclusive {
            count = count + Formula::number(1.);
        }
        Some(Self {
            start: start.scalar()?,
            bounds: [from[0], to[1].checked_sub(1 - extra)?],
            count,
            max,
        })
    }

    fn index(&self, lower: &mut Lower<'_>, span: Span, i: usize) -> Value {
        let mut delta = [None, None];
        delta[i] = Some(Formula::number(1.));
        lower.node(
            span,
            Kind::Affine(Box::new(Affine {
                base: self.start.clone(),
                delta,
                bounds: Some(self.bounds),
            })),
        )
    }
}

impl Lower<'_> {
    // Check the complete expression, including branches the current inputs
    // wouldn't take. A fold state may only be the direct Boolean receiver.
    fn pure(&self, e: &Expr) -> bool {
        let e = bare(e);
        match &e.kind {
            ExprKind::If {
                condition,
                then,
                otherwise: Some(other),
            } => {
                self.pure(condition)
                    && [then, other].iter().all(|block| {
                        block.statements.is_empty()
                            && block.result.as_ref().is_some_and(|v| self.pure(v))
                    })
            }
            ExprKind::Name(_) | ExprKind::Real(_) | ExprKind::Whole(_) => true,
            ExprKind::Tuple(v) | ExprKind::List(v) => v.iter().all(|e| self.pure(e)),
            ExprKind::Unary(_, a) | ExprKind::Field { target: a, .. } => self.pure(a),
            ExprKind::Binary { left, right, .. } => self.pure(left) && self.pure(right),
            _ => {
                if let Some((name, args)) = self.syntax.builtin(e) {
                    matches!(name, "sin" | "cos" | "sqrt") && args.iter().all(|a| self.pure(a))
                } else if let Some((name, args)) = self.syntax.call(e) {
                    matches!(
                        name,
                        "moved"
                            | "turn"
                            | "axis"
                            | "step"
                            | "box"
                            | "cone"
                            | "cylinder"
                            | "circle"
                            | "polygon"
                            | "rectangle"
                            | "rounded_rectangle"
                            | "extrude"
                            | "plane"
                            | "cut"
                            | "join"
                    ) && args.into_iter().flatten().all(|a| self.pure(a))
                } else {
                    false
                }
            }
        }
    }

    pub(super) fn lift(
        &mut self,
        step: &For,
        span: Span,
        start: &Node,
        end: &Node,
        inclusive: bool,
    ) -> Option<Value> {
        let outer = Range::new(start, end, inclusive)?;
        let Target::Name(index) = &step.target else {
            return None;
        };
        if step.guard.is_some() {
            return None;
        }
        let branches = step.body.statements.iter().any(|stmt| {
            matches!(stmt, Statement::Let(b) if matches!(bare(&b.value).kind, ExprKind::If { .. }))
        });
        if branches
            && step.state.is_none()
            && start.integer() == Some(0)
            && !inclusive
            && end.bounds()?[0] >= 2
        {
            let mut pair = vec![];
            let odd =
                (Formula::number(1.) - (Formula::degrees(180.) * outer.count.clone()).cos()) / 2.;
            for i in 0..=1 {
                let value = self.node(
                    index.span,
                    Kind::Affine(Box::new(Affine {
                        base: Formula::number(i as f64),
                        delta: [Some(Formula::number(2.)), None],
                        bounds: Some(outer.bounds),
                    })),
                );
                let range = Range {
                    count: (outer.count.clone() + odd.clone() * if i == 0 { 1. } else { -1. }) / 2.,
                    ..outer.clone()
                };
                let (seed, layout, None, false) =
                    self.with_local(index.span, value, |s| s.loop_body(step, &range, None))?
                else {
                    return None;
                };
                pair.push(self.array(span, "pattern", seed, layout));
            }
            return Some(self.node(span, call("alternating", pair)));
        }
        let initial = step.state.as_ref().map(|(_, init)| self.expr(init));
        let value = outer.index(self, index.span, 0);
        let (seed, layout, op, nested) =
            self.with_local(index.span, value, |s| s.loop_body(step, &outer, None))?;
        if let Some(body) = initial {
            let pattern = self.array(span, "pattern", seed, layout);
            Some(self.node(span, call(op?, [body, pattern])))
        } else {
            Some(self.array(
                span,
                if nested { "pattern_rows" } else { "copies" },
                seed,
                layout,
            ))
        }
    }

    fn loop_body(
        &mut self,
        step: &For,
        outer: &Range,
        inner: Option<&Range>,
    ) -> Option<(Value, PatternLayout, Option<&'static str>, bool)> {
        let result = bare(step.body.result.as_ref()?);
        let state = step.state.as_ref().map(|(n, _)| n.span);
        let syntax = self.syntax;
        let direct =
            |e: &Expr| matches!(&e.kind, ExprKind::Name(n) if syntax.declaration(n.span) == state);
        if let Some(name) = state
            && self
                .syntax
                .reads(step.body.span)
                .filter(|&s| s == name)
                .count()
                != 1
        {
            return None;
        }
        for stmt in &step.body.statements {
            let Statement::Let(binding) = stmt else {
                return None;
            };
            if !self.pure(&binding.value) {
                return None;
            }
        }
        self.bind_locals(&step.body)?;
        if let ExprKind::For(next) = &result.kind {
            if inner.is_some() || next.guard.is_some() {
                return None;
            }
            match (&next.state, state) {
                (Some((_, init)), Some(_)) if direct(init) => (),
                (None, None) => (),
                _ => return None,
            }
            let Series::Range { from, to, with_end } = &next.source else {
                return None;
            };
            if !self.pure(from) || !self.pure(to) {
                return None;
            }
            let range = Range::new(&self.expr(from), &self.expr(to), *with_end)?;
            if range.max * outer.max > MAX {
                return None;
            }
            let Target::Name(index) = &next.target else {
                return None;
            };
            let value = range.index(self, index.span, 1);
            return self.with_local(index.span, value, |s| {
                s.loop_body(next, outer, Some(&range))
            });
        }
        let op = if state.is_some() {
            let (name, args) = self.syntax.call(result)?;
            if !matches!(name, "cut" | "join") || !direct(args[0]?) {
                return None;
            }
            Some(name)
        } else {
            None
        };
        if !self.pure(result) {
            return None;
        }
        let body = self.expr(result);
        let tool = if op.is_some() {
            body.argument(1)?.value.clone()
        } else {
            body
        };
        // A composite tool (e.g. a cell pocket with a conical lead-in)
        // repeats as a unit only if both solids have the same translation.
        let (seed, layout) = if tool.call() == "join" {
            let (a, layout) = self.placement(tool.argument(0)?.value.clone(), outer, inner)?;
            let (b, other) = self.placement(tool.argument(1)?.value.clone(), outer, inner)?;
            if layout != other || matches!(layout, PatternLayout::Circular { .. }) {
                return None;
            }
            let seed = self.replace_arg(&tool, 0, a)?;
            (self.replace_arg(&seed, 1, b)?, layout)
        } else {
            self.placement(tool, outer, inner)?
        };
        Some((seed, layout, op, inner.is_some()))
    }

    fn placement(
        &mut self,
        tool: Value,
        outer: &Range,
        inner: Option<&Range>,
    ) -> Option<(Value, PatternLayout)> {
        let count = outer.count.clone();
        if tool.call() == "moved" && tool.arg(1)?.call() == "turn" && inner.is_none() {
            let turn = tool.arg(1)?;
            let Kind::Affine(a) = &turn.arg(0)?.kind else {
                return None;
            };
            let (origin, axis) = axis(turn.arg(1)?)?;
            return Some((
                tool.argument(0)?.value.clone(),
                PatternLayout::Circular {
                    count,
                    origin,
                    axis,
                    start_angle: a.base.clone(),
                    step_angle: Some(a.delta[0].clone()?),
                },
            ));
        }
        // Every vertex of a compound sketch must have the same displacement.
        // Express that displacement in the plane's world basis.
        let shape = if tool.call() == "extrude" {
            tool.arg(0)?
        } else {
            &tool
        };
        let world = |[x, y, z]: [Formula; 3]| -> Option<[Formula; 3]> {
            if tool.call() != "extrude" {
                return Some([x, y, z]);
            }
            let Some(p) = tool.arg(2) else {
                return Some([x, y, z]);
            };
            let (_, normal, axis) = super::sketch::plane_parts(p.plane()?);
            if axis.is_some() {
                return None;
            }
            match normal {
                PlannedDirection::Cardinal(CardinalAxis::PosZ) => Some([x, y, z]),
                PlannedDirection::Cardinal(CardinalAxis::NegY) => Some([x, z, y]),
                PlannedDirection::Cardinal(CardinalAxis::PosX) => Some([z, x, y]),
                _ => None,
            }
        };
        if tool.call() == "extrude"
            && inner.is_none()
            && matches!(shape.call(), "join" | "cut" | "common" | "polygon")
        {
            let mut delta = None;
            let profile = self.translated_profile(shape, &mut delta, &mut 1024, 0)?;
            let [x, y] = delta?;
            if x.is_none() && y.is_none() {
                return None;
            }
            let step = world([
                x.unwrap_or_else(|| Formula::mm(0.)),
                y.unwrap_or_else(|| Formula::mm(0.)),
                Formula::mm(0.),
            ])?;
            return Some((
                self.replace_arg(&tool, 0, profile)?,
                PatternLayout::Linear {
                    count,
                    step,
                    centered: false,
                },
            ));
        }
        let slot = match shape.call() {
            "moved" | "circle" => 1,
            "cylinder" | "rectangle" => 2,
            "box" | "rounded_rectangle" | "cone" => 3,
            _ => return None,
        };
        let at = shape.arg(slot)?;
        let shift;
        let coords = if at.call() == "step" {
            shift = directed(at.arg(0)?, at.arg(1)?)?;
            let Kind::Items(coords) = &shift else {
                return None;
            };
            coords.as_slice()
        } else {
            at.items()?
        };
        // A cylinder about Z is invariant under rotation about its own
        // axis. Never apply this shortcut to an oriented profile.
        if shape.call() == "cylinder"
            && inner.is_none()
            && let (Kind::Wave(false, x, Some(r)), Kind::Wave(true, y, Some(s))) =
                (&coords[0].kind, &coords[1].kind)
            && x == y
            && r == s
        {
            let base = self.point(
                at.span,
                vec![r.clone(), Formula::mm(0.), coords[2].length()?],
            );
            let seed = self.replace_arg(shape, slot, base)?;
            return Some((
                seed,
                PatternLayout::Circular {
                    count,
                    origin: zero(),
                    axis: PlannedDirection::Cardinal(CardinalAxis::PosZ),
                    start_angle: x.base.clone(),
                    step_angle: Some(x.delta[0].clone()?),
                },
            ));
        }
        let mut steps = [zero(), zero()];
        let mut base = vec![];
        let mut varies = [false; 2];
        for (i, v) in coords.iter().enumerate() {
            if let Kind::Affine(a) = &v.kind {
                base.push(a.base.clone());
                for j in 0..2 {
                    if let Some(d) = &a.delta[j] {
                        steps[j][i] = d.clone();
                        varies[j] = true
                    }
                }
            } else {
                base.push(v.length()?);
            }
        }
        if !varies[0] || inner.is_some() && !varies[1] {
            return None;
        }
        let point = self.point(at.span, base);
        let seed = self.replace_arg(shape, slot, point)?;
        let seed = if tool.call() == "extrude" {
            self.replace_arg(&tool, 0, seed)?
        } else {
            seed
        };
        // Grid replay is row-major. Keep the inner index fastest even
        // when the author iterates X in the outer loop.
        let [step, across] = steps;
        let (step, across) = (world(step)?, world(across)?);
        let layout = if let Some(inner) = inner {
            PatternLayout::Grid {
                cols: inner.count.clone(),
                rows: count,
                step_x: across,
                step_y: step,
                centered: false,
                row_stagger: None,
            }
        } else {
            PatternLayout::Linear {
                count,
                step,
                centered: false,
            }
        };
        Some((seed, layout))
    }

    fn translated_profile(
        &mut self,
        shape: &Node,
        delta: &mut Option<[Option<Formula>; 2]>,
        budget: &mut usize,
        depth: usize,
    ) -> Option<Value> {
        *budget = budget.checked_sub(1)?;
        if depth > 32 {
            return None;
        }
        if matches!(shape.call(), "join" | "cut" | "common") {
            let left = self.translated_profile(shape.arg(0)?, delta, budget, depth + 1)?;
            let right = self.translated_profile(shape.arg(1)?, delta, budget, depth + 1)?;
            let base = self.replace_arg(shape, 0, left)?;
            return self.replace_arg(&base, 1, right);
        }
        let mut point = |v: &Node| {
            let [x, y] = v.items()? else {
                return None;
            };
            let (x, y) = (Affine::of(x)?, Affine::of(y)?);
            if x.delta[1].is_some() || y.delta[1].is_some() {
                return None;
            }
            let d = [x.delta[0].clone(), y.delta[0].clone()];
            if delta.as_ref().is_some_and(|old| *old != d) {
                return None;
            }
            *delta = Some(d);
            Some(self.point(v.span, vec![x.base, y.base]))
        };
        let (slot, value) = match shape.call() {
            "polygon" => {
                let vertices = shape.arg(0)?.items()?;
                *budget = budget.checked_sub(vertices.len())?;
                let points = vertices.iter().map(|v| point(v)).collect::<Option<_>>()?;
                (0, self.node(shape.span, Kind::Items(points)))
            }
            "circle" | "moved" => (1, point(shape.arg(1)?)?),
            "rectangle" => (2, point(shape.arg(2)?)?),
            "rounded_rectangle" => (3, point(shape.arg(3)?)?),
            _ => return None,
        };
        self.replace_arg(shape, slot, value)
    }

    pub(super) fn point(&mut self, span: Span, coords: Vec<Formula>) -> Value {
        let items = coords
            .into_iter()
            .map(|f| self.node(span, Kind::Scalar(f)))
            .collect();
        self.node(span, Kind::Items(items))
    }

    fn replace_arg(&mut self, node: &Node, i: usize, new: Value) -> Option<Value> {
        let Kind::Call(name, args) = &node.kind else {
            return None;
        };
        let args = args
            .iter()
            .enumerate()
            .map(|(j, a)| {
                a.as_ref().map(|a| Resolved {
                    written: a.written,
                    value: if i == j { new.clone() } else { a.value.clone() },
                })
            })
            .collect();
        // Keep the call identity when a let-bound tool becomes the seed.
        Some(Value::new(Node {
            span: node.span,
            instance: node.instance,
            kind: Kind::Call(name, args),
        }))
    }
}
