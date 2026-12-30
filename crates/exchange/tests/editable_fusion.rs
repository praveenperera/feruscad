//! Author, edit and reopen a plate without an installed CAD application
#![cfg(feature = "fusion")]

use feruscad_exchange::{
    Exchange,
    FusionEditability::{CheckedFixedSolid, CheckedIntermediateSolid, EditableHistory},
    FusionExport, FusionExportError, Inputs, Limits, Origin, Outcome, Policy, Selection, Target,
    write_fusion, write_fusion_fixed,
};
use feruscad_files::parametric::{
    Boolean, Check, Depth, EdgeName, FirstFeature, FirstWork, Formula, HistoryMode, Key, Limit,
    ModelParts, Operand, Parameters, ParametricModel, PlannedFeature, PlannedLoop, PlannedPart,
    PlannedPlane, PlannedPoint, PlannedRequirement, PlannedRule, PlannedSketch, Purpose, Status,
    StepOrigin, Support, Work,
};
use feruscad_kernel::{
    BoxPosition, FaceName, ORIGIN, Placement, PlaneName, Solid, Surface, Tolerance, block, v2, v3,
};
use std::f64::consts::PI;

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn of(name: &str) -> Formula {
    Formula::of(&key(name))
}

fn face(feature: &str) -> FaceName {
    FaceName::feature(feature)
}

fn point(name: &str, x: f64, y: f64) -> PlannedPoint {
    PlannedPoint {
        name: key(name),
        near: v2(x, y),
    }
}

/// The same length in a form that the writer refuses, as nothing in the design keeps the width that it
/// divides by away from 0
fn over_width(length: Formula) -> Formula {
    length * of("width") / of("width")
}

/// The base of [`stock`] in a form that the writer refuses
fn refused_base(depth: Formula) -> PlannedSketch {
    rectangle(over_width(of("width")), depth, 0., 0.)
}

/// A boss that is 8 mm deep in a form that the writer refuses
fn refused_boss(width: f64, x: f64) -> PlannedSketch {
    rectangle(over_width(Formula::mm(width)), Formula::mm(8.), x, 10.)
}

/// A rectangle from a given corner of the sketch, with its corners `a` to `d`
fn rectangle(width: Formula, depth: Formula, x: f64, y: f64) -> PlannedSketch {
    let level = |a, b| PlannedRule::Horizontal {
        a: key(a),
        b: key(b),
    };
    let upright = |a, b| PlannedRule::Vertical {
        a: key(a),
        b: key(b),
    };
    let long = |a, b, length| PlannedRule::Distance {
        a: key(a),
        b: key(b),
        length,
    };
    let corners = [
        ("a", 0.0, 0.0),
        ("b", 9.0, 0.0),
        ("c", 9.0, 9.0),
        ("d", 0.0, 9.0),
    ];
    PlannedSketch::new(
        corners
            .map(|(name, dx, dy)| point(name, x + dx, y + dy))
            .to_vec(),
        vec![
            PlannedRule::At {
                point: key("a"),
                x: Formula::mm(x),
                y: Formula::mm(y),
            },
            level("a", "b"),
            upright("b", "c"),
            level("d", "c"),
            upright("a", "d"),
            long("a", "b", width),
            long("a", "d", depth),
        ],
        PlannedLoop::Polygon(["a", "b", "c", "d"].map(key).to_vec()),
        Vec::new(),
    )
    .unwrap()
}

fn circle(x: Formula, y: Formula, radius: Formula) -> PlannedSketch {
    PlannedSketch::new(
        vec![point("m", 0.0, 0.0)],
        vec![PlannedRule::At {
            point: key("m"),
            x,
            y,
        }],
        PlannedLoop::Circle {
            center: key("m"),
            radius,
        },
        Vec::new(),
    )
    .unwrap()
}

fn pad(name: &str, sketch: PlannedSketch, height: Formula) -> FirstFeature {
    FirstFeature {
        name: key(name),
        work: FirstWork::Pad {
            on: PlannedPlane::canonical(PlaneName::Xy),
            sketch,
            height,
            origin: StepOrigin::Authored,
        },
    }
}

fn later(name: &str, work: Work) -> PlannedFeature {
    PlannedFeature {
        name: key(name),
        work,
        origin: StepOrigin::Authored,
    }
}

fn stock() -> FirstFeature {
    pad(
        "stock",
        rectangle(of("width"), of("depth"), 0., 0.),
        of("thick"),
    )
}

fn model(first: FirstFeature, then: Vec<PlannedFeature>) -> ParametricModel {
    with_parameters(first, then, vec![])
}

fn with_parameters(
    first: FirstFeature,
    then: Vec<PlannedFeature>,
    extra: Vec<(Key, Formula)>,
) -> ParametricModel {
    let mut parameters = vec![
        (key("width"), Formula::mm(60.)),
        (key("half"), of("width") / 2.),
        (key("depth"), Formula::mm(40.)),
        (key("thick"), Formula::mm(10.)),
        (key("fillet"), Formula::mm(3.)),
        (key("pitch"), Formula::mm(14.)),
    ];
    parameters.extend(extra);
    ParametricModel::new(
        key("design"),
        ModelParts {
            parameters: Parameters::new(parameters).unwrap(),
            parts: vec![PlannedPart::single(key("plate"), first, then)],
            requirements: vec![PlannedRequirement {
                name: key("clearance"),
                purpose: Purpose::Functional,
                reason: "corner clearance".into(),
                check: Check::Formula {
                    left: of("fillet"),
                    limit: Limit::AtMost,
                    right: Formula::mm(3.5),
                },
            }],
            ..Default::default()
        },
    )
    .unwrap()
}

fn pocket(name: &str, sketch: PlannedSketch, depth: Depth) -> PlannedFeature {
    later(
        name,
        Work::Pocket {
            on: Support::Face(face("stock").end()),
            sketch,
            depth,
        },
    )
}

fn corner() -> Vec<EdgeName> {
    vec![EdgeName([
        face("stock").side(1, 4),
        face("stock").side(2, 4),
    ])]
}

fn through() -> PlannedFeature {
    pocket(
        "bore",
        circle(of("half"), of("depth") / 2., Formula::mm(5.)),
        Depth::Through,
    )
}

fn plate() -> ParametricModel {
    model(
        stock(),
        vec![
            later(
                "rounded",
                Work::Round {
                    edges: corner(),
                    radius: of("fillet"),
                },
            ),
            through(),
            pocket(
                "blind",
                circle(Formula::mm(12.), Formula::mm(20.), Formula::mm(2.)),
                Depth::Blind(Formula::mm(4.)),
            ),
        ],
    )
}

fn save(label: &str, export: &FusionExport) {
    if let Some(dir) = std::env::var_os("FUSION_SAMPLES") {
        std::fs::write(
            std::path::Path::new(&dir).join(format!("{label}.f3d")),
            &export.bytes,
        )
        .unwrap();
    }
}
fn body(out: &FusionExport) -> Solid {
    let session = Exchange::open(Inputs::new("part.f3d", &out.bytes), Limits::default()).unwrap();
    let plan = session
        .plan(
            session.select(Selection::Whole).unwrap(),
            Target::Step,
            Policy::default(),
        )
        .unwrap();
    let mut step = vec![];
    plan.execute(&mut step, |_| {}).unwrap();
    let decoded = feruscad_files::read_step(&step, Tolerance::new(0.001, 3.).unwrap()).unwrap();
    assert_eq!(decoded.bodies.len(), 1);
    decoded.bodies[0].solid().unwrap().clone()
}

