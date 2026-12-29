//! The report for one step with a known id
include!(concat!(env!("OUT_DIR"), "/losses.rs"));

enum FirstWork {
    Imported(()),
    Shape(()),
    Mechanical(()),
    Pad { origin: StepOrigin },
}
struct FirstFeature {
    work: FirstWork,
}
type ItemId = u8;
type IntentKind = u8;
struct Transfer {
    what: IntentKind,
    of: ItemId,
    origin: Origin,
    outcome: Outcome,
    why: String,
}
struct Told {
    all: Vec<Transfer>,
}

#[kani::proof]
#[kani::unwind(4)]
fn provenance() {
    let (work, expected) = match kani::any::<u8>() {
        0 => (FirstWork::Imported(()), Origin::Imported),
        1 => (FirstWork::Shape(()), Origin::Authored),
        2 => (FirstWork::Mechanical(()), Origin::Authored),
        _ => (
            FirstWork::Pad {
                origin: StepOrigin::Inferred,
            },
            Origin::Inferred,
        ),
    };
    let step = FirstFeature { work };
    assert!(step.origin() == expected, "invented authorship");
}

#[kani::proof]
#[kani::unwind(4)]
fn record_loss() {
    let outcome = match kani::any::<u8>() {
        0 => Outcome::Fixed,
        1 => Outcome::Approximated,
        2 => Outcome::Unsupported,
        3 => Outcome::Missing,
        _ => Outcome::Invalidated,
    };
    let origin = if kani::any() {
        Origin::Imported
    } else {
        Origin::Inferred
    };
    let (id, kind) = (kani::any(), kani::any());
    let mut report = Told { all: Vec::new() };
    report.say(kind, Some(id), origin, outcome, "");
    assert!(
        matches!(&report.all[..], [t] if t.outcome.is_loss() && t.outcome == outcome && t.origin == origin && t.of == id && t.what == kind && t.why.is_empty()),
        "lost transfer"
    );
}
