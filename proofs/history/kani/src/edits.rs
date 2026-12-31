//! One requirement, with names and reasons reduced to empty strings

use super::losses::Origin;

include!(concat!(env!("OUT_DIR"), "/edits.rs"));

type Key = u8;

struct Known<'a>(&'a Status);

impl<'a> Known<'a> {
    fn get(&self, name: &Key) -> Option<&&'a Status> {
        (*name == 0).then_some(&self.0)
    }
}

#[derive(Clone, PartialEq)]
enum Check {
    Formula,
    Measured,
    Diameter,
    Distance,
    Clearance,
    RestsOn,
    AssemblyOrder,
    IndependentParts,
    Motion,
    Outside,
}

#[derive(Clone)]
struct Requirement {
    check: Check,
}

#[derive(Clone)]
struct ModelParts {
    requirements: [Requirement; 1],
}

#[derive(Clone)]
struct ParametricModel {
    own: ModelParts,
    status: [Status; 1],
}

enum ModelError {
    Declaration { name: Key },
    Measured { name: Key },
}

impl ParametricModel {
    fn requirement(&self, _: &Key) -> Result<usize, ModelError> {
        Ok(0)
    }
}

#[kani::proof]
#[kani::unwind(3)]
fn invalidate() {
    let before = match kani::any::<u8>() {
        0 => Status::Measured,
        1 => Status::Claimed { by: String::new() },
        2 => Status::Failed {
            by: Checker::Rebuild,
            reason: String::new(),
        },
        3 => Status::Failed {
            by: Checker::Outside(String::new()),
            reason: String::new(),
        },
        4 => Status::Unchecked,
        5 => Status::Declared,
        _ => Status::Invalidated {
            held_before: kani::any(),
            by: Checker::Rebuild,
            by_change: String::new(),
        },
    };
    let unchecked = matches!(before, Status::Unchecked | Status::Declared);
    let after = verdict(Known(&before), 0, &Check::Formula, "");
    let declaration = verdict(Known(&before), kani::any(), &Check::IndependentParts, "");
    assert!(
        matches!(declaration, Status::Declared)
            && !declaration.is_open()
            && declaration.answered_by().is_none()
            && matches!(declaration.after(""), Status::Declared)
            && matches!(
                verdict(Known(&before), 1, &Check::Formula, ""),
                Status::Unchecked
            )
            && after.is_open()
            && matches!(after, Status::Unchecked) == unchecked
            && (unchecked || matches!(after, Status::Invalidated { .. })),
        "stale verdict"
    );
}

#[kani::proof]
#[kani::unwind(3)]
fn external() {
    let check = match kani::any::<u8>() {
        0 => Check::Formula,
        1 => Check::Diameter,
        2 => Check::Distance,
        3 => Check::Measured,
        4 => Check::Clearance,
        5 => Check::RestsOn,
        6 => Check::AssemblyOrder,
        7 => Check::Motion,
        8 => Check::IndependentParts,
        _ => Check::Outside,
    };
    let outside = check == Check::Outside;
    let declared = check == Check::IndependentParts;
    let status = Status::initial(&check);
    let model = ParametricModel {
        own: ModelParts {
            requirements: [Requirement { check }],
        },
        status: [status],
    };
    let holds = kani::any();
    let claim = if holds { Ok(()) } else { Err(String::new()) };
    let right = match model.with_claim(&1, "", claim) {
        Err(ModelError::Declaration { name }) => declared && name == 1,
        Err(ModelError::Measured { name }) => !outside && !declared && name == 1,
        Ok(next) => {
            outside
                && matches!(
                    (&next.status[0], holds),
                    (Status::Claimed { .. }, true) | (Status::Failed { .. }, false)
                )
        }
    };
    assert!(right, "outside answer bypassed the check");
}
