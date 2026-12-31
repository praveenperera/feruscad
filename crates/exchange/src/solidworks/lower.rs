//! Translate the selected rebuild into SOLIDWORKS dimensions, features and named supports

use super::formula::{Formula, Name, Operator, Term};
use super::graph::{
    Axis, Count, Cut, EdgeFinish, FinishKind, Outline, Owner, Part, Reach, Relations, Repeat, Row,
    Shape, Size, Solved,
};
use eyre::{OptionExt, Result, WrapErr, bail, ensure};
use feruscad_files::parametric::{
    Depth, EdgeName, FirstWork, Formula as Shared, FormulaExpr as Expr, FormulaOp as Op, Key,
    Operand, Parameters, ParametricModel, PatternLayout, PatternOp, PlannedBody, PlannedFeature,
    PlannedLoop, PlannedPattern, PlannedPlane, PlannedRule as Rule, PlannedSketch, RebuiltBody,
    Support, Work,
};
use feruscad_kernel::{Direction, FaceName, ORIGIN, PlaneName, Solid, Surface};
use feruscad_units::{Dimension, Quantity};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Plan {
    pub solved: Solved,
    pub features: BTreeMap<Key, Owner>,
}

/// Only six distinct axis-aligned planes enclosing the entire box can seed this replay
fn checked_box(body: &Solid) -> Result<[Size; 3]> {
    let bounds = body.bounds();
    let size = bounds.size();
    let topology = body.topology()?;
    ensure!(
        bounds.low.len() < 1e-8
            && topology.faces().len() == 6
            && body.euler() == 2
            && (body.volume() - size.x * size.y * size.z).abs() < 1e-9 * body.volume(),
        "intermediate body is not a block at the origin"
    );
    for axis in [Direction::X, Direction::Y, Direction::Z] {
        for sign in [-1., 1.] {
            let normal = axis.vector() * sign;
            let count = topology
                .faces()
                .iter()
                .filter(|f| {
                    f.is_exact()
                        && matches!(f.surface(),
                Surface::Flat{outward,..} if (outward.vector()-normal).len()<1e-10)
                })
                .count();
            ensure!(count == 1, "no unique face on the intermediate block");
        }
    }
    Ok([size.x, size.y, size.z].map(Size::Driving))
}