fn check_plate(label: &str, model: &ParametricModel, w: f64, t: f64, r: f64) {
    let built = model.rebuild().unwrap();
    assert_eq!(
        matches!(
            built.model().status(&key("clearance")),
            Ok(Status::Failed { .. })
        ),
        r > 3.5
    );
    let out = write_fusion(&built, &key("plate"), HistoryMode::Strict).unwrap();
    save(label, &out);
    assert_eq!(out.editability, EditableHistory);
    assert!(out.native_validation.contains("0 native Fusion runs"));
    assert!(out.transfers.iter().any(|tr| tr.item == "clearance"
        && tr.outcome == Outcome::Invalidated
        && (tr.reason == "source_requirement_failed") == (r > 3.5)));
    for formula in ["width / 2", "depth / 2"] {
        let bytes: Vec<_> = formula.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(out.bytes.windows(bytes.len()).any(|w| w == bytes));
    }
    let got = body(&out);
    let wanted = (w * 40. - PI * 25. - r * r * (1. - PI / 4.)) * t - PI * 4. * 4.;
    assert!((got.volume() - wanted).abs() < 1., "{}", got.volume());
    assert!((got.bounds().size() - v3(w, 40., t)).len() < 1e-6);
    let topology = got.topology().unwrap();
    for (x, rad, height) in [(w / 2., 5., t), (12., 2., 4.)] {
        assert!(topology.faces().iter().any(|face| {
            matches!(face.surface(), Surface::Cylinder { axis, radius, hollow: true }
                if (axis.through.x - x).abs() < 1e-6
                    && (axis.through.y - 20.).abs() < 1e-6
                    && (radius - rad).abs() < 1e-6
                    && (face.bounds().size().z - height).abs() < 1e-6)
        }));
    }
    assert!(topology.faces().iter().any(|face| {
        matches!(face.surface(), Surface::Cylinder { radius, hollow: false, .. }
            if (radius - r).abs() < 1e-6)
    }));
    assert!(got.contains(v3(12., 20., t - 4.1)));
    assert!(!got.contains(v3(12., 20., t - 3.9)));
}

#[test]
fn edit_rebuild_and_reopen() {
    let initial = plate();
    check_plate("initial", &initial, 60., 10., 3.);
    let wide = initial
        .with_parameter(&key("width"), Formula::mm(72.))
        .unwrap();
    check_plate("wide", &wide, 72., 10., 3.);
    let thick = wide
        .with_parameter(&key("thick"), Formula::mm(14.))
        .unwrap();
    check_plate("thick", &thick, 72., 14., 3.);
    let rebuilt = thick.rebuild().unwrap();
    let changed = rebuilt
        .model()
        .with_parameter(&key("fillet"), Formula::mm(4.))
        .unwrap();
    assert!(matches!(
        changed.status(&key("clearance")),
        Ok(Status::Invalidated { .. })
    ));
    check_plate("radius", &changed, 72., 14., 4.);
}

#[test]
fn placed_fixed_body() {
    let solid = block(v3(60., 40., 10.), BoxPosition::Corner(ORIGIN)).unwrap();
    let shift = v3(3., -6., 0.);
    let out = write_fusion_fixed("Block", &solid, Placement::shift(shift).unwrap()).unwrap();
    save("placed", &out);
    let got = body(&out);
    assert_eq!(out.editability, CheckedFixedSolid);
    assert!((got.bounds().low - shift).len() < 1e-8);
    assert!((got.volume() - 24000.).abs() < 1e-7);
}

#[test]
fn chamfer_and_blind_rectangular_pocket() {
    let cut = pocket(
        "slot",
        rectangle(Formula::mm(8.), Formula::mm(6.), 10., 9.),
        Depth::Blind(Formula::mm(4.)),
    );
    let bevel = later(
        "bevel",
        Work::Chamfer {
            edges: corner(),
            size: Formula::mm(2.),
        },
    );
    let built = model(stock(), vec![cut, bevel]).rebuild().unwrap();
    let out = write_fusion(&built, &key("plate"), HistoryMode::Strict).unwrap();
    save("chamfer", &out);
    let got = body(&out);
    assert_eq!(out.editability, EditableHistory);
    assert!((got.volume() - 23788.).abs() < 1e-5);
    assert!(!got.contains(v3(14., 11., 7.)));
    assert!(got.contains(v3(14., 11., 5.)));
}

#[test]
fn store_unsupported_step_and_replay_only_on_a_unique_face() {
    let base = pad("stock", refused_base(of("depth")), of("thick"));
    let built = model(base, vec![through()]).rebuild().unwrap();
    let refused = write_fusion(&built, &key("plate"), HistoryMode::Strict);
    let Err(FusionExportError::StrictHistoryRefused { reasons, .. }) = refused else {
        panic!("expected refusal")
    };
    assert!(
        reasons
            .iter()
            .any(|r| r.item == "stock" && r.outcome == Outcome::Unsupported)
    );
    let out = write_fusion(&built, &key("plate"), HistoryMode::AllowFixed).unwrap();
    save("replay", &out);
    assert_eq!(out.editability, CheckedIntermediateSolid);
    for (name, outcome) in [
        ("width", Outcome::Translated),
        ("half", Outcome::Translated),
        ("depth", Outcome::Translated),
        ("thick", Outcome::Invalidated),
        ("pitch", Outcome::Unsupported),
    ] {
        assert!(
            out.transfers
                .iter()
                .any(|t| t.item == name && t.property == "parameter" && t.outcome == outcome)
        );
    }
    assert!(
        out.transfers
            .iter()
            .any(|t| t.origin == Origin::Inferred && t.property == "support")
    );
    assert!(
        out.transfers
            .iter()
            .any(|t| t.outcome == Outcome::Invalidated && t.property == "dependency")
    );
    assert!(!body(&out).contains(v3(30., 20., 5.)));
}

#[test]
fn no_editable_suffix_keeps_the_final_exact_body() {
    let raised = later(
        "raised",
        Work::Pad {
            on: Support::Face(face("stock").end()),
            sketch: refused_boss(10., 10.),
            height: of("thick") / 2.,
        },
    );
    let built = model(stock(), vec![raised]).rebuild().unwrap();
    let Err(FusionExportError::StrictHistoryRefused { reasons, .. }) =
        write_fusion(&built, &key("plate"), HistoryMode::Strict)
    else {
        panic!("expected refusal")
    };
    assert!(reasons.iter().any(|r| r.item == "raised"));
    let out = write_fusion(&built, &key("plate"), HistoryMode::AllowFixed).unwrap();
    save("fallback", &out);
    assert_eq!(out.editability, CheckedFixedSolid);
    assert!(
        out.transfers
            .iter()
            .any(|t| t.item == "width" && t.outcome == Outcome::Invalidated)
    );
    assert!((body(&out).volume() - 24400.).abs() < 1e-7);
}

