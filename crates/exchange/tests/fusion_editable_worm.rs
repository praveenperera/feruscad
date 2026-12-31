//! Exports worms once, and replays edits from the equations, sketches and steps in the file
#![cfg(feature = "fusion")]

#[path = "shared/fusion_replay.rs"]
mod fusion_replay;

use feruscad_exchange::{
    FusionEditability::EditableHistory, FusionExportError, Outcome, write_fusion,
};
use feruscad_files::parametric::{
    Boolean, CardinalAxis, Formula, HistoryMode, Key, ModelParts, Operand, Parameters,
    ParametricModel, PlannedDirection, PlannedLoop, PlannedPart, PlannedPlane, PlannedPoint,
    PlannedRule, PlannedShape, PlannedSketch, PlannedTransform, SurfaceSolid, WormMember,
};
use feruscad_kernel::{Affine, Axis, Direction, ShapeErrorKind, Solid, v2, v3};
use fusion_replay::Archive;

/// How far the worm of a file may be from the one of its source, in mm
const FIT: f64 = 0.03;

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn of(name: &str) -> Formula {
    Formula::of(&key(name))
}

fn mm(value: f64) -> Formula {
    Formula::mm(value)
}

/// A rectangle from its corner nearest to the origin, drawn close to the given place and size
fn rectangle(corner: [Formula; 2], size: [Formula; 2], near: [f64; 4]) -> PlannedSketch {
    let [x, y, w, h] = near;
    let [a, b, c, d] = ["a", "b", "c", "d"].map(key);
    let points = [
        (a.clone(), x, y),
        (b.clone(), x + w, y),
        (c.clone(), x + w, y + h),
        (d.clone(), x, y + h),
    ];
    let points = points.into_iter().map(|(name, x, y)| PlannedPoint {
        name,
        near: v2(x, y),
    });
    let ([left, low], [width, height]) = (corner, size);
    let pair = |a: &Key, b: &Key| (a.clone(), b.clone());
    let level = |(a, b)| PlannedRule::Horizontal { a, b };
    let upright = |(a, b)| PlannedRule::Vertical { a, b };
    let long = |(a, b), length| PlannedRule::Distance { a, b, length };
    let rules = vec![
        PlannedRule::At {
            point: a.clone(),
            x: left,
            y: low,
        },
        level(pair(&a, &b)),
        upright(pair(&b, &c)),
        level(pair(&d, &c)),
        upright(pair(&a, &d)),
        long(pair(&a, &b), width),
        long(pair(&a, &d), height),
    ];
    let outline = PlannedLoop::Polygon(vec![a, b, c, d]);
    PlannedSketch::new(points.collect(), rules, outline, vec![]).unwrap()
}

const SIZES: [(&str, f64); 6] = [
    ("module", 2.),
    ("diameter", 16.),
    ("length", 30.),
    ("thickness", 8.),
    ("backlash", 0.2),
    ("shift", 5.),
];

fn drive(member: WormMember) -> SurfaceSolid {
    SurfaceSolid::Worm {
        member,
        teeth: Formula::number(20.),
        module: of("module"),
        backlash: of("backlash"),
        diameter: of("diameter"),
        length: of("length"),
        thickness: of("thickness"),
    }
}

/// A ring around the axis of the worm that is 4 mm shorter and gives it a bore
fn ring() -> SurfaceSolid {
    let far = of("module") * 10. + of("diameter") / 2.;
    let cardinal = PlannedDirection::Cardinal;
    let on = PlannedPlane::facing(
        [far, mm(0.), of("thickness") / 2.],
        cardinal(CardinalAxis::PosZ),
    );
    let sketch = rectangle(
        [mm(3.), mm(2.) - of("length") / 2.],
        [of("diameter"), of("length") - mm(4.)],
        [3., -13., 16., 26.],
    );
    SurfaceSolid::Stock(Box::new(Operand::Shape(PlannedShape::Revolve {
        on: on.with_x(cardinal(CardinalAxis::PosX)),
        sketch,
        axis_origin: [mm(0.), mm(0.)],
        axis_dir: [0., 1.].map(Formula::number),
        angle: Formula::degrees(360.),
    })))
}

fn moved(base: SurfaceSolid) -> SurfaceSolid {
    SurfaceSolid::Moved {
        base: Box::new(base),
        by: PlannedTransform::Compose(vec![
            PlannedTransform::RotateAxis {
                axis: CardinalAxis::PosZ,
                angle: Formula::degrees(30.),
            },
            PlannedTransform::Translate([of("shift"), mm(0.), mm(0.)]),
        ]),
    }
}

fn worm() -> SurfaceSolid {
    moved(SurfaceSolid::Boolean {
        base: Box::new(drive(WormMember::MeshedWorm)),
        op: Boolean::Common,
        tool: Box::new(ring()),
    })
}