pub(super) fn lower(
    model: &ParametricModel,
    part: &PlannedBody,
    built: &RebuiltBody,
    prefix: usize,
) -> Result<Plan> {
    let parameters = model.parameters();
    let mut compiler = Compiler::new(parameters, Scope::Part);
    // bound the short object and text fields of the archive before allocating rollback states
    ensure!(part.then.len() <= 100, "history exceeds archive limits");
    let before = |index| {
        built
            .stage_solid(index)
            .map(AsRef::as_ref)
            .ok_or_eyre("missing rebuilt stage")
    };
    let ([width, height, thickness], order) =
        if prefix > 0 {
            let base = before(prefix - 1)?;
            (checked_box(base)?, vec![Owner::Imported])
        } else {
            (|| -> Result<([Size; 3], Vec<Owner>)> {
            let FirstWork::Pad {
                on:
                    PlannedPlane::Canonical {
                        plane: PlaneName::Xy,
                        offset,
                    },
                sketch,
                height,
                ..
            } = &part.first.work
            else {
                bail!("needs an XY datum plane")
            };
            ensure!(parameters.value_of(height)?.value > 0., "negative pad height is unsupported");
            ensure!(offset.is_none(), "offset pad");
            ensure!(
                !matches!(sketch.outline(), PlannedLoop::Circle { .. }),
                "circular stock is unsupported (expected a rectangle with one corner at the origin)"
            );
            let (x, y) = anchor(sketch)?;
            ensure!(
                parameters.is_zero(x) && parameters.is_zero(y),
                "offset boss"
            );
            let [w, h] = compiler.rectangle(sketch)?;
            ensure!(
                !sketch
                    .rules()
                    .iter()
                    .any(|r| matches!(r, Rule::EqualLength { .. })),
                "equal-side boss needs an additional relation"
            );
            Ok((
                [w, h, compiler.size(height)?],
                vec![Owner::Outline, Owner::Boss],
            ))
        })()
        .wrap_err_with(|| part.first.name.to_string())?
        };
    let mut target = Part {
        name: part.name.to_string(),
        parameters: vec![],
        outline: Outline::Rectangle { width, height },
        thickness,
        cuts: vec![],
        repeats: vec![],
        finish: None,
        order,
    };
    let base = FaceName::feature(part.first.name.as_str());
    let mut features = BTreeMap::new();
    if prefix == 0 {
        features.insert(part.first.name.clone(), Owner::Boss);
    }
    let mut index = prefix.saturating_sub(1);
    while let Some(step) = part.then.get(index) {
        let name = &step.name;
        let advance = (|| -> Result<usize> {
            match &step.work {
                Work::Pocket { on, sketch, depth } => {
                    let top = match on {
                        Support::Face(face) => {
                            if prefix > 0 {
                                let body = before(index)?;
                                let face = body.topology()?.named_face(face)?.surface();
                                let Surface::Flat { outward, .. } = face else {
                                    bail!("nonplanar support")
                                };
                                ensure!(outward.vector().z.abs() == 1., "unsupported replay face");
                                outward.vector().z > 0.
                            } else {
                                ensure!(
                                    *face == base.end() || *face == base.start(),
                                    "{name} needs a cap of the boss"
                                );
                                *face == base.end()
                            }
                        }
                        Support::Plane(PlannedPlane::Canonical {
                            plane: PlaneName::Xy,
                            offset: Some(z),
                        }) if prefix == 0
                            && matches!(&part.first.work, FirstWork::Pad{height,..} if height == z.as_ref()) =>
                        {
                            true
                        }
                        Support::Plane(PlannedPlane::Canonical {
                            plane: PlaneName::Xy,
                            offset: None,
                        }) if matches!(depth, Depth::AlongNormal(_)) => true,
                        _ => bail!("unsupported support for {name}"),
                    };
                    let (x, y) = anchor(sketch)?;
                    let xy = [
                        compiler.size(x)?,
                        if top {
                            compiler.size(y)?
                        } else {
                            compiler.size(&(-y.clone()))?
                        },
                    ];
                    let shape = match sketch.outline() {
                        PlannedLoop::Circle { radius, .. } => Shape::Circle {
                            centre: xy,
                            diameter: compiler.size(&(radius.clone() * 2.))?,
                        },
                        PlannedLoop::Polygon(_) if top => {
                            let sides = compiler.rectangle(sketch)?;
                            if sketch
                                .rules()
                                .iter()
                                .any(|r| matches!(r, Rule::EqualLength { .. }))
                            {
                                Shape::Square {
                                    side: sides[0].clone(),
                                    corner: xy,
                                }
                            } else {
                                Shape::Rectangle { sides, corner: xy }
                            }
                        }
                        _ => bail!("unsupported cut profile for {name}"),
                    };
                    let reach = match depth {
                        Depth::Drill { .. } => bail!("drill requires a matching pocket"),
                        Depth::Through if top => Reach::ThroughFromTop,
                        Depth::Through => Reach::Through,
                        Depth::Blind(d) if top => Reach::FromTop(compiler.size(d)?),
                        Depth::Blind(d) => Reach::Blind(compiler.size(d)?),
                        Depth::AlongNormal(d)
                            if matches!(
                                on,
                                Support::Plane(PlannedPlane::Canonical {
                                    plane: PlaneName::Xy,
                                    offset: None,
                                })
                            ) =>
                        {
                            Reach::Blind(compiler.size(d)?)
                        }
                        Depth::AlongNormal(_) => bail!("unsupported direction for {name}"),
                    };
                    let cut = target.cuts.len();
                    features.insert(name.clone(), Owner::Cut(cut));
                    target
                        .order
                        .extend([Owner::CutSketch(cut), Owner::Cut(cut)]);
                    target.cuts.push(Cut { shape, reach });
                    if top
                        && target.finish.is_none()
                        && let Some((repeat, len)) = compiler.pattern(&part.then[index..], cut)?
                    {
                        let pattern = Owner::Repeat(target.repeats.len());
                        target.order.push(pattern);
                        target.repeats.push(repeat);
                        features.extend(
                            part.then[index + 1..index + len]
                                .iter()
                                .map(|s| (s.name.clone(), pattern)),
                        );
                        return Ok(len);
                    }
                    Ok(1)
                }
                Work::Round {
                    edges,
                    radius: size,
                }
                | Work::Chamfer { edges, size } => {
                    ensure!(
                        target.finish.is_none(),
                        "only one edge finish step is supported"
                    );
                    let kind = if matches!(step.work, Work::Round { .. }) {
                        FinishKind::Round
                    } else {
                        FinishKind::Bevel
                    };
                    let corners = corners(before(index)?, edges)?;
                    target.finish = Some(EdgeFinish {
                        kind,
                        corners,
                        size: compiler.size(size)?,
                    });
                    target.order.push(kind.owner());
                    features.insert(name.clone(), kind.owner());
                    Ok(1)
                }
                Work::Move(feruscad_files::parametric::PlannedTransform::ShapeOp(_)) => {
                    bail!("shape operations are unsupported")
                }
                Work::Move(_) => bail!("rigid motion is unsupported"),
                Work::Pattern(pattern) => {
                    ensure!(target.finish.is_none(), "pattern after an edge finish");
                    let cut = target.cuts.len();
                    let (seed, repeat) = compiler.authored_pattern(pattern, cut)?;
                    let owner = Owner::Repeat(target.repeats.len());
                    target.cuts.push(seed);
                    target.repeats.push(repeat);
                    target.order.extend([Owner::CutSketch(cut), Owner::Cut(cut), owner]);
                    features.insert(name.clone(), owner);
                    Ok(1)
                }
                Work::Boolean { op, .. } => bail!("{}", op.extrusion_limit()),
                Work::Pad { .. } => bail!("additional boss is unsupported for {name}"),
            }
        })()
        .wrap_err_with(|| name.to_string())?;
        index += advance;
    }
    target.parameters = compiler.equations()?;
    let solved = target.solve()?;
    compiler.check(solved.relations())?;
    ensure!(
        (solved.volume() - built.solid.volume()).abs()
            <= super::verify::volume_allowance(&built.solid)?,
        "rebuilt and analytic volumes differ"
    );
    Ok(Plan { solved, features })
}

