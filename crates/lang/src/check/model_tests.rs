//! Validate test inputs without building a model or opening input files

use std::collections::{BTreeMap, BTreeSet};

use super::{Checker, GlobalItem, InputKind};
use crate::diagnostic::{Code, Diagnostic};
use crate::model_tests::{Case, ChoiceName, Literal};
use crate::source::Span;

impl Checker<'_> {
    pub(super) fn check_tests(&mut self, cases: &[Case]) {
        let mut names = BTreeMap::new();
        for case in cases {
            if let Some(&first) = names.get(&case.name) {
                self.tell(
                    Diagnostic::new(
                        Code::DuplicateName,
                        case.span,
                        format!("there are two tests named {:?}", case.name),
                    )
                    .note(first, "the first test"),
                );
            } else {
                names.insert(&case.name, case.span);
            }
            let mut given = BTreeSet::new();
            for (name, value, span) in &case.sizes {
                if !given.insert(&name.text) {
                    self.tell(Diagnostic::new(
                        Code::DuplicateArgument,
                        name.span,
                        format!("this test gives `{}` twice", name.text),
                    ));
                    continue;
                }
                let Some(GlobalItem::Input(index)) =
                    self.globals.get(&name.text).map(|own| &own.item)
                else {
                    self.tell(Diagnostic::new(
                        Code::UnknownSize,
                        name.span,
                        format!("the model has no input `{}`", name.text),
                    ));
                    continue;
                };
                let Some(input) = &self.inputs[*index] else {
                    continue;
                };
                match (&input.kind, value) {
                    (InputKind::File(_), Literal::Text(_)) => continue,
                    (InputKind::Text(..), Literal::Text(_))
                    | (InputKind::Whole(..), Literal::Whole(_))
                    | (InputKind::Real(..), Literal::Real(_) | Literal::Whole(_))
                    | (InputKind::Truth, Literal::Truth(_)) => {}
                    (InputKind::Choice(_), Literal::Choice(choice)) => {
                        if let Some(problem) = of_another_enum(&name.text, &input.ty, choice, *span)
                        {
                            self.tell(problem);
                            continue;
                        }
                    }
                    _ => {
                        let expected = match input.kind {
                            InputKind::File(_) => "a quoted file path",
                            InputKind::Text(..) => "quoted text",
                            InputKind::Whole(..) => "a whole number",
                            InputKind::Real(..) => "a number or quantity",
                            InputKind::Truth => "`true` or `false`",
                            InputKind::Choice(_) => "a choice starting with `.`",
                        };
                        self.tell(Diagnostic::new(
                            Code::UnreadableSize,
                            *span,
                            format!("expected {expected} for `{}` ({})", name.text, input.ty),
                        ));
                        continue;
                    }
                }
                if let Err(problem) = input.parse(&value.argument()) {
                    self.tell(Diagnostic {
                        span: *span,
                        ..*problem
                    });
                }
            }
        }
    }
}

/// The problem of a choice that names another enum than the one of its input
fn of_another_enum(input: &str, ty: &str, choice: &ChoiceName, span: Span) -> Option<Diagnostic> {
    let ChoiceName { enum_name, variant } = choice;
    let found = enum_name.as_ref().filter(|own| *own != ty)?;
    let message = format!("`{input}` takes a case of `{ty}`, not of `{found}`");
    let problem = Diagnostic::new(Code::UnreadableSize, span, message)
        .mismatch(format!("{ty}.{variant}"), format!("{found}.{variant}"));
    Some(problem.hint(format!("write `{ty}.{variant}` or `.{variant}`")))
}
