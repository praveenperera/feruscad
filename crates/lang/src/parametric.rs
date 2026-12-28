//! Lower a checked, straight-line FerusCAD build into editable model steps.
mod sketch;
mod solid;

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::rc::Rc;
use std::sync::LazyLock;

use crate::capture::{
    self, Binary, Binding, Expr, ExprKind, Piece, Statement, Syntax, Target, Unary,
};
use crate::diagnostic::Diagnostic;
use crate::source::{Source, Span};
use feruscad_files::parametric::{
    Check, Formula, FormulaError, IntentKind, ItemId, Key, KeyError, Limit, Measurement,
    ModelError, ModelParts, Origin, Outcome, Parameters, ParametricModel, PlannedRequirement,
    Purpose, Transfer,
};

/// Errors from the language checker or the IR validator. When no body can be
/// represented, the transfer report remains available.
#[derive(Debug)]
pub enum Error {
    /// The source failed language checks.
    Language(Vec<Diagnostic>),
    /// The captured equations could not be evaluated.
    Formula(FormulaError),
    /// Model validation failed. Transfers describe omissions during capture.
    Model(ModelError, Vec<Transfer>),
}

/// How much of the source the editable model represents
#[derive(Debug)]
pub enum Capture {
    /// No transfer lost information
    Complete(ParametricModel),
    /// At least one transfer lost information
    Partial(PartialCapture),
}

impl Capture {
    fn from_model(model: ParametricModel) -> Self {
        let mut transfers = model.transfers();
        // keep the losses together so both reports can borrow the same entries
        transfers.sort_by_key(|entry| !entry.outcome.is_loss());
        let losses = transfers.partition_point(|entry| entry.outcome.is_loss());
        match NonZeroUsize::new(losses) {
            None => Self::Complete(model),
            Some(losses) => Self::Partial(PartialCapture {
                model,
                transfers,
                losses,
            }),
        }
    }

    /// Return the model only if every transfer preserved the source information
    #[expect(
        clippy::result_large_err,
        reason = "both outcomes return the same model by value for the caller to use"
    )]
    pub fn into_complete(self) -> Result<ParametricModel, PartialCapture> {
        match self {
            Self::Complete(model) => Ok(model),
            Self::Partial(partial) => Err(partial),
        }
    }
}

/// A model that requires explicit acceptance of its losses before use
#[derive(Debug)]
pub struct PartialCapture {
    model: ParametricModel,
    transfers: Vec<Transfer>,
    losses: NonZeroUsize,
}

impl PartialCapture {
    /// What the model omits or represents with less information
    pub fn omissions(&self) -> &[Transfer] {
        &self.transfers[..self.losses.get()]
    }

    /// All transfers, with the losses first
    pub fn transfers(&self) -> &[Transfer] {
        &self.transfers
    }

    /// Accept the omissions and take the model with its transfer notes
    pub fn into_partial_model(self) -> ParametricModel {
        self.model
    }
}

/// Map a FerusCAD part or model name to a parametric [`Key`]
///
/// FerusCAD names use `-` as their word separator while parametric keys use `_` so formulas stay
/// unambiguous. Callers checking multiple names must refuse collisions.
pub fn part_key(name: &str) -> Result<Key, KeyError> {
    name.replace('-', "_").parse()
}

/// Capture the default configuration and report any losses before the model is used
pub fn lower(source: &Source, name: Key) -> Result<Capture, Error> {
    capture::with_syntax(source, |syntax| {
        let mut state = Lower {
            source,
            syntax: &syntax,
            names: BTreeMap::new(),
            formulas: vec![],
            parts: ModelParts::default(),
            notes: vec![],
            calls: BTreeMap::new(),
            guards: vec![],
        };
        state.build()?;
        let mut model = ParametricModel::new(name, state.parts)
            .map_err(|e| Error::Model(e, state.notes.clone()))?;
        for note in state.notes {
            model = model.with_note(note).map_err(|e| Error::Model(e, vec![]))?;
        }
        Ok(Capture::from_model(model))
    })
    .map_err(Error::Language)?
}

struct Lower<'a> {
    source: &'a Source,
    syntax: &'a Syntax<'a>,
    names: BTreeMap<String, Value>,
    formulas: Vec<(Key, Formula)>,
    parts: ModelParts,
    notes: Vec<Transfer>,
    calls: BTreeMap<Span, &'static str>,
    guards: Vec<Guard>,
}

struct Guard {
    span: Span,
    reason: String,
    left: Value,
    limit: Limit,
    right: Value,
}