fn separate_holes(count: i32) -> Vec<PlannedFeature> {
    let mut steps = Vec::new();
    for i in 0..count {
        steps.push(pocket(
            &format!("hole{i}"),
            circle(
                Formula::mm(3. + 5. * f64::from(i % 10)),
                Formula::mm(3. + 4. * f64::from(i / 10)),
                Formula::mm(0.8 + 0.002 * f64::from(i)),
            ),
            Depth::Through,
        ));
    }
    steps
}

#[test]
fn unsupported_pad_after_eighty_holes_skips_replay() {
    let mut steps = separate_holes(80);
    steps.push(later(
        "raised",
        Work::Pad {
            on: Support::Face(face("stock").end()),
            sketch: refused_boss(6., 52.),
            height: of("thick") / 2.,
        },
    ));
    let built = model(stock(), steps).rebuild().unwrap();
    let start = std::time::Instant::now();
    let out = write_fusion(&built, &key("plate"), HistoryMode::AllowFixed).unwrap();
    let elapsed = start.elapsed();
    eprintln!("80 holes and raised pad export took {elapsed:?}");
    assert_eq!(out.editability, CheckedFixedSolid);
    let got = body(&out);
    assert!(got.contains(v3(55., 14., 12.)));
    assert!(!got.contains(v3(48., 31., 5.)));
}

#[test]
fn thin_walls_around_round_holes_keep_history() {
    for (side, height, diameter) in [
        (10., 10., 6.),
        (10., 10., 8.),
        (10., 10., 9.),
        (10., 10., 9.6),
        (10., 10., 9.9),
        (4., 4., 3.8),
        (60., 10., 58.),
        (60., 10., 59.6),
    ] {
        let center = side / 2.;
        let base = pad(
            "stock",
            rectangle(Formula::mm(side), Formula::mm(side), 0., 0.),
            Formula::mm(height),
        );
        let hole = pocket(
            "hole",
            circle(
                Formula::mm(center),
                Formula::mm(center),
                Formula::mm(diameter / 2.),
            ),
            Depth::Through,
        );
        let built = model(base, vec![hole]).rebuild().unwrap();
        let out = write_fusion(&built, &key("plate"), HistoryMode::Strict).unwrap();
        assert_eq!(out.editability, EditableHistory);
        if diameter == 9.6 {
            save("thin", &out);
        } else if diameter == 6. {
            save("small", &out);
        }
        let got = body(&out);
        let topology = got.topology().unwrap();
        assert!(topology.faces().iter().any(|f| {
            matches!(f.surface(), Surface::Cylinder { axis, radius, hollow: true }
                if (axis.through.x - center).abs() < 1e-8
                    && (axis.through.y - center).abs() < 1e-8
                    && (radius * 2. - diameter).abs() < 1e-8
                    && (f.bounds().size().z - height).abs() < 1e-8)
        }));
    }
}

#[test]
fn decreasing_spacing_keeps_separate_cuts() {
    for (mut x, pitch, increment) in [
        (Formula::mm(45.), 14., Formula::mm(-14.)),
        (of("x"), 14., Formula::mm(-14.)),
        (of("x"), -14., of("pitch")),
        (of("x"), 14., -of("pitch")),
    ] {
        let mut steps = vec![];
        for name in ["first", "second", "third"] {
            steps.push(pocket(
                name,
                circle(x.clone(), Formula::mm(20.), Formula::mm(2.)),
                Depth::Through,
            ));
            x = x + increment.clone();
        }
        let built = with_parameters(stock(), steps, vec![(key("x"), Formula::mm(45.))])
            .with_parameter(&key("pitch"), Formula::mm(pitch))
            .unwrap()
            .rebuild()
            .unwrap();
        let out = write_fusion(&built, &key("plate"), HistoryMode::Strict).unwrap();
        assert_eq!(out.editability, EditableHistory);
        let got = body(&out);
        if pitch < 0. {
            save("row", &out);
        }
        for x in [45., 31., 17.] {
            assert!(!got.contains(v3(x, 20., 5.)));
            assert!(got.contains(v3(x + 2.01, 20., 5.)));
        }
    }
}

#[test]
fn unused_parameters_do_not_enter_the_file() {
    let built = with_parameters(
        stock(),
        vec![],
        vec![
            (key("draft"), Formula::degrees(3.)),
            (key("SpeedOfLight"), Formula::mm(1.)),
            (key("area"), of("width") * of("depth")),
            (key("largest"), of("width").max(of("depth"))),
        ],
    )
    .rebuild()
    .unwrap();
    let out = write_fusion(&built, &key("plate"), HistoryMode::Strict).unwrap();
    assert_eq!(out.editability, EditableHistory);
    for name in ["draft", "area", "largest", "half", "SpeedOfLight"] {
        assert!(
            out.transfers
                .iter()
                .any(|tr| tr.item == name && tr.reason == "not_used_by_part")
        );
        let bytes: Vec<_> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(!out.bytes.windows(bytes.len()).any(|w| w == bytes));
    }
}

#[test]
fn under_constrained_sketch_reports_freedom() {
    let sketch = PlannedSketch::new(
        vec![point("m", 10., 10.)],
        vec![],
        PlannedLoop::Circle {
            center: key("m"),
            radius: Formula::mm(3.),
        },
        vec![],
    )
    .unwrap();
    let built = model(stock(), vec![pocket("loose", sketch, Depth::Through)])
        .rebuild()
        .unwrap();
    let Err(FusionExportError::StrictHistoryRefused { reasons, .. }) =
        write_fusion(&built, &key("plate"), HistoryMode::Strict)
    else {
        panic!("expected refusal")
    };
    assert!(reasons.iter().any(|tr| tr.item == "loose"
        && tr.reason == "under_constrained_sketch"
        && tr.consequence.as_deref() == Some("2 degrees of freedom")));
}

#[test]
fn placed_bodies_keep_their_separation() {
    let a = block(v3(10., 12., 8.), BoxPosition::Corner(ORIGIN)).unwrap();
    let b = a
        .moved(Placement::shift(v3(20., 0., 0.)).unwrap().map())
        .unwrap();
    let out = write_fusion_fixed("pair", &a.union(&b).unwrap(), Placement::STILL).unwrap();
    assert_eq!(out.editability, CheckedFixedSolid);
    let session = Exchange::open(Inputs::new("pair.f3d", &out.bytes), Limits::default()).unwrap();
    assert_eq!(session.inspect().items.len(), 2);
}

#[test]
fn slanted_profile_retains_driving_coordinates() {
    let points = [
        ("a", 0., 0.),
        ("b", 60., 0.),
        ("c", 45., 40.),
        ("d", 0., 40.),
    ];
    let sketch = PlannedSketch::new(
        points.map(|(n, x, y)| point(n, x, y)).to_vec(),
        points
            .map(|(n, x, y)| PlannedRule::Coordinates {
                point: key(n),
                x: if n == "c" {
                    of("width") - Formula::mm(15.)
                } else {
                    Formula::mm(x)
                },
                y: Formula::mm(y),
            })
            .to_vec(),
        PlannedLoop::Polygon(["a", "b", "c", "d"].map(key).to_vec()),
        vec![],
    )
    .unwrap();
    let built = model(pad("stock", sketch, of("thick")), vec![])
        .rebuild()
        .unwrap();
    let out = write_fusion(&built, &key("plate"), HistoryMode::Strict).unwrap();
    assert_eq!(out.editability, EditableHistory);
    assert!((body(&out).volume() - 21000.).abs() < 1e-5);
    save("slanted", &out);
}