fn model(solid: SurfaceSolid) -> ParametricModel {
    let sizes = SIZES.map(|(name, own)| (key(name), mm(own)));
    let part = PlannedPart::wave2e(
        key("part"),
        key("thread"),
        PlannedPart::surface_solid(Box::new(solid)),
        vec![],
    );
    let parts = ModelParts {
        parameters: Parameters::new(sizes.to_vec()).unwrap(),
        parts: vec![part],
        ..ModelParts::default()
    };
    ParametricModel::new(key("design"), parts).unwrap()
}

fn solid(model: &ParametricModel) -> Solid {
    let rebuilt = model.rebuild().unwrap();
    Solid::clone(&rebuilt.parts()[0].single_body().unwrap().solid)
}

/// Whether two solids are the same but for some mm, all over their surfaces
fn assert_close(label: &str, source: &Solid, file: &Solid) {
    assert_eq!(source.euler(), file.euler(), "{label}");
    let (a, b) = (source.volume(), file.volume());
    assert!((a - b).abs() < FIT * source.area(), "{label}: {a} and {b}");
    let (a, b) = (source.bounds(), file.bounds());
    for (a, b) in [(a.low, b.low), (a.high, b.high)] {
        assert!(a.distance_to(b) < 2. * FIT, "{label}: {a:?} and {b:?}");
    }
    for (own, other) in [(source, file), (file, source)] {
        let nearby = other.nearby();
        let middles = own.places().map(|[a, b, c]| (a + b + c) * (1. / 3.));
        for at in own.points().iter().copied().chain(middles) {
            let off = nearby.nearest(at).distance_to(at);
            assert!(off < FIT, "{label}: {off} mm apart at {at:?}");
        }
    }
}

/// The material that two solids share
fn shared(a: &Solid, b: &Solid) -> f64 {
    match a.intersect(b) {
        Ok(both) => both.volume(),
        Err(why) if why.kind == ShapeErrorKind::Nothing => 0.,
        Err(why) => panic!("{why}"),
    }
}

/// The turn of a worm around its own axis by half a turn, where it stands after its motion
fn half_turn(model: &ParametricModel) -> Affine {
    let size = |name| {
        let own = model.parameters().value(&key(name)).unwrap();
        own.value
    };
    let far = size("module") * 10. + size("diameter") / 2.;
    let by = Affine::turn_z(30.).then(Affine::shift(v3(size("shift"), 0., 0.)));
    let around = Axis {
        through: by.point(v3(far, 0., size("thickness") / 2.)),
        direction: Direction::new(by.vector(v3(0., 1., 0.))).unwrap(),
    };
    Affine::turn(180., around)
}

#[test]
fn an_edited_worm_follows_its_source_and_stays_in_mesh() {
    let source = model(worm());
    let mate = model(moved(drive(WormMember::Wheel)));
    let rebuilt = source.rebuild().unwrap();
    let out = write_fusion(&rebuilt, &key("part"), HistoryMode::AllowFixed)
        .unwrap_or_else(|why| panic!("{why:#?}"));
    assert_eq!(out.editability, EditableHistory);
    assert!(
        out.transfers
            .iter()
            .any(|t| t.outcome == Outcome::Approximated && t.reason == "flanks_as_arcs")
    );
    if let Some(dir) = std::env::var_os("FUSION_SAMPLES") {
        std::fs::write(std::path::Path::new(&dir).join("worm.f3d"), &out.bytes).unwrap();
    }
    let archive = Archive::read(&out.bytes);

    let edits = [
        None,
        Some(("module", 2.4)),
        Some(("module", 1.7)),
        Some(("diameter", 19.)),
        Some(("shift", 12.)),
        Some(("shift", 1.)),
    ];
    for edit in edits {
        let label = format!("{edit:?}");
        let now = |model: &ParametricModel| match edit {
            Some((name, value)) => model.with_parameter(&key(name), mm(value)).unwrap(),
            None => model.clone(),
        };
        let fresh = solid(&now(&source));
        let file = archive.solid(edit.as_slice());
        assert_close(&label, &fresh, &file);

        let wheel = solid(&now(&mate));
        assert!(
            shared(&file, &wheel) < 1e-6,
            "{label}: the worm cuts the wheel"
        );
        let nearby = wheel.nearby();
        let gaps = file.points().iter();
        let gaps = gaps.map(|&at| nearby.nearest(at).distance_to(at));
        let gap = gaps.fold(f64::INFINITY, f64::min);
        assert!((0.0..0.2).contains(&gap), "{label}: a gap of {gap} mm");
        // the same worm out of phase runs into the teeth
        let turned = file.moved(half_turn(&now(&source))).unwrap();
        assert!(shared(&turned, &wheel) > 1., "{label}: any angle fits");
    }
}