fn corners(body: &Solid, edges: &[EdgeName]) -> Result<BTreeSet<usize>> {
    let topology = body.topology()?;
    let mut result = BTreeSet::new();
    for EdgeName([a, b]) in edges {
        let [a, b] = [topology.named_face(a)?, topology.named_face(b)?];
        topology.edges_between(a, b)?.one()?;
        let side = |f: &feruscad_kernel::Face| -> Result<usize> {
            let Surface::Flat { outward, through } = f.surface() else {
                bail!("not a plane")
            };
            let x = Direction::X.vector();
            let y = Direction::Y.vector();
            let id = [-y, x, y, -x]
                .iter()
                .position(|v| (*v - outward.vector()).len() < 1e-10)
                .ok_or_eyre("not an upright edge")?;
            let p = if matches!(id, 0 | 3) {
                ORIGIN
            } else {
                body.bounds().high
            };
            ensure!(
                (through - p).dot(outward.vector()).abs() < 1e-8,
                "not an outside edge"
            );
            Ok(id)
        };
        let (x, y) = (side(a)?, side(b)?);
        let corner = if (x + 1) % 4 == y {
            x
        } else {
            ensure!((y + 1) % 4 == x, "opposite walls");
            y
        };
        ensure!(result.insert(corner), "duplicate corner");
    }
    Ok(result)
}