#[test]
fn replay_does_not_reattach_the_stored_width() {
    let stock = pad("stock", refused_base(of("depth")), of("thick"));
    let rounded = later(
        "rounded",
        Work::Round {
            edges: corner(),
            radius: of("fillet"),
        },
    );
    let built = model(stock, vec![through(), rounded]).rebuild().unwrap();
    let out = write_fusion(&built, &key("plate"), HistoryMode::AllowFixed).unwrap();
    assert_eq!(out.editability, CheckedIntermediateSolid);
    assert!(out.transfers.iter().any(|t| t.item == "width"
        && t.property == "dependency"
        && t.consequence.as_deref() == Some("No longer drives stock")));
    assert!(
        out.transfers
            .iter()
            .any(|t| t.item == "rounded" && t.outcome == Outcome::Translated)
    );
    let got = body(&out);
    assert!(!got.contains(v3(59.9, 39.9, 5.)));
    assert!(!got.contains(v3(30., 20., 5.)));
}

#[test]
fn blind_cut_at_full_depth_must_not_become_a_through_hole() {
    let cut = pocket(
        "drill",
        circle(of("half"), of("depth") / 2., Formula::mm(2.)),
        Depth::Blind(Formula::mm(10.)),
    );
    let design = model(stock(), vec![cut]);
    let built = design.rebuild().unwrap();
    let refusal = write_fusion(&built, &key("plate"), HistoryMode::Strict);
    let Err(FusionExportError::StrictHistoryRefused { reasons, .. }) = refusal else {
        panic!("expected refusal")
    };
    assert!(reasons.iter().any(|r| r.item == "drill"));
    let out = write_fusion(&built, &key("plate"), HistoryMode::AllowFixed).unwrap();
    assert_eq!(out.editability, CheckedFixedSolid);
    assert!(!body(&out).contains(v3(30., 20., 0.1)));
    let edited = design
        .with_parameter(&key("thick"), Formula::mm(14.))
        .unwrap()
        .rebuild()
        .unwrap();
    let out = write_fusion(&edited, &key("plate"), HistoryMode::Strict).unwrap();
    assert_eq!(out.editability, EditableHistory);
    assert!(body(&out).contains(v3(30., 20., 3.9)));
}

#[test]
fn bottom_cap_reflects_y_and_keeps_the_depth() {
    let cut = later(
        "underside",
        Work::Pocket {
            on: Support::Face(face("stock").start()),
            sketch: circle(of("half"), -of("depth") / 2., Formula::mm(2.)),
            depth: Depth::Blind(Formula::mm(4.)),
        },
    );
    let built = model(stock(), vec![cut]).rebuild().unwrap();
    let out = write_fusion(&built, &key("plate"), HistoryMode::Strict).unwrap();
    let got = body(&out);
    assert!(got.contains(v3(30., 20., 4.1)));
    assert!(!got.contains(v3(30., 20., 3.9)));
    let unknown = write_fusion(&built, &key("absent"), HistoryMode::AllowFixed);
    assert!(matches!(unknown, Err(FusionExportError::UnknownPart(k)) if k == key("absent")));
}

#[test]
fn independent_plane_preserves_the_direction_of_a_blind_cut() {
    let cut = later(
        "slot",
        Work::Pocket {
            on: Support::Plane(PlannedPlane::canonical(PlaneName::Xy)),
            sketch: rectangle(Formula::mm(8.), Formula::mm(6.), 10., 8.),
            depth: Depth::AlongNormal(of("fillet")),
        },
    );
    let built = model(stock(), vec![cut]).rebuild().unwrap();
    let out = write_fusion(&built, &key("plate"), HistoryMode::Strict).unwrap();
    assert_eq!(out.editability, EditableHistory);
    let got = body(&out);
    assert!(!got.contains(v3(14., 11., 2.9)));
    assert!(got.contains(v3(14., 11., 3.1)));
    assert!((got.volume() - (24000. - 8. * 6. * 3.)).abs() < 1e-7);
}

#[test]
fn equal_spacing_at_one_value_does_not_create_a_pattern() {
    let row = [Formula::mm(10.), of("half"), Formula::mm(50.)];
    let steps = row
        .into_iter()
        .enumerate()
        .map(|(i, x)| {
            pocket(
                &format!("cut{i}"),
                circle(x, Formula::mm(20.), Formula::mm(2.)),
                Depth::Through,
            )
        })
        .collect();
    let design = model(stock(), steps);
    for width in [60., 72.] {
        let built = design
            .with_parameter(&key("width"), Formula::mm(width))
            .unwrap()
            .rebuild()
            .unwrap();
        let out = write_fusion(&built, &key("plate"), HistoryMode::Strict).unwrap();
        let got = body(&out);
        for x in [10., width / 2., 50.] {
            assert!(!got.contains(v3(x, 20., 5.)));
        }
        assert_eq!(
            out.transfers
                .iter()
                .filter(|t| t.property == "timeline" && t.consequence.as_deref() == Some("Hole"))
                .count(),
            3
        );
        assert!((got.volume() - (width * 40. - 12. * PI) * 10.).abs() < 1.);
    }
}

fn eighty_holes() -> Vec<PlannedFeature> {
    (0..80)
        .map(|i| {
            pocket(
                &format!("hole{i}"),
                circle(
                    Formula::mm(3. + 5. * f64::from(i % 10)),
                    Formula::mm(3. + 4. * f64::from(i / 10)),
                    Formula::mm(0.8),
                ),
                Depth::Through,
            )
        })
        .collect()
}

#[test]
fn open_slot_after_eighty_holes_skips_replay() {
    let mut steps = eighty_holes();
    steps.push(pocket(
        "open",
        rectangle(Formula::mm(4.), Formula::mm(6.), 57., 20.),
        Depth::Blind(Formula::mm(4.)),
    ));
    let built = model(stock(), steps).rebuild().unwrap();
    let start = std::time::Instant::now();
    let out = write_fusion(&built, &key("plate"), HistoryMode::AllowFixed).unwrap();
    eprintln!("80 holes and open slot export took {:?}", start.elapsed());
    assert_eq!(out.editability, CheckedFixedSolid);
    assert!(out.transfers.iter().any(|t| {
        t.item == "open"
            && t.consequence
                .as_deref()
                .is_some_and(|why| why.contains("cut outside the base outline"))
    }));
    let got = body(&out);
    assert!(!got.contains(v3(59., 23., 8.)));
    assert!(got.contains(v3(59., 23., 5.)));
    assert!(!got.contains(v3(48., 31., 5.)));
}

