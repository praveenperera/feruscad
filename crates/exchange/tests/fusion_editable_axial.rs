//! Round rods between places that sizes turn around each other, with one file for all values
#![cfg(feature = "fusion")]

#[path = "shared/fusion_replay.rs"]
mod replay;

use cadmpeg_ir::design::edit::EvalError;
use feruscad_exchange::{FusionEditability::EditableHistory, FusionExportError, write_fusion};
use feruscad_files::parametric::{
    Boolean, Check, Depth, FirstFeature, FirstWork, Formula, HistoryMode, Key, Limit, ModelParts,
    Operand, Parameters, ParametricModel, PlannedDirection, PlannedFeature, PlannedLoop,
    PlannedPart, PlannedPlane, PlannedPoint, PlannedRequirement, PlannedRule, PlannedShape,
    PlannedSketch, Purpose, StepOrigin, Support, Work,
};
use feruscad_kernel::{FaceName, Solid, v2, v3};
use replay::Archive as Design;

/// Three coordinates along x, y and z
type Place = [Formula; 3];

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn of(name: &str) -> Formula {
    Formula::of(&key(name))
}

fn mm(value: f64) -> Formula {
    Formula::mm(value)
}

fn circle(radius: Formula) -> PlannedSketch {
    at_y(radius, 0.)
}

fn at_y(radius: Formula, y: f64) -> PlannedSketch {
    PlannedSketch::new(
        vec![PlannedPoint {
            name: key("m"),
            near: v2(0., y),
        }],
        vec![PlannedRule::At {
            point: key("m"),
            x: mm(0.),
            y: mm(y),
        }],
        PlannedLoop::Circle {
            center: key("m"),
            radius,
        },
        vec![],
    )
    .unwrap()
}

/// A round rod from one place to another, the way the language writes one
fn rod(from: Place, to: &Place, radius: Formula) -> Operand {
    let way: Place = std::array::from_fn(|i| to[i].clone() - from[i].clone());
    let [x, y, z] = way.clone().map(Formula::squared);
    Operand::Prism {
        on: PlannedPlane::Axial {
            origin: Box::new(from),
            normal: Box::new(PlannedDirection::Vector(way)),
        },
        sketch: circle(radius),
        height: (x + y + z).sqrt(),
    }
}

fn join(name: &str, tool: Operand) -> PlannedFeature {
    PlannedFeature {
        name: key(name),
        work: Work::Boolean {
            op: Boolean::Join,
            tool,
        },
        origin: StepOrigin::Authored,
    }
}

fn model(
    first: FirstWork,
    then: Vec<PlannedFeature>,
    sizes: &[(&str, Formula)],
) -> ParametricModel {
    let requirements = sizes
        .iter()
        .filter(|(name, _)| *name == "count")
        .map(|_| PlannedRequirement {
            name: key("multiple_seats"),
            purpose: Purpose::Functional,
            reason: "The ring needs multiple seats".into(),
            check: Check::Formula {
                left: of("count"),
                limit: Limit::Greater,
                right: Formula::number(1.),
            },
        })
        .collect();
    let sizes = sizes.iter().map(|(name, own)| (key(name), own.clone()));
    let first = FirstFeature {
        name: key("stock"),
        work: first,
    };
    ParametricModel::new(
        key("design"),
        ModelParts {
            requirements,
            parameters: Parameters::new(sizes.collect()).unwrap(),
            parts: vec![PlannedPart::single(key("part"), first, then)],
            ..Default::default()
        },
    )
    .unwrap()
}

fn solid(model: &ParametricModel) -> Solid {
    let rebuilt = model.rebuild().unwrap();
    Solid::clone(&rebuilt.parts()[0].single_body().unwrap().solid)
}

fn exported(label: &str, model: &ParametricModel) -> Design {
    let rebuilt = model.rebuild().unwrap();
    let file = write_fusion(&rebuilt, &key("part"), HistoryMode::Strict)
        .unwrap_or_else(|why| panic!("{label}: {why:?}"));
    assert_eq!(file.editability, EditableHistory, "{label}");
    if let Some(dir) = std::env::var_os("FUSION_SAMPLES") {
        let path = std::path::Path::new(&dir).join(format!("{label}.f3d"));
        std::fs::write(path, &file.bytes).unwrap();
    }
    Design::read(&file.bytes)
}

/// Compares a part from the equations of a file with one from the source for the same value
fn assert_follows(
    file: &Design,
    model: &ParametricModel,
    (name, typed, value): (&str, &str, Formula),
) {
    let label = format!("{name} = {typed}");
    let edit = model.parameters().value_of(&value).unwrap().value;
    let own = file.solid(&[(
        name,
        if typed.ends_with(" deg") {
            edit.to_radians()
        } else {
            edit
        },
    )]);
    let wanted = solid(&model.with_parameter(&key(name), value).unwrap());
    let (a, b) = (wanted.volume(), own.volume());
    // facets of round faces start at other angles in the two solids
    assert!((a - b).abs() < a * 5e-4, "{label}: volume {b} and not {a}");
    let both = wanted.intersect(&own).unwrap().volume();
    assert!(
        (a - both).abs() < a * 2.5e-3,
        "{label}: only {both} of {a} is shared"
    );
    let off = wanted.centroid().distance_to(own.centroid());
    assert!(off < 5e-3, "{label}: center off by {off}");
    let (a, b) = (wanted.bounds(), own.bounds());
    let off = a.low.distance_to(b.low).max(a.high.distance_to(b.high));
    assert!(off < 0.03, "{label}: {b:?} and not {a:?}");
}

