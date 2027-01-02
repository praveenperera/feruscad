//! Worms with plain shapes, motions and combinations as Fusion files that keep their steps
#![cfg(feature = "fusion")]

use feruscad_exchange::{
    FusionEditability::{CheckedFixedSolid, EditableHistory},
    FusionExport, FusionExportError, Outcome, write_fusion,
};
use feruscad_files::parametric::{
    Boolean, CardinalAxis, EdgeName, FirstFeature, FirstWork, Formula, HistoryMode, Key,
    ModelParts, Operand, Parameters, ParametricModel, PlannedBody, PlannedDirection,
    PlannedFeature, PlannedLoop, PlannedPart, PlannedPlane, PlannedPoint, PlannedRule,
    PlannedShape, PlannedSketch, PlannedSolid, PlannedTransform, PlannedWorm, StepOrigin, Work,
    WormMember,
};
use feruscad_kernel::{FaceName, v2};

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

fn drive(member: WormMember) -> PlannedSolid {
    PlannedSolid::Worm {
        member,
        spec: Box::new(PlannedWorm::new(
            Formula::number(20.),
            of("module"),
            of("backlash"),
            [of("diameter"), of("length"), of("thickness")],
        )),
    }
}

/// A ring around the axis of the worm that is 4 mm shorter and gives it a bore
fn ring() -> PlannedSolid {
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
    PlannedSolid::stock(Operand::Shape(PlannedShape::Revolve {
        on: on.with_x(cardinal(CardinalAxis::PosX)),
        sketch,
        axis_origin: [mm(0.), mm(0.)],
        axis_dir: [0., 1.].map(Formula::number),
        angle: Formula::degrees(360.),
    }))
}

fn moved(base: PlannedSolid) -> PlannedSolid {
    base.moved(PlannedTransform::Compose(vec![
        PlannedTransform::RotateAxis {
            axis: CardinalAxis::PosZ,
            angle: Formula::degrees(30.),
        },
        PlannedTransform::Translate([of("shift"), mm(0.), mm(0.)]),
    ]))
}

fn worm() -> PlannedSolid {
    moved(drive(WormMember::MeshedWorm).with(Boolean::Common, ring()))
}

fn model(solid: PlannedSolid) -> ParametricModel {
    let sizes = SIZES.map(|(name, own)| (key(name), mm(own)));
    let part = PlannedPart::from_steps(key("part"), key("thread"), solid, vec![]);
    let parts = ModelParts {
        parameters: Parameters::new(sizes.to_vec()).unwrap(),
        parts: vec![part],
        ..ModelParts::default()
    };
    ParametricModel::new(key("design"), parts).unwrap()
}

fn strict(source: &ParametricModel) -> FusionExport {
    let rebuilt = source.rebuild().unwrap();
    let out = write_fusion(&rebuilt, &key("part"), HistoryMode::Strict).unwrap();
    assert_eq!(out.editability, EditableHistory);
    out
}

/// Every size drives the file or is named as one that the part does not use
fn assert_driven(source: &ParametricModel, unused: &[&str]) {
    let out = strict(source);
    for (name, _) in SIZES {
        let mut found = out.transfers.iter();
        let own = found.find(|own| own.item == name && own.property == "parameter");
        let reason = own.expect("the file tells of each parameter").reason;
        let wanted = if unused.contains(&name) {
            "not_used_by_part"
        } else {
            "driving_parameter"
        };
        assert_eq!(reason, wanted, "{name}");
    }
    for reason in ["start_level_of_sweep", "source_limits"] {
        let mut noted = out.transfers.iter();
        assert!(noted.any(|own| own.reason == reason), "{reason}");
    }
}