#[test]
fn reserved_parameter_names_drive_history_under_another_name() {
    for name in "PI E Gravity SpeedOfLight
        if and or not true false max min abs sin cos tan asin acos atan atan2
        sinh cosh tanh asinh acosh atanh sqrt pow floor ceil round ln log log10
        exp sign random mod truncate trunc isolate unitless ul
        rad deg grad rpm acre circular_mil farad coulomb S mho dol A J erg
        calorie Btu V ccs cis cfm cmh gpm lph N dyne lbforce ounceforce tonforce
        Hz lx H mm cm m hm micron in ft yd mi nauticalMile mil cd EV lm Wb
        maxwell T gamma gauss oersted g kg slug lbmass ouncemass tonmass pcs
        W hp Pa psi psf ksi bar atm inH2O ftH2O mH2O mmHg inHg ohm sr mps fps
        mph knots mmpm mpm inpm ftpm mole K C F R s min hr poise l gal qt pt cup fl_oz
        dm km um nm inch rev gon mg lb lbm oz ton tonne ms sec day mL kN lbf
        kPa MPa GPa kJ kW kHz degC degF degR
        e Sin MIL"
        .split_ascii_whitespace()
    {
        let hole = pocket(
            "bore",
            circle(of(name) * 2., Formula::mm(20.), Formula::mm(2.)),
            Depth::Through,
        );
        let built = with_parameters(stock(), vec![hole], vec![(key(name), Formula::mm(10.))])
            .rebuild()
            .unwrap();
        let out = write_fusion(&built, &key("plate"), HistoryMode::Strict)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(out.editability, EditableHistory, "{name}");
        let renamed = out
            .transfers
            .iter()
            .find(|t| t.reason == "renamed_reserved_parameter")
            .unwrap_or_else(|| panic!("{name} kept its name"));
        assert_eq!(renamed.item, name);
        let note = renamed.consequence.as_deref().unwrap();
        assert!(note.contains(&format!("{name}_value")), "{note}");
        let got = body(&out);
        assert!(!got.contains(v3(20., 20., 5.)), "{name}");
        assert!(got.contains(v3(23., 20., 5.)), "{name}");
    }
}

#[test]
fn case_collision_identifies_both_names() {
    let hole = pocket(
        "bore",
        circle(of("X"), of("x"), Formula::mm(2.)),
        Depth::Through,
    );
    let built = with_parameters(
        stock(),
        vec![hole],
        vec![(key("X"), Formula::mm(30.)), (key("x"), Formula::mm(20.))],
    )
    .rebuild()
    .unwrap();
    let Err(FusionExportError::StrictHistoryRefused { reasons, .. }) =
        write_fusion(&built, &key("plate"), HistoryMode::Strict)
    else {
        panic!("expected conflicting names")
    };
    assert!(reasons.iter().any(|t| {
        t.reason == "case_insensitive_parameter_conflict"
            && t.consequence.as_deref().is_some_and(|s| {
                s.contains("case-insensitive") && s.contains("\"X\"") && s.contains("\"x\"")
            })
    }));
}

/// The same model with one more requirement, that a formula is below or above another one
fn requiring(
    model: &ParametricModel,
    left: Formula,
    limit: Limit,
    right: Formula,
) -> ParametricModel {
    let own = PlannedRequirement {
        name: key(&format!("own_{}", model.requirements().count())),
        purpose: Purpose::Functional,
        reason: "the shape needs it".into(),
        check: Check::Formula { left, limit, right },
    };
    let others = model.requirements().map(|(own, _)| own.clone());
    ParametricModel::new(
        key("design"),
        ModelParts {
            parameters: model.parameters().clone(),
            parts: model.parts().to_vec(),
            requirements: others.chain([own]).collect(),
            ..Default::default()
        },
    )
    .unwrap()
}

/// A plate around the origin with a hole at a distance `a - b` from its middle
fn with_offset_bore(offset: f64) -> ParametricModel {
    let base = pad(
        "stock",
        rectangle(of("width"), of("depth"), -30., -20.),
        of("thick"),
    );
    let hole = pocket(
        "bore",
        circle(of("offset"), Formula::mm(5.), Formula::mm(2.)),
        Depth::Through,
    );
    let sizes = vec![
        (key("a"), Formula::mm(20. + offset)),
        (key("b"), Formula::mm(20.)),
        (key("offset"), of("a") - of("b")),
    ];
    with_parameters(base, vec![hole], sizes)
}

#[test]
fn a_distance_without_a_bound_works_on_both_sides_of_zero() {
    let mut equations = Vec::new();
    for offset in [5., 0., -5.] {
        let built = with_offset_bore(offset).rebuild().unwrap();
        let out = write_fusion(&built, &key("plate"), HistoryMode::Strict).unwrap();
        assert_eq!(out.editability, EditableHistory);
        assert!(!body(&out).contains(v3(offset, 5., 5.)));
        assert!(body(&out).contains(v3(offset + 3., 5., 5.)));
        // nothing is assumed about the side, and the equations are the same on both sides
        assert!(
            !out.transfers
                .iter()
                .any(|t| t.reason == "signed_distance_side")
        );
        let own = out.transfers.iter().filter(|t| t.property == "equation");
        let own = own.map(|t| (t.item.clone(), t.consequence.clone()));
        equations.push(own.collect::<Vec<_>>());
    }
    assert_eq!(equations[0], equations[1]);
    assert_eq!(equations[0], equations[2]);
}

#[test]
fn bounds_of_the_design_prove_the_side_of_a_distance() {
    for (offset, limit, side) in [
        (5., Limit::Greater, "positive"),
        (-5., Limit::Less, "negative"),
    ] {
        let model = with_offset_bore(offset);
        let model = requiring(&model, of("a"), limit, of("b"));
        let built = model.rebuild().unwrap();
        let out = write_fusion(&built, &key("plate"), HistoryMode::Strict).unwrap();
        let mut sides = out
            .transfers
            .iter()
            .filter(|t| t.reason == "signed_distance_side");
        let assumption = sides.next().unwrap();
        assert_eq!(assumption.origin, Origin::Inferred);
        assert_eq!(assumption.item, "bore_m_x");
        assert!(
            assumption
                .consequence
                .as_deref()
                .is_some_and(|s| s.contains(side) && s.contains("zero"))
        );
        assert!(sides.next().is_none());
        assert!(!body(&out).contains(v3(offset, 5., 5.)));
    }
}

#[test]
fn trimmed_cylindrical_wall_is_checked() {
    let bore = pocket(
        "bore",
        circle(Formula::mm(48.), Formula::mm(3.), Formula::mm(0.8)),
        Depth::Through,
    );
    let slot = pocket(
        "slot",
        rectangle(Formula::mm(8.), Formula::mm(6.), 47.5, 1.5),
        Depth::Blind(Formula::mm(4.)),
    );
    let built = model(stock(), vec![bore, slot]).rebuild().unwrap();
    let out = write_fusion(&built, &key("plate"), HistoryMode::AllowFixed).unwrap();
    assert_eq!(out.editability, CheckedFixedSolid);
    save("trimmed", &out);
    let got = body(&out);
    assert!(!got.contains(v3(48., 3., 1.)));
    assert!(!got.contains(v3(47.4, 3., 9.)));
    assert!(got.contains(v3(54., 4., 5.)));
    assert!(!got.contains(v3(54., 4., 8.)));
}

#[test]
fn through_hole_at_origin() {
    let centered = pad(
        "stock",
        rectangle(of("width"), of("depth"), -30., -20.),
        of("thick"),
    );
    let bore = pocket(
        "bore",
        circle(Formula::mm(0.), Formula::mm(0.), Formula::mm(5.)),
        Depth::Through,
    );
    let built = model(centered, vec![bore]).rebuild().unwrap();
    let out = write_fusion(&built, &key("plate"), HistoryMode::Strict).unwrap();
    assert_eq!(out.editability, EditableHistory);
    save("origin", &out);
    assert!(!body(&out).contains(v3(0., 0., 1.)));
}