fn refusal(model: &ParametricModel) -> String {
    let rebuilt = model.rebuild().unwrap();
    match write_fusion(&rebuilt, &key("part"), HistoryMode::Strict) {
        Err(FusionExportError::StrictHistoryRefused { reasons, .. }) => format!("{reasons:?}"),
        Err(other) => panic!("{other:?}"),
        Ok(_) => panic!("the file has an editable history"),
    }
}

const BALLS: usize = 8;

/// The place of a ball on the ring, where the last ones share the place of the last that counts
fn seat(index: usize) -> Place {
    let index = Formula::number(index as f64).min(of("count") - Formula::number(1.));
    let angle = of("phase") + Formula::degrees(360.) / of("count") * index;
    [
        of("radius") * angle.clone().cos(),
        of("radius") * angle.sin(),
        mm(0.),
    ]
}

/// The place after a ball, which is the first one again after the last that counts
fn next_seat(index: usize) -> Place {
    let index = Formula::number(index as f64 + 1.).min(of("count"));
    let angle = of("phase") + Formula::degrees(360.) / of("count") * index;
    [
        of("radius") * angle.clone().cos(),
        of("radius") * angle.sin(),
        mm(0.),
    ]
}

fn ball(center: Place) -> PlannedShape {
    PlannedShape::Sphere {
        center,
        radius: mm(4.),
    }
}

/// Balls on a circle with a rod between neighbors
fn ring() -> ParametricModel {
    let mut steps = Vec::new();
    for index in 0..BALLS {
        if index > 0 {
            let tool = Operand::Shape(ball(seat(index)));
            steps.push(join(&format!("ball_{index}"), tool));
        }
        let tool = rod(seat(index), &next_seat(index), mm(1.5));
        steps.push(join(&format!("link_{index}"), tool));
    }
    model(
        FirstWork::Shape(ball(seat(0))),
        steps,
        &[
            ("radius", mm(30.)),
            ("phase", Formula::degrees(10.)),
            ("count", Formula::number(8.)),
        ],
    )
}

#[test]
fn a_ring_of_balls_follows_its_radius_and_count() {
    let model = ring();
    let file = exported("ring", &model);
    for radius in [30., 24.5, 41.] {
        assert_follows(
            &file,
            &model,
            ("radius", &format!("{radius} mm"), mm(radius)),
        );
    }
    // the links and balls past the count repeat the last ones inside of the body
    for count in [7., 5.] {
        let typed = count.to_string();
        assert_follows(&file, &model, ("count", &typed, Formula::number(count)));
    }
}

#[test]
fn a_ring_of_balls_turns_through_all_quadrants() {
    let model = ring();
    let file = exported("turned_ring", &model);
    // the rods are parallel to the axes of the plane at 22.5 degrees and every 45 degrees after that
    for phase in [0., 22.5, 67.5, 100., 157.5, 190., 247.5, 300.] {
        let typed = format!("{phase} deg");
        assert_follows(&file, &model, ("phase", &typed, Formula::degrees(phase)));
    }
    let typed = "-35 deg";
    assert_follows(&file, &model, ("phase", typed, Formula::degrees(-35.)));
}

/// A place on a circle around the origin at a level
fn around(angle: Formula, level: Formula) -> Place {
    [
        of("radius") * angle.clone().cos(),
        of("radius") * angle.sin(),
        level,
    ]
}

/// A single rod that turns around the origin
fn spoke([start, end]: [Formula; 2]) -> ParametricModel {
    let from = around(of("phase"), start);
    let to = around(of("phase") + Formula::degrees(140.), end);
    let Operand::Prism { on, sketch, height } = rod(from, &to, of("thick")) else {
        unreachable!("a rod is a prism");
    };
    model(
        FirstWork::Pad {
            on,
            sketch,
            height,
            origin: StepOrigin::Authored,
        },
        vec![join(
            "ball",
            Operand::Shape(ball(around(of("phase"), of("lift")))),
        )],
        &[
            ("radius", mm(20.)),
            ("phase", Formula::degrees(15.)),
            ("thick", mm(2.)),
            ("lift", mm(6.)),
        ],
    )
}

#[test]
fn a_rod_follows_the_level_of_both_its_ends() {
    let model = spoke([of("lift"), of("lift")]);
    let file = exported("lifted", &model);
    for lift in [6., 0., 19., -8.] {
        assert_follows(&file, &model, ("lift", &format!("{lift} mm"), mm(lift)));
    }
    for phase in [20., 110., 200., 290.] {
        let typed = format!("{phase} deg");
        assert_follows(&file, &model, ("phase", &typed, Formula::degrees(phase)));
    }
    assert_follows(&file, &model, ("radius", "13 mm", mm(13.)));
    assert_follows(&file, &model, ("thick", "3.5 mm", mm(3.5)));
}

