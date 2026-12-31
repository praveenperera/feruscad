//! Screw threads, as a region that a sweep turns on its way up

use super::super::super::verify::close;
use super::super::gear::FIT;
use super::super::grow::Chain;
use super::super::place::Frame;
use super::super::{EdgeName, Translation, contract};
use super::*;
use feruscad_files::parametric::{PlannedMechanical, PlannedPlane, PlannedThreadProfile};
use feruscad_kernel::FaceName;

fn number(own: f64) -> Formula {
    Formula::number(own)
}

/// A profile with sizes that follow parameters
fn profile(lead_in: bool) -> PlannedThreadProfile {
    PlannedThreadProfile {
        crest: of("flat"),
        root: of("foot"),
        depth: Some(of("deep")),
        lead_in,
    }
}

fn rod(on: PlannedPlane, left_hand: bool, profile: PlannedThreadProfile) -> PlannedMechanical {
    PlannedMechanical::ThreadedRod {
        on,
        diameter: of("wide"),
        pitch: of("rise"),
        length: of("tall"),
        clearance: of("gap"),
        left_hand,
        profile,
    }
}

fn cutter(on: PlannedPlane, left_hand: bool, profile: PlannedThreadProfile) -> PlannedMechanical {
    PlannedMechanical::ThreadCutter {
        on,
        diameter: of("wide"),
        pitch: of("rise"),
        length: of("tall"),
        clearance: of("gap"),
        left_hand,
        profile,
    }
}

fn alone(own: PlannedMechanical) -> ParametricModel {
    threaded(own, vec![], &[])
}

