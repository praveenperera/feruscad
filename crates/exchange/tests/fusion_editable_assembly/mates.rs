//! Mates that become joints, and those that no joint can keep

use feruscad_exchange::{
    FixedReason, FusionValue, JointKind, JointSize, OccurrenceRelationship, RelationshipCounts,
};

use super::motions::{equation, stored};
use super::*;

/// The sides of a rectangle by the way that they look
#[derive(Clone, Copy)]
enum Side {
    Front = 0,
    Right = 1,
}

fn side(own: Side) -> FaceName {
    FaceName::feature("slab").side(own as usize, 4)
}

fn top() -> FaceName {
    FaceName::feature("slab").end()
}

fn bottom() -> FaceName {
    FaceName::feature("slab").start()
}

/// A drill makes one face, which goes by the name of the step
fn bore() -> FaceName {
    FaceName::feature("bore")
}

/// A slab with a bore, whose sizes and places are now as `near` says
struct Slab {
    name: &'static str,
    size: [Formula; 3],
    bore: [Formula; 2],
    near: [f64; 4],
}

impl Slab {
    fn part(self) -> PlannedPart {
        let [width, depth, height] = self.size;
        let [x, y, bore_x, bore_y] = self.near;
        part(
            self.name,
            pad(
                "slab",
                rectangle(width, depth, [x, y]),
                height.positive_length(),
            ),
            vec![hole(
                "bore",
                "slab",
                circle(self.bore, [bore_x, bore_y], mm(4.)),
            )],
            None,
        )
    }
}

fn mate(
    name: &str,
    stays: (&str, FaceName),
    moves: (&str, FaceName),
    rule: PlannedMateRule,
) -> PlannedMate {
    let face = |(of, face): (&str, FaceName)| OccurrenceFace { of: key(of), face };
    PlannedMate {
        name: key(name),
        stays: face(stays),
        moves: face(moves),
        rule,
    }
}

/// An occurrence of the part with its name
fn stand(name: &str, place: Placement, is_held: bool) -> Occurrence {
    Occurrence {
        name: key(name),
        part: key(name),
        place,
        is_held,
    }
}

fn at(x: f64, y: f64, z: f64) -> Placement {
    Placement::shift(v3(x, y, z)).unwrap()
}

fn mated(
    name: &str,
    sizes: &[(&str, Formula)],
    parts: Vec<PlannedPart>,
    occurrences: Vec<Occurrence>,
    mates: Vec<PlannedMate>,
) -> ParametricModel {
    let sizes = sizes.iter().map(|(name, own)| (key(name), own.clone()));
    let own = ModelParts {
        parameters: Parameters::new(sizes.collect()).unwrap(),
        parts,
        occurrences,
        mates,
        ..Default::default()
    };
    ParametricModel::new(key(name), own).unwrap()
}

/// A plate and a block that floats above it at a gap, with its bore over that of the plate
fn block_and_plate() -> ParametricModel {
    let plate = Slab {
        name: "plate",
        size: [of("width"), mm(30.), of("thickness")],
        bore: [of("width") / 3., mm(12.)],
        near: [60., 30., 20., 12.],
    };
    let block = Slab {
        name: "block",
        size: [mm(24.), mm(20.), mm(8.)],
        bore: [mm(10.), mm(12.)],
        near: [24., 20., 10., 12.],
    };
    mated(
        "block_and_plate",
        &[("width", mm(60.)), ("thickness", mm(6.)), ("gap", mm(3.))],
        vec![plate.part(), block.part()],
        vec![
            stand("plate", Placement::STILL, true),
            stand("block", at(5., 1., 20.), false),
        ],
        vec![
            mate(
                "over_bore",
                ("plate", bore()),
                ("block", bore()),
                PlannedMateRule::Concentric,
            ),
            mate(
                "flush_front",
                ("plate", side(Side::Front)),
                ("block", side(Side::Front)),
                PlannedMateRule::Coincident,
            ),
            mate(
                "floats",
                ("plate", top()),
                ("block", bottom()),
                PlannedMateRule::Distance(of("gap") * 2.),
            ),
        ],
    )
}