fn anchor(sketch: &PlannedSketch) -> Result<(&Shared, &Shared)> {
    ensure!(sketch.holes().is_empty(), "nested loops");
    let first = match sketch.outline() {
        PlannedLoop::Polygon(points) => points.first().ok_or_eyre("empty loop")?,
        PlannedLoop::Circle { center, .. } => {
            ensure!(
                sketch.points().len() == 1 && sketch.rules().len() == 1,
                "extra circle constraints"
            );
            center
        }
        PlannedLoop::RoundedRectangle { .. } => bail!("rounded rectangles are unsupported"),
        PlannedLoop::Profile2d(_) => bail!("computed profiles are unsupported"),
        PlannedLoop::UnorientedPolygon(_) => bail!("unoriented profile"),
    };
    pin(sketch, first).ok_or_eyre("no anchor")
}

fn pin<'a>(s: &'a PlannedSketch, key: &Key) -> Option<(&'a Shared, &'a Shared)> {
    s.rules().iter().find_map(|r| match r {
        Rule::At { point, x, y } | Rule::Coordinates { point, x, y } if point == key => {
            Some((x, y))
        }
        _ => None,
    })
}

/// Translates the values of mates, and every parameter that they read
pub(super) fn mate_relations(
    parameters: &Parameters,
    mates: &[(Name, &Shared)],
) -> Result<Relations> {
    let mut compiler = Compiler::new(parameters, Scope::Assembly);
    let mut sizes = Vec::with_capacity(mates.len());
    for (name, formula) in mates {
        sizes.push((name.clone(), compiler.size(formula)?));
    }
    let variables = compiler.equations()?.into_iter();
    let mut named: Vec<_> = variables
        .map(|(key, size)| (Name::Parameter(key), size))
        .collect();
    named.append(&mut sizes);
    let borrowed: Vec<_> = named
        .iter()
        .map(|(name, size)| (name.clone(), size))
        .collect();
    let relations = Relations::solve(&borrowed)?;
    compiler.check(&relations)?;
    for (name, formula) in mates {
        let value = relations.value(name).ok_or_eyre("missing mate value")?;
        ensure!(
            (value - parameters.value_of(formula)?.value).abs() < 1e-8,
            "wrong equation for {name}"
        );
    }
    Ok(relations)
}

/// The document that the equations stand in
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Part,
    /// Only mates have angles
    Assembly,
}

struct Compiler<'a> {
    scope: Scope,
    parameters: &'a Parameters,
    intermediates: Vec<(Key, Size)>,
    referenced: BTreeSet<Key>,
}

impl<'a> Compiler<'a> {
    fn new(parameters: &'a Parameters, scope: Scope) -> Self {
        Self {
            scope,
            parameters,
            intermediates: vec![],
            referenced: BTreeSet::new(),
        }
    }

    /// The native equations give every parameter the value of the model
    fn check(&self, relations: &Relations) -> Result<()> {
        for name in &self.referenced {
            let actual = relations
                .value(&Name::Parameter(name.clone()))
                .ok_or_eyre("missing equation")?;
            ensure!(
                (actual - self.parameters.value(name)?.value).abs() < 1e-8,
                "wrong equation for {name}"
            );
        }
        for (name, formula) in relations.equations() {
            ensure!(
                name.to_string().len() + formula.text().len() + 5 < 255,
                "equation is too long"
            );
        }
        Ok(())
    }

    /// A number as the native equations write it, or `None` for a unit without a native form
    fn literal(&self, q: Quantity) -> Option<Term> {
        match q.dimension {
            Dimension::LENGTH => Some(Term::Length(q.value)),
            Dimension::NONE => Some(Term::Number(q.value)),
            Dimension::ANGLE if self.scope == Scope::Assembly => Some(Term::Angle(q.value)),
            _ => None,
        }
    }

