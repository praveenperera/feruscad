//! Which steps hold for every design that a model accepts
//!
//! Writers use a captured requirement as a proof, so the capture needs evidence for it: every accepted run
//! gets to the step, and its failure ends the run. [`Sure`] is that evidence, and only this file makes
//! one. The text says what always runs together, and the lowering says which of the other parts run. A
//! part that neither of them names counts as left out

use std::collections::{BTreeMap, BTreeSet};

use super::{Binary, Expr, ExprKind, Lower, Node, Span, Statement, Value, fallible};
use super::{freeform_topo, may_return_design as may_leave, provenance::Switches};
use crate::capture::Syntax;
use crate::syntax::{Binding, Block, Function, Piece, Series, Target, TypeKind};

/// Evidence that a step succeeded in every run that the model accepts
#[derive(Clone)]
pub(super) struct Sure {
    /// The switches whose selection takes the run there
    chosen_by: Switches,
}

impl Sure {
    pub(super) fn chosen_by(&self) -> &Switches {
        &self.chosen_by
    }
}

/// What the lowering knows about the step that it is at
#[derive(Clone)]
pub(super) struct Footing {
    /// The function around it is called in every accepted run, which ends if the function fails
    is_sure: bool,
    /// The parts of the text around it that run
    taken: Vec<Place>,
    /// The switches that take the run there
    chosen_by: Switches,
}

impl Default for Footing {
    fn default() -> Self {
        Self {
            is_sure: true,
            taken: vec![],
            chosen_by: Switches::new(),
        }
    }
}

impl Lower<'_> {
    /// Evidence for a step that can fail
    pub(super) fn sure(&self, step: Span) -> Option<Sure> {
        let is_handed = self.answers.handed.contains(&step);
        is_handed.then(|| self.reached(step)).flatten()
    }

    /// Evidence for a step that cannot fail itself
    pub(super) fn reached(&self, step: Span) -> Option<Sure> {
        let mut place = self.answers.place(step)?;
        while let Some(outer) = self.answers.outer[place.0] {
            self.footing.taken.contains(&place).then_some(())?;
            place = outer;
        }
        self.footing.is_sure.then(|| Sure {
            chosen_by: self.footing.chosen_by.clone(),
        })
    }

    /// Lowers the body of a function that is called here
    pub(super) fn called<T>(
        &mut self,
        call: Span,
        helper: &Function,
        body: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let sure = if can_fail(helper) {
            self.sure(call)
        } else {
            self.reached(call)
        };
        let is_sure = sure.is_some();
        self.with_footing(|own| own.is_sure = is_sure, body)
    }

    /// Lowers a part with a value that not every run has
    pub(super) fn supposing<T>(&mut self, part: impl FnOnce(&mut Self) -> T) -> T {
        self.with_footing(|own| own.is_sure = false, part)
    }

    /// Lowers a part that runs in every accepted design, as long as these switches stay as they are
    pub(super) fn taken<T>(
        &mut self,
        part: Span,
        switches: &Switches,
        lower: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let place = self.answers.place(part);
        self.with_footing(
            |own| {
                own.taken.extend(place);
                own.chosen_by.extend(switches.iter().cloned());
            },
            lower,
        )
    }

    fn with_footing<T>(
        &mut self,
        change: impl FnOnce(&mut Footing),
        lower: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let before = self.footing.clone();
        change(&mut self.footing);
        let value = lower(self);
        self.footing = before;
        value
    }

    /// The right side of an operator, which `&&` and `||` leave out if the left side decides
    pub(super) fn right_side(&mut self, left: &Node, operator: Binary, right: &Expr) -> Value {
        let goes_on = match operator {
            Binary::And => Some(true),
            Binary::Or => Some(false),
            _ => None,
        };
        if goes_on.is_some() && left.truth() == goes_on {
            self.taken(right.span, &left.chosen_by, |s| s.expr(right))
        } else {
            self.expr(right)
        }
    }
}

/// A part of the text that runs as a whole or not at all, such as a round of a loop
#[derive(Clone, Copy, PartialEq, Eq)]
struct Place(usize);