fn counts(file: &FusionAssembly) -> [usize; 5] {
    let RelationshipCounts {
        grounded_bases,
        functioning_joints,
        driven_placements,
        fixed_placements,
        dropped_mates,
    } = file.relationships.counts();
    [
        grounded_bases,
        functioning_joints,
        driven_placements,
        fixed_placements,
        dropped_mates,
    ]
}

/// The kind of the joint of an occurrence, its mates, and its driven sizes with their equations
fn joint<'a>(
    file: &'a FusionAssembly,
    name: &str,
) -> (JointKind, Vec<&'a str>, Vec<(JointSize, &'a str)>) {
    match file.relationships.of(name) {
        Some(OccurrenceRelationship::FunctioningNativeJoint {
            kind,
            mates,
            driven_formulas,
            ..
        }) => (
            *kind,
            mates.iter().map(Key::as_str).collect(),
            driven_formulas
                .iter()
                .map(|own| (own.size, own.equation.as_str()))
                .collect(),
        ),
        other => panic!("{name} is held by {other:?}"),
    }
}

/// The kinds of all joints and the value of the only size with an equation, as another reader of the
/// format finds them
fn decoded(file: &FusionAssembly, words: &str) -> (Vec<String>, f64) {
    let inputs = Inputs::new("own.f3d", &file.export.bytes);
    let session = Exchange::open(inputs, Limits::default()).unwrap();
    let history = session.inspect().fusion_history.as_ref().unwrap();
    let kinds = history.joints.iter().map(|own| own.kind.clone()).collect();
    let (all, _) = stored(file);
    let mut found = all.iter().filter(|own| {
        let name = own.name.as_deref().unwrap();
        equation(&all, name) == words
    });
    let (Some(own), None) = (found.next(), found.next()) else {
        let all: Vec<_> = all
            .iter()
            .map(|own| equation(&all, own.name.as_deref().unwrap()))
            .collect();
        panic!("{words} is not there once in {all:?}");
    };
    let Some(FusionValue::Number(value)) = own.value else {
        panic!("{words} has the value {:?}", own.value);
    };
    (kinds, value)
}

/// Writes the model again with another size
fn again(model: &ParametricModel, (name, value, unit): Edit) -> FusionAssembly {
    let edited = model.with_parameter(&key(name), unit(value)).unwrap();
    write_fusion_assembly(&edited.rebuild().unwrap(), HistoryMode::Strict).unwrap()
}

#[test]
fn a_block_keeps_its_gap_over_a_plate() {
    let model = block_and_plate();
    let now = model.rebuild().unwrap();
    let file = written("block_and_plate", &now, 2, 1);
    assert_eq!(counts(&file), [1, 1, 0, 0, 0]);
    assert_eq!(
        file.relationships.of("plate"),
        Some(&OccurrenceRelationship::GroundedBase)
    );
    let (kind, mates, driven) = joint(&file, "block");
    assert_eq!(kind, JointKind::Rigid);
    assert_eq!(mates, ["over_bore", "flush_front", "floats"]);
    // the bore of the plate moves with its width
    let words: Vec<_> = driven.iter().map(|own| own.1).collect();
    assert_eq!(words.len(), 2, "{words:?}");
    assert!(words.iter().any(|own| own.contains("width")), "{words:?}");
    let words = words.iter().find(|own| own.contains("gap")).unwrap();
    let (kinds, value) = decoded(&file, words);
    assert_eq!(kinds, ["rigid"]);
    assert!((value.abs() - 12.).abs() < 1e-9, "{words} = {value}");
    let (kinds, value) = decoded(&again(&model, ("gap", 5., mm)), words);
    assert_eq!(kinds, ["rigid"]);
    assert!((value.abs() - 16.).abs() < 1e-9, "{words} = {value}");
    for edit in [
        ("gap", 5., mm as fn(f64) -> Formula),
        ("thickness", 9., mm),
        ("width", 84., mm),
    ] {
        assert_follows("block_and_plate", &model, &file, edit, FACETS);
    }
}