    // start with the dimensions that survived lowering, including only the editable suffix on replay
    fn equations(&mut self) -> Result<Vec<(Key, Size)>> {
        let formulas = self.parameters.formulas();
        let by_name: BTreeMap<_, _> = formulas.iter().map(|(k, f)| (k, f)).collect();
        let mut pending: Vec<_> = self.referenced.iter().cloned().collect();
        while let Some(name) = pending.pop() {
            ensure!(self.referenced.len() <= 512, "too many input parameters");
            for dependency in by_name[&name].parameters() {
                if self.referenced.insert(dependency.clone()) {
                    pending.push(dependency);
                }
            }
        }
        let mut equations = Vec::with_capacity(self.referenced.len());
        for (name, f) in formulas {
            if !self.referenced.contains(name) {
                continue;
            }
            let q = self.parameters.value(name)?;
            let literal = self
                .literal(q)
                .ok_or_else(|| eyre::eyre!("unsupported units for {name}"))?;
            let hole = crate::parametric::printer_hole(self.parameters, name);
            let f = hole.as_ref().unwrap_or(f);
            let rhs = if !f.is_fixed() {
                self.expression(f.view())?
            } else {
                literal.into()
            };
            equations.push((name.clone(), Size::Driven(rhs)));
        }
        equations.append(&mut self.intermediates);
        ensure!(equations.len() <= 768, "too many equation variables");
        Ok(equations)
    }

    fn rectangle(&mut self, s: &PlannedSketch) -> Result<[Size; 2]> {
        let PlannedLoop::Polygon(names) = s.outline() else {
            bail!("expected rectangular sketch")
        };
        let [a, b, c, d] = names.as_slice() else {
            bail!("expected four sides")
        };
        ensure!(
            s.points().len() == 4 && matches!(s.rules().len(), 7 | 10),
            "extra or missing rectangle constraints"
        );
        let pair = |p, q, x, y| (p == x && q == y) || (p == y && q == x);
        for (i, (x, y)) in [(a, b), (b, c), (c, d), (d, a)].into_iter().enumerate() {
            ensure!(
                s.rules().iter().any(|r| match r {
                    Rule::Horizontal { a, b } if i % 2 == 0 => pair(a, b, x, y),
                    Rule::Vertical { a, b } if i % 2 == 1 => pair(a, b, x, y),
                    _ => false,
                }),
                "missing axis alignment"
            );
        }
        let length = |p| {
            s.rules().iter().find_map(|r| match r {
                Rule::Distance { a: x, b: y, length } if pair(x, y, a, p) => Some(length),
                _ => None,
            })
        };
        let w = length(b).ok_or_eyre("missing width")?;
        let equal_sides = s.rules().iter().any(|r| match r {
            Rule::EqualLength {
                a: x,
                b: y,
                c: u,
                d: v,
            } => pair(x, y, a, b) && (pair(u, v, a, d) || pair(u, v, b, c)),
            _ => false,
        });
        let h = match length(d) {
            Some(h) => h,
            None if equal_sides => w,
            None => bail!("missing height"),
        };
        if s.rules().len() == 10 {
            let (left, bottom) = anchor(s)?;
            let (right, low) = pin(s, b).ok_or_eyre("missing second corner")?;
            let (high, top) = pin(s, c).ok_or_eyre("missing third corner")?;
            let (start, end) = pin(s, d).ok_or_eyre("missing last corner")?;
            let spans = |l: &Shared, r: &Shared, span: &Shared| {
                matches!((l.view(),r.view()),
                (Expr::Both(x,Op::Minus,p),Expr::Both(y,Op::Plus,q)) if x==y && p==q && p.as_ref()==(span.clone()/2.).view())
            };
            ensure!(
                low == bottom
                    && right == high
                    && left == start
                    && top == end
                    && spans(left, right, w)
                    && spans(bottom, top, h),
                "independent corner equations"
            );
        }
        Ok([self.size(w)?, self.size(h)?])
    }

