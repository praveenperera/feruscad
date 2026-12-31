//! Gears, as a blank with one space between two teeth that the file repeats

use super::super::super::verify::close;
use super::super::gear::FIT;
use super::*;
use feruscad_files::parametric::{
    PlannedGear, PlannedGearKind, PlannedLean, PlannedMechanical, PlannedTooth, PlannedTrain,
    PlannedTrainMember, PlannedUndercut,
};
use feruscad_kernel::{GearHand, GivesWay};

fn number(own: f64) -> Formula {
    Formula::number(own)
}

/// A tooth with sizes that follow parameters
fn tooth() -> PlannedTooth {
    PlannedTooth {
        pressure_angle: of("steep"),
        backlash: of("play"),
        ..PlannedTooth::new(of("size"))
    }
}

fn geared(on: PlannedPlane, tooth: PlannedTooth, kind: PlannedGearKind) -> FirstFeature {
    FirstFeature {
        name: key("wheel"),
        work: FirstWork::Mechanical(PlannedMechanical::Gear(Box::new(PlannedGear {
            on,
            thickness: of("thick"),
            tooth,
            kind,
        }))),
    }
}

fn sizes(own: &[(&'static str, Formula)]) -> Vec<(&'static str, Formula)> {
    let usual = [
        ("size", mm(1.)),
        ("steep", Formula::degrees(20.)),
        ("play", mm(0.)),
        ("thick", mm(4.)),
    ];
    let is_own = |name: &str| own.iter().any(|(other, _)| *other == name);
    let mut all: Vec<_> = usual
        .into_iter()
        .filter(|(name, _)| !is_own(name))
        .collect();
    all.extend(own.iter().cloned());
    all
}

/// Replays the one recipe with each value, and writes the file for the sizes of now
fn assert_gear(label: &str, model: &ParametricModel, edits: &[(&str, &[f64])]) {
    let rebuilt = model.rebuild().unwrap();
    let file = crate::write_fusion(&rebuilt, &key("part"), HistoryMode::Strict);
    let file = file.unwrap_or_else(|why| panic!("{label}: {why:?}"));
    assert_eq!(file.editability, crate::FusionEditability::EditableHistory);
    for (name, values) in edits {
        for &value in *values {
            let [source, file] = after(model, name, value);
            close(&source, &file, FIT)
                .unwrap_or_else(|why| panic!("{label}, {name} = {value}: {why:#}"));
        }
    }
}

#[test]
fn external_gears_follow_their_sizes() {
    let kind = PlannedGearKind::External {
        teeth: of("many"),
        shift: of("aside"),
    };
    let model = part(
        geared(PlannedPlane::xy(), tooth(), kind),
        vec![],
        sizes(&[("many", number(24.)), ("aside", number(0.))]),
    );
    let edits: &[(&str, &[f64])] = &[
        ("size", &[1.5, 0.8]),
        ("many", &[25., 30., 19.]),
        ("steep", &[25., 18.]),
        ("play", &[0.2]),
        ("aside", &[0.2, -0.1]),
        ("thick", &[7.]),
    ];
    assert_gear("spur", &model, edits);
}

#[test]
fn feet_can_lose_and_get_a_flat() {
    let kind = PlannedGearKind::External {
        teeth: number(24.),
        shift: number(0.),
    };
    let model = part(
        geared(PlannedPlane::xy(), tooth(), kind),
        vec![],
        sizes(&[("steep", Formula::degrees(25.))]),
    );
    assert_gear("full feet", &model, &[("steep", &[25., 20., 28.])]);
}

#[test]
fn undercut_gears_follow_their_sizes() {
    let kind = PlannedGearKind::External {
        teeth: number(12.),
        shift: number(0.),
    };
    let tooth = PlannedTooth {
        undercut: PlannedUndercut::Allowed,
        ..tooth()
    };
    let model = part(
        geared(PlannedPlane::xy(), tooth, kind),
        vec![],
        sizes(&[("play", mm(0.1))]),
    );
    let edits: &[(&str, &[f64])] = &[
        ("size", &[2., 0.7]),
        // the undercut ends between 24 and 26 degrees
        ("steep", &[17., 22., 24., 25., 26.]),
        ("play", &[0.2, 0.]),
    ];
    assert_gear("undercut", &model, edits);
}

#[test]
fn feet_that_end_on_the_base_circle_follow_their_sizes() {
    // the gap at the flanks lets the rack reach just to the end of the involute, so rounding decides
    // if the feet are undercut
    let kind = PlannedGearKind::External {
        teeth: number(12.),
        shift: number(0.),
    };
    let tooth = PlannedTooth {
        undercut: PlannedUndercut::Allowed,
        ..tooth()
    };
    let model = part(
        geared(PlannedPlane::xy(), tooth, kind),
        vec![],
        sizes(&[
            ("size", mm(0.8)),
            ("steep", Formula::degrees(25.)),
            ("play", mm(0.24)),
        ]),
    );
    let edits: &[(&str, &[f64])] = &[
        ("size", &[0.8, 0.801, 0.81, 0.79, 1.2]),
        ("play", &[0.28, 0.2, 0.05]),
        ("thick", &[5.]),
    ];
    assert_gear("just undercut", &model, edits);
}

#[test]
fn internal_gears_follow_their_sizes() {
    let kind = PlannedGearKind::Internal {
        teeth: of("many"),
        shift: of("aside"),
        rim: of("wall"),
    };
    let model = part(
        geared(PlannedPlane::xy_offset(mm(3.)), tooth(), kind),
        vec![],
        sizes(&[
            ("many", number(36.)),
            ("aside", number(0.)),
            ("wall", mm(4.)),
        ]),
    );
    let edits: &[(&str, &[f64])] = &[
        ("size", &[1.3, 0.8]),
        ("many", &[37., 48., 30.]),
        ("steep", &[23.]),
        ("play", &[0.15]),
        ("aside", &[0.1]),
        ("wall", &[6.]),
        ("thick", &[7.]),
    ];
    assert_gear("ring", &model, edits);
}

fn train(member: PlannedTrainMember) -> PlannedGearKind {
    PlannedGearKind::Planetary {
        train: PlannedTrain {
            sun_teeth: number(15.),
            planet_teeth: number(12.),
            planets: number(3.),
            sun_shift: of("sun_aside"),
            planet_shift: number(0.),
            gives_way: GivesWay::RingTips,
        },
        member,
    }
}

#[test]
fn members_of_a_train_follow_its_sizes() {
    let members = [
        ("sun", PlannedTrainMember::Sun { bore: None }),
        ("planet", PlannedTrainMember::Planet { bore: None }),
        ("ring", PlannedTrainMember::Ring { rim: of("wall") }),
    ];
    for (label, member) in members {
        let is_ring = label == "ring";
        let tooth = PlannedTooth {
            undercut: PlannedUndercut::Allowed,
            ..tooth()
        };
        let mut own = vec![("sun_aside", number(0.)), ("play", mm(0.1))];
        if is_ring {
            own.push(("wall", mm(3.)));
        }
        let model = part(
            geared(PlannedPlane::xy(), tooth, train(member)),
            vec![],
            sizes(&own),
        );
        let mut edits: Vec<(&str, &[f64])> =
            vec![("size", &[1.4]), ("steep", &[22.]), ("play", &[0.2])];
        if is_ring {
            edits.extend([("wall", [5.].as_slice()), ("sun_aside", &[0.1])]);
        }
        assert_gear(label, &model, &edits);
    }
}

#[test]
fn planetary_bores_follow_their_diameters() {
    for member in [
        PlannedTrainMember::Sun {
            bore: Some(of("bore")),
        },
        PlannedTrainMember::Planet {
            bore: Some(of("bore")),
        },
    ] {
        let tooth = PlannedTooth {
            undercut: PlannedUndercut::Allowed,
            ..tooth()
        };
        let model = part(
            geared(PlannedPlane::xy(), tooth, train(member)),
            vec![],
            sizes(&[
                ("sun_aside", number(0.)),
                ("play", mm(0.1)),
                ("bore", mm(2.)),
            ]),
        );
        assert_gear("bored gear", &model, &[("bore", &[3., 1.5])]);
    }
}

fn spur() -> PlannedGearKind {
    PlannedGearKind::External {
        teeth: of("many"),
        shift: number(0.),
    }
}

#[test]
fn gears_follow_a_side_plane_a_move_and_the_body_that_they_cut() {
    let own = || sizes(&[("many", number(24.)), ("lift", mm(0.)), ("deep", mm(12.))]);
    let side = PlannedPlane::facing(
        [of("lift"), mm(0.), mm(20.)],
        PlannedDirection::Vector([mm(1.), mm(0.), mm(0.)]),
    );
    let upright = part(geared(side, tooth(), spur()), vec![], own());
    let edits: &[(&str, &[f64])] = &[
        ("lift", &[-4., 3.]),
        ("many", &[31.]),
        ("thick", &[6.]),
        ("size", &[1.3]),
    ];
    assert_gear("side", &upright, edits);

    let along = PlannedTransform::Translate([of("lift"), mm(2.), of("lift")]);
    let tilt = PlannedTransform::RotateAxis {
        axis: CardinalAxis::PosX,
        angle: Formula::degrees(90.),
    };
    let moves = vec![
        step("shift", Work::Move(along)),
        step("tilt", Work::Move(tilt)),
    ];
    let moved = part(geared(PlannedPlane::xy(), tooth(), spur()), moves, own());
    assert_gear("moved", &moved, edits);

    let plate = FirstFeature {
        name: key("plate"),
        work: FirstWork::Pad {
            on: PlannedPlane::xy(),
            sketch: square(50.),
            height: of("deep"),
            origin: StepOrigin::Authored,
        },
    };
    let FirstWork::Mechanical(tool) = geared(
        PlannedPlane::xy_offset(of("deep") - of("thick")),
        tooth(),
        spur(),
    )
    .work
    else {
        unreachable!("a gear is mechanical");
    };
    let cut = step(
        "socket",
        Work::Boolean {
            op: Boolean::Cut,
            tool: Operand::Mechanical(tool),
        },
    );
    let socket = part(plate, vec![cut], own());
    let edits: &[(&str, &[f64])] = &[
        ("deep", &[9., 15.]),
        ("many", &[19., 31.]),
        ("size", &[1.3]),
    ];
    assert_gear("socket", &socket, edits);
}

#[test]
fn gears_follow_a_turn_that_sizes_drive() {
    let turn = |angle| {
        Work::Move(PlannedTransform::RotateAxis {
            axis: CardinalAxis::PosZ,
            angle,
        })
    };
    let out = PlannedTransform::Translate([mm(31.), mm(4.), mm(0.)]);
    for (label, kind) in [
        ("outer", spur()),
        (
            "inner",
            PlannedGearKind::Internal {
                teeth: of("many"),
                shift: number(0.),
                rim: mm(4.),
            },
        ),
    ] {
        let moves = vec![
            step("roll", turn(of("aim") * 2.)),
            step("out", Work::Move(out.clone())),
            step("swing", turn(of("aim"))),
        ];
        let model = part(
            geared(PlannedPlane::xy(), tooth(), kind),
            moves,
            sizes(&[("many", number(37.)), ("aim", Formula::degrees(0.))]),
        );
        let edits: &[(&str, &[f64])] = &[
            ("aim", &[17., 31., 52., 95., 170., -21., -77.]),
            ("many", &[41.]),
        ];
        assert_gear(label, &model, edits);
    }
}

#[test]
fn teeth_that_wind_around_the_axis_are_refused() {
    let tooth = PlannedTooth {
        lean: PlannedLean::Helical {
            by: Formula::degrees(15.),
            hand: GearHand::Right,
        },
        ..tooth()
    };
    let model = part(
        geared(PlannedPlane::xy(), tooth, spur()),
        vec![],
        sizes(&[("many", number(24.))]),
    );
    let rebuilt = model.rebuild().unwrap();
    let file = crate::write_fusion(&rebuilt, &key("part"), HistoryMode::Strict);
    let refused = format!("{:?}", file.unwrap_err());
    assert!(
        refused.contains("The lean of the teeth is fixed in the boundary"),
        "{refused}"
    );
}

fn ring(teeth: [f64; 2]) -> (PlannedTooth, PlannedGearKind) {
    let tooth = PlannedTooth {
        undercut: PlannedUndercut::Allowed,
        tip_cut: of("cut"),
        ..tooth()
    };
    let [sun_teeth, planet_teeth] = teeth.map(number);
    let train = PlannedTrain {
        sun_teeth,
        planet_teeth,
        planets: number(3.),
        sun_shift: of("sun_aside"),
        planet_shift: number(0.),
        gives_way: GivesWay::RingTips,
    };
    let member = PlannedTrainMember::Ring { rim: mm(3.) };
    (tooth, PlannedGearKind::Planetary { train, member })
}

fn assert_ring(teeth: [f64; 2], [cut, aside]: [f64; 2], edits: &[(&str, &[f64])]) {
    let (tooth, kind) = ring(teeth);
    let own = sizes(&[
        ("play", mm(0.1)),
        ("cut", number(cut)),
        ("sun_aside", number(aside)),
    ]);
    let model = part(geared(PlannedPlane::xy(), tooth, kind), vec![], own);
    assert_gear(&format!("ring with {cut} off"), &model, edits);
}

#[test]
fn ring_tips_are_cut_as_asked_or_as_the_planets_need() {
    // the planets need 0.49 modules, unless the ring has lost 0.21 or more already
    let cuts: &[f64] = &[0., 0.1, 0.18, 0.25, 0.4, 0.6];
    for cut in [0., 0.3, 0.6] {
        assert_ring([15., 12.], [cut, 0.], &[("cut", cuts), ("size", &[1.5])]);
    }
}

#[test]
fn ring_tips_give_way_once_a_shift_makes_them_press() {
    // the planets need 0.12 modules, and 0.06 beside a sun that is shifted by 0.2
    for aside in [0., 0.2] {
        let edits: &[(&str, &[f64])] = &[("sun_aside", &[0., 0.2]), ("cut", &[0., 0.09, 0.3])];
        assert_ring([18., 18.], [0.09, aside], edits);
    }
}