#[test]
fn strict_refuses_an_arc_approximation_of_the_involute() {
    let rebuilt = model(worm()).rebuild().unwrap();
    let Err(FusionExportError::StrictHistoryRefused { reasons, .. }) =
        write_fusion(&rebuilt, &key("part"), HistoryMode::Strict)
    else {
        panic!("an approximated flank must not pass strict export")
    };
    assert!(
        reasons
            .iter()
            .any(|t| t.outcome == Outcome::Approximated && t.reason == "flanks_as_arcs")
    );
}

#[test]
fn a_worm_without_a_core_is_refused() {
    let source = model(worm());
    for name in ["module", "diameter", "length"] {
        let why = source.with_parameter(&key(name), mm(0.)).unwrap_err();
        assert!(why.to_string().contains(name), "{why}");
    }
    for (name, value) in [("diameter", 4.5), ("module", 6.6)] {
        let edited = source.with_parameter(&key(name), mm(value)).unwrap();
        let why = edited.rebuild().unwrap_err();
        let why = why.to_string();
        let words = "a worm has to be above 0 mm long and wide, and thick enough for its threads";
        assert!(why.contains(words), "{name}: {why}");
    }
}

#[test]
fn a_wheel_is_refused_by_its_name() {
    let rebuilt = model(moved(drive(WormMember::Wheel))).rebuild().unwrap();
    let refused = write_fusion(&rebuilt, &key("part"), HistoryMode::Strict);
    let Err(FusionExportError::StrictHistoryRefused { reasons, .. }) = refused else {
        panic!("{:?}", refused.map(|own| own.editability));
    };
    let names: Vec<_> = reasons.iter().map(|own| own.reason).collect();
    assert!(names.contains(&"worm_wheel"), "{names:?}");
    assert!(!names.contains(&"unknown_kernel_shape"), "{names:?}");
}

#[test]
fn a_worm_without_a_ring_moves_past_the_origin() {
    let source = model(moved(drive(WormMember::MeshedWorm)));
    let rebuilt = source.rebuild().unwrap();
    let out = write_fusion(&rebuilt, &key("part"), HistoryMode::AllowFixed).unwrap();
    assert_eq!(out.editability, EditableHistory);
    let fresh = solid(&source.with_parameter(&key("shift"), mm(-7.)).unwrap());
    let file = Archive::read(&out.bytes).solid(&[("shift", -7.)]);
    assert_close("shift -7", &fresh, &file);
}

#[test]
fn a_refused_chamfer_on_worm_stock_allows_a_checked_fixed_solid() {
    use feruscad_files::parametric::{
        EdgeName, FirstFeature, FirstWork, PlannedBody, PlannedFeature, StepOrigin, Work,
    };
    use feruscad_kernel::FaceName;

    let sketch = PlannedSketch::new(
        vec![PlannedPoint {
            name: key("center"),
            near: v2(0., 0.),
        }],
        vec![PlannedRule::At {
            point: key("center"),
            x: mm(0.),
            y: mm(0.),
        }],
        PlannedLoop::Circle {
            center: key("center"),
            radius: mm(3.),
        },
        vec![],
    )
    .unwrap();
    let shaft = FaceName::feature("shaft");
    let body = PlannedBody {
        name: key("stock"),
        first: FirstFeature {
            name: key("shaft"),
            work: FirstWork::Pad {
                on: PlannedPlane::facing(
                    [mm(28.), mm(0.), mm(4.)],
                    PlannedDirection::Cardinal(CardinalAxis::PosY),
                ),
                sketch,
                height: mm(20.),
                origin: StepOrigin::Authored,
            },
        },
        then: vec![PlannedFeature {
            name: key("rim"),
            work: Work::Chamfer {
                edges: vec![EdgeName([shaft.end(), shaft.side(0, 1)])],
                size: mm(0.5),
            },
            origin: StepOrigin::Authored,
        }],
    };
    let source = model(SurfaceSolid::Boolean {
        base: Box::new(drive(WormMember::MeshedWorm)),
        op: Boolean::Join,
        tool: Box::new(SurfaceSolid::Stock(Box::new(Operand::Construction(
            Box::new(body),
        )))),
    });
    let now = source.rebuild().unwrap();
    let out = write_fusion(&now, &key("part"), HistoryMode::AllowFixed).unwrap();
    assert_eq!(
        out.editability,
        feruscad_exchange::FusionEditability::CheckedFixedSolid
    );
    let err = write_fusion(&now, &key("part"), HistoryMode::Strict).unwrap_err();
    let FusionExportError::StrictHistoryRefused { reasons, .. } = err else {
        panic!("{err:?}");
    };
    assert!(
        reasons
            .iter()
            .any(|reason| reason.reason == "replay_refused"
                && reason
                    .consequence
                    .as_deref()
                    .is_some_and(|why| why.contains("upright corner"))),
        "{reasons:?}"
    );
}