    fn size(&mut self, f: &Shared) -> Result<Size> {
        if f.is_fixed() {
            return Ok(Size::Driving(self.parameters.value_of(f)?.value));
        }
        Ok(self.expression(f.view())?.into())
    }
    // intermediate variables preserve grouping in the flat token stream
    fn term(&mut self, e: &Expr) -> Result<Term> {
        Ok(match e {
            Expr::Value(q) => self.literal(*q).ok_or_eyre("unsupported literal")?,
            Expr::Parameter(k) => {
                self.referenced.insert(k.clone());
                Term::parameter(k)
            }
            _ => {
                let rhs = self.expression(e)?;
                if let Some((key, _)) = self
                    .intermediates
                    .iter()
                    .find(|(_, s)| matches!(s,Size::Driven(f) if *f==rhs))
                {
                    return Ok(Term::parameter(key));
                }
                let mut index = self.intermediates.len();
                let key = loop {
                    let key: Key = format!("Intermediate{index}").parse()?;
                    if self.parameters.value(&key).is_err()
                        && !self.intermediates.iter().any(|(k, _)| k == &key)
                    {
                        break key;
                    }
                    index += 1;
                };
                self.intermediates.push((key.clone(), Size::Driven(rhs)));
                Term::parameter(&key)
            }
        })
    }
    fn expression(&mut self, e: &Expr) -> Result<Formula> {
        Ok(match e {
            Expr::Both(left, op, right) => Formula::from(self.term(left)?).then(
                match op {
                    Op::Plus => Operator::Plus,
                    Op::Minus => Operator::Minus,
                    Op::Times => Operator::Times,
                    Op::Over => Operator::Over,
                    Op::Minimum => bail!("minimum is unsupported"),
                    Op::Maximum => bail!("maximum has no supported equation token"),
                },
                self.term(right)?,
            ),
            Expr::Negative(x) => {
                Formula::from(Term::Number(-1.)).then(Operator::Times, self.term(x)?)
            }
            Expr::Sin(_) | Expr::Cos(_) | Expr::Tan(_) | Expr::Sqrt(_) => {
                bail!("trigonometry and square roots are unsupported")
            }
            Expr::PositiveLength(_) => bail!("unsupported positive length constraint"),
            Expr::Absolute(_) => bail!("absolute value has no supported equation token"),
            Expr::Floor(_) => bail!("floor has no supported equation token"),
            Expr::Squared(x) => Formula::from(self.term(x)?).then(Operator::Times, self.term(x)?),
            _ => self.term(e)?.into(),
        })
    }
}