/// The plate and the block again, with the outline of the plate turned in its component by the angle
/// of a triangle with sides of 3, 4 and 5. Its corners are fixed, and its bore follows the width
fn askew_block_and_plate() -> ParametricModel {
    let from = block_and_plate();
    let corners = [
        ("a", 0., 0.),
        ("b", 48., 36.),
        ("c", 30., 60.),
        ("d", -18., 24.),
    ];
    let rules = corners.map(|(name, x, y)| PlannedRule::At {
        point: key(name),
        x: mm(x),
        y: mm(y),
    });
    let outline = PlannedSketch::new(
        corners.map(|(name, x, y)| point(name, x, y)).to_vec(),
        rules.to_vec(),
        PlannedLoop::Polygon(corners.map(|own| key(own.0)).to_vec()),
        vec![],
    );
    let along = || of("width") / 3.;
    let center = [along() * 0.8 - mm(12. * 0.6), along() * 0.6 + mm(12. * 0.8)];
    let plate = part(
        "plate",
        pad("slab", outline.unwrap(), of("thickness").positive_length()),
        vec![hole("bore", "slab", circle(center, [8.8, 21.6], mm(4.)))],
        None,
    );
    let own = ModelParts {
        parameters: from.parameters().clone(),
        parts: vec![plate, from.parts()[1].clone()],
        occurrences: from.occurrences().to_vec(),
        mates: from.mates().to_vec(),
        ..Default::default()
    };
    ParametricModel::new(key("askew_block_and_plate"), own).unwrap()
}

#[test]
fn a_joint_keeps_a_frame_that_is_along_no_axis() {
    let model = askew_block_and_plate();
    let now = model.rebuild().unwrap();
    let file = written("askew", &now, 2, 1);
    let (kind, mates, driven) = joint(&file, "block");
    assert_eq!(kind, JointKind::Rigid);
    assert_eq!(mates, ["over_bore", "flush_front", "floats"]);
    assert!(driven.iter().any(|own| own.1.contains("width")));
    for (name, value, corner) in [
        ("gap", 3., v3(8., 6., 12.)),
        ("gap", 5., v3(8., 6., 16.)),
        ("width", 84., v3(14.4, 10.8, 12.)),
    ] {
        let found = file.edited(name, value).unwrap();
        let [x, y, z, at] = found[1].place.map().columns();
        for (own, wanted) in [
            (x, v3(0.8, 0.6, 0.)),
            (y, v3(-0.6, 0.8, 0.)),
            (z, v3(0., 0., 1.)),
            (at, corner),
        ] {
            assert!(own.distance_to(wanted) < 1e-9, "{name} = {value}: {own:?}");
        }
        assert_follows("askew", &model, &file, (name, value, mm), FACETS);
    }
}

fn oblique() -> ModelParts {
    let from = askew_block_and_plate();
    ModelParts {
        parameters: from.parameters().clone(),
        parts: from.parts().to_vec(),
        occurrences: from.occurrences().to_vec(),
        mates: from
            .mates()
            .iter()
            .filter(|mate| mate.name.as_str() == "flush_front")
            .cloned()
            .collect(),
        ..Default::default()
    }
}

/// Without the bore and top mates, the block is free to turn about the
/// oblique front normal. Relabelling the axes would change that freedom.
#[test]
fn a_planar_mate_requires_a_recomputable_normal() {
    let now = ParametricModel::new(key("oblique"), oblique())
        .unwrap()
        .rebuild()
        .unwrap();
    let why = axis_refusal(&now, "block/flush_front", "mate");
    assert!(why.contains("planar joint"), "{why}");
    let file = write_fusion_assembly(&now, HistoryMode::AllowFixed).unwrap();
    assert_eq!(counts(&file), [1, 0, 0, 1, 1]);
    let dropped = &file.relationships.dropped_mates[0];
    assert!(why.ends_with(&dropped.because), "{why}");
    assert!(file.export.transfers.iter().any(|own| {
        own.item == "flush_front"
            && own.outcome == Outcome::Unsupported
            && own.reason == "joint_axis_not_recomputable"
    }));
    assert_eq!(stored(&file).1, 0);
}

