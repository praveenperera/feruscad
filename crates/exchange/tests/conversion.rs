//! End-to-end checks against physical dimensions and the serialized formats

#[path = "shared/step.rs"]
mod step;

use feruscad_exchange::{
    Exchange, Inputs, Limits, Outcome, Policy, Progress, Refusal, Selection, Session, Target,
};
use feruscad_files::{
    DxfOptions, FileUnit, SvgLook, SvgScale, read_dxf, read_glb, read_step, read_stl, read_svg,
};
use feruscad_kernel::{Bounds, Chain, Color, CurveKind, Tolerance, v3};
use serde_json::{Value, json};

fn open(bytes: &[u8]) -> Session {
    Exchange::open(Inputs::new("source", bytes), Limits::default()).unwrap()
}

fn convert(session: &Session, selection: Selection, target: Target) -> (Vec<u8>, Value) {
    let selected = session.select(selection).unwrap();
    let plan = session.plan(selected, target, Policy::default()).unwrap();
    let mut bytes = Vec::new();
    let mut events = Vec::new();
    let done = plan
        .execute(&mut bytes, |event| events.push(event))
        .unwrap();
    assert_eq!(events, [Progress::Encoding, Progress::Readback]);
    let report = serde_json::to_value(done.report()).unwrap();
    assert_eq!(report["schema"], "feruscad.exchange");
    assert_eq!(report["version"], 1);
    assert_eq!(report["status"], "written");
    assert_eq!(
        report["checks"],
        json!({"output_readback":"passed","design_requirements":"not_run"})
    );
    assert_eq!(report["artifact"]["bytes"], bytes.len());
    (bytes, report)
}

fn glb_json(bytes: &[u8]) -> Value {
    let size = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&bytes[20..20 + size]).unwrap()
}

#[test]
fn motor_keeps_placed_bounds_and_volume_in_both_meshes() {
    let file = step::MOTOR.as_bytes();
    let session = open(file);
    assert_eq!(session.inspect().definitions.known, 2);
    assert_eq!(session.inspect().occurrences.known, 2);
    let source = read_step(file, Tolerance::STANDARD).unwrap();
    let volume: f64 = source
        .bodies
        .iter()
        .map(|b| b.solid().unwrap().volume())
        .sum();
    assert!((volume - 72260.).abs() < 150.);
    for target in [Target::Glb, Target::StlBinary] {
        let (bytes, report) = convert(&session, Selection::Whole, target);
        assert_eq!(report["selection"]["definitions"], 2);
        assert_eq!(report["selection"]["occurrences"], 2);
        assert_eq!(bytes, convert(&open(file), Selection::Whole, target).0);
        let (bounds, total) = if matches!(target, Target::Glb) {
            let scene = read_glb(&bytes, FileUnit::Meter).unwrap();
            assert_eq!(scene.parts.len(), 2);
            let parts = scene.parts.iter().map(|p| p.mesh.mesh());
            let bounds = parts
                .clone()
                .map(|m| m.bounds().unwrap())
                .reduce(Bounds::join)
                .unwrap();
            (bounds, parts.map(|m| m.volume()).sum::<f64>())
        } else {
            let mesh = read_stl(&bytes, FileUnit::Millimeter).unwrap();
            assert_eq!(bytes.len(), 84 + 50 * mesh.triangles().len());
            (mesh.bounds().unwrap(), mesh.volume())
        };
        assert!((total - volume).abs() < 0.05, "{total} vs {volume}");
        assert!((bounds.low - v3(-21.15, -21.15, 0.)).len() < 0.001);
        assert!((bounds.high - v3(27.15, 21.15, 60.)).len() < 0.001);
    }
}

