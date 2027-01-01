//! Steps that hand their errors on, and enums of the model itself
use super::{Expr, ExprKind, IntentKind, Kind, Lower, Node, Value, bare, choices::accepts};
use crate::syntax::{Arm, Name, PatternKind};

fn is_named(pattern: &PatternKind, label: &str) -> bool {
    matches!(pattern, PatternKind::Case { case, .. } if case.text.as_ref() == label)
}

/// Whether an arm only hands an error on, so that a model with a result never takes it
pub(super) fn only_fails(e: &Expr) -> bool {
    match &bare(e).kind {
        ExprKind::Return(Some(value)) => only_fails(value),
        ExprKind::Call { name, .. } => name.text.as_ref() == "Err",
        ExprKind::Match { arms, .. } => arms.iter().all(|arm| only_fails(&arm.value)),
        ExprKind::Block(block) => block.result.as_deref().is_some_and(only_fails),
        _ => false,
    }
}

/// The name that takes the value of an `Ok`, and what follows from it
pub(super) fn success(arms: &[Arm]) -> Option<(&Name, &Expr)> {
    let mut found = None;
    for arm in arms {
        if is_named(&arm.pattern.kind, "Ok") {
            let PatternKind::Case { parts, .. } = &arm.pattern.kind else {
                return None;
            };
            let [part] = parts.as_slice() else {
                return None;
            };
            let PatternKind::Name(name) = &part.pattern.kind else {
                return None;
            };
            if found.replace((name, &arm.value)).is_some() {
                return None;
            }
        } else if !is_named(&arm.pattern.kind, "Err") || !only_fails(&arm.value) {
            return None;
        }
    }
    found
}

/// The arm for a case that the model names itself
pub(super) fn known_arm<'a>(value: &Node, arms: &'a [Arm]) -> Option<&'a Expr> {
    fn names_cases(pattern: &PatternKind) -> bool {
        match pattern {
            PatternKind::Case { .. } => true,
            PatternKind::Either(all) => all.iter().any(|one| names_cases(&one.kind)),
            _ => false,
        }
    }
    let Kind::Text(label) = &value.kind else {
        return None;
    };
    // the letters of a text have arms of their own
    if !arms.iter().any(|arm| names_cases(&arm.pattern.kind)) {
        return None;
    }
    let arm = arms.iter().find(|arm| accepts(&arm.pattern, label))?;
    Some(&arm.value)
}

impl Lower<'_> {
    /// The value of a `match` that only hands errors on
    pub(super) fn fallible(&mut self, value: &Expr, arms: &[Arm]) -> Option<Value> {
        let (name, then) = success(arms)?;
        let own = self.bound(value);
        if matches!(own.value.kind, Kind::Unknown) {
            self.omitted(self.active.clone(), IntentKind::Features, own.value.span);
            return Some(own.value);
        }
        own.value.calls(&mut self.calls, &self.active);
        self.with_local(name.span, own, |s| Some(s.expr(then)))
    }

    /// A case of an enum of the model itself, which has no call
    pub(super) fn own_case(&self, e: &Expr) -> Option<Kind> {
        let ExprKind::Case {
            case, arguments, ..
        } = &e.kind
        else {
            return None;
        };
        let is_own = arguments.is_empty() && self.syntax.call(e).is_none();
        is_own.then(|| Kind::Text(case.text.to_string()))
    }
}