#[test]
fn strict_mode_reports_the_imported_part_leaning_place_and_oblique_mate_together() {
    let mut own = oblique();
    let place = PlannedTransform::Compose(vec![
        turn(CardinalAxis::PosX, degrees(35.)),
        turn(CardinalAxis::PosY, degrees(-20.)),
        shift(mm(4.), of("gap") / 2., of("gap")),
    ]);
    own.parts.extend([hardware(), peg("high", Some(place))]);
    for name in ["hardware", "high"] {
        own.occurrences.push(stand(name, Placement::STILL, true));
    }
    let now = ParametricModel::new(key("mixed"), own)
        .unwrap()
        .rebuild()
        .unwrap();
    let error = write_fusion_assembly(&now, HistoryMode::Strict).unwrap_err();
    let FusionExportError::AssemblyRefused(parts) = error else {
        panic!("{error:?}");
    };
    assert_eq!(parts.len(), 3, "{parts:?}");
    let reasons = |name: &str| {
        let part = parts.iter().find(|own| own.part == key(name)).unwrap();
        &part.reasons
    };
    assert!(reasons("hardware").iter().any(|own| own.item == "bought"));
    for (part, item) in [("high", "high"), ("block", "flush_front")] {
        let [reason] = reasons(part).as_slice() else {
            panic!("{parts:?}");
        };
        assert_eq!(reason.item, item);
        assert_eq!(reason.outcome, Outcome::Unsupported);
        assert_eq!(reason.reason, "joint_axis_not_recomputable");
    }
}

/// A lever on the bore of a base, at an angle that `swing` drives
fn hinge(rests: bool) -> ParametricModel {
    let base = Slab {
        name: "base",
        size: [mm(40.), mm(30.), of("thickness")],
        bore: [mm(15.), mm(15.)],
        near: [40., 30., 15., 15.],
    };
    let lever = Slab {
        name: "lever",
        size: [of("reach"), mm(12.), mm(4.)],
        bore: [mm(6.), mm(6.)],
        near: [50., 12., 6., 6.],
    };
    let mut mates = vec![
        mate(
            "pivot",
            ("base", bore()),
            ("lever", bore()),
            PlannedMateRule::Concentric,
        ),
        mate(
            "swings",
            ("base", side(Side::Right)),
            ("lever", side(Side::Right)),
            PlannedMateRule::Angle(of("swing") + degrees(10.)),
        ),
    ];
    if rests {
        mates.push(mate(
            "rests",
            ("base", top()),
            ("lever", bottom()),
            PlannedMateRule::Coincident,
        ));
    }
    mated(
        "hinge",
        &[
            ("thickness", mm(5.)),
            ("reach", mm(50.)),
            ("swing", degrees(25.)),
        ],
        vec![base.part(), lever.part()],
        vec![
            stand("base", Placement::STILL, true),
            stand("lever", at(3., 2., 9.), false),
        ],
        mates,
    )
}

#[test]
fn a_lever_swings_with_its_parameter() {
    let model = hinge(true);
    let file = written("hinge", &model.rebuild().unwrap(), 2, 1);
    assert_eq!(counts(&file), [1, 1, 0, 0, 0]);
    let (kind, mates, driven) = joint(&file, "lever");
    assert_eq!(kind, JointKind::Rigid);
    assert_eq!(mates, ["pivot", "swings", "rests"]);
    let angle = driven.iter().find(|own| own.0 == JointSize::Angle);
    assert_eq!(angle.unwrap().1, "-(swing + 10 deg)");
    let words = "-(swing + 10[deg])";
    let (kinds, value) = decoded(&file, words);
    assert_eq!(kinds, ["rigid"]);
    assert!((value.abs() - 35_f64.to_radians()).abs() < 1e-9, "{value}");
    let edit = ("swing", 60., degrees as fn(f64) -> Formula);
    let (_, value) = decoded(&again(&model, edit), words);
    assert!((value.abs() - 70_f64.to_radians()).abs() < 1e-9, "{value}");
    for edit in [edit, ("thickness", 8., mm), ("reach", 65., mm)] {
        assert_follows("hinge", &model, &file, edit, FACETS);
    }
}