impl Guard {
    fn check(&self, captured: &BTreeMap<Span, Key>) -> Option<Check> {
        let (of, measurement, limit, size) = match (&self.left.kind, &self.right.kind) {
            (Kind::Extent(of, axis), _) => (of, *axis, self.limit, self.right.scalar()?),
            (_, Kind::Extent(of, axis)) => {
                let limit = match self.limit {
                    Limit::Less => Limit::Greater,
                    Limit::Greater => Limit::Less,
                    Limit::LessOrEqual => Limit::GreaterOrEqual,
                    Limit::GreaterOrEqual => Limit::LessOrEqual,
                    Limit::AtLeast => Limit::AtMost,
                    Limit::AtMost => Limit::AtLeast,
                    other => other,
                };
                (of, *axis, limit, self.left.scalar()?)
            }
            _ => {
                return Some(Check::Formula {
                    left: self.left.scalar()?,
                    limit: self.limit,
                    right: self.right.scalar()?,
                });
            }
        };
        Some(Check::Measured {
            part: captured.get(of)?.clone(),
            measurement,
            limit,
            size,
        })
    }
}

// Keep resolved arguments shared. A let can be reused, including after a
// different binding has shadowed one of the names it read.
type Value = Rc<Node>;
struct Node {
    span: Span,
    kind: Kind,
}

enum Kind {
    Whole(i64),
    Scalar(Formula),
    Extent(Span, Measurement),
    Text(String),
    Items(Vec<Value>),
    Call(&'static str, Vec<Option<Value>>),
    Up,
    Down,
    Unknown,
}

impl Node {
    fn calls(&self, seen: &mut BTreeMap<Span, &'static str>) {
        match &self.kind {
            Kind::Call(call, args) if seen.insert(self.span, call).is_none() => {
                args.iter().flatten().for_each(|arg| arg.calls(seen));
            }
            Kind::Items(items) => items.iter().for_each(|item| item.calls(seen)),
            _ => {}
        }
    }

    fn call(&self) -> &str {
        match self.kind {
            Kind::Call(name, _) => name,
            _ => "",
        }
    }
    fn arg(&self, n: usize) -> Option<&Node> {
        let Kind::Call(_, args) = &self.kind else {
            return None;
        };
        args.get(n)?.as_deref()
    }
    fn extra(&self, from: usize) -> bool {
        matches!(&self.kind, Kind::Call(_, args) if args.iter().skip(from).any(Option::is_some))
    }
    fn items(&self) -> Option<&[Value]> {
        match &self.kind {
            Kind::Items(all) => Some(all),
            _ => None,
        }
    }
    fn scalar(&self) -> Option<Formula> {
        match &self.kind {
            Kind::Whole(n) if n.unsigned_abs() <= 1 << 53 => Some(Formula::number(*n as f64)),
            Kind::Scalar(f) => Some(f.clone()),
            Kind::Call("box_gap", _) => self.box_gap(),
            Kind::Call("volume", _) => self.arg(0)?.volume(),
            _ => None,
        }
    }
    fn binary(&self, op: Binary, other: &Node) -> Kind {
        if let (Kind::Whole(a), Kind::Whole(b)) = (&self.kind, &other.kind)
            && op != Binary::Divide
        {
            return match op {
                Binary::Add => a.checked_add(*b),
                Binary::Subtract => a.checked_sub(*b),
                Binary::Multiply => a.checked_mul(*b),
                Binary::Remainder => a.checked_rem_euclid(*b),
                _ => None,
            }
            .map_or(Kind::Unknown, Kind::Whole);
        }
        match (self.scalar(), op, other.scalar()) {
            (Some(a), Binary::Add, Some(b)) => Kind::Scalar(a + b),
            (Some(a), Binary::Subtract, Some(b)) => Kind::Scalar(a - b),
            (Some(a), Binary::Multiply, Some(b)) => Kind::Scalar(a * b),
            (Some(a), Binary::Divide, Some(b)) => Kind::Scalar(a / b),
            _ => Kind::Unknown,
        }
    }
    fn length(&self) -> Option<Formula> {
        let f = self.scalar()?;
        Some(if f == Formula::number(0.) {
            Formula::mm(0.)
        } else {
            f
        })
    }
    fn coords<const N: usize>(&self) -> Option<[Formula; N]> {
        self.items()?
            .iter()
            .map(|v| v.length())
            .collect::<Option<Vec<_>>>()?
            .try_into()
            .ok()
    }
    fn key(&self) -> Option<Key> {
        match &self.kind {
            Kind::Text(s) => s.parse().ok(),
            _ => None,
        }
    }
    fn text_part_key(&self) -> Option<(&str, Key)> {
        match &self.kind {
            Kind::Text(s) => Some((s.as_str(), part_key(s).ok()?)),
            _ => None,
        }
    }
    fn part_raw_and_key(&self) -> Option<(&str, Key)> {
        (self.call() == "part").then_some(())?;
        self.arg(0)?.text_part_key()
    }
    fn part_name(&self) -> Option<Key> {
        self.part_raw_and_key().map(|(_, key)| key)
    }
}

fn key(name: &str) -> Key {
    name.parse().expect("internal name")
}

fn bare(mut e: &Expr) -> &Expr {
    while let ExprKind::Try { value, .. } = &e.kind {
        e = value;
    }
    e
}

impl Lower<'_> {
    fn loss(&mut self, what: IntentKind, span: Span) {
        self.loss_why(
            what,
            span,
            format!(
                "line {}: {}",
                self.source.place(span.start).line,
                self.source.slice(span)
            ),
        );
    }