#[test]
fn oblique_triangle_uses_a_minor_angle() {
    let points = [("a", 10., 10.), ("b", 30., 10.), ("c", 20., 25.)];
    let rules = vec![
        PlannedRule::At {
            point: key("a"),
            x: Formula::mm(10.),
            y: Formula::mm(10.),
        },
        PlannedRule::Horizontal {
            a: key("a"),
            b: key("b"),
        },
        PlannedRule::Distance {
            a: key("a"),
            b: key("b"),
            length: Formula::mm(20.),
        },
        PlannedRule::Distance {
            a: key("a"),
            b: key("c"),
            length: Formula::mm(18.),
        },
        PlannedRule::Angle {
            a: key("a"),
            b: key("b"),
            c: key("a"),
            d: key("c"),
            angle: Formula::degrees(50.),
        },
    ];
    let tri = PlannedSketch::new(
        points.iter().map(|&(n, x, y)| point(n, x, y)).collect(),
        rules,
        PlannedLoop::Polygon(points.iter().map(|p| key(p.0)).collect()),
        vec![],
    )
    .unwrap();
    let built = model(
        stock(),
        vec![pocket("tri", tri, Depth::Blind(Formula::mm(4.)))],
    )
    .rebuild()
    .unwrap();
    let out = write_fusion(&built, &key("plate"), HistoryMode::Strict).unwrap();
    assert_eq!(out.editability, EditableHistory);
    save("angle", &out);
    assert!(!body(&out).contains(v3(15., 12., 8.)));
}

#[test]
fn overlapping_slots_after_eighty_holes_skip_replay() {
    let mut steps = eighty_holes();
    for (name, x, y, depth) in [("one", 10., 33., 4.), ("two", 14., 34., 6.)] {
        steps.push(pocket(
            name,
            rectangle(Formula::mm(8.), Formula::mm(5.), x, y),
            Depth::Blind(Formula::mm(depth)),
        ));
    }
    let built = model(stock(), steps).rebuild().unwrap();
    for mode in [HistoryMode::Strict, HistoryMode::AllowFixed] {
        let start = std::time::Instant::now();
        let result = write_fusion(&built, &key("plate"), mode);
        eprintln!(
            "80 holes and overlapping slots {mode:?} export took {:?}",
            start.elapsed()
        );
        let reasons = match (mode, result) {
            (HistoryMode::Strict, Err(FusionExportError::StrictHistoryRefused { reasons, .. })) => {
                reasons
            }
            (HistoryMode::AllowFixed, Ok(out)) => {
                assert_eq!(out.editability, CheckedFixedSolid);
                let got = body(&out);
                assert!(got.contains(v3(12., 36., 5.)));
                assert!(!got.contains(v3(16., 36., 5.)));
                assert!(got.contains(v3(16., 36., 3.)));
                out.transfers
            }
            _ => panic!("unexpected result for {mode:?}"),
        };
        assert!(reasons.iter().any(|t| {
            t.item == "two"
                && t.consequence
                    .as_deref()
                    .is_some_and(|msg| msg.contains("overlapping cuts"))
        }));
        assert!(!reasons.iter().any(|t| t.reason == "replay_refused"));
    }
}

#[test]
fn replay_preserves_the_later_refusal() {
    let trim = pocket(
        "trim",
        rectangle(Formula::mm(20.), Formula::mm(60.), 50., -10.),
        Depth::Through,
    );
    let bore = pocket("bore", refused_boss(6., 20.), Depth::Through);
    let built = model(stock(), vec![trim, bore]).rebuild().unwrap();
    let out = write_fusion(&built, &key("plate"), HistoryMode::AllowFixed).unwrap();
    assert_eq!(out.editability, CheckedFixedSolid);
    assert!(out.transfers.iter().any(|t| {
        t.item == "trim"
            && t.consequence
                .as_deref()
                .is_some_and(|msg| msg.contains("cut outside"))
    }));
    assert!(
        out.transfers
            .iter()
            .any(|t| t.item == "bore" && t.reason == "replay_refused")
    );
}

#[test]
fn internal_dimensions_skip_user_names() {
    for name in ["d13", "d14", "d15", "d16", "D13", "D14", "D15", "D16"] {
        let bore = pocket(
            "bore",
            circle(of(name) * 2., Formula::mm(20.), Formula::mm(3.)),
            Depth::Through,
        );
        let blind = pocket(
            "p",
            circle(Formula::mm(40.), Formula::mm(20.), Formula::mm(3.)),
            Depth::Blind(of("thick") / 3.),
        );
        let built = with_parameters(
            stock(),
            vec![bore, blind],
            vec![(key(name), Formula::mm(10.))],
        )
        .rebuild()
        .unwrap();
        let out = write_fusion(&built, &key("plate"), HistoryMode::Strict).unwrap();
        assert_eq!(out.editability, EditableHistory);
        assert!(
            out.transfers
                .iter()
                .any(|t| t.item == name && t.outcome == Outcome::Translated)
        );
    }
}

#[test]
fn nested_cuts_keep_editable_history() {
    let round_cut = |name: &str, x: f64, y: f64, r: f64, depth: Depth| {
        pocket(
            name,
            circle(Formula::mm(x), Formula::mm(y), Formula::mm(r)),
            depth,
        )
    };
    let rect_cut = |name: &str, w: f64, h: f64, x: f64, y: f64, depth: Depth| {
        pocket(name, rectangle(Formula::mm(w), Formula::mm(h), x, y), depth)
    };
    let underside = |name: &str, x: f64, y: f64, r: f64, d: f64| {
        later(
            name,
            Work::Pocket {
                on: Support::Face(face("stock").start()),
                sketch: circle(Formula::mm(x), Formula::mm(-y), Formula::mm(r)),
                depth: Depth::Blind(Formula::mm(d)),
            },
        )
    };
    let cases: Vec<(&str, Vec<PlannedFeature>)> = vec![
        (
            "counterbore hole first",
            vec![
                round_cut("h", 30., 20., 3., Depth::Through),
                round_cut("c", 30., 20., 6., Depth::Blind(Formula::mm(4.))),
            ],
        ),
        (
            "counterbore recess first",
            vec![
                round_cut("c", 30., 20., 6., Depth::Blind(Formula::mm(4.))),
                round_cut("h", 30., 20., 3., Depth::Through),
            ],
        ),
        (
            "counterbore underside",
            vec![
                round_cut("h", 30., 20., 3., Depth::Through),
                underside("c", 30., 20., 6., 4.),
            ],
        ),
        (
            "hole inside pocket",
            vec![
                rect_cut("s", 8., 6., 10., 10., Depth::Blind(Formula::mm(4.))),
                round_cut("h", 14., 13., 2., Depth::Through),
            ],
        ),
        (
            "stepped pocket",
            vec![
                rect_cut("s", 20., 16., 10., 10., Depth::Blind(Formula::mm(3.))),
                rect_cut("t", 8., 6., 14., 14., Depth::Blind(Formula::mm(6.))),
            ],
        ),
        (
            "four holes in pocket floor",
            vec![
                rect_cut("s", 40., 30., 10., 5., Depth::Blind(Formula::mm(4.))),
                round_cut("a", 15., 10., 2., Depth::Through),
                round_cut("b", 45., 10., 2., Depth::Through),
                round_cut("c", 15., 30., 2., Depth::Through),
                round_cut("d", 45., 30., 2., Depth::Through),
            ],
        ),
    ];
    for (label, steps) in cases {
        let built = model(stock(), steps).rebuild().unwrap();
        let out = write_fusion(&built, &key("plate"), HistoryMode::Strict)
            .unwrap_or_else(|e| panic!("{label}: {e}"));
        assert_eq!(out.editability, EditableHistory, "{label}");
        let got = body(&out);
        let expected = built
            .part(&key("plate"))
            .unwrap()
            .single_body()
            .unwrap()
            .solid
            .volume();
        assert!((got.volume() - expected).abs() < 1.5, "{label}");
    }
}