/// What the text of a model says about failures and the parts that may be left out
#[derive(Default)]
pub(super) struct Answers {
    /// Expressions whose failure is always one of the function around them
    handed: BTreeSet<Span>,
    /// Declarations whose value hands its failure on at a later place
    names: BTreeSet<Span>,
    /// Where each name is declared
    declared: BTreeMap<Span, Place>,
    /// The part that each expression and each block is in, unless the text gives it two
    places: BTreeMap<Span, Option<Place>>,
    /// The part around each part. The body of a function has none
    outer: Vec<Option<Place>>,
}

impl Answers {
    pub(super) fn new(syntax: &Syntax<'_>) -> Self {
        let mut names = BTreeSet::new();
        // a name is used behind its declaration, so each round finds what the last one asks for
        loop {
            let known = names.len();
            let all = Self::read(syntax, names);
            if all.names.len() == known {
                return all;
            }
            names = all.names;
        }
    }

    fn read(syntax: &Syntax<'_>, names: BTreeSet<Span>) -> Self {
        let mut all = Self {
            names,
            ..Self::default()
        };
        let start = all.function();
        for (rule, _) in syntax.rules() {
            all.value(syntax, rule, start);
        }
        for binding in syntax.globals() {
            all.binding(syntax, binding, start);
        }
        let (statements, result) = syntax.build();
        all.steps(syntax, statements, result, start);
        for body in syntax.bodies() {
            let own = all.function();
            all.block(syntax, body, own);
        }
        all
    }

    fn place(&self, part: Span) -> Option<Place> {
        self.places.get(&part).copied().flatten()
    }
}

/// What happens to the value of an expression
#[derive(Clone, Copy)]
struct Use {
    /// Its failure is one of the function around it
    is_handed: bool,
    place: Place,
}

impl Use {
    fn handed(self, is_handed: bool) -> Self {
        Self { is_handed, ..self }
    }
}

/// Whether a function can end with a failure, which only a `Result` hands to the caller
fn can_fail(helper: &Function) -> bool {
    match helper.result.as_ref().map(|ty| &ty.kind) {
        Some(TypeKind::Named(name, _)) => &*name.text == "Result",
        Some(TypeKind::Power(..) | TypeKind::Product(..) | TypeKind::Quotient(..)) => false,
        Some(TypeKind::Tuple(_)) => false,
        Some(TypeKind::Broken) | None => true,
    }
}

/// Whether an arm ends the function around it
fn returns(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Return(_) | ExprKind::Try { .. } => true,
        ExprKind::Block(block) => block.result.as_deref().is_some_and(returns),
        _ => false,
    }
}

/// Whether a call always works this value out before it runs
fn runs_before(syntax: &Syntax<'_>, call: &Expr, value: &Expr) -> bool {
    let wraps = |name: &str| matches!(name, "Ok" | "Err" | "Some");
    syntax.helper(call).is_some()
        || syntax.call(call).is_some()
        || syntax.record_fields(call.span).is_some()
        || syntax.always_runs(value.span)
        || freeform_topo::printed(call).is_some()
        || matches!(&call.kind, ExprKind::Call { name, .. } if wraps(&name.text))
}

impl Answers {
    fn add(&mut self, outer: Option<Place>) -> Place {
        self.outer.push(outer);
        Place(self.outer.len() - 1)
    }

    fn function(&mut self) -> Use {
        Use {
            is_handed: true,
            place: self.add(None),
        }
    }

    /// The same use in a part that not every run gets to
    fn sometimes(&mut self, own: Use) -> Use {
        let place = self.add(Some(own.place));
        Use { place, ..own }
    }

    /// The use of a step, whose place is another one if the function may end there
    fn from(&mut self, step: &Expr, own: Use) -> Use {
        if may_leave(step) {
            self.sometimes(own)
        } else {
            own
        }
    }

    fn put(&mut self, part: Span, place: Place) {
        let known = self.places.entry(part).or_insert(Some(place));
        if *known != Some(place) {
            *known = None;
        }
    }

    fn block(&mut self, syntax: &Syntax<'_>, block: &Block, own: Use) {
        self.put(block.span, own.place);
        self.steps(syntax, &block.statements, block.result.as_deref(), own);
    }

    fn steps(&mut self, syntax: &Syntax<'_>, all: &[Statement], result: Option<&Expr>, own: Use) {
        let mut own = own;
        for step in all {
            match step {
                Statement::Let(binding) => {
                    own = self.from(&binding.value, own);
                    self.binding(syntax, binding, own);
                }
                Statement::Do(value) => {
                    own = self.from(value, own);
                    self.value(syntax, value, own.handed(false));
                }
            }
        }
        if let Some(result) = result {
            let own = self.from(result, own);
            self.value(syntax, result, own);
        }
    }