    fn loss_why(&mut self, what: IntentKind, _span: Span, why: String) {
        self.notes.push(Transfer {
            what,
            of: ItemId::Model,
            origin: Origin::Authored,
            outcome: Outcome::Unsupported,
            why,
        });
    }

    fn expr(&self, expr: &Expr) -> Value {
        let e = bare(expr);
        let kind = match &e.kind {
            ExprKind::Name(n) if self.names.contains_key(&*n.text) => {
                return self.names[&*n.text].clone();
            }
            ExprKind::Name(n) if &*n.text == "Z" => Kind::Up,
            ExprKind::Name(n) if &*n.text == "GROUND" => Kind::Call("GROUND", vec![]),
            ExprKind::Real(q) => Kind::Scalar(Formula::fixed(*q)),
            ExprKind::Whole(0) => self
                .syntax
                .zero(e.span)
                .map_or(Kind::Whole(0), |q| Kind::Scalar(Formula::fixed(q))),
            ExprKind::Whole(n) => Kind::Whole(*n),
            ExprKind::Text(parts) => match &parts[..] {
                [Piece::Letters(s)] => Kind::Text(s.clone()),
                _ => Kind::Unknown,
            },
            ExprKind::List(all) | ExprKind::Tuple(all) => {
                Kind::Items(all.iter().map(|v| self.expr(v)).collect())
            }
            ExprKind::Unary(Unary::Minus, x) => {
                let x = self.expr(x);
                match x.kind {
                    Kind::Up => Kind::Down,
                    Kind::Down => Kind::Up,
                    Kind::Whole(n) => n.checked_neg().map_or(Kind::Unknown, Kind::Whole),
                    _ => x.scalar().map_or(Kind::Unknown, |x| Kind::Scalar(-x)),
                }
            }
            ExprKind::Binary {
                left,
                operator,
                right,
                ..
            } => self.expr(left).binary(*operator, &self.expr(right)),
            ExprKind::Field { target, name } => {
                let v = self.expr(target);
                let axis = ["x", "y", "z"]
                    .into_iter()
                    .position(|s| s == name.text.as_ref());
                if let Some(value) = axis.and_then(|i| v.items()?.get(i)) {
                    return value.clone();
                }
                axis.and_then(|i| v.component(i)).unwrap_or(Kind::Unknown)
            }
            _ => {
                if let Some((name, slots)) = self.syntax.call(e) {
                    Kind::Call(
                        name,
                        slots.into_iter().map(|s| s.map(|v| self.expr(v))).collect(),
                    )
                } else if let Some(of) = self.syntax.absolute(e.span) {
                    let x = self.expr(of);
                    match x.kind {
                        Kind::Whole(n) => n.checked_abs().map_or(Kind::Unknown, Kind::Whole),
                        _ => x.scalar().map_or(Kind::Unknown, |x| Kind::Scalar(x.abs())),
                    }
                } else if let Some(of) = self.syntax.squared(e.span) {
                    self.expr(of)
                        .scalar()
                        .map_or(Kind::Unknown, |x| Kind::Scalar(x.squared()))
                } else {
                    Kind::Unknown
                }
            }
        };
        Rc::new(Node { span: e.span, kind })
    }