#[test]
fn angles_are_unsigned_only_within_their_bounds() {
    let at = |p: &str, x: f64, y: f64| PlannedRule::At {
        point: key(p),
        x: Formula::mm(x),
        y: Formula::mm(y),
    };
    let polar = PlannedSketch::new(
        vec![
            point("o", 30., 20.),
            point("x", 40., 20.),
            point("m", 42., 21.),
        ],
        vec![
            at("o", 30., 20.),
            at("x", 40., 20.),
            PlannedRule::Distance {
                a: key("o"),
                b: key("m"),
                length: Formula::mm(12.),
            },
            PlannedRule::Angle {
                a: key("o"),
                b: key("x"),
                c: key("o"),
                d: key("m"),
                angle: of("theta"),
            },
        ],
        PlannedLoop::Circle {
            center: key("m"),
            radius: Formula::mm(3.),
        },
        vec![],
    )
    .unwrap();
    let written = |model: ParametricModel| {
        let built = model.rebuild().unwrap();
        let out = write_fusion(&built, &key("plate"), HistoryMode::Strict).unwrap();
        assert_eq!(out.editability, EditableHistory);
        let own = out.transfers.into_iter();
        let own = own.filter(|t| t.reason == "signed_angle_side" && t.origin == Origin::Inferred);
        own.map(|t| t.consequence.unwrap()).collect::<Vec<_>>()
    };
    let model = |deg: f64| {
        with_parameters(
            stock(),
            vec![pocket("bore", polar.clone(), Depth::Through)],
            vec![(key("theta"), Formula::degrees(deg))],
        )
    };
    for deg in [20., 0., -20.] {
        assert!(written(model(deg)).is_empty(), "{deg}");
    }
    for (deg, [low, high], words) in [
        (20., [0., 180.], "0 and 180"),
        (-20., [-180., 0.], "-180 and 0"),
    ] {
        let above = requiring(
            &model(deg),
            of("theta"),
            Limit::Greater,
            Formula::degrees(low),
        );
        // one end alone is no proof
        assert!(written(above.clone()).is_empty(), "{deg}");
        let within = requiring(&above, of("theta"), Limit::Less, Formula::degrees(high));
        let assumed = written(within);
        assert!(assumed.iter().any(|own| own.contains(words)), "{assumed:?}");
    }
}

#[test]
fn coincident_circle_centers_keep_editable_history() {
    let ring = PlannedSketch::new(
        vec![point("m", 0., 0.), point("n", 0.5, 0.)],
        vec![
            PlannedRule::At {
                point: key("m"),
                x: Formula::mm(20.),
                y: Formula::mm(20.),
            },
            PlannedRule::At {
                point: key("n"),
                x: Formula::mm(20.),
                y: Formula::mm(20.),
            },
        ],
        PlannedLoop::Circle {
            center: key("m"),
            radius: Formula::mm(15.),
        },
        vec![PlannedLoop::Circle {
            center: key("n"),
            radius: Formula::mm(6.),
        }],
    )
    .unwrap();
    let built = model(pad("stock", ring, Formula::mm(10.)), vec![])
        .rebuild()
        .unwrap();
    let out = write_fusion(&built, &key("plate"), HistoryMode::Strict).unwrap();
    assert_eq!(out.editability, EditableHistory);
    let got = body(&out);
    let expected = PI * (15. * 15. - 6. * 6.) * 10.;
    assert!((got.volume() - expected).abs() < 1.5);
}

#[test]
fn user_d_names_do_not_clash_with_library_parameters_in_later_features() {
    let edge = |a: usize, b: usize| EdgeName([face("stock").side(a, 4), face("stock").side(b, 4)]);
    for name in ["d1", "d7", "d8", "d9", "d10", "d12"] {
        for role in 0..4 {
            let pick = |slot: usize, fallback: f64| {
                if slot == role {
                    of(name)
                } else {
                    Formula::mm(fallback)
                }
            };
            let steps = vec![
                later(
                    "r",
                    Work::Round {
                        edges: vec![edge(0, 1)],
                        radius: pick(0, 3.),
                    },
                ),
                later(
                    "c",
                    Work::Chamfer {
                        edges: vec![edge(2, 3)],
                        size: pick(1, 3.),
                    },
                ),
                pocket(
                    "h",
                    circle(Formula::mm(20.), Formula::mm(20.), pick(2, 3.)),
                    Depth::Through,
                ),
                pocket(
                    "p",
                    circle(Formula::mm(40.), Formula::mm(20.), Formula::mm(3.)),
                    Depth::Blind(pick(3, 3.)),
                ),
            ];
            let built = with_parameters(stock(), steps, vec![(key(name), Formula::mm(3.))])
                .rebuild()
                .unwrap();
            let out = write_fusion(&built, &key("plate"), HistoryMode::Strict)
                .unwrap_or_else(|e| panic!("{name} role {role}: {e}"));
            assert_eq!(out.editability, EditableHistory);
        }
    }
}

#[test]
fn replay_recovers_after_base_name_clash_and_avoids_duplicate_non_block_noise() {
    // base pad uses `thick`, later bore uses `THICK`: storing the base block lets `ok` and `bore` replay
    let steps = vec![
        pocket(
            "ok",
            circle(Formula::mm(10.), Formula::mm(10.), Formula::mm(2.)),
            Depth::Through,
        ),
        pocket(
            "bore",
            circle(of("THICK") * 2., Formula::mm(20.), Formula::mm(3.)),
            Depth::Through,
        ),
    ];
    let built = with_parameters(stock(), steps, vec![(key("THICK"), Formula::mm(10.))])
        .rebuild()
        .unwrap();
    let out = write_fusion(&built, &key("plate"), HistoryMode::AllowFixed).unwrap();
    assert_eq!(out.editability, CheckedIntermediateSolid);
    assert!(!body(&out).contains(v3(20., 20., 5.)));

    // open slot breaks block geometry once; 60 following holes must not generate 60 refusals
    let mut noisy = vec![pocket(
        "open",
        rectangle(Formula::mm(8.), Formula::mm(6.), 55., 32.),
        Depth::Blind(Formula::mm(4.)),
    )];
    noisy.extend(eighty_holes().into_iter().take(60));
    let built = model(stock(), noisy).rebuild().unwrap();
    let out = write_fusion(&built, &key("plate"), HistoryMode::AllowFixed).unwrap();
    assert_eq!(out.editability, CheckedFixedSolid);
    let replay_refusals: Vec<_> = out
        .transfers
        .iter()
        .filter(|t| t.reason == "replay_refused")
        .collect();
    assert_eq!(replay_refusals.len(), 1);
    assert_eq!(replay_refusals[0].item, "open");
}

