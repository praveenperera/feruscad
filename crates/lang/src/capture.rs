//! Checked expressions for consumers that preserve design intent.

use crate::check::{InputKind, check_with_ranges};
use crate::diagnostic::Diagnostic;
use crate::ranges::scalar::{Math, ScalarSyntax};
use crate::source::{Source, Span};
use feruscad::InputValue;
use feruscad_units::Quantity;

pub use crate::syntax::{Binary, Binding, Expr, ExprKind, Piece, Statement, Target, Unary};

/// A checked model, borrowed for the duration of lowering.
pub struct Syntax<'a> {
    syntax: &'a ScalarSyntax,
    pub(crate) inputs: &'a [crate::check::ProgramInput],
    rules: &'a [crate::check::ProgramRule],
}

/// Run a model with the same sketch constructors that are available to
/// [with_syntax]. Static errors are returned before any geometry is built.
pub fn run(job: &crate::Job<'_>) -> Result<crate::Outcome, Vec<Diagnostic>> {
    crate::run::on_big_stack(|| {
        let start = std::time::Instant::now();
        let report = crate::check::check(job.source, &crate::sdk::sketch_registry());
        let elapsed = start.elapsed();
        let Some(program) = report.program else {
            return Err(report.problems);
        };
        let checked = crate::run::checked(Some(&program), report.problems);
        let mut outcome =
            crate::run::evaluate(&program, job, checked, crate::run::OverrideFiles::Caller);
        outcome.check_time = elapsed;
        Ok(outcome)
    })
}