#[test]
fn a_worm_cut_by_a_revolved_ring_keeps_its_steps() {
    assert_driven(&model(worm()), &[]);
    if let Some(dir) = std::env::var_os("FUSION_SAMPLES") {
        let dir = std::path::Path::new(&dir);
        std::fs::write(dir.join("worm.f3d"), strict(&model(worm())).bytes).unwrap();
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
fn a_worm_keeps_its_steps_without_stock_or_motion() {
    let worm = || drive(WormMember::MeshedWorm);
    assert_driven(&model(worm()), &["shift"]);
    assert_driven(&model(moved(worm())), &[]);
    let upright = drive(WormMember::Worm);
    assert_driven(&model(upright), &["shift", "thickness"]);
}

/// Strict refuses the part with these words, and the other mode writes a fixed solid that says the same
fn assert_fixed(source: &ParametricModel, words: &str) {
    let rebuilt = source.rebuild().unwrap();
    let refused = write_fusion(&rebuilt, &key("part"), HistoryMode::Strict);
    let Err(FusionExportError::StrictHistoryRefused { reasons, .. }) = refused else {
        panic!("{:?}", refused.map(|own| own.editability));
    };
    let out = write_fusion(&rebuilt, &key("part"), HistoryMode::AllowFixed).unwrap();
    assert_eq!(out.editability, CheckedFixedSolid);
    for transfers in [&reasons, &out.transfers] {
        assert!(
            transfers.iter().any(|own| {
                let why = own.consequence.as_deref().unwrap_or_default();
                own.reason == "replay_refused"
                    && own.outcome == Outcome::Unsupported
                    && why.contains(words)
            }),
            "{transfers:?}"
        );
    }
}

#[test]
fn a_worm_with_two_threads_is_fixed() {
    let sizes = [of("diameter"), of("length"), of("thickness")];
    let mut spec = PlannedWorm::new(Formula::number(20.), of("module"), of("backlash"), sizes);
    spec.starts = Formula::number(2.).into();
    let source = model(PlannedSolid::Worm {
        member: WormMember::MeshedWorm,
        spec: Box::new(spec),
    });
    assert_fixed(&source, "more than one thread");
}

fn disc(radius: f64) -> PlannedSketch {
    let center = || key("center");
    PlannedSketch::new(
        vec![PlannedPoint {
            name: center(),
            near: v2(0., 0.),
        }],
        vec![PlannedRule::At {
            point: center(),
            x: mm(0.),
            y: mm(0.),
        }],
        PlannedLoop::Circle {
            center: center(),
            radius: mm(radius),
        },
        vec![],
    )
    .unwrap()
}

/// A worm joined to a shaft that one more step finishes
fn with_shaft(name: &str, work: Work) -> ParametricModel {
    let body = PlannedBody {
        name: key("stock"),
        first: FirstFeature {
            name: key("shaft"),
            work: FirstWork::Pad {
                on: beside(),
                sketch: disc(3.),
                height: mm(20.),
                origin: StepOrigin::Authored,
            },
        },
        then: vec![PlannedFeature {
            name: key(name),
            work,
            origin: StepOrigin::Authored,
        }],
    };
    let stock = PlannedSolid::stock(Operand::Construction(Box::new(body)));
    model(drive(WormMember::MeshedWorm).with(Boolean::Join, stock))
}

/// A plane through the axis of the wheel that the shaft starts on
fn beside() -> PlannedPlane {
    PlannedPlane::facing(
        [mm(28.), mm(0.), mm(4.)],
        PlannedDirection::Cardinal(CardinalAxis::PosY),
    )
}

#[test]
fn a_worm_joined_to_a_shaft_with_a_collar_keeps_its_steps() {
    let collar = Operand::Prism {
        on: beside(),
        sketch: disc(5.),
        height: mm(18.),
    };
    let work = Work::Boolean {
        op: Boolean::Join,
        tool: collar,
    };
    assert_driven(&with_shaft("collar", work), &["shift"]);
}

#[test]
fn a_worm_joined_to_a_shaft_with_a_chamfered_rim_is_fixed() {
    let shaft = FaceName::feature("shaft");
    let work = Work::Chamfer {
        edges: vec![EdgeName([shaft.end(), shaft.side(0, 1)])],
        size: mm(0.5),
    };
    let source = with_shaft("rim", work);
    assert_fixed(
        &source,
        "rim: finish needs a unique upright corner of the base",
    );
}
