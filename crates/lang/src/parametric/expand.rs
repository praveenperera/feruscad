use std::collections::BTreeMap;
use std::rc::Rc;

use super::{Binary, Block, Expr, Kind, Lower, Node, Series, Site, Span, Statement, Target, Value};
use crate::syntax::{For, Function};
use feruscad_files::parametric::{Formula, FormulaExpr};

const MAX_ROUNDS: usize = 2048;
const MAX_ITEMS: usize = 8192;

struct Frame {
    expression: Span,
    condition: Option<Span>,
    locals: BTreeMap<Span, Value>,
}

impl Frame {
    fn new(expression: Span) -> Self {
        Self {
            expression,
            condition: None,
            locals: BTreeMap::new(),
        }
    }

    fn branch(expression: Span, condition: Span) -> Self {
        Self {
            expression,
            condition: Some(condition),
            locals: BTreeMap::new(),
        }
    }
}

#[derive(Default)]
pub(super) struct Expansion {
    frames: Vec<Frame>,
    helpers: Vec<Span>,
    origins: BTreeMap<Site, PartOrigin>,
    rounds: usize,
    visits: usize,
    instance: usize,
}

struct PartOrigin {
    binding: Option<Span>,
    enclosing: Span,
    conditions: Vec<Span>,
}

impl Expansion {
    pub(super) fn record_part(&mut self, site: Site, owner: &super::Owner) {
        let binding = match owner {
            super::Owner::Binding(span) => Some(*span),
            _ => None,
        };
        let enclosing = self.frames.first().map_or(site.span, |f| f.expression);
        let conditions = self.frames.iter().filter_map(|f| f.condition).collect();
        self.origins.insert(
            site,
            PartOrigin {
                binding,
                enclosing,
                conditions,
            },
        );
    }

    pub(super) fn visit(&mut self) -> bool {
        self.visits += 1;
        self.visits <= 100_000
    }
    pub(super) fn local(&self, name: Span) -> Option<Value> {
        self.frames
            .iter()
            .rev()
            .find_map(|frame| frame.locals.get(&name))
            .cloned()
    }
}

pub(super) fn compare<T: PartialOrd>(a: &T, op: Binary, b: &T) -> Option<bool> {
    Some(match op {
        Binary::Equal => a == b,
        Binary::NotEqual => a != b,
        Binary::More => a > b,
        Binary::Less => a < b,
        Binary::AtMost => a <= b,
        Binary::AtLeast => a >= b,
        _ => return None,
    })
}

impl Node {
    pub(super) fn truth(&self) -> Option<bool> {
        if let Kind::Truth(b) = self.kind {
            Some(b)
        } else {
            None
        }
    }

    fn integer(&self) -> Option<i64> {
        if let Kind::Whole(n) = self.kind {
            Some(n)
        } else {
            None
        }
    }
}

fn bind(frame: &mut Frame, target: &Target, value: Value) -> Option<()> {
    match target {
        Target::Name(n) => {
            frame.locals.insert(n.span, value);
        }
        Target::Parts(names, _) => {
            let items = value.items()?;
            if names.len() != items.len() {
                return None;
            }
            frame.locals.extend(
                names
                    .iter()
                    .zip(items)
                    .map(|(name, v)| (name.span, v.clone())),
            );
        }
    }
    Some(())
}

pub(super) fn fits(formula: &Formula) -> bool {
    fn visit(expr: &FormulaExpr, remaining: &mut usize, depth: usize) -> bool {
        if *remaining == 0 || depth == 0 {
            return false;
        }
        *remaining -= 1;
        match expr {
            FormulaExpr::Value(_) | FormulaExpr::Parameter(_) => true,
            FormulaExpr::Both(a, _, b) => {
                visit(a, remaining, depth - 1) && visit(b, remaining, depth - 1)
            }
            FormulaExpr::Negative(x)
            | FormulaExpr::Squared(x)
            | FormulaExpr::Absolute(x)
            | FormulaExpr::Sin(x)
            | FormulaExpr::Cos(x)
            | FormulaExpr::Tan(x)
            | FormulaExpr::PositiveLength(x)
            | FormulaExpr::Sqrt(x) => visit(x, remaining, depth - 1),
        }
    }
    visit(formula.view(), &mut 4096, 128)
}

