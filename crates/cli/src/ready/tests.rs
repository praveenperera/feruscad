use std::time::Duration;

use feruscad::{Design, Exceptions, Part, PrintedPiece, Printer, Solid, Supports, mm};

use feruscad_lang::source::Source;

use super::orca::{PlateTold, SpeedClass};
use super::{Checked, FilesTold, Hanging, Look, Looked, Pass, Slicing, in_the_air};
use crate::model_tests::ModelTests;

fn checked(slicing: Slicing) -> Checked<'static> {
    static TESTS: std::sync::LazyLock<ModelTests> = std::sync::LazyLock::new(ModelTests::default);
    Checked {
        tests: &TESTS,
        project: "clip.3mf".into(),
        files: Looked::Done(FilesTold::default()),
        slicing,
        changed: Vec::new(),
        is_starter: false,
    }
}

fn look() -> Look {
    Look {
        speed: SpeedClass::Standard,
        walls: 2,
        has_own_fill: false,
        plates: vec![PlateTold {
            grams: 22.36,
            layers: 125,
            time: Duration::from_secs(9592),
            support: 0.0,
        }],
        problems: Vec::new(),
        hanging: Vec::new(),
        notes: Vec::new(),
    }
}

fn hanging(is_settled: bool) -> Hanging {
    Hanging {
        part: "arm".into(),
        what: "large overhangs".into(),
        is_settled,
    }
}

#[test]
fn only_a_file_that_was_sliced_without_a_problem_is_ready() {
    assert_eq!(checked(Slicing::Done(look())).pass(), Some(Pass::Ready));
    assert_eq!(checked(Slicing::LeftOut).pass(), Some(Pass::NotSliced));
    let starter = Checked {
        is_starter: true,
        ..checked(Slicing::Done(look()))
    };
    assert_eq!(starter.pass(), Some(Pass::Starter));

    let gone = "Docker is not here".to_string();
    for own in [
        checked(Slicing::NotDone(gone.clone())),
        checked(Slicing::Refused(gone.clone())),
        checked(Slicing::Done(Look {
            problems: vec![gone.clone()],
            ..look()
        })),
        checked(Slicing::Done(Look {
            hanging: vec![hanging(true), hanging(false)],
            ..look()
        })),
        Checked {
            changed: vec!["clip.fcad".into()],
            ..checked(Slicing::Done(look()))
        },
        Checked {
            files: Looked::Done(FilesTold {
                notes: Vec::new(),
                faults: vec![gone.clone()],
            }),
            ..checked(Slicing::LeftOut)
        },
        Checked {
            files: Looked::NotDone(gone.clone()),
            ..checked(Slicing::LeftOut)
        },
    ] {
        let mut text = String::new();
        own.text(&mut text, &Source::new("clip.fcad", ""));
        assert_eq!(own.pass(), None, "{text}");
        assert!(text.contains("FAIL "), "{text}");
        assert!(!text.contains("READY"), "{text}");
    }
    let settled = checked(Slicing::Done(Look {
        hanging: vec![hanging(true)],
        ..look()
    }));
    assert_eq!(settled.pass(), Some(Pass::Ready));
}

#[test]
fn a_look_that_nobody_took_is_no_fault_of_the_design() {
    let why = || "the disk is full".to_string();
    let unread = |slicing| Checked {
        files: Looked::NotDone(why()),
        ..checked(slicing)
    };
    for (own, is_refused) in [
        (checked(Slicing::NotDone(why())), false),
        (unread(Slicing::LeftOut), false),
        (unread(Slicing::NotDone(why())), false),
        (checked(Slicing::Refused(why())), true),
        (
            checked(Slicing::Done(Look {
                problems: vec![why()],
                ..look()
            })),
            true,
        ),
        (checked(Slicing::Done(look())), false),
    ] {
        let mut text = String::new();
        own.text(&mut text, &Source::new("clip.fcad", ""));
        assert_eq!(own.is_refused(), is_refused, "{text}");
    }
}

#[test]
fn only_a_piece_that_settles_its_supports_may_hang_in_the_air() {
    let pieces_of = |specs: &[(&str, bool)]| -> Vec<PrintedPiece> {
        let parts = specs
            .iter()
            .enumerate()
            .map(|(i, &(name, settles))| {
                let solid = Solid::block(
                    mm(10.0),
                    mm(10.0),
                    mm(10.0),
                    (mm(i as f64 * 20.0), mm(0.0), mm(5.0)),
                )
                .expect("a block");
                let part = Part::new(name, &solid).expect("a part");
                if settles {
                    part.with_supports(Supports::Everywhere).unwrap()
                } else {
                    part
                }
            })
            .collect();
        let verified = Design::new(&Printer::unmeasured(), parts, Vec::new(), Vec::new())
            .expect("a design")
            .verify(&Exceptions::none())
            .expect("verified");
        let pieces = verified.pieces().to_vec();
        for (piece, &(_, settles)) in pieces.iter().zip(specs) {
            assert_eq!(piece.settles_supports, settles, "{}", piece.name);
        }
        pieces
    };
    let warning = |name: &str| {
        vec![format!(
            "It seems object {name} has floating regions. Please re-orient the object or enable support generation."
        )]
    };
    for (name, pieces, pass) in [
        ("arm", pieces_of(&[("arm", true)]), Some(Pass::Ready)),
        ("arm", pieces_of(&[("arm", false), ("leg", true)]), None),
        // a warning about something that nobody knows is no yes
        ("head", pieces_of(&[("arm", true)]), None),
    ] {
        let mut own = look();
        own.warn(&warning(name), &pieces);
        assert_eq!(own.hanging.len(), 1);
        assert_eq!(checked(Slicing::Done(own)).pass(), pass, "{name}");
    }
}

#[test]
fn a_plate_tells_its_grams_time_and_speed_class() {
    let source = Source::new("clip.fcad", "");
    for (speed, class) in [
        (SpeedClass::Fast, "fast"),
        (SpeedClass::Standard, "standard"),
    ] {
        let own = checked(Slicing::Done(Look { speed, ..look() }));
        let mut text = String::new();
        own.text(&mut text, &source);
        assert!(
            text.contains(&format!(
                "plate 1: 22.4 g of PLA in 125 layers, 2 h 40 min at approximate {class} baseline speeds, with 2 walls and 15% infill\n"
            )),
            "{text}"
        );
        let json = own.json(own.pass(), &source).to_string();
        let report: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(report["slicer"]["speed_class"], class);
    }
}

#[test]
fn a_plate_tells_that_its_parts_have_walls_or_infill_of_their_own() {
    let mut text = String::new();
    let own = Look {
        has_own_fill: true,
        ..look()
    };
    checked(Slicing::Done(own)).text(&mut text, &Source::new("clip.fcad", ""));
    let told = "with 2 walls and 15% infill, apart from what a part asks for itself\n";
    assert!(text.contains(told), "{text}");
}

#[test]
fn a_warning_about_supports_names_its_part() {
    let text = "It seems object top has holes has floating regions. Please re-orient the object or enable support generation.";
    assert_eq!(
        in_the_air(text),
        Some(("top has holes", "floating regions"))
    );
    assert_eq!(in_the_air("It seems object top is large."), None);
}
