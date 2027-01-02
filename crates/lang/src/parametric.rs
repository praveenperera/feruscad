//! Lower a checked FerusCAD build into editable model steps.
mod advanced;
mod answers;
mod bounds;
mod checks_extra;
mod choices;
mod curves;
mod expand;
mod fallible;
mod freeform_topo;
mod gears;
mod interval;
mod lattice;
mod lists;
mod lost_sizes;
mod mechanical;
mod motion;
mod numbers;
pub(crate) mod pattern;
mod printer;
mod profiles2d;
mod provenance;
pub(crate) mod recipes;
mod references;
mod seams;
mod shapes;
mod sketch;
mod solid;
mod surface_detail;
mod text_inputs;

use bounds::Bounds;
use expand::{Named, Trail};
use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::rc::Rc;
use std::sync::LazyLock;

use crate::capture::{
    self, Binary, Binding, Expr, ExprKind, Piece, Statement, Syntax, Target, Unary,
};
use crate::check::ProgramInput;
use crate::diagnostic::{Code, Diagnostic};
use crate::source::{Source, Span};
use crate::syntax::{Block, Series};
use feruscad::InputValue;
use feruscad_files::parametric::{
    CardinalAxis, Check, Formula, FormulaError, FormulaExpr, IntentKind, ItemId, Key, KeyError,
    Limit, Measurement, ModelError, ModelParts, Origin, Outcome, Parameters, ParametricModel,
    PlannedDirection, PlannedRequirement, Purpose, Transfer,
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
    lower_with_context(source, name, &feruscad::Printer::unmeasured(), &|_| {
        Err(std::io::ErrorKind::NotFound.into())
    })
}

/// Capture numeric defaults with the evaluator's printer and model-relative asset reader.
pub fn lower_with_context(
    source: &Source,
    name: Key,
    printer: &feruscad::Printer,
    read: crate::ReadFile<'_>,
) -> Result<Capture, Error> {
    lower_at(source, name, &[], printer, read)
}

/// Capture the model as a caller sets it, with these values in place of the declared defaults
///
/// A switch can decide which parts a model has. The capture then holds the parts of its selection,
/// so whoever wants the others starts from them. Each value is read as [`Job::sizes`](crate::Job::sizes)
/// are, and one that its input does not take is an [`Error::Language`]
pub fn lower_at(
    source: &Source,
    name: Key,
    sizes: &[(String, String)],
    printer: &feruscad::Printer,
    read: crate::ReadFile<'_>,
) -> Result<Capture, Error> {
    capture_scope(source, name, Scope::Design, sizes, printer, read)
}

/// Capture one part in definition coordinates with only the equations, bounds,
/// and checks it depends on
///
/// Losses with no known owner still apply. Assembly relationships and checks
/// outside this definition are reported separately from shape losses
pub fn lower_part(source: &Source, name: Key, part: Key) -> Result<Capture, Error> {
    lower_part_with_context(
        source,
        name,
        part,
        &feruscad::Printer::unmeasured(),
        &|_| Err(std::io::ErrorKind::NotFound.into()),
    )
}

/// Capture a selection using the same printer and assets as a whole design.
pub fn lower_part_with_context(
    source: &Source,
    name: Key,
    part: Key,
    printer: &feruscad::Printer,
    read: crate::ReadFile<'_>,
) -> Result<Capture, Error> {
    lower_part_at(source, name, part, &[], printer, read)
}

/// Capture one part of the model as a caller sets it, as [`lower_at`] does for all of them
pub fn lower_part_at(
    source: &Source,
    name: Key,
    part: Key,
    sizes: &[(String, String)],
    printer: &feruscad::Printer,
    read: crate::ReadFile<'_>,
) -> Result<Capture, Error> {
    capture_scope(
        source,
        name,
        Scope::Part {
            part,
            reached: BTreeSet::new(),
            evaluated: BTreeSet::new(),
        },
        sizes,
        printer,
        read,
    )
}

enum Scope {
    Design,
    Part {
        part: Key,
        reached: BTreeSet<Span>,
        evaluated: BTreeSet<Span>,
    },
}

#[derive(Clone)]
enum Owner {
    Global,
    Binding(Span),
    Part(Key),
}

impl Scope {
    fn retains_loss(&self, owner: &Owner) -> bool {
        self.includes(owner)
            || matches!((self, owner), (Self::Part { evaluated, .. }, Owner::Binding(span)) if evaluated.contains(span))
    }

    fn includes(&self, owner: &Owner) -> bool {
        match (self, owner) {
            (Self::Design, _) | (_, Owner::Global) => true,
            (Self::Part { part, .. }, Owner::Part(name)) => part == name,
            (Self::Part { reached, .. }, Owner::Binding(span)) => reached.contains(span),
        }
    }
}

/// The inputs of a model with the values of a caller as their defaults
fn starting_at(
    inputs: &[ProgramInput],
    sizes: &[(String, String)],
) -> Result<Vec<ProgramInput>, Box<Diagnostic>> {
    let mut own = inputs.to_vec();
    let mut set = BTreeSet::new();
    for (name, value) in sizes {
        let refused = |message| Box::new(Diagnostic::new(Code::BadInput, Span::default(), message));
        let input = own
            .iter_mut()
            .find(|input| *input.name == **name)
            .ok_or_else(|| refused(format!("the model has no input `{name}`")))?;
        if !set.insert(name) {
            return Err(refused(format!("`{name}` has two values")));
        }
        let (_, value) = input.parse(value)?;
        input.default = match value {
            InputValue::Quantity(size) => size.to_string(),
            InputValue::Count(count) => count.to_string(),
            InputValue::Switch(is_on) => is_on.to_string(),
            InputValue::Choice(text) | InputValue::Text(text) => text,
            _ => return Err(refused(format!("a capture cannot start from `{name}`"))),
        };
    }
    Ok(own)
}

fn capture_scope(
    source: &Source,
    name: Key,
    scope: Scope,
    sizes: &[(String, String)],
    printer: &feruscad::Printer,
    read: crate::ReadFile<'_>,
) -> Result<Capture, Error> {
    capture::with_syntax(source, |syntax| {
        let inputs =
            starting_at(syntax.inputs, sizes).map_err(|problem| Error::Language(vec![*problem]))?;
        let mut syntax = syntax;
        syntax.inputs = &inputs;
        let mut state = Lower {
            source,
            printer,
            read,
            rules: BTreeMap::new(),
            choices: BTreeMap::new(),
            clearances: vec![],
            contents: BTreeMap::new(),
            drawing_calls: BTreeMap::new(),
            syntax: &syntax,
            scope,
            definitions: BTreeMap::new(),
            parameter_names: BTreeSet::new(),
            source_names: BTreeSet::new(),
            formulas: vec![],
            parts: ModelParts::default(),
            notes: vec![],
            lost: lost_sizes::LostSizes::default(),
            calls: BTreeMap::new(),
            active: Owner::Global,
            demands: vec![],
            other_guards: vec![],
            unchecked: BTreeMap::new(),
            constants: RefCell::new(None),
            expansion: expand::Expansion::default(),
            maps: syntax.read_by_calls(&surface_detail::MAPS),
            answers: answers::Answers::new(&syntax),
            footing: answers::Footing::default(),
        };
        state.build()?;
        let notes: Vec<_> = state
            .notes
            .into_iter()
            .filter(|(owner, _)| state.scope.retains_loss(owner))
            .map(|(_, note)| note)
            .collect();
        let lost: Vec<_> = state.lost.into_parts().collect();
        let mut model = ParametricModel::new(name, state.parts).map_err(|e| {
            let losses = notes.iter().filter(|note| note.outcome.is_loss()).cloned();
            let lost = lost.iter();
            let lost = lost.map(|(_, loft)| lost_sizes::transfer(source, ItemId::Model, loft));
            Error::Model(e, losses.chain(lost).collect())
        })?;
        model = model.with_source_names(state.source_names);
        let lost = lost.iter().map(|(part, loft)| {
            let part = model.part_id(part).map_or(ItemId::Model, ItemId::Part);
            lost_sizes::transfer(source, part, loft)
        });
        let notes: Vec<_> = notes.into_iter().chain(lost).collect();
        for note in notes {
            model = model.with_note(note).map_err(|e| Error::Model(e, vec![]))?;
        }
        Ok(Capture::from_model(model))
    })
    .map_err(Error::Language)?
}