#[test]
fn mates_leave_the_freedom_that_they_do_not_take() {
    let plain = |keep: &[&str], from: ParametricModel| {
        let own = ModelParts {
            parameters: from.parameters().clone(),
            parts: from.parts().to_vec(),
            occurrences: from.occurrences().to_vec(),
            mates: from
                .mates()
                .iter()
                .filter(|own| keep.contains(&own.name.as_str()))
                .cloned()
                .collect(),
            ..Default::default()
        };
        ParametricModel::new(from.name().clone(), own).unwrap()
    };
    type Case = (
        &'static str,
        &'static str,
        ParametricModel,
        JointKind,
        &'static str,
        Edit,
    );
    let cases: [Case; 5] = [
        (
            "slides_and_turns",
            "block",
            plain(&["over_bore"], block_and_plate()),
            JointKind::Cylindrical,
            "cylindrical",
            ("width", 84., mm),
        ),
        (
            "turns",
            "block",
            plain(&["over_bore", "floats"], block_and_plate()),
            JointKind::Revolute,
            "revolute",
            ("gap", 5., mm),
        ),
        (
            "slides_on_a_face",
            "block",
            plain(&["floats"], block_and_plate()),
            JointKind::Planar,
            "planar",
            ("thickness", 9., mm),
        ),
        (
            "slides_along_an_edge",
            "block",
            plain(&["flush_front", "floats"], block_and_plate()),
            JointKind::Slider,
            "slider",
            ("gap", 5., mm),
        ),
        (
            "slides_at_an_angle",
            "lever",
            hinge(false),
            JointKind::Slider,
            "slider",
            ("swing", 60., degrees),
        ),
    ];
    for (label, own, model, wanted, words, edit) in cases {
        let now = model.rebuild().unwrap();
        let file = written(label, &now, 2, 1);
        assert_eq!(joint(&file, own).0, wanted, "{label}");
        let freedom = now.placed()[1].freedom;
        assert_eq!(wanted.freedom(), freedom, "{label}");
        let inputs = Inputs::new("own.f3d", &file.export.bytes);
        let session = Exchange::open(inputs, Limits::default()).unwrap();
        let history = session.inspect().fusion_history.as_ref().unwrap();
        assert_eq!(history.joints[0].kind, words, "{label}");
        assert_follows(label, &model, &file, edit, FACETS);
    }
}