impl Compiler<'_> {
    // The native pattern repeats a cut, not an arbitrary placed tool.
    // Keep the seed depth as a dimension and every spacing as an equation.
    fn authored_pattern(
        &mut self,
        pattern: &PlannedPattern,
        cut: usize,
    ) -> Result<(Cut<Size>, Repeat<Size>)> {
        let PatternOp::Cut(Operand::Prism { on, sketch, height }) = &pattern.op else {
            bail!("pattern requires a prismatic cut")
        };
        ensure!(*on == PlannedPlane::xy(), "pattern seed needs the XY datum");
        let PlannedLoop::Circle { radius, .. } = sketch.outline() else {
            bail!("pattern seed needs a circular sketch")
        };
        let (x, y) = anchor(sketch)?;
        ensure!(
            self.parameters.value_of(height)?.value > 0.,
            "nonpositive seed depth"
        );
        let seed = Cut {
            shape: Shape::Circle {
                centre: [self.size(x)?, self.size(y)?],
                diameter: self.size(&(radius.clone() * 2.))?,
            },
            reach: Reach::Blind(self.size(height)?),
        };
        let mut row = |count: &Shared, step: &[Shared; 3]| -> Result<(Axis, Row<Size>)> {
            let Expr::Value(n) = count.view() else {
                bail!("pattern count requires a literal dimension")
            };
            let count = Count::new(n.value as u32)?;
            ensure!(
                f64::from(count.get()) == n.value,
                "nonintegral pattern count"
            );
            let [x, y, z] = step;
            ensure!(*z == Shared::mm(0.), "pattern leaves the sketch plane");
            let axis = if *y == Shared::mm(0.) {
                Axis::X
            } else {
                ensure!(*x == Shared::mm(0.), "oblique pattern");
                Axis::Y
            };
            let spacing = &step[axis as usize];
            ensure!(
                self.parameters.value_of(spacing)?.value > 0.,
                "nonpositive pattern spacing"
            );
            Ok((
                axis,
                Row {
                    count,
                    spacing: self.size(spacing)?,
                },
            ))
        };
        let (along, first, second) = match &*pattern.layout {
            PatternLayout::Linear {
                count,
                step,
                centered: false,
            } => {
                let (along, first) = row(count, step)?;
                (along, first, None)
            }
            PatternLayout::Grid {
                cols,
                rows,
                step_x,
                step_y,
                centered: false,
                row_stagger: None,
            } => {
                let (along, first) = row(cols, step_x)?;
                let (across, second) = row(rows, step_y)?;
                ensure!(
                    across == along.across(),
                    "grid requires perpendicular directions"
                );
                (along, first, Some(second))
            }
            _ => bail!("pattern requires an uncentered linear or rectangular layout"),
        };
        Ok((
            seed,
            Repeat {
                cut,
                along,
                first,
                second,
            },
        ))
    }

    // only fold consecutive holes with the same tool and symbolic increments
    fn pattern(
        &mut self,
        steps: &[PlannedFeature],
        cut: usize,
    ) -> Result<Option<(Repeat<Size>, usize)>> {
        let Work::Pocket { on, sketch, depth } = &steps[0].work else {
            return Ok(None);
        };
        let PlannedLoop::Circle { radius, .. } = sketch.outline() else {
            return Ok(None);
        };
        let centers: Vec<_> = steps
            .iter()
            .map_while(|step| {
                let Work::Pocket {
                    on: s,
                    sketch: other,
                    depth: d,
                } = &step.work
                else {
                    return None;
                };
                let PlannedLoop::Circle { radius: r, .. } = other.outline() else {
                    return None;
                };
                if on != s || d != depth || r != radius {
                    return None;
                }
                let (x, y) = anchor(other).ok()?;
                Some([x, y])
            })
            .collect();
        let [first, next, ..] = centers.as_slice() else {
            return Ok(None);
        };
        let axis = if first[1] == next[1] {
            Axis::X
        } else if first[0] == next[0] {
            Axis::Y
        } else {
            return Ok(None);
        };
        let a = axis as usize;
        let b = 1 - a;
        let increment = |k: usize, axis: usize| {
            let start = first[axis];
            let end = centers[k][axis];
            let Expr::Both(x, Op::Plus, d) = end.view() else {
                return None;
            };
            if x.as_ref() != start.view() {
                return None;
            }
            let spacing = self
                .parameters
                .value_of(end)
                .ok()?
                .minus(self.parameters.value_of(start).ok()?)
                .ok()?
                .expect(Dimension::LENGTH)
                .ok()?;
            (spacing > 0.).then_some(d.as_ref())
        };
        let Some(dx) = increment(1, a) else {
            return Ok(None);
        };
        let follows = |old: &Shared, new: &Shared, by: &Expr| matches!(new.view(), Expr::Both(x, Op::Plus, d) if x.as_ref() == old.view() && d.as_ref() == by);
        let mut width = 2;
        while width < centers.len()
            && centers[width][b] == first[b]
            && follows(centers[width - 1][a], centers[width][a], dx)
        {
            width += 1;
        }
        let mut length = width;
        let mut second = None;
        if centers.len() >= 2 * width
            && let Some(dy) = increment(width, b)
        {
            while length + width <= centers.len()
                && (length..length + width).all(|i| {
                    centers[i][a] == centers[i % width][a]
                        && follows(centers[i - width][b], centers[i][b], dy)
                })
            {
                length += width
            }
            if length > width {
                second = Some(Row {
                    count: Count::new((length / width) as u32)?,
                    spacing: self.expression(dy)?.into(),
                });
            }
        }
        let first = Row {
            count: Count::new(width as u32)?,
            spacing: self.expression(dx)?.into(),
        };
        Ok(Some((
            Repeat {
                cut,
                along: axis,
                first,
                second,
            },
            length,
        )))
    }
}