    fn binding(&mut self, syntax: &Syntax<'_>, binding: &Binding, own: Use) {
        let is_handed = match &binding.target {
            Target::Name(name) => {
                self.declared.insert(name.span, own.place);
                self.names.contains(&name.span)
            }
            Target::Parts(..) => false,
        };
        self.value(syntax, &binding.value, own.handed(is_handed));
    }

    /// Only what shares the place of the expression always runs with it
    fn value(&mut self, syntax: &Syntax<'_>, e: &Expr, own: Use) {
        self.put(e.span, own.place);
        if own.is_handed {
            self.handed.insert(e.span);
        }
        let apart = own.handed(false);
        match &e.kind {
            ExprKind::Real(_)
            | ExprKind::Whole(_)
            | ExprKind::Bool(_)
            | ExprKind::Return(None)
            | ExprKind::Broken => {}
            ExprKind::Name(name) => {
                if own.is_handed
                    && let Some(name) = syntax.declaration(name.span)
                    && self.declared.get(&name) == Some(&own.place)
                {
                    self.names.insert(name);
                }
            }
            ExprKind::Try { value, .. } | ExprKind::Return(Some(value)) => {
                self.value(syntax, value, own.handed(true));
            }
            ExprKind::Call { arguments, .. } | ExprKind::Case { arguments, .. } => {
                for one in arguments {
                    self.argument(syntax, e, &one.value, apart);
                }
            }
            ExprKind::Method {
                target, arguments, ..
            } => {
                self.argument(syntax, e, target, apart);
                for one in arguments {
                    self.argument(syntax, e, &one.value, apart);
                }
            }
            ExprKind::Text(pieces) => {
                for piece in pieces {
                    if let Piece::Value(value) = piece {
                        self.value(syntax, value, apart);
                    }
                }
            }
            ExprKind::Field { target: value, .. } | ExprKind::Unary(_, value) => {
                self.value(syntax, value, apart);
            }
            ExprKind::Index {
                target: a,
                index: b,
            } => {
                self.value(syntax, a, apart);
                self.value(syntax, b, apart);
            }
            ExprKind::Binary {
                operator,
                left,
                right,
                ..
            } => {
                self.value(syntax, left, apart);
                let own = match operator {
                    Binary::And | Binary::Or => self.sometimes(apart),
                    _ => apart,
                };
                self.value(syntax, right, own);
            }
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => {
                self.value(syntax, condition, apart);
                for block in std::iter::once(then).chain(otherwise) {
                    let own = self.sometimes(own);
                    self.block(syntax, block, own);
                }
            }
            ExprKind::Match { value, arms } => {
                let success = fallible::success(arms).map(|(_, then)| then.span);
                let mut failures = arms.iter().filter(|arm| fallible::only_fails(&arm.value));
                let is_handed =
                    success.is_some() && (own.is_handed || failures.all(|arm| returns(&arm.value)));
                self.value(syntax, value, own.handed(is_handed));
                for arm in arms {
                    let goes_on = is_handed && success == Some(arm.value.span);
                    let own = if goes_on { own } else { self.sometimes(own) };
                    self.value(syntax, &arm.value, own);
                }
            }
            ExprKind::For(step) => {
                match &step.source {
                    Series::Range { from, to, .. } => {
                        self.value(syntax, from, apart);
                        self.value(syntax, to, apart);
                    }
                    Series::List(list) => self.value(syntax, list, apart),
                }
                if let Some((_, start)) = &step.state {
                    self.value(syntax, start, apart);
                }
                if let Some(guard) = &step.guard {
                    let round = self.sometimes(apart);
                    self.value(syntax, guard, round);
                }
                let round = self.sometimes(apart);
                self.block(syntax, &step.body, round);
            }
            ExprKind::Block(block) => self.block(syntax, block, own),
            ExprKind::List(parts) | ExprKind::Tuple(parts) => {
                for part in parts {
                    self.value(syntax, part, apart);
                }
            }
        }
    }

    fn argument(&mut self, syntax: &Syntax<'_>, call: &Expr, value: &Expr, own: Use) {
        let own = if runs_before(syntax, call, value) {
            own
        } else {
            self.sometimes(own)
        };
        self.value(syntax, value, own);
    }
}