impl Lower<'_> {
    pub(super) fn reach_origin(&mut self, site: Site) {
        let super::Scope::Part { evaluated, .. } = &mut self.scope else {
            return;
        };
        if let Some(origin) = self.expansion.origins.get(&site) {
            evaluated.extend(origin.binding);
            let mut roots = Vec::with_capacity(1 + origin.conditions.len());
            roots.push(origin.enclosing);
            roots.extend(origin.conditions.iter().copied());
            super::trace(self.syntax, &self.definitions, evaluated, roots);
        }
    }

    pub(super) fn node(&mut self, span: Span, kind: Kind) -> Value {
        self.expansion.instance += 1;
        let kind = match kind {
            Kind::Scalar(ref f) | Kind::Integer(ref f, _) if !fits(f) => Kind::Unknown,
            Kind::Items(ref items) if items.len() > MAX_ITEMS => Kind::Unknown,
            other => other,
        };
        Rc::new(Node {
            instance: self.expansion.instance,
            span,
            kind,
        })
    }

    pub(super) fn polar(&mut self, node: &Node) -> Option<Value> {
        let r = node.arg(0)?.length()?;
        let a = node.arg(1)?.scalar()?;
        let x = self.node(node.span, Kind::Scalar(r.clone() * a.clone().cos()));
        let y = self.node(node.span, Kind::Scalar(r * a.sin()));
        Some(self.node(node.span, Kind::Items(vec![x, y])))
    }

    pub(super) fn builtin(&mut self, name: &str, args: &[&Expr]) -> Option<Kind> {
        let a = self.expr(args.first()?);
        if let Some(kind) = super::pattern::builtin(name, &a) {
            return Some(kind);
        }
        Some(match name {
            "sin" => Kind::Scalar(a.scalar()?.sin()),
            "cos" => Kind::Scalar(a.scalar()?.cos()),
            "tan" => Kind::Scalar(a.scalar()?.tan()),
            "sqrt" => Kind::Scalar(a.scalar()?.sqrt()),
            "min" | "max" => {
                let b = self.expr(args.get(1)?);
                match (a.integer(), b.integer(), name) {
                    (Some(x), Some(y), "min") => Kind::Whole(x.min(y)),
                    (Some(x), Some(y), _) => Kind::Whole(x.max(y)),
                    (_, _, "min") => Kind::Scalar(a.scalar()?.min(b.scalar()?)),
                    _ => Kind::Scalar(a.scalar()?.max(b.scalar()?)),
                }
            }
            "concat" => {
                let b = self.expr(args.get(1)?);
                Kind::Items(a.items()?.iter().chain(b.items()?).cloned().collect())
            }
            "flat" => {
                let mut flat = Vec::new();
                for group in a.items()? {
                    let items = group.items()?;
                    if flat.len() + items.len() > MAX_ITEMS {
                        return None;
                    }
                    flat.extend_from_slice(items);
                }
                Kind::Items(flat)
            }
            _ => return None,
        })
    }

    pub(super) fn inline(
        &mut self,
        helper: &Function,
        args: Vec<&Expr>,
        caller: Span,
    ) -> Option<Value> {
        if self.expansion.helpers.len() >= 16 || self.expansion.helpers.contains(&helper.name.span)
        {
            return None;
        }
        let mut frame = Frame::new(caller);
        for (param, expr) in helper.parameters.iter().zip(args) {
            let value = self.expr(expr);
            if matches!(value.kind, Kind::Unknown) {
                return None;
            }
            value.calls(&mut self.calls, &self.active);
            frame.locals.insert(param.name.span, value);
        }
        self.expansion.helpers.push(helper.name.span);
        self.expansion.frames.push(frame);
        let result = self.scoped(&helper.body);
        self.expansion.frames.pop();
        self.expansion.helpers.pop();
        result
    }

    pub(super) fn scoped(&mut self, block: &Block) -> Option<Value> {
        self.expansion.frames.push(Frame::new(block.span));
        let result = self.block_value(block);
        self.expansion.frames.pop();
        result
    }

    pub(super) fn scoped_branch(&mut self, block: &Block, condition: Span) -> Option<Value> {
        self.expansion
            .frames
            .push(Frame::branch(block.span, condition));
        let result = self.block_value(block);
        self.expansion.frames.pop();
        result
    }

    fn block_value(&mut self, block: &Block) -> Option<Value> {
        self.bind_locals(block)?;
        Some(self.expr(block.result.as_ref()?))
    }

    pub(super) fn bind_locals(&mut self, block: &Block) -> Option<()> {
        for stmt in &block.statements {
            let Statement::Let(binding) = stmt else {
                return None;
            };
            let value = self.expr(&binding.value);
            if matches!(value.kind, Kind::Unknown) {
                return None;
            }
            value.calls(&mut self.calls, &self.active);
            bind(self.expansion.frames.last_mut()?, &binding.target, value)?;
        }
        Some(())
    }

    pub(super) fn with_local<T>(
        &mut self,
        name: Span,
        value: Value,
        f: impl FnOnce(&mut Self) -> Option<T>,
    ) -> Option<T> {
        let mut frame = Frame::new(name);
        frame.locals.insert(name, value);
        self.expansion.frames.push(frame);
        let result = f(self);
        self.expansion.frames.pop();
        result
    }

    pub(super) fn unroll(&mut self, step: &For, span: Span) -> Option<Value> {
        let values = match &step.source {
            Series::Range { from, to, with_end } => {
                let start = self.expr(from).integer()?;
                let end = self.expr(to);
                if start == 0 && !with_end && matches!(end.kind, Kind::Integer(..)) {
                    return self.lift(step, span, &end);
                }
                let end = end.integer()?.checked_add(i64::from(*with_end))?;
                let count = usize::try_from(end.checked_sub(start)?.max(0)).ok()?;
                if count > MAX_ROUNDS - self.expansion.rounds {
                    return None;
                }
                (start..end)
                    .map(|n| self.node(span, Kind::Whole(n)))
                    .collect()
            }
            Series::List(expr) => {
                let list = self.expr(expr);
                list.calls(&mut self.calls, &self.active);
                list.items()?.to_vec()
            }
        };
        if values.len() > MAX_ROUNDS - self.expansion.rounds {
            return None;
        }
        self.expansion.rounds += values.len();
        let mut state = step.state.as_ref().map(|(_, init)| self.expr(init));
        if let Some(initial) = &state {
            if matches!(initial.kind, Kind::Unknown) {
                return None;
            }
            initial.calls(&mut self.calls, &self.active);
        }
        let mut items = Vec::new();
        for value in values {
            let mut frame = Frame::new(span);
            bind(&mut frame, &step.target, value)?;
            if let (Some((name, _)), Some(previous)) = (&step.state, &state) {
                frame.locals.insert(name.span, previous.clone());
            }
            self.expansion.frames.push(frame);
            let guard = step
                .guard
                .as_ref()
                .map_or(Some(true), |expr| self.expr(expr).truth());
            let result = if guard == Some(true) {
                self.block_value(&step.body)
            } else {
                None
            };
            self.expansion.frames.pop();
            if !guard? {
                continue;
            }
            let result = result?;
            if matches!(result.kind, Kind::Unknown) {
                return None;
            }
            if state.is_some() {
                result.calls(&mut self.calls, &self.active);
                state = Some(result);
            } else {
                items.push(result);
            }
        }
        Some(state.unwrap_or_else(|| self.node(span, Kind::Items(items))))
    }
}