    fn bind(&mut self, b: &Binding) {
        let name = match &b.target {
            Target::Name(name) => name,
            Target::Parts(names, _) => {
                // even an unsupported binding hides every earlier value of its names
                for name in names.iter().filter(|name| !name.is_nothing()) {
                    let unknown = Node {
                        span: name.span,
                        kind: Kind::Unknown,
                    };
                    self.names.insert(name.text.to_string(), Rc::new(unknown));
                }
                self.loss(IntentKind::Equations, b.value.span);
                return;
            }
        };
        let mut v = self.expr(&b.value);
        // an extent needs the finished solid, so it cannot be a parameter equation
        if self.syntax.real(&b.value) && !matches!(v.kind, Kind::Extent(..)) {
            if let (Ok(k), Some(f)) = (name.text.parse::<Key>(), v.scalar()) {
                let k = if self.formulas.iter().any(|(old, _)| old == &k) {
                    key(&format!("local_{}", name.span.start))
                } else {
                    k
                };
                self.formulas.push((k.clone(), f));
                v = Rc::new(Node {
                    span: b.value.span,
                    kind: Kind::Scalar(Formula::of(&k)),
                });
            } else {
                self.loss(IntentKind::Equations, b.value.span);
            }
        } else if matches!(v.kind, Kind::Unknown) {
            self.loss(IntentKind::Features, b.value.span);
        }
        // keep the effects of a binding even after its name is shadowed
        v.calls(&mut self.calls);
        self.names.insert(name.text.to_string(), v);
    }

    fn discarded(&mut self, represented: &BTreeMap<Span, &'static str>) {
        // a result can be discarded without a question mark. The SDK also checks
        // side indices immediately, before it returns the face name
        static FALLIBLE: LazyLock<BTreeSet<&str>> = LazyLock::new(|| {
            crate::sdk::sketch_registry()
                .functions()
                .iter()
                .filter(|f| f.result.must_use().is_some())
                .map(|f| f.name)
                .chain(["side"])
                .collect()
        });
        for (span, call) in std::mem::take(&mut self.calls) {
            if !represented.contains_key(&span) && FALLIBLE.contains(call) {
                let kind = match call {
                    "mated" => IntentKind::Mates,
                    "verify" | "check_clearance" | "check_inter_group_clearance" => {
                        IntentKind::Requirements
                    }
                    _ => IntentKind::Features,
                };
                self.loss(kind, span);
            }
        }
    }

    fn require(&mut self, reason: String, check: Check) {
        self.parts.requirements.push(PlannedRequirement {
            name: key(&format!(
                "requirement_{}",
                self.parts.requirements.len() + 1
            )),
            purpose: Purpose::Functional,
            reason,
            check,
        });
    }

    fn guard(&mut self, e: &Expr, reason: Option<&str>) {
        // Keep the dependencies of the two bounds separate.
        if let ExprKind::Binary {
            left,
            operator: Binary::And,
            right,
            ..
        } = &e.kind
        {
            self.guard(left, reason);
            self.guard(right, reason);
            return;
        }
        let text = reason
            .unwrap_or_else(|| self.source.slice(e.span))
            .to_string();
        let comparison = || {
            let ExprKind::Binary {
                left,
                operator,
                right,
                ..
            } = &e.kind
            else {
                return None;
            };
            let limit = match operator {
                Binary::Less => Limit::Less,
                Binary::More => Limit::Greater,
                Binary::AtLeast => Limit::GreaterOrEqual,
                Binary::AtMost => Limit::LessOrEqual,
                Binary::Equal => Limit::Equal,
                Binary::NotEqual => Limit::NotEqual,
                _ => return None,
            };
            Some((self.expr(left), limit, self.expr(right)))
        };
        if let Some((left, limit, right)) = comparison() {
            self.guards.push(Guard {
                span: e.span,
                reason: text,
                left,
                limit,
                right,
            });
        } else {
            self.loss(IntentKind::Requirements, e.span);
            self.require(text, Check::Outside);
        }
    }