struct Lower<'a> {
    source: &'a Source,
    printer: &'a feruscad::Printer,
    read: crate::ReadFile<'a>,
    rules: BTreeMap<Key, printer::Rule>,
    choices: BTreeMap<Key, choices::Choice>,
    clearances: Vec<(usize, choices::Clearance)>,
    contents: BTreeMap<Key, text_inputs::Content>,
    /// The calls behind each row that holds a drawing
    drawing_calls: BTreeMap<Key, Value>,
    syntax: &'a Syntax<'a>,
    scope: Scope,
    definitions: BTreeMap<Span, Definition>,
    parameter_names: BTreeSet<Key>,
    source_names: BTreeSet<Key>,
    formulas: Vec<(Span, Key, Formula)>,
    parts: ModelParts,
    notes: Vec<(Owner, Transfer)>,
    lost: lost_sizes::LostSizes,
    active: Owner,
    calls: BTreeMap<Site, (&'static str, Owner)>,
    demands: Vec<Demand>,
    /// Branches of another selection with requirements that this capture never sees
    other_guards: Vec<(Span, provenance::Switches)>,
    /// The calls behind the checks that are reported as lost
    unchecked: BTreeMap<Site, (&'static str, Owner)>,
    constants: RefCell<Option<expand::Constants>>,
    expansion: expand::Expansion,
    /// Declarations that the rows of a height map come from
    maps: BTreeSet<Span>,
    answers: answers::Answers,
    footing: answers::Footing,
}

/// Something that every accepted design meets
struct Demand {
    sure: answers::Sure,
    span: Span,
    what: Demanded,
}

enum Demanded {
    Guard(Guard),
    /// A spring that the kernel accepted
    Spring(Value),
}

impl Demanded {
    fn values(&self) -> Vec<&Value> {
        match self {
            Self::Guard(guard) => vec![&guard.left, &guard.right],
            Self::Spring(spring) => vec![spring],
        }
    }
}

struct Guard {
    reason: String,
    left: Value,
    limit: Limit,
    right: Value,
}

impl Guard {
    fn check(&self, captured: &BTreeMap<Site, Key>) -> Option<Check> {
        if self.left.call() == "gap"
            && let Some(mesh) = self.left.arg(0)?.train_mesh()
        {
            return Some(Check::Motion(Box::new(
                feruscad_files::parametric::MotionCheck::GearGap {
                    mesh: Box::new(mesh),
                    limit: self.limit,
                    size: self.right.length()?,
                },
            )));
        }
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
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Site {
    span: Span,
    instance: usize,
}

struct Node {
    instance: usize,
    span: Span,
    kind: Kind,
    direction: OnceCell<Option<Box<PlannedDirection>>>,
    /// The switches that decide this value. For a list or a record, those that decide where its
    /// items are, as each item has its own
    chosen_by: provenance::Switches,
    /// Whether it or an item in it has such a switch
    is_decided: bool,
    holds_part: bool,
}

#[derive(Clone)]
enum Kind {
    Whole(i64),
    Integer(Formula, Bounds),
    Affine(Box<pattern::Affine>),
    Wave(bool, Box<pattern::Affine>, Option<Formula>),
    Layout(Box<feruscad_files::parametric::PatternLayout>),
    Truth(bool),
    Choice(Key),
    /// Whether a true or false choice has this value
    Switch(Key, bool),
    /// A comparison that an input can change, as a formula that is 1 where it holds and 0 elsewhere
    Test(Formula),
    Record(BTreeMap<Rc<str>, Value>),
    Scalar(Formula),
    Extent(Site, Measurement),
    /// An input with a text or a drawing file
    Input(Key),
    Drawing(Rc<text_inputs::Drawing>),
    /// One part for each label of a choice
    Arms(Key, Vec<(String, Value)>),
    Text(String),
    /// A font input
    Font(Key),
    Given(freeform_topo::Given),
    Items(Vec<Value>),
    /// The rows of a height map that no input changes
    Heights(Rc<[Vec<f64>]>),
    Lists(lists::Lists),
    Call(&'static str, Vec<Option<Resolved>>),
    Direction(PlannedDirection),
    Unknown,
}

// an alias reads the expression at its own site but keeps the original call identity
#[derive(Clone)]
struct Resolved {
    written: Span,
    value: Value,
}

/// A name outside of helpers, with the expression that states it
struct Definition {
    written: Span,
    named: Named,
}

impl Definition {
    /// A value that the source states itself, as an input
    fn given(span: Span, value: Value) -> Self {
        Self {
            written: span,
            named: Named::new(value, &Trail::default()),
        }
    }
}

impl Resolved {
    fn unknown(span: Span) -> Self {
        Self {
            written: span,
            value: Rc::new(Node::synthetic(span, Kind::Unknown)),
        }
    }
}

impl Node {
    fn synthetic(span: Span, kind: Kind) -> Self {
        Self {
            instance: 0,
            span,
            is_decided: kind.is_decided(),
            holds_part: Self::holds_part(&kind),
            direction: OnceCell::new(),
            kind,
            chosen_by: BTreeSet::new(),
        }
    }

    fn with_kind(&self, kind: Kind) -> Self {
        Self {
            instance: self.instance,
            ..Self::synthetic(self.span, kind)
        }
        .with_chosen_by(self.chosen_by.clone())
    }

    fn with_chosen_by(self, chosen_by: provenance::Switches) -> Self {
        Self {
            is_decided: !chosen_by.is_empty() || self.kind.is_decided(),
            chosen_by,
            ..self
        }
    }

    fn is_unknown(&self) -> bool {
        matches!(self.kind, Kind::Unknown)
    }
    fn site(&self) -> Site {
        Site {
            span: self.span,
            instance: self.instance,
        }
    }
    fn calls(&self, seen: &mut BTreeMap<Site, (&'static str, Owner)>, owner: &Owner) {
        let mut pending = vec![self];
        let mut lists = BTreeSet::new();
        while let Some(value) = pending.pop() {
            match &value.kind {
                // The empty face finder cannot fail. Other faces overloads can.
                Kind::Call("faces", args) if args.is_empty() => {}
                // nor can the bounds of a drawing
                Kind::Call("bounds", args) if value.drawn_bounds().is_some() => {
                    pending.extend(args.iter().flatten().map(|arg| arg.value.as_ref()));
                }
                Kind::Call(call, args) if !seen.contains_key(&value.site()) => {
                    seen.insert(value.site(), (call, owner.clone()));
                    pending.extend(args.iter().flatten().map(|arg| arg.value.as_ref()));
                }
                Kind::Record(fields) if lists.insert(value.site()) => {
                    pending.extend(fields.values().map(AsRef::as_ref));
                }
                Kind::Drawing(own) => pending.push(&own.source),
                Kind::Arms(_, parts) if lists.insert(value.site()) => {
                    pending.extend(parts.iter().map(|(_, part)| part.as_ref()));
                }
                Kind::Lists(rows) if lists.insert(value.site()) => {
                    pending.extend(rows.cases.iter().flatten().map(AsRef::as_ref));
                }
                Kind::Items(items) if lists.insert(value.site()) => {
                    pending.extend(items.iter().map(AsRef::as_ref));
                }
                _ => {}
            }
        }
    }

    fn call(&self) -> &str {
        match self.authored().kind {
            Kind::Call(name, _) => name,
            _ => "",
        }
    }
    fn arg(&self, n: usize) -> Option<&Node> {
        Some(&self.argument(n)?.value)
    }
    fn argument(&self, n: usize) -> Option<&Resolved> {
        let Kind::Call(_, args) = &self.authored().kind else {
            return None;
        };
        args.get(n)?.as_ref()
    }
    fn extra(&self, from: usize) -> bool {
        matches!(&self.authored().kind, Kind::Call(_, args) if args.iter().skip(from).any(Option::is_some))
    }
    fn extra_except(&self, from: usize, skip: usize) -> bool {
        matches!(
            &self.kind,
            Kind::Call(_, args)
                if args
                    .iter()
                    .enumerate()
                    .skip(from)
                    .any(|(i, arg)| i != skip && arg.is_some())
        )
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
            Kind::Integer(f, _) | Kind::Scalar(f) => Some(f.clone()),
            Kind::Call("center_distance" | "reduction", _) => self.train_measure(),
            Kind::Call("mesh_distance", _) => self.arg(0)?.mesh_distance(),
            Kind::Call("distance_to", _) => {
                let a = self.arg(0)?.items()?;
                let b = self.arg(1)?.items()?;
                if !matches!(a.len(), 2 | 3) || a.len() != b.len() {
                    return None;
                }
                Some(
                    a.iter()
                        .zip(b)
                        .map(|(x, y)| Some((x.length()? - y.length()?).squared()))
                        .collect::<Option<Vec<_>>>()?
                        .into_iter()
                        .reduce(|x, y| x + y)?
                        .sqrt(),
                )
            }
            Kind::Call("teeth", _) => self.arg(0)?.tooth_count(),
            Kind::Call("box_gap", _) => self.box_gap(),
            Kind::Call("volume", _) => self.arg(0)?.volume(),
            _ => None,
        }
    }
    fn binary(&self, op: Binary, other: &Node) -> Kind {
        if let (Kind::Whole(a), Kind::Whole(b)) = (&self.kind, &other.kind)
            && op != Binary::Divide
        {
            if let Some(value) = expand::compare(a, op, b) {
                return Kind::Truth(value);
            }
            return match op {
                Binary::Add => a.checked_add(*b),
                Binary::Subtract => a.checked_sub(*b),
                Binary::Multiply => a.checked_mul(*b),
                Binary::Remainder => a.checked_rem_euclid(*b),
                _ => None,
            }
            .map_or(Kind::Unknown, Kind::Whole);
        }
        if let (Kind::Text(a), Kind::Text(b)) = (&self.kind, &other.kind) {
            return expand::compare(a, op, b).map_or(Kind::Unknown, Kind::Truth);
        }
        if let (Kind::Truth(a), Kind::Truth(b)) = (&self.kind, &other.kind) {
            return match op {
                Binary::And => Kind::Truth(*a && *b),
                Binary::Or => Kind::Truth(*a || *b),
                _ => expand::compare(a, op, b).map_or(Kind::Unknown, Kind::Truth),
            };
        }
        if let Some(kind) = self.switch(op, other) {
            return kind;
        }
        if let Some(kind) = pattern::binary(self, op, other) {
            return kind;
        }
        match (self.scalar(), op, other.scalar()) {
            (Some(a), Binary::Add, Some(b)) => return Kind::Scalar(a + b),
            (Some(a), Binary::Subtract, Some(b)) => return Kind::Scalar(a - b),
            (Some(a), Binary::Multiply, Some(b)) => return Kind::Scalar(a * b),
            (Some(a), Binary::Divide, Some(b)) => return Kind::Scalar(a / b),
            (Some(a), _, Some(b)) if a.is_fixed() && b.is_fixed() => {
                let p = Parameters::default();
                if let (Ok(a), Ok(b)) = (p.value_of(&a), p.value_of(&b))
                    && a.dimension == b.dimension
                    && let Some(value) = expand::compare(&a.value, op, &b.value)
                {
                    return Kind::Truth(value);
                }
            }
            _ => {}
        }
        let wrap = |coords: Vec<Formula>| {
            if !coords.iter().all(expand::fits) {
                return Kind::Unknown;
            }
            Kind::Items(
                coords
                    .into_iter()
                    .map(|f| Rc::new(Node::synthetic(self.span, Kind::Scalar(f))))
                    .collect(),
            )
        };
        if matches!(op, Binary::Add | Binary::Subtract) {
            let combine = |(a, b): (Formula, Formula)| {
                if op == Binary::Add { a + b } else { a - b }
            };
            if let (Some(a), Some(b)) = (self.coords::<2>(), other.coords::<2>()) {
                return wrap(a.into_iter().zip(b).map(combine).collect());
            }
            if let (Some(a), Some(b)) = (self.coords::<3>(), other.coords::<3>()) {
                return wrap(a.into_iter().zip(b).map(combine).collect());
            }
        }
        if matches!(op, Binary::Divide | Binary::Multiply) {
            let point = |v: &Node| {
                v.coords::<3>()
                    .map(Vec::from)
                    .or_else(|| v.coords::<2>().map(Vec::from))
            };
            let pair = point(self).zip(other.scalar()).or_else(|| {
                if op == Binary::Multiply {
                    point(other).zip(self.scalar())
                } else {
                    None
                }
            });
            if let Some((coords, by)) = pair {
                return wrap(
                    coords
                        .into_iter()
                        .map(|v| {
                            if op == Binary::Multiply {
                                v * by.clone()
                            } else {
                                v / by.clone()
                            }
                        })
                        .collect(),
                );
            }
        }
        if op == Binary::Multiply {
            let scaled = self
                .direction()
                .zip(other.length())
                .or_else(|| other.direction().zip(self.length()));
            if let Some((way, len)) = scaled {
                return wrap(freeform_topo::along(&way, len).into());
            }
        }
        Kind::Unknown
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
        if N == 3
            && self.call() == "step"
            && let Some(way) = self.arg(0).and_then(Node::direction)
            && let Some(len) = self.arg(1).and_then(Node::length)
        {
            let step = freeform_topo::along(&way, len);
            return step.into_iter().collect::<Vec<_>>().try_into().ok();
        }
        self.items()?
            .iter()
            .map(|v| v.length())
            .collect::<Option<Vec<_>>>()?
            .try_into()
            .ok()
    }
    fn direction(&self) -> Option<PlannedDirection> {
        self.direction
            .get_or_init(|| self.capture_direction().map(Box::new))
            .as_deref()
            .cloned()
    }
    fn capture_direction(&self) -> Option<PlannedDirection> {
        let dir = match &self.kind {
            Kind::Direction(dir) => dir.clone(),
            Kind::Call("reversed", _) => self.arg(0)?.direction()?.reversed(),
            Kind::Call("direction", _) => PlannedDirection::Vector(self.arg(0)?.coords::<3>()?),
            Kind::Call("turned", _) => {
                let way = self.arg(0)?.direction()?;
                turned(&way, self.arg(1)?.scalar()?, &self.arg(2)?.direction()?)?
            }
            _ => return None,
        };
        direction_fits(&dir).then_some(dir)
    }
    fn is_down(&self) -> bool {
        matches!(
            self.direction(),
            Some(PlannedDirection::Cardinal(CardinalAxis::NegZ))
        )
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
        (matches!(self.call(), "part" | "split_part" | "reference")).then_some(())?;
        self.arg(0)?.text_part_key()
    }
    fn part_of_bodies_raw_and_key(&self) -> Option<(&str, Key)> {
        (self.call() == "part_of_bodies").then_some(())?;
        self.arg(0)?.text_part_key()
    }
    fn any_part_raw_and_key(&self) -> Option<(&str, Key)> {
        let part = self.first_arm().unwrap_or(self);
        part.part_raw_and_key()
            .or_else(|| part.part_of_bodies_raw_and_key())
    }
    fn part_name(&self) -> Option<Key> {
        self.part_raw_and_key().map(|(_, key)| key)
    }
}

fn axis_step(axis: CardinalAxis, len: Formula) -> [Formula; 3] {
    let zero = Formula::mm(0.);
    match axis {
        CardinalAxis::PosX => [len, zero.clone(), zero],
        CardinalAxis::NegX => [-len, zero.clone(), zero],
        CardinalAxis::PosY => [zero.clone(), len, zero],
        CardinalAxis::NegY => [zero.clone(), -len, zero],
        CardinalAxis::PosZ => [zero.clone(), zero, len],
        CardinalAxis::NegZ => [zero.clone(), zero, -len],
    }
}

fn direction_fits(dir: &PlannedDirection) -> bool {
    match dir {
        PlannedDirection::Cardinal(_) => true,
        PlannedDirection::Vector(coords) => coords.iter().all(expand::fits),
    }
}

fn fixed_vector(dir: &PlannedDirection) -> Option<[f64; 3]> {
    let fixed = Parameters::default();
    let raw = match dir {
        PlannedDirection::Cardinal(CardinalAxis::PosX) => [1., 0., 0.],
        PlannedDirection::Cardinal(CardinalAxis::NegX) => [-1., 0., 0.],
        PlannedDirection::Cardinal(CardinalAxis::PosY) => [0., 1., 0.],
        PlannedDirection::Cardinal(CardinalAxis::NegY) => [0., -1., 0.],
        PlannedDirection::Cardinal(CardinalAxis::PosZ) => [0., 0., 1.],
        PlannedDirection::Cardinal(CardinalAxis::NegZ) => [0., 0., -1.],
        PlannedDirection::Vector([x, y, z]) => {
            if !x.parameters().is_empty()
                || !y.parameters().is_empty()
                || !z.parameters().is_empty()
            {
                return None;
            }
            [
                fixed.value_of(x).ok()?.value,
                fixed.value_of(y).ok()?.value,
                fixed.value_of(z).ok()?.value,
            ]
        }
    };
    let len = (raw[0] * raw[0] + raw[1] * raw[1] + raw[2] * raw[2]).sqrt();
    (len.is_finite() && len > 0.).then_some([raw[0] / len, raw[1] / len, raw[2] / len])
}

/// A direction turned around another one, by the formula of Rodrigues
fn turned(
    way: &PlannedDirection,
    angle: Formula,
    around: &PlannedDirection,
) -> Option<PlannedDirection> {
    if angle.parameters().is_empty()
        && let (Some(v), Some(k)) = (fixed_vector(way), fixed_vector(around))
        && let Ok(q) = Parameters::default().value_of(&angle)
        && q.dimension == feruscad_units::Dimension::ANGLE
        && q.value.is_finite()
    {
        let (sin, cos) = feruscad_trig::sin_cos_degrees(q.value);
        let dot = k[0] * v[0] + k[1] * v[1] + k[2] * v[2];
        let rest = dot * (1. - cos);
        let out = [0, 1, 2].map(|i| {
            let (j, m) = ((i + 1) % 3, (i + 2) % 3);
            v[i] * cos + (k[j] * v[m] - k[m] * v[j]) * sin + k[i] * rest
        });
        if out.iter().all(|c| c.is_finite()) {
            return Some(PlannedDirection::Vector(out.map(Formula::mm)));
        }
    }
    if !expand::fits(&angle) || !direction_fits(way) || !direction_fits(around) {
        return None;
    }
    let unit = Formula::mm(1.);
    // a direction of any length does, so one of no length is refused where every other one is
    let way = match way {
        PlannedDirection::Cardinal(_) => freeform_topo::along(way, unit.clone()),
        PlannedDirection::Vector(way) => way.clone(),
    };
    let axis = freeform_topo::along(around, unit.clone()).map(|x| x / unit.clone());
    let (sin, cos) = (angle.clone().sin(), angle.cos());
    let product = |i: usize, j: usize| axis[i].clone() * way[j].clone();
    let along = product(0, 0) + product(1, 1) + product(2, 2);
    let rest = along * (Formula::number(1.) - cos.clone());
    let of = |i: usize| {
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        way[i].clone() * cos.clone()
            + (product(j, k) - product(k, j)) * sin.clone()
            + axis[i].clone() * rest.clone()
    };
    let out = PlannedDirection::Vector([of(0), of(1), of(2)]);
    direction_fits(&out).then_some(out)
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

fn block_may_return_design(block: &Block) -> bool {
    block.statements.iter().any(|step| match step {
        Statement::Let(binding) => may_return_design(&binding.value),
        Statement::Do(expr) => may_return_design(expr),
    }) || block.result.as_deref().is_some_and(may_return_design)
}

fn may_return_design(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Real(_)
        | ExprKind::Whole(_)
        | ExprKind::Bool(_)
        | ExprKind::Name(_)
        | ExprKind::Broken => false,
        ExprKind::Return(None) => true,
        ExprKind::Return(Some(value)) => match &bare(value).kind {
            ExprKind::Call { name, arguments } if &*name.text == "Err" => {
                arguments.iter().any(|arg| may_return_design(&arg.value))
            }
            _ => true,
        },
        ExprKind::Text(pieces) => pieces
            .iter()
            .any(|piece| matches!(piece, Piece::Value(value) if may_return_design(value))),
        ExprKind::Case { arguments, .. } | ExprKind::Call { arguments, .. } => {
            arguments.iter().any(|arg| may_return_design(&arg.value))
        }
        ExprKind::Method {
            target, arguments, ..
        } => may_return_design(target) || arguments.iter().any(|arg| may_return_design(&arg.value)),
        ExprKind::Field { target, .. } => may_return_design(target),
        ExprKind::Index { target, index } => may_return_design(target) || may_return_design(index),
        ExprKind::Unary(_, value) | ExprKind::Try { value, .. } => may_return_design(value),
        ExprKind::Binary { left, right, .. } => may_return_design(left) || may_return_design(right),
        ExprKind::If {
            condition,
            then,
            otherwise,
        } => {
            may_return_design(condition)
                || block_may_return_design(then)
                || otherwise.as_ref().is_some_and(block_may_return_design)
        }
        ExprKind::Match { value, arms } => {
            may_return_design(value) || arms.iter().any(|arm| may_return_design(&arm.value))
        }
        ExprKind::For(step) => {
            let source = match &step.source {
                Series::Range { from, to, .. } => may_return_design(from) || may_return_design(to),
                Series::List(list) => may_return_design(list),
            };
            source
                || step.guard.as_ref().is_some_and(may_return_design)
                || step
                    .state
                    .as_ref()
                    .is_some_and(|(_, start)| may_return_design(start))
                || block_may_return_design(&step.body)
        }
        ExprKind::Block(block) => block_may_return_design(block),
        ExprKind::List(parts) | ExprKind::Tuple(parts) => parts.iter().any(may_return_design),
    }
}

pub(super) struct CheckParams {
    part_scope: bool,
    available: BTreeSet<Key>,
    touches_body: BTreeSet<Key>,
    needed: BTreeSet<Key>,
}

impl CheckParams {
    fn new(
        formulas: &[(Span, Key, Formula)],
        scope: &Scope,
        other_inputs: &BTreeSet<Key>,
        rules: &BTreeMap<Key, printer::Rule>,
    ) -> Self {
        let part_scope = matches!(scope, Scope::Part { .. });
        let mut available = BTreeSet::new();
        let mut touches_body = BTreeSet::new();
        let mut needed = BTreeSet::new();
        if part_scope {
            // Formulas are already in declaration order, so one forward pass
            // identifies every derived binding that reaches no unrelated input.
            for (span, key, formula) in formulas {
                if scope.includes(&Owner::Binding(*span)) {
                    needed.insert(key.clone());
                    available.insert(key.clone());
                    touches_body.insert(key.clone());
                } else if !other_inputs.contains(key) {
                    let deps = choices::dependencies(rules, key, formula);
                    if deps.is_subset(&available) {
                        available.insert(key.clone());
                        if !deps.is_disjoint(&touches_body) {
                            touches_body.insert(key.clone());
                        }
                    }
                }
            }
        }
        Self {
            part_scope,
            available,
            touches_body,
            needed,
        }
    }

    pub(super) fn keep_measured(&mut self, params: &BTreeSet<Key>) -> bool {
        if !self.part_scope {
            return true;
        }
        if !params.is_subset(&self.available) {
            return false;
        }
        self.needed.extend(params.iter().cloned());
        true
    }

    fn keep_formula(&mut self, params: &BTreeSet<Key>) -> bool {
        if !self.part_scope {
            return true;
        }
        if !params.is_subset(&self.available) {
            return false;
        }
        if !params.is_empty() && params.is_disjoint(&self.touches_body) {
            return false;
        }
        self.needed.extend(params.iter().cloned());
        true
    }

    fn close_dependencies(
        &mut self,
        formulas: &[(Span, Key, Formula)],
        rules: &BTreeMap<Key, printer::Rule>,
    ) {
        if !self.part_scope {
            return;
        }
        for (_, key, formula) in formulas.iter().rev() {
            if self.needed.contains(key) {
                self.needed
                    .extend(choices::dependencies(rules, key, formula));
            }
        }
    }

    fn includes(&self, key: &Key) -> bool {
        !self.part_scope || self.needed.contains(key)
    }
}

fn keep_check(check: &Check, checks: &mut CheckParams) -> bool {
    match check {
        Check::Formula { left, right, .. } => {
            let mut params = left.parameters();
            params.extend(right.parameters());
            checks.keep_formula(&params)
        }
        Check::Measured { size, .. }
        | Check::Diameter { size, .. }
        | Check::Distance { size, .. } => checks.keep_measured(&size.parameters()),
        Check::Motion(_)
        | Check::Clearance { .. }
        | Check::RestsOn { .. }
        | Check::AssemblyOrder { .. } => checks.keep_measured(&check.parameters()),
        Check::IndependentParts | Check::Outside => true,
    }
}

// A loop evaluates every row, but only the selected row's formulas drive its part.
fn trace(
    syntax: &Syntax<'_>,
    definitions: &BTreeMap<Span, Definition>,
    reached: &mut BTreeSet<Span>,
    mut pending: Vec<Span>,
) {
    while let Some(span) = pending.pop() {
        for helper in syntax.helper_bodies(span) {
            if reached.insert(helper) {
                pending.push(helper);
            }
        }
        for declaration in syntax.reads(span) {
            if let Some(definition) = definitions.get(&declaration)
                && reached.insert(definition.written)
            {
                pending.push(definition.written);
            }
        }
    }
}

impl Lower<'_> {
    fn reach(&mut self, body: Span) {
        if let Scope::Part { reached, .. } = &mut self.scope {
            trace(self.syntax, &self.definitions, reached, vec![body]);
        }
    }

    fn loss(&mut self, what: IntentKind, span: Span) {
        self.omitted(Owner::Global, what, span);
    }

    fn omitted(&mut self, owner: Owner, what: IntentKind, span: Span) {
        let why = format!(
            "line {}: {}",
            self.source.place(span.start).line,
            self.source.slice(span)
        );
        self.loss_why(owner, what, why);
    }

    fn loss_why(&mut self, owner: Owner, what: IntentKind, why: String) {
        self.transfer(owner, what, Outcome::Unsupported, why);
    }

    fn transfer(&mut self, owner: Owner, what: IntentKind, outcome: Outcome, why: String) {
        self.notes.push((
            owner,
            Transfer {
                what,
                of: ItemId::Model,
                origin: Origin::Authored,
                outcome,
                why,
            },
        ));
    }

    fn lowered(&mut self, expr: &Expr) -> Value {
        let e = bare(expr);
        let syntax = self.syntax;
        if !self.expansion.visit() {
            return Resolved::unknown(e.span).value;
        }
        if let Some((helper, args)) = syntax.helper(e) {
            return self
                .inline(helper, args, e.span)
                .unwrap_or_else(|| Resolved::unknown(e.span).value);
        }
        if let Some(shown) = freeform_topo::printed(e) {
            self.told_print(e.span);
            return self.expr(shown);
        }
        if let Some((name, args)) = syntax.builtin(e).or_else(|| expand::additional_builtin(e)) {
            let kind = self.builtin(name, &args).unwrap_or(Kind::Unknown);
            return self.node(e.span, kind);
        }
        let mut loft_trail = None;
        let kind = match &e.kind {
            ExprKind::Name(n) => {
                if let Some(declaration) = self.syntax.declaration(n.span) {
                    return match self.read(declaration) {
                        Some(value) => self.resolved_switch(value),
                        None => Resolved::unknown(e.span).value,
                    };
                }
                match n.text.as_ref() {
                    "X" => Kind::Direction(PlannedDirection::Cardinal(CardinalAxis::PosX)),
                    "Y" => Kind::Direction(PlannedDirection::Cardinal(CardinalAxis::PosY)),
                    "Z" => Kind::Direction(PlannedDirection::Cardinal(CardinalAxis::PosZ)),
                    "GROUND" => Kind::Call("GROUND", vec![]),
                    "FRONT" => Kind::Call("FRONT", vec![]),
                    "SIDE" => Kind::Call("SIDE", vec![]),
                    "STANDARD_NOZZLE" => Kind::Call("STANDARD_NOZZLE", vec![]),
                    _ => Kind::Unknown,
                }
            }
            ExprKind::Match { value, arms } => {
                if let Some(v) = self
                    .fallible(value, arms)
                    .or_else(|| self.lookup(value, arms, e.span))
                {
                    return v;
                }
                self.omitted(self.active.clone(), IntentKind::Equations, e.span);
                Kind::Unknown
            }
            ExprKind::Call { name, arguments }
                if name.text.as_ref() == "Ok" && arguments.len() == 1 =>
            {
                return self.expr(&arguments[0].value);
            }
            ExprKind::Call { arguments, .. } if syntax.record_fields(e.span).is_some() => {
                Kind::Record(
                    syntax
                        .record_fields(e.span)
                        .unwrap()
                        .iter()
                        .cloned()
                        .zip(arguments.iter().map(|arg| self.expr(&arg.value)))
                        .collect(),
                )
            }
            ExprKind::Bool(b) => Kind::Truth(*b),
            ExprKind::Unary(Unary::Not, x) => match &self.expr(x).kind {
                Kind::Truth(v) => Kind::Truth(!v),
                Kind::Switch(choice, on) => Kind::Switch(choice.clone(), !on),
                _ => Kind::Unknown,
            },
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => {
                return self
                    .branch(condition, then, otherwise.as_ref(), e.span)
                    .unwrap_or_else(|| Resolved::unknown(e.span).value);
            }
            ExprKind::Block(block) => {
                return self
                    .scoped(block)
                    .unwrap_or_else(|| Resolved::unknown(e.span).value);
            }
            ExprKind::For(step) => {
                return self
                    .unroll(step, e.span)
                    .unwrap_or_else(|| Resolved::unknown(e.span).value);
            }
            ExprKind::Real(q) => Kind::Scalar(Formula::fixed(*q)),
            ExprKind::Whole(0) => self
                .syntax
                .zero(e.span)
                .filter(|q| q.dimension != feruscad_units::Dimension::NONE)
                .map_or(Kind::Whole(0), |q| Kind::Scalar(Formula::fixed(q))),
            ExprKind::Whole(n) => Kind::Whole(*n),
            ExprKind::Text(parts) => {
                let mut text = String::new();
                for piece in parts {
                    match piece {
                        Piece::Letters(s) => text.push_str(s),
                        Piece::Value(value) => {
                            let Some(n) = self.expr(value).integer() else {
                                return Resolved::unknown(e.span).value;
                            };
                            text.push_str(&n.to_string());
                        }
                    }
                }
                Kind::Text(text)
            }
            ExprKind::List(all) | ExprKind::Tuple(all) => {
                let items = self.items(all).into_iter();
                Kind::Items(items.map(|own| own.value).collect())
            }
            ExprKind::Unary(Unary::Minus, x) => {
                let x = self.expr(x);
                if let Some(dir) = x.direction() {
                    Kind::Direction(dir.reversed())
                } else if let Some(kind) = pattern::negate(&x) {
                    kind
                } else {
                    match x.kind {
                        Kind::Whole(n) => n.checked_neg().map_or(Kind::Unknown, Kind::Whole),
                        _ => x.scalar().map_or(Kind::Unknown, |x| Kind::Scalar(-x)),
                    }
                }
            }
            ExprKind::Binary {
                left,
                operator,
                right,
                ..
            } => {
                let a = self.expr(left);
                let b = self.right_side(&a, *operator, right);
                match a.binary(*operator, &b) {
                    Kind::Unknown => matches!(
                        operator,
                        Binary::Less | Binary::More | Binary::AtLeast | Binary::AtMost
                    )
                    .then(|| {
                        self.bounded_comparison(&a, *operator, &b)
                            .or_else(|| self.driven_comparison(&a, *operator, &b))
                    })
                    .flatten()
                    .or_else(|| self.along_whole_skin(&a, *operator, &b))
                    .or_else(|| self.along(e.span, [&a, &b], *operator))
                    .or_else(|| {
                        let side = |written: &Expr, value| Resolved {
                            written: written.span,
                            value,
                        };
                        let sides = [side(left, a), side(right, b)];
                        checks_extra::measured_binary(*operator, sides)
                    })
                    .unwrap_or(Kind::Unknown),
                    kind => kind,
                }
            }
            ExprKind::Index { target, index } => {
                let list = self.expr(target);
                let index = self.expr(index);
                return index
                    .integer()
                    .and_then(|i| usize::try_from(i).ok())
                    .and_then(|i| list.items()?.get(i).cloned())
                    .unwrap_or_else(|| Resolved::unknown(e.span).value);
            }
            ExprKind::Field { target, name } => {
                let v = self.expr(target);
                if let Kind::Record(fields) = &v.kind
                    && let Some(value) = fields.get(&name.text)
                {
                    return value.clone();
                }
                let own = Resolved {
                    written: target.span,
                    value: v.clone(),
                };
                if let Some(kind) = surface_detail::field(&own, &name.text) {
                    return self.node(e.span, kind);
                }
                if syntax.signature(e).is_some_and(|s| s.contains("(printer:")) {
                    let rule = match name.text.as_ref() {
                        "hole_compensation" => Some("hole_compensation"),
                        "nozzle" => Some("nozzle"),
                        _ => None,
                    };
                    if let Some(rule) = rule {
                        let call = self.node(e.span, Kind::Call(rule, vec![]));
                        if let Some(value) = self.printer_rule(&call) {
                            return value;
                        }
                    }
                    self.omitted(self.active.clone(), IntentKind::Equations, e.span);
                    return Resolved::unknown(e.span).value;
                }
                let field = match name.text.as_ref() {
                    "place" if v.call() == "mesh" => Some("mesh_place"),
                    "center_distance" if v.call() == "mesh" => Some("mesh_distance"),
                    other => v.mesh_field(other),
                };
                if let Some(field) = field {
                    return self.node(
                        e.span,
                        Kind::Call(
                            field,
                            vec![Some(Resolved {
                                written: target.span,
                                value: v,
                            })],
                        ),
                    );
                }
                if v.call() == "halved" && matches!(name.text.as_ref(), "front" | "back") {
                    let side = if name.text.as_ref() == "front" {
                        "front"
                    } else {
                        "back"
                    };
                    return self.node(
                        e.span,
                        Kind::Call(
                            side,
                            vec![Some(Resolved {
                                written: target.span,
                                value: v,
                            })],
                        ),
                    );
                }
                if let Some(value) = self.drawn_size(e.span, &v, &name.text) {
                    return value;
                }
                let axis = ["x", "y", "z"]
                    .into_iter()
                    .position(|s| s == name.text.as_ref());
                if let Some(value) = axis.and_then(|i| v.items()?.get(i)) {
                    return value.clone();
                }
                let corner = axis.and_then(|i| v.corner(i));
                axis.and_then(|i| v.component(i))
                    .or_else(|| {
                        let of = Resolved {
                            written: target.span,
                            value: v,
                        };
                        corner.map(|name| Kind::Call(name, vec![Some(of)]))
                    })
                    .unwrap_or(Kind::Unknown)
            }
            _ => {
                if let Some((name, slots)) = syntax.call(e) {
                    if let Some(map) = self.height_map_call(name, &slots, e.span) {
                        return map;
                    }
                    let name = if name == "motion"
                        && syntax
                            .signature(e)
                            .is_some_and(|s| s.contains("from: Angle"))
                    {
                        "turn_motion"
                    } else if name == "split"
                        && syntax.signature(e).is_some_and(|s| s.contains("seams:"))
                    {
                        "split_part"
                    } else {
                        name
                    };
                    if !syntax.signature(e).is_some_and(|s| s.contains("(printer:")) {
                        self.expansion.measure();
                    }
                    let (slots, trail) = self.with_trail(|own| {
                        let given = slots.into_iter().map(|s| {
                            s.map(|v| {
                                let value = own.expr(v);
                                Resolved {
                                    written: v.span,
                                    value: own.settle(value, v.span),
                                }
                            })
                        });
                        given.collect::<Vec<_>>()
                    });
                    if name == "loft" {
                        loft_trail = Some(trail);
                    }
                    Kind::Call(name, slots)
                } else if let Some(of) = syntax.absolute(e.span) {
                    let x = self.expr(of);
                    match x.kind {
                        Kind::Whole(n) => n.checked_abs().map_or(Kind::Unknown, Kind::Whole),
                        _ => x.scalar().map_or(Kind::Unknown, |x| Kind::Scalar(x.abs())),
                    }
                } else if let Some(of) = syntax.squared(e.span) {
                    self.expr(of)
                        .scalar()
                        .map_or(Kind::Unknown, |x| Kind::Scalar(x.squared()))
                } else {
                    self.own_case(e).unwrap_or(Kind::Unknown)
                }
            }
        };
        let node = self.node(e.span, kind);
        if let Some(trail) = loft_trail {
            self.note_loft(&node, &trail);
        }
        if let Some(answer) = self.measured_on_file(&node) {
            return answer;
        }
        match node.call() {
            _ if let Some(value) = self.drawn_value(&node) => value,
            "shell"
                if node.arg(1).and_then(Node::cap_direction).is_some()
                    && node.arg(0).is_some_and(|s| s.call() == "extrude")
                    && !node
                        .arg(0)
                        .and_then(|s| s.arg(1))
                        .and_then(Node::length)
                        .and_then(|f| self.linear_min(f))
                        .is_some_and(|h| h > 0.) =>
            {
                Resolved::unknown(e.span).value
            }
            "solid_length" => self.solid_length(&node).unwrap_or(node),
            "screw_places" => self.motor_seats(&node).unwrap_or(node),
            "solid" => self.whole_train(&node).unwrap_or(node),
            "planet_places" => self.planet_places(&node).unwrap_or(node),
            "rounded" => self.rounded_cross(&node).unwrap_or(node),
            "frame" => self.lattice(&node).unwrap_or(node),
            "extrude_shaped" => self.tapered(&node).unwrap_or(node),
            "thread_ridge" if node.arg(7).and_then(Node::truth) == Some(true) => {
                self.inward(&node).unwrap_or(node)
            }
            "distance_to" => node
                .scalar()
                .map(|f| self.node(e.span, Kind::Scalar(f)))
                .unwrap_or(node),
            "hole" | "gap" | "hole_compensation" | "first_layer" | "layer_height" | "nozzle"
                if syntax.signature(e).is_some_and(|s| s.contains("(printer:")) =>
            {
                if let Some(value) = self.printer_rule(&node) {
                    return value;
                }
                self.omitted(self.active.clone(), IntentKind::Equations, node.span);
                node
            }
            "pieces_for" if let Some(count) = self.pieces_for(&node) => count,
            "first_layer_spread" | "bed" | "pieces_for"
                if syntax.signature(e).is_some_and(|s| s.contains("(printer:")) =>
            {
                self.omitted(self.active.clone(), IntentKind::Equations, node.span);
                node
            }
            "part" | "split_part" | "part_of_bodies" | "reference" => {
                self.expansion.record_part(node.site(), &self.active);
                node
            }
            "row" | "grid" | "circle" if node.arg(2).is_some() => self
                .explicit_pattern(&node)
                .unwrap_or_else(|| Resolved::unknown(e.span).value),
            // Simultaneous planar operations can differ from pairwise booleans.
            "join_all" | "cut_all"
                if syntax
                    .signature(e)
                    .is_some_and(|s| s.ends_with(" -> Result<Solid>")) =>
            {
                self.pattern_list(&node)
                    .or_else(|| self.boolean_list(&node))
                    .unwrap_or(node)
            }
            "boss" | "pocket" => self.face_tool(&node).unwrap_or(node),
            "polar" => self.polar(&node).unwrap_or(node),
            "rounded_rectangle"
                if self.rounded_dimensions(&node).is_none() && !node.is_capsule() =>
            {
                Resolved::unknown(e.span).value
            }
            _ => node,
        }
    }

    /// A key that no input and no equation has
    fn free_key(&mut self, name: &str) -> Key {
        let is_input = |own: &Key| self.syntax.inputs.iter().any(|i| *i.name == *own.as_str());
        let mut names = std::iter::once(key(name))
            .chain((2..).map(|n| key(&format!("{name}_{n}"))))
            .filter(|own| !is_input(own) && !self.parameter_names.contains(own));
        let own = names.next().expect("there is always another number");
        self.parameter_names.insert(own.clone());
        own
    }

    fn parameter(&mut self, mut k: Key, name: Span, value: Span, formula: Formula) -> Key {
        let mut suffix = name.start;
        while !self.parameter_names.insert(k.clone()) {
            k = key(&format!("local_{suffix}"));
            suffix += 1;
        }
        self.formulas.push((value, k.clone(), formula));
        k
    }

    /// The inputs that nothing but requirements reads, directly or through names
    fn only_in_limits(&self) -> BTreeSet<Key> {
        let holds = |outer: Span, inner: Span| outer.start <= inner.start && inner.end <= outer.end;
        let guards = self.demands.iter().filter_map(|demand| match demand.what {
            Demanded::Guard(_) => Some(demand.span),
            Demanded::Spring(_) => None,
        });
        let guards: Vec<_> = guards.collect();
        let (statements, _) = self.syntax.build();
        // the message of a requirement can read the limit too
        let steps = statements.iter().filter_map(|step| match step {
            Statement::Do(own) => Some(own.span),
            Statement::Let(_) => None,
        });
        let steps = steps.filter(|step| guards.iter().any(|guard| holds(*step, *guard)));
        let mut limits: Vec<_> = steps.chain(guards.iter().copied()).collect();
        let is_limit = |limits: &[Span], declaration: Span| {
            let mut reads = self.syntax.reads_of(declaration);
            reads.all(|at| limits.iter().any(|own| own.start <= at && at < own.end))
        };
        // a name comes after all that it reads, so its readers are known first
        for step in statements.iter().rev() {
            if let Statement::Let(own) = step
                && let Target::Name(name) = &own.target
                && is_limit(&limits, name.span)
            {
                limits.push(own.value.span);
            }
        }
        let inputs = self.syntax.inputs();
        let inputs = inputs.filter(|(_, span, _)| is_limit(&limits, *span));
        inputs.filter_map(|(name, ..)| name.parse().ok()).collect()
    }

    /// The parameters that a new line in `build` can name, as their name stands for nothing else there
    fn names_in_build(&self) -> BTreeSet<Key> {
        let inputs = self.syntax.inputs();
        let inputs = inputs.map(|(name, span, _)| (name, Some(span)));
        let (statements, _) = self.syntax.build();
        let direct = statements.iter().filter_map(|step| match step {
            Statement::Let(own) => Some(own),
            Statement::Do(_) => None,
        });
        let bound = self.syntax.globals().chain(direct).flat_map(|own| {
            let (names, value) = match &own.target {
                Target::Name(name) => (std::slice::from_ref(name), Some(own.value.span)),
                Target::Parts(names, _) => (names.as_slice(), None),
            };
            names.iter().map(move |name| (&*name.text, value))
        });
        let mut places: BTreeMap<&str, Vec<Option<Span>>> = BTreeMap::new();
        for (name, value) in inputs.chain(bound) {
            places.entry(name).or_default().push(value);
        }
        let own = self.formulas.iter().filter(|(value, key, _)| {
            let places = places.get(key.as_str());
            places.is_some_and(|all| *all == [Some(*value)])
        });
        own.map(|(_, key, _)| key.clone()).collect()
    }

    fn bind(&mut self, b: &Binding) {
        let span = b.value.span;
        let name = match &b.target {
            Target::Name(name) => name,
            Target::Parts(names, _) => {
                let owner = if names.iter().all(|name| name.is_nothing()) {
                    Owner::Global
                } else {
                    Owner::Binding(span)
                };
                let previous = std::mem::replace(&mut self.active, owner.clone());
                let own = self.bound_value(b);
                self.active = previous;
                let value = &own.value;
                if let Some(items) = own.each_item().filter(|xs| {
                    let is_known = |own: &Named| !matches!(own.value.kind, Kind::Unknown);
                    xs.len() == names.len() && xs.iter().all(is_known)
                }) {
                    value.calls(&mut self.calls, &Owner::Binding(span));
                    for (name, item) in names.iter().zip(items) {
                        let own = self.decided(item.value.clone(), &value.chosen_by);
                        let own = self.named_lookup(&b.value, name, &own).unwrap_or(own);
                        let named = item.with_value(own);
                        let written = span;
                        self.definitions
                            .insert(name.span, Definition { written, named });
                    }
                    return;
                }
                for name in names.iter().filter(|name| !name.is_nothing()) {
                    let value = Resolved::unknown(span).value;
                    self.definitions
                        .insert(name.span, Definition::given(span, value));
                }
                self.omitted(owner, IntentKind::Equations, span);
                return;
            }
        };
        let owner = if name.is_nothing() {
            Owner::Global
        } else {
            Owner::Binding(span)
        };
        let previous = std::mem::replace(&mut self.active, owner.clone());
        let own = self.bound_value(b);
        let mut v = own.value.clone();
        self.active = previous;
        if !name.is_nothing() {
            v = self.named_drawing(&name.text, v);
        }
        // an extent needs the finished solid, so it cannot be a parameter equation
        if let Some(table) = self.named_lookup(&b.value, name, &v) {
            v = table;
        } else if self.syntax.real(&b.value)
            && !v.is_measure()
            && !v.is_along_skin()
            && !v.is_along_wire()
        {
            if let (Ok(k), Some(f)) = (name.text.parse::<Key>(), v.scalar()) {
                let k = self.parameter(k, name.span, span, f);
                let named = Node::synthetic(b.value.span, Kind::Scalar(Formula::of(&k)));
                v = Rc::new(named.with_chosen_by(v.chosen_by.clone()));
            } else {
                self.omitted(owner.clone(), IntentKind::Equations, span);
            }
        } else if let Kind::Integer(f, range) = &v.kind
            && !matches!(f.view(), FormulaExpr::Parameter(_))
            && let Ok(k) = name.text.parse::<Key>()
        {
            let k = self.parameter(k, name.span, span, f.clone());
            let named = self.node(b.value.span, Kind::Integer(Formula::of(&k), range.clone()));
            v = self.decided(named, &v.chosen_by);
        } else if matches!(v.kind, Kind::Unknown) {
            self.omitted(owner.clone(), IntentKind::Features, span);
        }
        // keep the effects of a binding even after its name is shadowed
        v.calls(&mut self.calls, &owner);
        let named = own.with_value(v);
        let written = span;
        self.definitions
            .insert(name.span, Definition { written, named });
    }

    fn discarded(&mut self, represented: &BTreeMap<Site, (&'static str, Owner)>) {
        let drawn = self.keep_used_drawings();
        let mut unchecked = std::mem::take(&mut self.unchecked);
        // a part that lost something may have needed what the check looks at as well
        let is_whole = self.notes.iter().all(|(_, note)| {
            note.what == IntentKind::Requirements
                || !note.outcome.is_loss()
                || note.outcome == Outcome::Fixed
        });
        if !is_whole {
            unchecked.clear();
        }
        for (site, (call, owner)) in std::mem::take(&mut self.calls) {
            if !represented.contains_key(&site)
                && !drawn.contains_key(&site)
                && !unchecked.contains_key(&site)
                && let Some((owner, kind)) = discarded_omission(call, &owner)
            {
                self.omitted(owner, kind, site.span);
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

    /// Reports a requirement that the model does not have
    fn lost(&mut self, span: Span, reason: String) {
        self.loss(IntentKind::Requirements, span);
        if matches!(self.scope, Scope::Design) {
            self.require(reason, Check::Outside);
        }
    }

    /// Keeps the condition of a step that always holds
    fn guard(&mut self, e: &Expr, reason: Option<&str>, sure: &answers::Sure) {
        // Keep the dependencies of the two bounds separate.
        if let ExprKind::Binary {
            left,
            operator: Binary::And,
            right,
            ..
        } = &e.kind
        {
            self.guard(left, reason, sure);
            self.taken(right.span, &BTreeSet::new(), |s| {
                s.guard(right, reason, sure)
            });
            return;
        }
        let text = reason
            .unwrap_or_else(|| self.source.slice(e.span))
            .to_string();
        let mut comparison = || {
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
        let is_kept = match comparison() {
            Some((left, _, right)) if left.is_unknown() || right.is_unknown() => {
                self.look_behind(e);
                false
            }
            Some((left, limit, right)) => {
                self.demands.push(Demand {
                    sure: sure.clone(),
                    span: e.span,
                    what: Demanded::Guard(Guard {
                        reason: text.clone(),
                        left,
                        limit,
                        right,
                    }),
                });
                true
            }
            None => self.guard_value(e, &text, sure).is_some(),
        };
        if !is_kept {
            self.lost(e.span, text);
        }
    }

    /// The requirements of a demand, each with its reason
    fn demanded(
        &self,
        demand: &Demand,
        design: &Node,
        captured: &BTreeMap<Site, Key>,
    ) -> Option<Vec<(String, Check)>> {
        let mut values = demand.what.values().into_iter();
        let is_kept = self.keeps(demand.sure.chosen_by())
            && values.all(|value| self.keeps_switches_of(value));
        is_kept.then_some(())?;
        match &demand.what {
            Demanded::Guard(guard) => {
                let checks = self.guard_checks(guard, design, captured)?.into_iter();
                Some(checks.map(|check| (guard.reason.clone(), check)).collect())
            }
            Demanded::Spring(spring) => spring.spring_limits(),
        }
    }

    /// Remember what a lost check looks at, as a tool that has to reach a screw, and keep nothing else
    fn look_behind(&mut self, step: &Expr) {
        let before = self.checkpoint();
        let other_guards = self.other_guards.len();
        self.calls.clear();
        let lost = self.expr(step);
        lost.calls(&mut self.calls, &Owner::Global);
        self.unchecked.append(&mut self.calls);
        self.roll_back(before);
        self.other_guards.truncate(other_guards);
    }

    /// A step without a result, which asks something of the model
    fn statement(&mut self, step: &Expr) {
        let call = bare(step);
        let guard = self.syntax.guard(call.span);
        if freeform_topo::only_prints(step) {
            self.told_print(step.span);
        } else if let Some(guard) = guard
            && let Some(sure) = self.sure(call.span)
        {
            let message = self.guard_message(call);
            self.guard(guard, message.as_deref(), &sure);
        } else if guard.is_some() || self.check_statement(step).is_none() {
            self.loss(IntentKind::Requirements, step.span);
            self.look_behind(guard.unwrap_or(step));
        }
    }

    fn build(&mut self) -> Result<(), Error> {
        let syntax = self.syntax;
        let mut bounds = vec![];
        let mut input_keys = BTreeSet::new();
        let mut integers = pattern::Integers::default();
        for (input, (name, span, values)) in syntax.inputs.iter().zip(syntax.inputs()) {
            // an override must never address a local that shadows an unsupported input
            let key = name.parse::<Key>();
            if let Ok(k) = &key {
                self.parameter_names.insert(k.clone());
            }
            if let Ok(k) = &key
                && let crate::check::InputKind::Choice(labels) = &input.kind
            {
                self.choices.insert(
                    k.clone(),
                    choices::Choice {
                        span,
                        labels: labels.iter().map(|(label, _)| label.to_string()).collect(),
                        selected: input.default.clone(),
                        fit: input.ty == "Fit",
                        pinned: false,
                    },
                );
                let value = self.node(span, Kind::Choice(k.clone()));
                self.definitions
                    .insert(span, Definition::given(span, value));
                continue;
            }
            if let Ok(k) = &key
                && let crate::check::InputKind::Truth = &input.kind
            {
                self.choices.insert(
                    k.clone(),
                    choices::Choice {
                        span,
                        labels: [false, true].map(|on| on.to_string()).into(),
                        selected: input.default.clone(),
                        fit: false,
                        pinned: false,
                    },
                );
                let value = self.node(span, Kind::Switch(k.clone(), true));
                self.definitions
                    .insert(span, Definition::given(span, value));
                continue;
            }
            // a font has no field to edit, so its key does not have to be its name
            let content = match (&key, &*input.ty) {
                (Ok(k), _) => Some(k.clone()),
                (Err(_), "Font") => Some(self.free_key("font")),
                (Err(_), _) => None,
            };
            if let Some(k) = &content
                && let Some(kind) = self.content_input(input, k, span)
            {
                let value = self.node(span, kind);
                self.definitions
                    .insert(span, Definition::given(span, value));
                continue;
            }
            if input.ty == "File"
                && let Ok(bytes) = (self.read)(crate::FileName::OfModel(&input.default))
            {
                let name = input.default.as_str().into();
                let bytes = bytes.into();
                let given = freeform_topo::Given::File { name, bytes };
                let value = self.node(span, Kind::Given(given));
                self.definitions
                    .insert(span, Definition::given(span, value));
                continue;
            }
            let integer = key.as_ref().ok().and_then(|k| integers.input(input, k));
            let values = values.or(integer);
            let (Ok(k), Some([value, lo, hi])) = (key, values) else {
                self.omitted(Owner::Binding(span), IntentKind::Equations, span);
                let value = Resolved::unknown(span).value;
                self.definitions
                    .insert(span, Definition::given(span, value));
                continue;
            };
            input_keys.insert(k.clone());
            self.formulas.push((span, k.clone(), Formula::fixed(value)));
            let left = Formula::of(&k);
            let kind = if integer.is_some() {
                Kind::Integer(
                    left.clone(),
                    Bounds::new([lo.value as i64, hi.value as i64]),
                )
            } else {
                Kind::Scalar(left.clone())
            };
            let value = Rc::new(Node::synthetic(span, kind));
            self.definitions
                .insert(span, Definition::given(span, value));
            for (limit, end) in [(Limit::GreaterOrEqual, lo), (Limit::LessOrEqual, hi)] {
                let reason = format!("{name} {} {end}", limit.as_str());
                let check = Check::Formula {
                    left: left.clone(),
                    limit,
                    right: Formula::fixed(end),
                };
                match self.scope {
                    Scope::Design => self.require(reason, check),
                    Scope::Part { .. } => bounds.push((k.clone(), reason, check)),
                }
            }
        }
        for (expr, reason) in syntax.rules() {
            match self.sure(expr.span) {
                Some(sure) => self.guard(expr, reason, &sure),
                None => self.loss(IntentKind::Requirements, expr.span),
            }
        }
        for binding in syntax.globals() {
            self.bind(binding);
        }
        let (statements, result) = syntax.build();
        for step in statements {
            match step {
                Statement::Let(b) => self.bind(b),
                // an early return of a design can replace the returned shape
                Statement::Do(e) if may_return_design(e) => {
                    self.loss(IntentKind::Features, e.span);
                }
                Statement::Do(e) => self.statement(e),
            }
        }
        let design = result.map(|e| self.expr(e));
        let mut seen = BTreeMap::new();
        let captured = if let Some(design) = &design {
            design.calls(&mut seen, &Owner::Global);
            self.design_parts(design)
        } else {
            BTreeMap::new()
        };
        self.drop_unselectable_arms();
        let mut used: BTreeSet<_> = self
            .parts
            .parts
            .iter()
            .flat_map(|part| part.all_parameters())
            .collect();
        if let Scope::Part {
            reached, evaluated, ..
        } = &mut self.scope
        {
            for (span, key, formula) in self.formulas.iter().rev() {
                if used.contains(key) {
                    reached.insert(*span);
                    used.extend(choices::dependencies(&self.rules, key, formula));
                }
            }
            let mut missing: Vec<_> = self
                .notes
                .iter()
                .filter_map(|(owner, _)| match owner {
                    Owner::Binding(span) if evaluated.contains(span) => Some(*span),
                    _ => None,
                })
                .collect();
            if design.is_some() {
                for (site, (call, owner)) in &self.calls {
                    if !seen.contains_key(site)
                        && let Some((Owner::Binding(span), _)) = discarded_omission(call, owner)
                        && evaluated.contains(&span)
                    {
                        missing.push(span);
                    }
                }
            }
            trace(self.syntax, &self.definitions, reached, missing);
        }
        // a limit that no part reads belongs to the design, and not to another part
        let limits = self.only_in_limits();
        input_keys.retain(|key| !limits.contains(key));
        let mut checks = CheckParams::new(&self.formulas, &self.scope, &input_keys, &self.rules);
        if let Some(design) = &design {
            self.design_requirements(design, &captured, &mut checks);
            let demands = std::mem::take(&mut self.demands).into_iter();
            let (guards, springs): (Vec<_>, Vec<_>) =
                demands.partition(|demand| matches!(demand.what, Demanded::Guard(_)));
            for demand in guards.into_iter().chain(springs) {
                // a rebuild of the spring itself asks for the same
                if let Demanded::Spring(spring) = &demand.what
                    && seen.contains_key(&spring.site())
                {
                    continue;
                }
                let found = self.demanded(&demand, design, &captured);
                let found = found.filter(|found| {
                    let mut all = found.iter();
                    all.all(|(_, check)| keep_check(check, &mut checks))
                });
                let looked_at = match &found {
                    Some(_) => &mut seen,
                    None => &mut self.unchecked,
                };
                for value in demand.what.values() {
                    value.calls(looked_at, &Owner::Global);
                }
                let Some(found) = found else {
                    let reason = match demand.what {
                        Demanded::Guard(guard) => guard.reason,
                        Demanded::Spring(_) => self.source.slice(demand.span).into(),
                    };
                    self.lost(demand.span, reason);
                    continue;
                };
                for (reason, check) in found {
                    self.require(reason, check);
                }
            }
            self.hold_pressed_parts(design, &captured);
            self.discarded(&seen);
        }
        self.source_names = self.names_in_build();
        let raw_formulas = std::mem::take(&mut self.formulas);
        checks.close_dependencies(&raw_formulas, &self.rules);
        let formulas: Vec<(Key, Formula)> = raw_formulas
            .into_iter()
            .filter(|(_, key, _)| checks.includes(key))
            .map(|(_, key, formula)| (key, formula))
            .collect();
        for (key, reason, check) in bounds {
            if checks.includes(&key) {
                self.require(reason, check);
            }
        }
        self.parts.parameters = self
            .solve(formulas)
            .and_then(|p| integers.parameters(p))
            .map_err(Error::Formula)?;
        self.finish_clearances()?;
        Ok(())
    }
}

fn discarded_omission(call: &str, owner: &Owner) -> Option<(Owner, IntentKind)> {
    // a result can be discarded without a question mark. The SDK also checks
    // side indices immediately, before it returns the face name
    static FALLIBLE: LazyLock<BTreeSet<&str>> = LazyLock::new(|| {
        crate::sdk::sketch_registry()
            .functions()
            .iter()
            .filter(|f| f.result.must_use().is_some())
            .map(|f| f.name)
            .chain(["side", "pattern"])
            .collect()
    });
    if !FALLIBLE.contains(call) {
        return None;
    }
    Some(match call {
        "mated" => (Owner::Global, IntentKind::Mates),
        // an assembly that no design takes its parts from is only there to be checked
        "assembly" | "verify" | "check_clearance" | "check_inter_group_clearance" => {
            (Owner::Global, IntentKind::Requirements)
        }
        _ => (owner.clone(), IntentKind::Features),
    })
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