/// Resolve names, overloads, dimensions, defaults and ranges with the normal checker.
pub fn with_syntax<T: Send>(
    source: &Source,
    lower: impl FnOnce(Syntax<'_>) -> T + Send,
) -> Result<T, Vec<Diagnostic>> {
    crate::run::on_big_stack(|| {
        let mut syntax = ScalarSyntax::for_capture();
        let report = check_with_ranges(source, &crate::sdk::sketch_registry(), Some(&mut syntax));
        let program = report.program.ok_or(report.problems)?;
        Ok(lower(Syntax {
            syntax: &syntax,
            inputs: &program.inputs,
            rules: &program.rules,
        }))
    })
}

impl Syntax<'_> {
    pub(crate) fn record_fields(&self, span: Span) -> Option<&[std::rc::Rc<str>]> {
        self.syntax.records.get(&span).map(Vec::as_slice)
    }

    /// Declaration of a variable or input at this name
    pub(crate) fn declaration(&self, name: Span) -> Option<Span> {
        self.syntax.reads.get(&name.start).copied()
    }

    /// Declaration sites read by this expression, including inside unsupported calls
    pub(crate) fn reads(&self, span: Span) -> impl Iterator<Item = Span> {
        self.syntax
            .reads
            .range(span.start..span.end)
            .map(|(_, declaration)| *declaration)
    }

    /// Where the source reads a declaration, by the first byte of each place
    pub(crate) fn reads_of(&self, declaration: Span) -> impl Iterator<Item = u32> {
        let all = self.syntax.reads.iter();
        all.filter(move |(_, own)| **own == declaration)
            .map(|(at, _)| *at)
    }

    /// Declarations read by the arguments of all calls of SDK functions with one of these names
    pub(crate) fn read_by_calls(&self, names: &[&str]) -> std::collections::BTreeSet<Span> {
        let calls = self.syntax.capture.iter().flatten();
        calls
            .filter(|(_, call)| names.contains(&call.name))
            .flat_map(|(span, _)| self.reads(*span))
            .collect()
    }

    /// Input name, declaration, and, for quantities, default and inclusive endpoints.
    pub fn inputs(&self) -> impl Iterator<Item = (&str, Span, Option<[Quantity; 3]>)> {
        self.inputs.iter().map(|input| {
            let values = match (&input.kind, input.parse(&input.default)) {
                (InputKind::Real(d, lo, hi), Ok((_, InputValue::Quantity(q))))
                    if input.refinement.is_none() =>
                {
                    Some([q, Quantity::new(lo.get(), *d), Quantity::new(hi.get(), *d)])
                }
                _ => None,
            };
            (&*input.name, input.span, values)
        })
    }

    /// Input guards and their optional messages.
    pub fn rules(&self) -> impl Iterator<Item = (&Expr, Option<&str>)> {
        self.syntax
            .rules
            .iter()
            .zip(self.rules)
            .map(|(expr, rule)| (expr, rule.reason.as_deref()))
    }

    /// Top-level bindings in dependency order.
    pub fn globals(&self) -> impl Iterator<Item = &Binding> {
        self.syntax.globals.iter().map(AsRef::as_ref)
    }

    /// The direct body of build.
    pub fn build(&self) -> (&[Statement], Option<&Expr>) {
        let body = &self.syntax.build.as_ref().expect("checked build").body;
        (&body.statements, body.result.as_deref())
    }

    /// Whether the checker resolved this binding to a real quantity.
    pub fn real(&self, value: &Expr) -> bool {
        self.syntax.real_bindings.contains(&value.span)
    }

    /// The condition of a resolved ensure call.
    pub fn guard(&self, span: Span) -> Option<&Expr> {
        self.syntax.guards.get(&span)
    }

    /// Whether this is a value of a core function that runs whenever the call does
    pub(crate) fn always_runs(&self, value: Span) -> bool {
        self.syntax.always.contains(&value)
    }

    /// The dimension assigned to a bare zero by the checker.
    pub fn zero(&self, span: Span) -> Option<Quantity> {
        self.syntax.zeros.get(&span).copied()
    }

    /// The operand of the built-in absolute value operation.
    pub fn absolute(&self, span: Span) -> Option<&Expr> {
        match self.syntax.math.get(&span)? {
            (Math::Abs, of) => Some(of),
            _ => None,
        }
    }

    /// The operand of the built-in square operation.
    pub fn squared(&self, span: Span) -> Option<&Expr> {
        match self.syntax.math.get(&span)? {
            (Math::Squared, of) => Some(of),
            _ => None,
        }
    }

    pub(crate) fn helper<'a>(
        &self,
        expr: &'a Expr,
    ) -> Option<(&crate::syntax::Function, Vec<&'a Expr>)> {
        let (helper, slots) = self.syntax.helpers.get(&expr.span)?;
        let written = written(expr)?;
        Some((helper, slots.iter().map(|&i| written[i]).collect()))
    }

    /// The bodies of all functions that the model calls
    pub(crate) fn bodies(&self) -> impl Iterator<Item = &crate::syntax::Block> {
        let helpers = self.syntax.helpers.values();
        let bodies: std::collections::BTreeMap<_, _> = helpers
            .map(|(helper, _)| (helper.body.span, &helper.body))
            .collect();
        bodies.into_values()
    }

    pub(crate) fn helper_bodies(&self, span: Span) -> impl Iterator<Item = Span> {
        self.syntax
            .helpers
            .range(
                Span {
                    start: span.start,
                    end: 0,
                }..Span {
                    start: span.end,
                    end: 0,
                },
            )
            .filter(move |(call, _)| call.end <= span.end)
            .map(|(_, (f, _))| f.body.span)
    }

    /// The exact overload selected by the checker for a captured SDK or built-in call.
    pub fn signature(&self, expr: &Expr) -> Option<&str> {
        self.syntax
            .capture
            .as_ref()?
            .get(&expr.span)
            .map(|c| c.signature.as_str())
            .or_else(|| self.syntax.builtins.get(&expr.span).map(|c| c.signature))
    }

    /// Built-in arguments in declaration order.
    pub fn builtin<'a>(&self, expr: &'a Expr) -> Option<(&'static str, Vec<&'a Expr>)> {
        let builtin = self.syntax.builtins.get(&expr.span)?;
        let written = written(expr)?;
        Some((
            builtin.name,
            builtin
                .arguments
                .iter()
                .map(|s| written.iter().copied().find(|e| e.span == *s))
                .collect::<Option<_>>()?,
        ))
    }

    /// Resolved SDK name and arguments in declaration order, including omitted slots.
    pub fn call<'a>(&self, expr: &'a Expr) -> Option<(&'static str, Vec<Option<&'a Expr>>)> {
        let call = self.syntax.capture.as_ref()?.get(&expr.span)?;
        let written = written(expr)?;
        Some((
            call.name,
            call.slots
                .iter()
                .map(|slot| slot.map(|i| written[i]))
                .collect(),
        ))
    }
}

fn written(expr: &Expr) -> Option<Vec<&Expr>> {
    let (receiver, arguments) = match &expr.kind {
        ExprKind::Call { arguments, .. } | ExprKind::Case { arguments, .. } => (None, arguments),
        ExprKind::Method {
            target, arguments, ..
        } => (Some(target.as_ref()), arguments),
        _ => return None,
    };
    Some(
        receiver
            .into_iter()
            .chain(arguments.iter().map(|arg| &arg.value))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_receiver_does_not_reach_its_enclosing_method() {
        let source = Source::new(
            "methods.fcad",
            r#"//! Chained helpers
fn inner(x: Length) -> Length { x }
fn outer(x: Length) -> Length { 2 * x }
fn build() -> Result<Design> {
    let w = inner(5mm).outer()
    design(parts: [part("sample", rectangle(width: w, height: 6mm)?.extrude(2mm)?)?])
}"#,
        );
        with_syntax(&source, |syntax| {
            let Statement::Let(binding) = &syntax.build().0[0] else {
                panic!("missing binding")
            };
            let ExprKind::Method { target, .. } = &binding.value.kind else {
                panic!("missing receiver")
            };
            let bodies = syntax.helper_bodies(target.span).collect::<Vec<_>>();
            assert_eq!(bodies.len(), 1);
            assert_eq!(source.slice(bodies[0]), "{ x }");
            assert_eq!(syntax.helper_bodies(binding.value.span).count(), 2);
        })
        .unwrap();
    }
}