    fn build(&mut self) -> Result<(), Error> {
        let syntax = self.syntax;
        for (name, span, values) in syntax.inputs() {
            let (Ok(k), Some([value, lo, hi])) = (name.parse::<Key>(), values) else {
                self.loss(IntentKind::Equations, span);
                continue;
            };
            self.formulas.push((k.clone(), Formula::fixed(value)));
            let left = Formula::of(&k);
            self.names.insert(
                name.to_owned(),
                Rc::new(Node {
                    span,
                    kind: Kind::Scalar(left.clone()),
                }),
            );
            for (limit, end) in [(Limit::GreaterOrEqual, lo), (Limit::LessOrEqual, hi)] {
                self.require(
                    format!("{name} {} {end}", limit.as_str()),
                    Check::Formula {
                        left: left.clone(),
                        limit,
                        right: Formula::fixed(end),
                    },
                );
            }
        }
        for (expr, reason) in syntax.rules() {
            self.guard(expr, reason);
        }
        for binding in syntax.globals() {
            self.bind(binding);
        }
        let (statements, result) = syntax.build();
        for step in statements {
            match step {
                Statement::Let(b) => self.bind(b),
                Statement::Do(e) => {
                    let call = bare(e);
                    if let Some(guard) = syntax.guard(call.span) {
                        let message = match &call.kind {
                            ExprKind::Call { arguments, .. }
                            | ExprKind::Method { arguments, .. } => {
                                arguments.last().and_then(|a| {
                                    if let Kind::Text(s) = &self.expr(&a.value).kind {
                                        Some(s.clone())
                                    } else {
                                        None
                                    }
                                })
                            }
                            _ => None,
                        };
                        self.guard(guard, message.as_deref());
                    } else {
                        self.loss(IntentKind::Requirements, e.span);
                    }
                }
            }
        }
        self.parts.parameters =
            Parameters::new(std::mem::take(&mut self.formulas)).map_err(Error::Formula)?;
        if let Some(e) = result {
            let design = self.expr(e);
            let mut seen = BTreeMap::new();
            design.calls(&mut seen);
            let captured = self.design(&design);
            for guard in std::mem::take(&mut self.guards) {
                if let Some(check) = guard.check(&captured) {
                    guard.left.calls(&mut seen);
                    guard.right.calls(&mut seen);
                    self.require(guard.reason, check);
                } else {
                    self.loss(IntentKind::Requirements, guard.span);
                    self.require(guard.reason, Check::Outside);
                }
            }
            self.discarded(&seen);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_lossy_transfers_make_a_capture_partial() {
        let source = Source::new(
            "plate.fcad",
            r#"//! Plate
fn build() -> Result<Design> {
    let plate = part("plate", rectangle(width: 10mm, height: 10mm)?.extrude(2mm)?)?
    design(parts: [plate])
}"#,
        );
        let model = lower(&source, key("plate"))
            .unwrap()
            .into_complete()
            .unwrap();
        let note = |outcome| Transfer {
            what: IntentKind::Features,
            of: ItemId::Model,
            origin: Origin::Authored,
            outcome,
            why: "plate extrusion".into(),
        };
        let model = model.with_note(note(Outcome::Preserved)).unwrap();
        let model = model.with_note(note(Outcome::Translated)).unwrap();
        let model = Capture::from_model(model).into_complete().unwrap();
        for loss in [
            Outcome::Unsupported,
            Outcome::Missing,
            Outcome::Fixed,
            Outcome::Approximated,
            Outcome::Invalidated,
        ] {
            let changed = model.clone().with_note(note(loss)).unwrap();
            let partial = Capture::from_model(changed).into_complete().unwrap_err();
            assert_eq!(partial.omissions(), &[note(loss)]);
            assert_eq!(
                partial.transfers(),
                &[
                    note(loss),
                    note(Outcome::Preserved),
                    note(Outcome::Translated)
                ]
            );
        }
    }

    #[test]
    fn hyphenated_part_names_capture_and_collisions_refuse() {
        let source = Source::new(
            "doors.fcad",
            r#"//! Doors
fn build() -> Result<Design> {
    let base = part("base", rectangle(width: 20mm, height: 12mm)?.extrude(3mm)?)?
    let door = part("left-door", rectangle(width: 10mm, height: 8mm)?.extrude(2mm)?)?
    design(parts: [base, door])
}"#,
        );
        let model = lower(&source, part_key("front-doors").unwrap())
            .unwrap()
            .into_complete()
            .unwrap();
        let rebuilt = model.rebuild().unwrap();
        assert!(rebuilt.part(&part_key("base").unwrap()).is_some());
        assert!(rebuilt.part(&part_key("left-door").unwrap()).is_some());

        let colliding = Source::new(
            "collide.fcad",
            r#"//! Collide
fn build() -> Result<Design> {
    let a = part("left-door", rectangle(width: 20mm, height: 12mm)?.extrude(3mm)?)?
    let b = part("left_door", rectangle(width: 10mm, height: 8mm)?.extrude(2mm)?)?
    design(parts: [a, b])
}"#,
        );
        let partial = lower(&colliding, part_key("collide").unwrap())
            .unwrap()
            .into_complete()
            .unwrap_err();
        assert!(
            partial
                .omissions()
                .iter()
                .any(|t| t.why.contains("collides with")),
            "{:?}",
            partial.omissions()
        );
    }
}