#[test]
fn capped_free_tool_leaves_the_driven_floor_after_stock_edits() {
    let tool = Operand::Prism {
        on: PlannedPlane::xy_offset(Formula::mm(2.)),
        sketch: rectangle(of("width") - Formula::mm(4.), Formula::mm(36.), 2., 2.),
        height: of("thick"),
    };
    let cut = later(
        "room",
        Work::Boolean {
            op: Boolean::Cut,
            tool,
        },
    );
    let source = model(stock(), vec![cut]);
    let mut design = ParametricModel::new(
        key("box"),
        ModelParts {
            parts: source.parts().to_vec(),
            parameters: source.parameters().clone(),
            requirements: vec![PlannedRequirement {
                name: key("minimum"),
                purpose: Purpose::Functional,
                reason: "leave room above the floor".into(),
                check: Check::Formula {
                    left: of("thick"),
                    limit: Limit::GreaterOrEqual,
                    right: Formula::mm(6.),
                },
            }],
            ..Default::default()
        },
    )
    .unwrap();
    for height in [10., 14., 10.] {
        design = design
            .with_parameter(&key("thick"), Formula::mm(height))
            .unwrap();
        let rebuilt = design.rebuild().unwrap();
        let out = write_fusion(&rebuilt, &key("plate"), HistoryMode::Strict).unwrap();
        assert_eq!(out.editability, EditableHistory);
        let solid = body(&out);
        assert!((solid.volume() - (2400. * height - 56. * 36. * (height - 2.))).abs() < 1e-5);
        assert!(solid.contains(v3(15., 10., 1.99)));
        assert!(!solid.contains(v3(15., 10., 2.01)));
    }
}

#[test]
fn zero_offset_face_pocket_keeps_editable_history() {
    for offset in [Formula::mm(0.0), of("width") - of("width")] {
        let hole = later(
            "bore",
            Work::Pocket {
                on: Support::face_with_offset(face("stock").end(), offset),
                sketch: circle(Formula::mm(30.0), Formula::mm(20.0), Formula::mm(3.0)),
                depth: Depth::Through,
            },
        );
        let built = model(stock(), vec![hole]).rebuild().unwrap();
        let out = write_fusion(&built, &key("plate"), HistoryMode::Strict).unwrap();
        assert_eq!(out.editability, EditableHistory);
    }

    let raised = later(
        "bore",
        Work::Pocket {
            on: Support::face_with_offset(face("stock").end(), Formula::mm(2.0)),
            sketch: circle(Formula::mm(30.0), Formula::mm(20.0), Formula::mm(3.0)),
            depth: Depth::Through,
        },
    );
    let built = model(stock(), vec![raised]).rebuild().unwrap();
    let out = write_fusion(&built, &key("plate"), HistoryMode::Strict).unwrap();
    assert_eq!(out.editability, EditableHistory);
    let left = (2400. - PI * 9.) * 10.;
    assert!((body(&out).volume() - left).abs() < 1.);
}

#[test]
fn downward_pads_start_below_the_ground() {
    let first = pad(
        "stock",
        rectangle(of("width"), of("depth"), 0., 0.),
        -of("thick"),
    );
    let built = model(first, vec![]).rebuild().unwrap();
    let plate = key("plate");
    assert_eq!(
        built.parts()[0].single_body().unwrap().solid.bounds().low.z,
        -10.
    );
    let out = write_fusion(&built, &plate, HistoryMode::Strict).unwrap();
    assert_eq!(out.editability, EditableHistory);
    let bounds = body(&out).bounds();
    assert!((bounds.low - v3(0., 0., -10.)).len() < 1e-6);
    assert!((bounds.high - v3(60., 40., 0.)).len() < 1e-6);
    #[cfg(feature = "inventor")]
    assert!(
        matches!(feruscad_exchange::export_inventor(&built,&plate,HistoryMode::Strict),
        Err(feruscad_exchange::InventorExportError::StrictHistoryRefused { reasons,.. }) if reasons.iter().any(|r| r.outcome==Outcome::Unsupported))
    );
    #[cfg(feature = "solidworks")]
    assert!(
        matches!(feruscad_exchange::write_solidworks(&built,&plate,HistoryMode::Strict),
        Err(feruscad_exchange::SolidworksExportError::StrictHistoryRefused { reasons,.. }) if reasons.iter().any(|r| r.outcome==Outcome::Unsupported))
    );
}

#[test]
fn corners_of_every_angle_are_rounded_and_cut_off() {
    let outlines = [
        // corners of 29, 53 and 98 degrees
        ("triangle", vec![[0., 0.], [60., 0.], [15., 20.]]),
        ("slanted", vec![[0., 0.], [40., 0.], [60., 30.], [20., 30.]]),
        (
            "hexagon",
            vec![
                [15., 0.],
                [45., 0.],
                [60., 26.],
                [45., 52.],
                [15., 52.],
                [0., 26.],
            ],
        ),
        // the bend of an L goes in
        (
            "bracket",
            vec![
                [0., 0.],
                [40., 0.],
                [40., 15.],
                [15., 15.],
                [15., 40.],
                [0., 40.],
            ],
        ),
    ];
    for (name, corners) in outlines {
        let names: Vec<_> = (0..corners.len())
            .map(|at| key(&format!("p{at}")))
            .collect();
        let points = names.iter().zip(&corners);
        let sketch = PlannedSketch::new(
            points
                .clone()
                .map(|(name, &[x, y])| point(name.as_str(), x, y))
                .collect(),
            points
                .map(|(name, &[x, y])| PlannedRule::At {
                    point: name.clone(),
                    x: Formula::mm(x),
                    y: Formula::mm(y),
                })
                .collect(),
            PlannedLoop::Polygon(names),
            Vec::new(),
        )
        .unwrap();
        let count = corners.len();
        let edges: Vec<_> = (0..count)
            .map(|at| {
                let walls = [at, (at + 1) % count].map(|at| face("stock").side(at, count));
                EdgeName(walls)
            })
            .collect();
        for is_round in [true, false] {
            let model = model(
                pad("stock", sketch.clone(), of("thick")),
                vec![later(
                    "finish",
                    if is_round {
                        Work::Round {
                            edges: edges.clone(),
                            radius: of("fillet"),
                        }
                    } else {
                        Work::Chamfer {
                            edges: edges.clone(),
                            size: of("fillet"),
                        }
                    },
                )],
            );
            for edited in [3., 1.5] {
                let model = model
                    .with_parameter(&key("fillet"), Formula::mm(edited))
                    .unwrap();
                let built = model.rebuild().unwrap();
                let out = write_fusion(&built, &key("plate"), HistoryMode::Strict).unwrap();
                save(&format!("{name}-{is_round}-{edited}"), &out);
                assert_eq!(out.editability, EditableHistory, "{name}");
                let topology = body(&out);
                let faces = topology.topology().unwrap().faces().len();
                assert_eq!(faces, 2 + 2 * count, "{name}");
            }
        }
    }
}