#[test]
fn a_rod_between_two_driven_levels_is_refused() {
    let why = refusal(&spoke([of("lift"), of("lift") * 2.]));
    assert!(why.contains("tilts with a parameter"), "{why}");
    assert!(why.contains("no plane that keeps its direction"), "{why}");
}

#[test]
fn a_rod_without_a_length_is_refused() {
    let place = || around(of("phase"), mm(0.));
    let model = model(
        FirstWork::Shape(ball(place())),
        vec![join("link", rod(place(), &place(), mm(1.)))],
        &[("radius", mm(20.)), ("phase", Formula::degrees(15.))],
    );
    let why = model.rebuild().unwrap_err().to_string();
    assert!(why.contains("link"), "{why}");
}

#[test]
fn an_edit_that_leaves_a_rod_no_length_has_no_value() {
    let model = spoke([of("lift"), of("lift")]);
    let file = exported("shrunk", &model);
    let why = file.values(&[("radius", 0.)]).unwrap_err();
    assert_eq!(why, EvalError::Domain("division by zero"));
}

#[test]
fn a_rod_follows_its_ends_when_the_axis_reverses() {
    let start = [mm(0.), of("lift") - mm(2.), mm(0.)];
    let end = [mm(0.), of("lift") + of("reach"), mm(0.)];
    let Operand::Prism { on, sketch, height } = rod(start, &end, mm(2.)) else {
        unreachable!()
    };
    let model = model(
        FirstWork::Pad {
            on,
            sketch,
            height,
            origin: StepOrigin::Authored,
        },
        vec![],
        &[("reach", mm(20.)), ("lift", mm(3.))],
    );
    let file = exported("reversible", &model);
    assert_follows(&file, &model, ("reach", "8 mm", mm(8.)));
    assert_follows(&file, &model, ("reach", "-9 mm", mm(-9.)));
    assert_follows(&file, &model, ("lift", "-12 mm", mm(-12.)));
}

#[test]
fn a_blind_pocket_follows_a_reversing_rod() {
    let Operand::Prism { on, sketch, height } = rod(
        [mm(0.), mm(0.), mm(0.)],
        &[mm(0.), mm(0.), of("reach")],
        mm(3.),
    ) else {
        unreachable!()
    };
    check_reversing_pad(on, sketch, height);
}

#[test]
fn a_blind_pocket_follows_a_signed_pad() {
    check_reversing_pad(PlannedPlane::xy(), circle(mm(3.)), of("reach"));
}

#[test]
fn a_blind_pocket_uses_the_face_axes_of_a_diagonal_rod() {
    let Operand::Prism { on, sketch, height } = rod(
        [mm(0.), mm(0.), mm(0.)],
        &[of("reach") * 3., of("reach"), of("reach") * 2.],
        mm(3.),
    ) else {
        unreachable!()
    };
    let stock = recessed(on, sketch, height);
    let file = exported("diagonal", &stock);
    assert_follows(&file, &stock, ("reach", "-8 mm", mm(-8.)));
    assert_follows(&file, &stock, ("reach", "6 mm", mm(6.)));
}

fn recessed(on: PlannedPlane, sketch: PlannedSketch, height: Formula) -> ParametricModel {
    let pocket = PlannedFeature {
        name: key("seat"),
        work: Work::Pocket {
            on: Support::Face(FaceName::feature("stock").end()),
            sketch: at_y(mm(1.), 1.5),
            depth: Depth::Blind(mm(2.)),
        },
        origin: StepOrigin::Authored,
    };
    model(
        FirstWork::Pad {
            on,
            sketch,
            height,
            origin: StepOrigin::Authored,
        },
        vec![pocket],
        &[("reach", mm(10.))],
    )
}

fn check_reversing_pad(on: PlannedPlane, sketch: PlannedSketch, height: Formula) {
    let stock = recessed(on, sketch, height);
    let reversed = stock.with_parameter(&key("reach"), mm(-10.)).unwrap();
    assert!(solid(&stock).centroid().z < 5.);
    assert!(solid(&reversed).centroid().z > -5.);
    assert!(solid(&stock).centroid().y < 0.);
    assert!(solid(&reversed).centroid().y > 0.);
    for (label, source, edit) in [
        ("cap-forward", &stock, -10.),
        ("cap-reversed", &reversed, 10.),
    ] {
        let file = exported(label, source);
        let cut = file.solid(&[("reach", edit)]);
        let sign = edit.signum();
        assert!(!cut.contains(v3(0., sign * 1.5, sign * 9.)));
        assert!(cut.contains(v3(0., sign * 1.5, sign * 7.9)));
        assert!(cut.contains(v3(0., -sign * 1.5, sign * 9.)));
        assert_follows(&file, source, ("reach", label, mm(edit)));
    }
}
