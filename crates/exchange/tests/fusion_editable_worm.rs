//! Fusion leaves the thread section behind when the worm axis moves during a module edit.
#![cfg(feature = "fusion")]

use feruscad_exchange::{
    FusionEditability::CheckedFixedSolid, FusionExportError, Outcome, Transfer, write_fusion,
};
use feruscad_files::parametric::{
    Boolean, CardinalAxis, Formula, HistoryMode, Key, ModelParts, Operand, Parameters,
    ParametricModel, PlannedDirection, PlannedLoop, PlannedPart, PlannedPlane, PlannedPoint,
    PlannedRule, PlannedShape, PlannedSketch, PlannedTransform, SurfaceSolid, WormMember,
};
use feruscad_kernel::v2;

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

fn assert_stale_section(transfers: &[Transfer]) {
    assert!(
        transfers.iter().any(|item| {
            item.reason == "worm_section_not_recomputed"
                && item.outcome == Outcome::Unsupported
                && item
                    .consequence
                    .as_deref()
                    .is_some_and(|why| why.contains("module") && why.contains("thread section"))
        }),
        "{transfers:?}"
    );
}

fn assert_fixed_only(source: &ParametricModel) -> Vec<u8> {
    let rebuilt = source.rebuild().unwrap();
    let err = write_fusion(&rebuilt, &key("part"), HistoryMode::Strict).unwrap_err();
    let FusionExportError::StrictHistoryRefused { reasons, .. } = err else {
        panic!("{err:?}");
    };
    assert_stale_section(&reasons);

    let out = write_fusion(&rebuilt, &key("part"), HistoryMode::AllowFixed).unwrap();
    assert_eq!(out.editability, CheckedFixedSolid);
    assert_stale_section(&out.transfers);
    out.bytes
}

#[test]
fn a_worm_cut_by_a_revolved_ring_is_fixed() {
    let bytes = assert_fixed_only(&model(worm()));
    if let Some(dir) = std::env::var_os("FUSION_SAMPLES") {
        std::fs::write(std::path::Path::new(&dir).join("worm_fixed.f3d"), bytes).unwrap();
    }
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
fn a_worm_is_fixed_even_without_stock_or_motion() {
    assert_fixed_only(&model(drive(WormMember::MeshedWorm)));
    assert_fixed_only(&model(moved(drive(WormMember::MeshedWorm))));
}

#[test]
fn a_worm_joined_to_a_chamfered_pad_is_fixed() {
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
    assert_fixed_only(&source);
}