fn threaded(
    own: PlannedMechanical,
    then: Vec<PlannedFeature>,
    more: &[(&'static str, Formula)],
) -> ParametricModel {
    let first = FirstFeature {
        name: key("screw"),
        work: FirstWork::Mechanical(own),
    };
    part(first, then, sizes(more))
}

fn sizes(own: &[(&'static str, Formula)]) -> Vec<(&'static str, Formula)> {
    let mut all = vec![
        ("wide", mm(20.)),
        ("rise", mm(4.)),
        ("tall", mm(14.)),
        ("gap", mm(0.3)),
        ("flat", number(0.3)),
        ("foot", number(0.25)),
        ("deep", mm(1.6)),
    ];
    all.extend(own.iter().cloned());
    all
}

/// Replays the one recipe with each value, and writes the file for the sizes of now
fn assert_thread(label: &str, model: &ParametricModel, edits: &[(&str, &[f64])]) {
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

const EDITS: &[(&str, &[f64])] = &[
    ("wide", &[16., 27.]),
    ("rise", &[3., 5.5]),
    ("tall", &[9., 21.]),
    ("gap", &[0., 0.6]),
    ("flat", &[0.1, 0.45]),
    ("foot", &[0.1, 0.5]),
    ("deep", &[0.8, 2.2]),
];

#[test]
fn rods_follow_their_sizes() {
    assert_thread(
        "rod",
        &alone(rod(PlannedPlane::xy(), false, profile(true))),
        EDITS,
    );
}

#[test]
fn cutters_follow_their_sizes() {
    assert_thread(
        "cutter",
        &alone(cutter(PlannedPlane::xy(), false, profile(true))),
        EDITS,
    );
}

#[test]
fn left_hands_and_plain_ends_follow_their_sizes() {
    let at = PlannedPlane::xy_offset(of("lift"));
    let own = [
        ("left rod", rod(at.clone(), true, profile(false))),
        ("left cutter", cutter(at.clone(), true, profile(true))),
        ("plain cutter", cutter(at, false, profile(false))),
    ];
    for (label, own) in own {
        let model = threaded(own, vec![], &[("lift", mm(3.))]);
        let edits: &[(&str, &[f64])] = &[
            ("lift", &[-2., 0.]),
            ("rise", &[3.2]),
            ("tall", &[7., 17.]),
            ("deep", &[1.2]),
        ];
        assert_thread(label, &model, edits);
    }
}

#[test]
fn flanks_of_60_degrees_follow_the_pitch() {
    let profile = PlannedThreadProfile::default();
    let model = threaded(rod(PlannedPlane::xy(), false, profile), vec![], &[]);
    assert_thread("iso", &model, &[("rise", &[2.5, 3.3]), ("wide", &[24.])]);
}

fn boolean(op: Boolean, own: PlannedMechanical) -> PlannedFeature {
    let tool = Operand::Mechanical(own);
    step("screw", Work::Boolean { op, tool })
}

fn plate_of_40() -> FirstFeature {
    FirstFeature {
        name: key("plate"),
        work: FirstWork::Pad {
            on: PlannedPlane::xy(),
            sketch: square(40.),
            height: of("thick"),
            origin: StepOrigin::Authored,
        },
    }
}

#[test]
fn a_nut_and_a_bolt_follow_the_sizes_of_their_plate() {
    let extra = sizes(&[("thick", mm(9.)), ("away", mm(0.))]);
    let shift = [of("away"), mm(1.), of("away")];
    let moved = || {
        step(
            "moved",
            Work::Move(PlannedTransform::Translate(shift.clone())),
        )
    };

    let through = PlannedMechanical::ThreadCutter {
        on: PlannedPlane::xy(),
        diameter: of("wide"),
        pitch: of("rise"),
        length: of("thick"),
        clearance: of("gap"),
        left_hand: false,
        profile: profile(true),
    };
    let steps = vec![boolean(Boolean::Cut, through), moved()];
    let nut = part(plate_of_40(), steps, extra.clone());
    let edits: &[(&str, &[f64])] = &[
        ("thick", &[6., 13.]),
        ("wide", &[17.]),
        ("away", &[-3., 4.]),
        ("flat", &[0.2]),
    ];
    assert_thread("nut", &nut, edits);

    let above = PlannedPlane::xy_offset(of("thick") - mm(1.));
    let steps = vec![
        boolean(Boolean::Join, rod(above, false, profile(true))),
        moved(),
    ];
    let bolt = part(plate_of_40(), steps, extra);
    assert_thread("bolt", &bolt, edits);
}

#[test]
fn no_step_refers_to_a_wall_of_a_thread() {
    let above = PlannedPlane::xy_offset(of("thick"));
    let steps = vec![boolean(Boolean::Join, rod(above, false, profile(true)))];
    let model = part(plate_of_40(), steps, sizes(&[("thick", mm(9.))]));
    let rebuilt = model.rebuild().unwrap();
    let (_, built) = rebuilt.extrusions(&key("part")).unwrap();
    let chain = Chain {
        plan: model.parts()[0].single_body().unwrap(),
        built: &built,
        prefix: 0,
        stage: None,
    };
    let facts = contract::facts(&model, chain.plan);
    let mut work = Translation::new(&model, facts).unwrap();
    let grown = work.grow(&chain, Frame::default()).unwrap();

    let (plate, screw) = (FaceName::feature("plate"), FaceName::feature("screw"));
    for allowed in [plate.side(0, 4), plate.end(), screw.start(), screw.end()] {
        work.refuse_thread_wall(&allowed).unwrap();
    }
    for refused in [screw.side(0, 10), screw.side(9, 10), screw.clone()] {
        let edge = EdgeName([screw.end(), refused.clone()]);
        let why = work.corners(&chain, &grown, &[edge], 1).unwrap_err();
        assert!(why.to_string().contains("a wall of the thread screw"));

        let state = &built.sketches[0];
        let why = work.laid(&grown, &Support::Face(refused), state);
        let why = why.unwrap_err().to_string();
        assert!(why.contains("a wall of the thread screw"), "{why}");
    }
}

#[test]
fn every_edge_of_a_flank_has_its_curve_over_the_face() {
    use cadmpeg_ir::Codec;
    use cadmpeg_ir::eval::admission::EvaluationAdmission::Standard;
    use cadmpeg_ir::eval::decode::{curve_point_solved, pcurve_uv, surface_point_solved};
    use cadmpeg_ir::geometry::{CurveGeometry, SolvedSurfaceGeometry, SurfaceGeometry};
    use cadmpeg_ir::topology::Sense;

    let model = alone(rod(PlannedPlane::xy(), false, profile(true)));
    let built = model.rebuild().unwrap();
    let file = crate::write_fusion(&built, &key("part"), HistoryMode::Strict).unwrap();
    let options = crate::fusion::archive::own_options();
    let bytes = &mut std::io::Cursor::new(&file.bytes);
    let read = cadmpeg_codec_f3d::F3dCodec.decode(bytes, &options).unwrap();
    let g = &read.ir().geometry;
    let (mut count, mut widest) = (0, 0f64);
    for coedge in &g.coedges {
        let ring = g.loops.iter().find(|own| own.id == coedge.owner_loop);
        let face = g.faces.iter().find(|own| own.id == ring.unwrap().face);
        let surface = g
            .surfaces
            .iter()
            .find(|own| own.id == face.unwrap().surface);
        let solved = match &surface.unwrap().geometry {
            SurfaceGeometry::Solved(own) => own,
            other => other.solved_cache().unwrap(),
        };
        let is_smooth = matches!(solved, SolvedSurfaceGeometry::Nurbs(_));
        assert_eq!(coedge.pcurves.len(), usize::from(is_smooth));
        for own in &coedge.pcurves {
            let pcurve = g.pcurves.iter().find(|other| other.id == own.pcurve);
            let pcurve = pcurve.unwrap();
            let edge = g.edges.iter().find(|own| own.id == coedge.edge).unwrap();
            let curve = edge.carrier.curve().unwrap();
            let curve = g.curves.iter().find(|own| own.id == *curve).unwrap();
            let curve = match &curve.geometry {
                CurveGeometry::Solved(own) => own,
                other => other.solved_cache().unwrap(),
            };
            let [from, to] = edge.carrier.param_range().unwrap().get();
            let [start, end] = pcurve.range_of(own).unwrap();
            // a use that runs against its edge counts down from 0
            let is_against = coedge.sense == Sense::Reversed;
            for part in 0..=100 {
                let part = f64::from(part) / 100.;
                let uv = pcurve_uv(
                    Standard,
                    &pcurve.geometry,
                    (end - start).mul_add(part, start),
                );
                let uv = uv.unwrap();
                let on = surface_point_solved(Standard, solved, uv.get().u, uv.get().v).unwrap();
                let part = if is_against { 1. - part } else { part };
                let at = curve_point_solved(Standard, curve, (to - from).mul_add(part, from));
                widest = widest.max(on.get().distance(at.unwrap().get()));
            }
        }
        count += usize::from(is_smooth);
    }
    assert!(widest < 1e-4, "a curve is {widest} mm off its edge");
    assert!(count > 100, "{count} uses of edges are on flanks");
}

#[test]
fn a_thread_comes_after_cuts_of_the_body_that_it_joins() {
    let on = || PlannedPlane::xy_offset(of("thick"));
    let names = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"];
    let mut steps: Vec<_> = names
        .iter()
        .zip(1..)
        .map(|(name, place)| {
            let tool = Operand::Prism {
                on: PlannedPlane::xy_offset(mm(0.4 * f64::from(place))),
                sketch: circle(4.),
                height: mm(3.),
            };
            let op = Boolean::Cut;
            step(name, Work::Boolean { op, tool })
        })
        .collect();
    steps.push(boolean(Boolean::Join, rod(on(), false, profile(true))));
    let model = part(plate_of_40(), steps, sizes(&[("thick", mm(9.))]));
    assert_thread("late", &model, &[("thick", &[8., 13.]), ("tall", &[9.])]);
}

#[test]
fn threads_follow_a_side_plane_and_a_tilt() {
    let side = || {
        PlannedPlane::facing(
            [of("lift"), mm(0.), mm(20.)],
            PlannedDirection::Vector([mm(1.), mm(0.), mm(0.)]),
        )
    };
    let own = [("lift", mm(0.)), ("thick", mm(40.))];
    let edits: &[(&str, &[f64])] = &[("lift", &[-4., 3.]), ("rise", &[3.2]), ("wide", &[17.])];
    let alone = threaded(rod(side(), false, profile(true)), vec![], &own);
    assert_thread("side", &alone, edits);

    let tilt = PlannedTransform::RotateAxis {
        axis: CardinalAxis::PosX,
        angle: Formula::degrees(90.),
    };
    let along = PlannedTransform::Translate([of("lift"), mm(2.), of("lift")]);
    let moves = vec![
        step("shift", Work::Move(along)),
        step("tilt", Work::Move(tilt)),
    ];
    let moved = threaded(rod(PlannedPlane::xy(), true, profile(true)), moves, &own);
    assert_thread("moved", &moved, edits);

    let drilled = part(
        plate_of_40(),
        vec![boolean(Boolean::Cut, cutter(side(), false, profile(true)))],
        sizes(&own),
    );
    assert_thread("drilled", &drilled, edits);
}

#[test]
fn threads_follow_a_turn_that_sizes_drive() {
    let turn = |angle| {
        Work::Move(PlannedTransform::RotateAxis {
            axis: CardinalAxis::PosZ,
            angle,
        })
    };
    let out = PlannedTransform::Translate([mm(31.), mm(4.), mm(0.)]);
    let moves = || {
        vec![
            step("roll", turn(of("aim") * 2.)),
            step("out", Work::Move(out.clone())),
            step("swing", turn(of("aim"))),
        ]
    };
    let own = [("aim", Formula::degrees(0.))];
    let edits: &[(&str, &[f64])] = &[
        ("aim", &[17., 52., 95., 170., -21., -77.]),
        ("rise", &[3.2]),
    ];
    for (label, own_thread) in [
        ("rod", rod(PlannedPlane::xy(), false, profile(true))),
        ("cutter", cutter(PlannedPlane::xy(), true, profile(true))),
    ] {
        assert_thread(label, &threaded(own_thread, moves(), &own), edits);
    }
}