/// A slab hangs on the one before it. The bore of the first moved one follows a size, so that this
/// side of its joint has to take the offsets
#[test]
fn a_chain_follows_from_the_ground_up() {
    let slab = |name, width: Formula, near: f64| Slab {
        name,
        size: [width, mm(20.), of("thickness")],
        bore: [of("inset"), mm(10.)],
        near: [near, 20., 8., 10.],
    };
    let parts = vec![
        Slab {
            name: "root",
            size: [mm(50.), mm(20.), mm(5.)],
            bore: [mm(30.), mm(10.)],
            near: [50., 20., 30., 10.],
        }
        .part(),
        slab("middle", mm(40.), 40.).part(),
        slab("tip", mm(30.), 30.).part(),
    ];
    let model = mated(
        "chain",
        &[("thickness", mm(4.)), ("inset", mm(8.))],
        parts,
        vec![
            // the model names the tip before the slab that it hangs on
            stand("tip", at(20., 1., 12.), false),
            stand("middle", at(20., 0., 6.), false),
            stand("root", Placement::STILL, true),
        ],
        vec![
            mate(
                "tip_pivot",
                ("middle", bore()),
                ("tip", bore()),
                PlannedMateRule::Concentric,
            ),
            mate(
                "tip_rests",
                ("middle", top()),
                ("tip", bottom()),
                PlannedMateRule::Coincident,
            ),
            mate(
                "tip_flush",
                ("middle", side(Side::Front)),
                ("tip", side(Side::Front)),
                PlannedMateRule::Coincident,
            ),
            mate(
                "pivot",
                ("root", bore()),
                ("middle", bore()),
                PlannedMateRule::Concentric,
            ),
            mate(
                "rests",
                ("root", top()),
                ("middle", bottom()),
                PlannedMateRule::Coincident,
            ),
        ],
    );
    let now = model.rebuild().unwrap();
    let file = written("chain", &now, 3, 2);
    assert_eq!(counts(&file), [1, 2, 0, 0, 0]);
    let (kind, mates, driven) = joint(&file, "middle");
    assert_eq!((kind, mates), (JointKind::Revolute, vec!["pivot", "rests"]));
    assert!(
        driven.iter().any(|own| own.1.contains("inset")),
        "{driven:?}"
    );
    assert_eq!(joint(&file, "tip").0, JointKind::Rigid);
    assert_follows("chain", &model, &file, ("thickness", 6., mm), FACETS);
    assert_follows("chain", &model, &file, ("inset", 11., mm), FACETS);
}

/// The block and the plate with a post that nobody moves, and maybe a shim that slides on the plate
/// at an angle
fn with_post(has_shim: bool) -> ParametricModel {
    let from = block_and_plate();
    let mut parts = from.parts().to_vec();
    let mut occurrences = from.occurrences().to_vec();
    let mut mates = from.mates().to_vec();
    let plain = |name| Slab {
        name,
        size: [mm(12.), mm(16.), mm(9.)],
        bore: [mm(6.), mm(7.)],
        near: [12., 16., 6., 7.],
    };
    parts.push(plain("post").part());
    occurrences.push(stand("post", at(-40., 3., 2.), true));
    if has_shim {
        let mut shim = plain("shim");
        shim.size[0] = mm(14.);
        shim.near[0] = 14.;
        parts.push(shim.part());
        occurrences.push(stand("shim", at(70., 0., 9.), false));
        mates.push(mate(
            "shim_rests",
            ("plate", top()),
            ("shim", bottom()),
            PlannedMateRule::Coincident,
        ));
        mates.push(mate(
            "shim_leans",
            ("plate", side(Side::Front)),
            ("shim", side(Side::Front)),
            PlannedMateRule::Angle(degrees(20.)),
        ));
    }
    let own = ModelParts {
        parameters: from.parameters().clone(),
        parts,
        occurrences,
        mates,
        ..Default::default()
    };
    ParametricModel::new(key("mixed"), own).unwrap()
}

#[test]
fn a_fixed_occurrence_is_counted_apart_from_a_mated_one() {
    let model = with_post(false);
    let file = written("mixed", &model.rebuild().unwrap(), 3, 1);
    assert_eq!(counts(&file), [1, 1, 0, 1, 0]);
    assert_eq!(
        file.relationships.of("post"),
        Some(&OccurrenceRelationship::FixedPlacement {
            reason: FixedReason::Authored
        })
    );
    assert_follows("mixed", &model, &file, ("gap", 5., mm), FACETS);
}