#[test]
fn repeated_mesh_has_one_definition_and_individually_selectable_instances() {
    let session = open(step::boxes(3).as_bytes());
    assert_eq!(session.inspect().definitions.known, 1);
    assert_eq!(session.inspect().occurrences.known, 3);
    let (bytes, _) = convert(&session, Selection::Whole, Target::Glb);
    let file = glb_json(&bytes);
    assert_eq!(file["meshes"].as_array().unwrap().len(), 1);
    assert_eq!(
        file["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|n| n["mesh"] == 0)
            .count(),
        3
    );
    let scene = read_glb(&bytes, FileUnit::Meter).unwrap();
    assert_eq!(scene.parts.len(), 3);
    for (i, part) in scene.parts.iter().enumerate() {
        assert!(part.name.contains("block"), "{}", part.name);
        assert_eq!(
            part.color,
            Some(Color {
                red: 255,
                green: 0,
                blue: 0
            })
        );
        assert!((part.mesh.mesh().bounds().unwrap().low.x - i as f64 * 10.).abs() < 1e-5);
    }
    let (bytes, report) = convert(
        &session,
        Selection::Subset(vec!["body-1.2".into()]),
        Target::StlBinary,
    );
    assert_eq!(
        report["selection"]["excluded"],
        json!(["body-1.1", "body-1.3"])
    );
    let mesh = read_stl(&bytes, FileUnit::Millimeter).unwrap();
    assert_eq!(mesh.bounds().unwrap().low.x, 10.);
    assert_eq!(mesh.volume(), 6.);
}

#[test]
fn inch_coordinates_are_scaled_to_meters_and_reoriented() {
    let mm = "(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))";
    let inch = "(CONVERSION_BASED_UNIT('INCH',#90002)LENGTH_UNIT()NAMED_UNIT(#90001))";
    let extra = format!(
        "DATA;\n#90001=DIMENSIONAL_EXPONENTS(1.,0.,0.,0.,0.,0.,0.);\n#90002=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#90003);\n#90003={mm};"
    );
    let input = step::boxes(1)
        .replace(mm, inch)
        .replacen("DATA;", &extra, 1);
    let session = open(input.as_bytes());
    assert_eq!(session.inspect().millimeters_per_unit, Some(25.4));
    let (bytes, report) = convert(&session, Selection::Whole, Target::Glb);
    let scene = read_glb(&bytes, FileUnit::Meter).unwrap();
    assert!((scene.parts[0].mesh.mesh().bounds().unwrap().size().x - 25.4).abs() < 1e-5);
    let glb = glb_json(&bytes);
    let position = glb["meshes"][0]["primitives"][0]["attributes"]["POSITION"]
        .as_u64()
        .unwrap() as usize;
    let max = &glb["accessors"][position]["max"];
    assert!((max[0].as_f64().unwrap() - 0.0254).abs() < 1e-7);
    assert!((max[1].as_f64().unwrap() - 0.0762).abs() < 1e-7);
    assert_eq!(report["target"]["up"], "y");
    for code in ["target_requires_triangles", "mm_to_m", "z_up_to_y_up"] {
        assert!(
            report["transfers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["reason"] == code)
        );
    }
}

#[test]
fn unavailable_selections_and_foreign_sessions_never_reach_the_writer() {
    let damaged = open(step::incomplete().as_bytes());
    assert!(matches!(
        damaged.select(Selection::Whole),
        Err(Refusal::IncompleteAssembly {
            missing_occurrences: 1,
            ..
        })
    ));
    let mixed = Selection::Subset(vec!["body-2".into(), "body-1".into()]);
    assert!(matches!(
        damaged.select(mixed),
        Err(Refusal::UnavailableItem { .. })
    ));
    let other = open(step::boxes(1).as_bytes());
    let select = || other.select(Selection::Whole).unwrap();
    assert!(matches!(
        damaged.plan(select(), Target::Glb, Policy::Standard),
        Err(Refusal::WrongSession)
    ));
    assert!(matches!(
        other.plan(select(), Target::Dxf, Policy::Standard),
        Err(Refusal::ProjectionRequired)
    ));
    let tiny = Limits {
        output_bytes: 5,
        ..Limits::default()
    };
    let limited = Exchange::open(Inputs::new("small", step::boxes(1).as_bytes()), tiny).unwrap();
    let plan = limited
        .plan(
            limited.select(Selection::Whole).unwrap(),
            Target::StlBinary,
            Policy::Standard,
        )
        .unwrap();
    let mut old = vec![42];
    assert!(plan.execute(&mut old, |_| {}).is_err());
    assert_eq!(old, [42]);
}

#[test]
fn open_and_closed_curves_keep_layers_and_physical_dimensions() {
    let dxf = "0 SECTION 2 HEADER 9 $INSUNITS 70 4 0 ENDSEC 0 SECTION 2 ENTITIES
        0 CIRCLE 8 plate 10 0 20 0 40 10
        0 CIRCLE 8 plate 10 0 20 0 40 2
        0 ELLIPSE 8 oval 10 30 20 0 11 4 21 0 40 0.5 41 0 42 6.283185307179586
        0 LINE 8 marks 10 0 20 15 11 10 21 15
        0 ARC 8 marks 10 10 20 20 40 5 50 270 51 360
        0 TEXT 8 marks 1 abc 0 ENDSEC 0 EOF"
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let source = open(dxf.as_bytes());
    assert!(
        source
            .inspect()
            .transfers
            .iter()
            .any(|t| t.item == "TEXT" && t.outcome == Outcome::Unsupported)
    );
    assert!(
        source
            .inspect()
            .transfers
            .iter()
            .any(|t| t.reason == "endpoints_joined")
    );
    for look in [SvgLook::Cut, SvgLook::Picture] {
        let (svg, report) = convert(&source, Selection::Whole, Target::Svg(look));
        assert!(
            report["transfers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["item"] == "TEXT")
        );
        let shapes = read_svg(&svg, SvgScale::FromFile).unwrap().shapes;
        assert_eq!(shapes.iter().flat_map(|s| &s.chains).count(), 4);
        let (bytes, _) = convert(&open(&svg), Selection::Whole, Target::Dxf);
        let back = read_dxf(&bytes, &DxfOptions::default()).unwrap();
        assert_eq!(back.outlines.len(), 4);
        let marks = back.outlines.iter().find(|o| o.layer == "marks").unwrap();
        assert!(matches!(marks.chain, Chain::Open(_)));
        let kinds: Vec<_> = marks.chain.curves().iter().map(|c| c.kind()).collect();
        assert_eq!(kinds, [CurveKind::Line, CurveKind::Circle]);
        let oval = back.outlines.iter().find(|o| o.layer == "oval").unwrap();
        assert!(matches!(oval.chain, Chain::Closed(_)));
        assert!(
            oval.chain
                .curves()
                .iter()
                .all(|c| c.kind() == CurveKind::Ellipse)
        );
        let plate = read_dxf(
            &bytes,
            &DxfOptions {
                layer: Some("plate".into()),
                unit: None,
            },
        )
        .unwrap()
        .drawing()
        .unwrap();
        assert_eq!(plate.profiles()[0].loops().len(), 2);
        assert!((plate.profiles()[0].area() - 96. * std::f64::consts::PI).abs() < 1e-5);
    }
}

#[test]
fn open_marks_do_not_erase_a_hole_on_the_same_layer() {
    let svg = br#"<svg width="40mm" height="40mm" viewBox="0 0 40 40">
      <g id="etch"><circle cx="20" cy="20" r="15"/><circle cx="20" cy="20" r="3"/>
      <line x1="10" y1="12" x2="20" y2="12"/></g>
      <g id="part--holes"><circle cx="20" cy="20" r="1"/></g></svg>"#;
    let (dxf, _) = convert(&open(svg), Selection::Whole, Target::Dxf);
    let (picture, _) = convert(&open(&dxf), Selection::Whole, Target::Svg(SvgLook::Picture));
    let back = read_svg(&picture, SvgScale::FromFile).unwrap();
    let etched: Vec<_> = back
        .shapes
        .iter()
        .filter(|s| s.layer.as_deref() == Some("etch"))
        .collect();
    assert_eq!(etched.len(), 2);
    assert_eq!(etched[0].drawing().unwrap().profiles()[0].loops().len(), 2);
    assert!(matches!(etched[1].chains.as_slice(), [Chain::Open(_)]));
    assert_eq!(back.shapes[2].layer.as_deref(), Some("part--holes"));
}

#[test]
fn cancellation_at_readback_keeps_the_previous_bytes() {
    use feruscad_exchange::ExchangeError;
    use feruscad_kernel::{Budget, Limit};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let stop = Arc::new(AtomicBool::new(false));
    let limits = Limits {
        budget: Budget {
            stop: Some(stop.clone()),
            ..Budget::default()
        },
        ..Limits::default()
    };
    let session = Exchange::open(Inputs::new("boxes", step::boxes(1).as_bytes()), limits).unwrap();
    let plan = session
        .plan(
            session.select(Selection::Whole).unwrap(),
            Target::Glb,
            Policy::Standard,
        )
        .unwrap();
    let mut output = vec![1, 2, 3];
    let error = plan
        .execute(&mut output, |stage| {
            stop.store(stage == Progress::Readback, Ordering::Relaxed)
        })
        .unwrap_err();
    assert!(matches!(error, ExchangeError::Budget(Limit::Stopped)));
    assert_eq!(output, [1, 2, 3]);
}