#[test]
fn a_mate_without_a_joint_only_fixes_its_own_occurrence() {
    let model = with_post(true);
    let now = model.rebuild().unwrap();
    match write_fusion_assembly(&now, HistoryMode::Strict) {
        Err(FusionExportError::AssemblyRefused(parts)) => {
            let [own] = parts.as_slice() else {
                panic!("{parts:?}");
            };
            assert_eq!(own.part.as_str(), "shim");
            let items: Vec<_> = own.reasons.iter().map(|own| own.item.as_str()).collect();
            assert_eq!(items, ["shim_rests", "shim_leans"]);
        }
        other => panic!("{other:?}"),
    }

    let file = write_fusion_assembly(&now, HistoryMode::AllowFixed).unwrap();
    save("mixed_with_shim", &file, &now);
    assert_eq!(file.export.editability, CheckedIntermediateSolid);
    assert_eq!(counts(&file), [1, 1, 0, 2, 2]);
    let (_, mates, _) = joint(&file, "block");
    assert_eq!(mates, ["over_bore", "flush_front", "floats"]);
    let Some(OccurrenceRelationship::FixedPlacement {
        reason: FixedReason::MatesNotWritten { mates, because },
    }) = file.relationships.of("shim")
    else {
        panic!("{:?}", file.relationships);
    };
    let mates: Vec<_> = mates.iter().map(Key::as_str).collect();
    assert_eq!(mates, ["shim_rests", "shim_leans"]);
    assert!(because.contains("slides in a plane"), "{because}");
    for dropped in &file.relationships.dropped_mates {
        let names: Vec<_> = dropped.occurrences.iter().map(Key::as_str).collect();
        assert_eq!(names, ["shim"], "{}", dropped.mate);
    }
    let lost: Vec<_> = file
        .export
        .transfers
        .iter()
        .filter(|own| own.reason == "mate_not_written")
        .collect();
    assert_eq!(lost.len(), 2, "{lost:?}");
    assert!(lost.iter().all(|own| {
        own.outcome == Outcome::Unsupported
            && own.consequence.as_deref().unwrap().starts_with("shim ")
    }));

    // the shim stands on the thickness of now, and the block still follows the gap
    assert_follows("mixed_with_shim", &model, &file, ("gap", 5., mm), FACETS);
}

#[test]
fn a_mate_between_two_parts_that_stand_still_is_reported() {
    let from = block_and_plate();
    let mut occurrences = from.occurrences().to_vec();
    occurrences[1] = stand("block", now_of(&from, "block"), true);
    let own = ModelParts {
        parameters: from.parameters().clone(),
        parts: from.parts().to_vec(),
        occurrences,
        mates: from.mates().to_vec(),
        ..Default::default()
    };
    let model = ParametricModel::new(key("both_held"), own).unwrap();
    let file = write_fusion_assembly(&model.rebuild().unwrap(), HistoryMode::AllowFixed).unwrap();
    assert_eq!(counts(&file), [2, 0, 0, 0, 3]);
    let names: Vec<_> = file.relationships.dropped_mates[0]
        .occurrences
        .iter()
        .map(Key::as_str)
        .collect();
    assert_eq!(names, ["plate", "block"]);
}

fn now_of(model: &ParametricModel, name: &str) -> Placement {
    let now = model.rebuild().unwrap();
    let own = now.placed().iter().find(|own| own.name.as_str() == name);
    own.unwrap().place
}

#[test]
fn a_refused_part_does_not_blame_its_mate_partner() {
    let model = mated(
        "imported_base",
        &[("width", mm(10.))],
        vec![hardware(), peg("peg", None)],
        vec![
            stand("hardware", Placement::STILL, true),
            stand("peg", at(19., 3., 4.), false),
        ],
        vec![mate(
            "rests",
            ("hardware", FaceName::feature("bought").end()),
            ("peg", FaceName::feature("shaft").start()),
            PlannedMateRule::Coincident,
        )],
    );
    let now = model.rebuild().unwrap();
    let err = write_fusion_assembly(&now, HistoryMode::Strict).unwrap_err();
    let FusionExportError::AssemblyRefused(parts) = err else {
        panic!("{err:?}");
    };
    assert_eq!(parts.len(), 1, "{parts:?}");
    assert_eq!(parts[0].part, key("hardware"));
    assert!(parts[0].reasons.iter().any(|own| own.item == "bought"));
    assert!(parts[0].reasons.iter().all(|own| own.property != "mate"));
}
