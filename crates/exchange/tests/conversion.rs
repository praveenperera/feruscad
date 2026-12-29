//! End-to-end checks against physical dimensions and the serialized formats

#[path = "shared/step.rs"]
mod step;

use feruscad_exchange::{
    Exchange, Inputs, Limits, Outcome, Policy, Progress, Refusal, Selection, Session, Target,
};
use feruscad_files::{
    DxfOptions, FileUnit, SvgLook, SvgScale, read_dxf, read_dxf_entities, read_glb, read_step,
    read_stl, read_svg,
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
                ..DxfOptions::default()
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

fn svg_layer(layer: &str, elements: &str) -> Session {
    open(format!(r#"<svg width="20mm" height="20mm" viewBox="0 0 20 20"><g id="{layer}">{elements}</g></svg>"#).as_bytes())
}

fn dxf_strokes(elements: &str) -> (Vec<u8>, Value) {
    convert(&svg_layer("marks", elements), Selection::Whole, Target::Dxf)
}

#[test]
fn dxf_joins_an_svg_corner_but_keeps_both_strokes() {
    let (bytes, _) = dxf_strokes(r#"<line x2="10"/><line x1="10" x2="10" y2="5"/>"#);
    let file = read_dxf(&bytes, &DxfOptions::default()).unwrap();
    assert_eq!(file.outlines.len(), 1);
    assert_eq!(file.joined, 1);
    assert_eq!(file.outlines[0].chain.curves().len(), 2);
}

#[test]
fn four_svg_lines_can_form_one_dxf_rectangle() {
    let (bytes, _) = dxf_strokes(
        r#"<line x2="10"/><line x1="10" x2="10" y2="5"/>
        <line x1="10" y1="5" y2="5"/><line y1="5"/>"#,
    );
    let file = read_dxf(&bytes, &DxfOptions::default()).unwrap();
    assert_eq!(file.joined, 4);
    assert_eq!(file.drawing().unwrap().profiles()[0].area(), 50.);
}

#[test]
fn an_almost_closed_svg_stroke_can_close_in_dxf() {
    let (bytes, _) = dxf_strokes(r#"<path d="M 0 0 H 10 V 5 H 0 V 0.0005"/>"#);
    let file = read_dxf(&bytes, &DxfOptions::default()).unwrap();
    assert_eq!(file.joined, 1);
    assert_eq!(file.drawing().unwrap().profiles()[0].area(), 50.);
}

#[test]
fn svg_strokes_outside_join_tolerance_stay_separate() {
    let (bytes, _) = dxf_strokes(r#"<line x2="10"/><line x1="10.0011" x2="15"/>"#);
    let file = read_dxf(&bytes, &DxfOptions::default()).unwrap();
    assert_eq!(file.outlines.len(), 2);
    assert_eq!(file.joined, 0);
}

#[test]
fn dxf_discloses_short_strokes_that_outline_import_would_skip() {
    for (length, short) in [("0.0005", true), ("0.001", true), ("0.0011", false)] {
        let (bytes, report) = dxf_strokes(&format!(
            r#"<line x2="{length}"/><line y1="5" x2="10" y2="5"/>"#
        ));
        let file = read_dxf(&bytes, &DxfOptions::default()).unwrap();
        assert_eq!(file.degenerate, usize::from(short));
        assert_eq!(
            report["transfers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["reason"] == "dxf_short_entity" && t["item"] == "layer-1"),
            short
        );
    }
}

#[test]
fn isolated_short_stroke_is_in_the_dxf_and_disclosed() {
    let (bytes, report) = dxf_strokes(r#"<line x2="0.0005"/>"#);
    let raw = read_dxf_entities(&bytes, &DxfOptions::default()).unwrap();
    assert_eq!(raw.outlines.len(), 1);
    assert!(raw.outlines[0].below_join_tolerance());
    assert_eq!(raw.outlines[0].chain.curves()[0].length(), 0.0005);
    assert!(
        report["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["reason"] == "dxf_short_entity")
    );
}

fn check_step_label(encoded: &str, decoded: &str, expected: &str) {
    let file = step::boxes(1).replace("'block'", &format!("'{encoded}'"));
    let session = open(file.as_bytes());
    assert_eq!(session.inspect().items[0].name, decoded);
    let (stl, _) = convert(&session, Selection::Whole, Target::StlBinary);
    assert_eq!(read_stl(&stl, FileUnit::Millimeter).unwrap().volume(), 6.);
    let (bytes, report) = convert(&session, Selection::Whole, Target::Glb);
    let part = &read_glb(&bytes, FileUnit::Meter).unwrap().parts[0];
    let transfer = report["transfers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["property"] == "name")
        .unwrap();
    assert_eq!(transfer["item"], "body-1");
    assert_eq!(part.name, expected);
    if expected != decoded {
        assert_eq!(transfer["outcome"], "translated");
        assert_eq!(transfer["reason"], "part_name_sanitized");
        assert_eq!(convert(&session, Selection::Whole, Target::Glb).0, bytes);
    } else {
        assert_eq!(transfer["outcome"], "preserved");
    }
}

#[test]
fn valid_step_label_at_the_file_limit_stays_intact() {
    let label = "a".repeat(60);
    check_step_label(&label, &label, &label);
}

#[test]
fn long_step_label_is_shortened_only_for_glb() {
    let label = format!("{}é", "a".repeat(59));
    check_step_label(&label, &label, &"a".repeat(59));
}

#[test]
fn trailing_step_backslash_is_translated_only_for_glb() {
    check_step_label(r"plate\\", r"plate\", "plate");
    check_step_label(r"\\", r"\", "body-1");
}

#[test]
fn step_control_character_is_translated_only_for_glb() {
    check_step_label(r"plate\X\09top", "plate\ttop", "plate_top");
}

#[test]
fn a_stopped_drawing_cannot_be_planned() {
    use feruscad_kernel::Budget;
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
    let session = Exchange::open(
        Inputs::new(
            "plate.svg",
            br#"<svg width="10mm" viewBox="0 0 10 10"><circle cx="5" cy="5" r="3"/></svg>"#,
        ),
        limits,
    )
    .unwrap();
    let plan = || {
        session.plan(
            session.select(Selection::Whole).unwrap(),
            Target::Dxf,
            Policy::Standard,
        )
    };
    let report = serde_json::to_value(plan().unwrap().report()).unwrap();
    assert_eq!(report["status"], "planned");
    stop.store(true, Ordering::Relaxed);
    assert_eq!(plan().unwrap_err(), Refusal::Stopped);
}

#[test]
fn hole_suffix_is_normalized_on_svg_input() {
    for layer in ["PART--holes", "PART--HOLES", "PART--HoLeS"] {
        let input = svg_layer(layer, r#"<circle r="2"/>"#);
        let (bytes, report) = convert(&input, Selection::Whole, Target::Dxf);
        let file = read_dxf(&bytes, &DxfOptions::default()).unwrap();
        assert_eq!(file.outlines[0].layer, "PART--holes");
        assert_eq!(
            report["transfers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["reason"] == "layer_name_normalized"),
            layer != "PART--holes"
        );
    }
}

#[test]
fn hole_suffix_is_normalized_on_dxf_input() {
    let data = "0 SECTION 2 HEADER 9 $INSUNITS 70 4 0 ENDSEC 0 SECTION 2 ENTITIES 0 CIRCLE 8 PART--HOLES 10 0 20 0 40 2 0 ENDSEC 0 EOF".replace(' ',"\n") + "\n";
    let (bytes, _) = convert(
        &open(data.as_bytes()),
        Selection::Whole,
        Target::Svg(SvgLook::Cut),
    );
    let file = read_svg(&bytes, SvgScale::FromFile).unwrap();
    assert_eq!(file.shapes[0].layer.as_deref(), Some("PART--holes"));
}

#[test]
fn stl_keeps_all_facets_at_shared_faces_edges_and_corners() {
    for offset in [v3(1., 0., 0.), v3(1., 2., 0.), v3(1., 2., 3.)] {
        let input = step::boxes_at([v3(0., 0., 0.), offset]);
        let session = open(input.as_bytes());
        let (bytes, report) = convert(&session, Selection::Whole, Target::StlBinary);
        assert_eq!(report["selection"]["occurrences"], 2);
        assert_eq!(bytes.len(), 84 + 24 * 50);
        let mesh = read_stl(&bytes, FileUnit::Millimeter).unwrap();
        assert_eq!(mesh.triangles().len(), 24);
        assert_eq!(mesh.volume(), 12.);
        assert_eq!(mesh.bounds().unwrap().high, offset + v3(1., 2., 3.));
        assert_eq!(
            bytes,
            convert(&session, Selection::Whole, Target::StlBinary).0
        );
    }
}

#[test]
fn stl_limit_counts_one_header_and_all_placements() {
    let file = step::boxes_at([v3(0., 0., 0.), v3(1., 0., 0.)]);
    for output_bytes in [1283, 1284] {
        let session = Exchange::open(
            Inputs::new("boxes.step", file.as_bytes()),
            Limits {
                output_bytes,
                ..Limits::default()
            },
        )
        .unwrap();
        let plan = session
            .plan(
                session.select(Selection::Whole).unwrap(),
                Target::StlBinary,
                Policy::Standard,
            )
            .unwrap();
        let mut bytes = vec![42];
        let result = plan.execute(&mut bytes, |_| {});
        if output_bytes == 1283 {
            assert!(matches!(
                result,
                Err(feruscad_exchange::ExchangeError::Refused(
                    Refusal::LimitExceeded
                ))
            ));
            assert_eq!(bytes, [42]);
        } else {
            result.unwrap();
            assert_eq!(bytes.len(), 1284);
        }
    }
}

fn dxf(tables: &str, entities: &str) -> String {
    let file = format!(
        "0 SECTION 2 HEADER 9 $INSUNITS 70 4 0 ENDSEC
        0 SECTION 2 TABLES {tables} 0 ENDSEC 0 SECTION 2 ENTITIES {entities} 0 ENDSEC 0 EOF"
    );
    file.split_whitespace().collect::<Vec<_>>().join("\n") + "\n"
}

#[test]
fn touching_triangles_and_branches_keep_every_svg_stroke() {
    let triangle =
        "0 LINE 10 0 20 0 11 3 21 0 0 LINE 10 3 20 0 11 0 21 4 0 LINE 10 0 20 4 11 0 21 0";
    for (other, length) in [
        ("0 LINE 10 0 20 0 11 -2 21 0", 14.),
        (
            "0 LINE 10 0 20 0 11 -3 21 0 0 LINE 10 -3 20 0 11 0 21 -4 0 LINE 10 0 20 -4 11 0 21 0",
            24.,
        ),
    ] {
        let session = open(dxf("", &format!("{triangle} {other}")).as_bytes());
        for look in [SvgLook::Cut, SvgLook::Picture] {
            let (bytes, _) = convert(&session, Selection::Whole, Target::Svg(look));
            let svg = read_svg(&bytes, SvgScale::FromFile).unwrap();
            let chains = svg.shapes.iter().flat_map(|s| &s.chains);
            assert_eq!(chains.clone().count(), 2);
            assert_eq!(
                chains
                    .flat_map(|c| c.curves())
                    .map(|c| c.length())
                    .sum::<f64>(),
                length
            );
        }
    }
}

#[test]
fn picture_paints_the_plate_under_the_etch() {
    let session = open(
        dxf(
            "",
            "0 CIRCLE 8 etch 10 20 20 20 40 2
        0 LWPOLYLINE 8 plate 90 4 70 1 10 0 20 0 10 40 20 0 10 40 20 40 10 0 20 40",
        )
        .as_bytes(),
    );
    let (bytes, _) = convert(&session, Selection::Whole, Target::Svg(SvgLook::Picture));
    let svg = read_svg(&bytes, SvgScale::FromFile).unwrap();
    let order: Vec<_> = svg
        .shapes
        .iter()
        .map(|s| s.layer.as_deref().unwrap())
        .collect();
    assert_eq!(order, ["plate", "etch"]);
    assert!(svg.shapes[0].drawing().unwrap().profiles()[0].area() > 1599.);
}

#[test]
fn dxf_reports_style_overrides_and_hidden_layers() {
    let tables = "0 TABLE 2 LAYER 70 2 0 LAYER 2 off 70 0 62 -3 6 DASHED 370 35
        0 LAYER 2 ice 70 1 62 7 420 255 0 ENDTAB";
    let entities = "0 LINE 8 off 62 1 6 CENTER 370 50 10 0 20 0 11 5 21 0
        0 LINE 8 ice 420 65280 10 0 20 5 11 5 21 5";
    let session = open(dxf(tables, entities).as_bytes());
    let (bytes, report) = convert(&session, Selection::Whole, Target::Svg(SvgLook::Cut));
    assert_eq!(
        read_svg(&bytes, SvgScale::FromFile).unwrap().shapes.len(),
        2
    );
    for (reason, count) in [
        ("dxf_color", 4),
        ("dxf_linetype", 2),
        ("dxf_lineweight", 2),
        ("dxf_layer_off", 1),
        ("dxf_layer_frozen", 1),
    ] {
        let transfer = report["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["reason"] == reason)
            .unwrap();
        assert_eq!(transfer["outcome"], "unsupported");
        assert!(
            transfer["consequence"]
                .as_str()
                .unwrap()
                .starts_with(&format!("{count} "))
        );
    }
    let plain = open(
        dxf(
            "0 LAYER 2 test 62 7 70 0 6 Continuous 370 -3",
            "0 LINE 8 test 62 256 6 BYLAYER 370 -1 10 1 20 0 11 3 21 0",
        )
        .as_bytes(),
    );
    assert!(
        !plain
            .inspect()
            .transfers
            .iter()
            .any(|t| t.outcome == Outcome::Unsupported)
    );
}

#[test]
fn dxf_allows_roundoff_but_refuses_separate_planes() {
    let two = |z: &str| {
        dxf(
            "",
            &format!("0 CIRCLE 10 0 20 0 40 3 0 CIRCLE 10 10 20 0 30 {z} 40 2"),
        )
    };
    let session = open(two("1e-10").as_bytes());
    let (bytes, _) = convert(&session, Selection::Whole, Target::Svg(SvgLook::Cut));
    assert_eq!(
        read_svg(&bytes, SvgScale::FromFile).unwrap().shapes.len(),
        2
    );
    assert!(matches!(
        Exchange::open(
            Inputs::new("plate.dxf", two("5").as_bytes()),
            Limits::default()
        ),
        Err(feruscad_exchange::ExchangeError::Refused(
            Refusal::MultipleHeights
        ))
    ));
}

#[test]
fn case_collisions_preserve_both_layers_and_stable_ids() {
    let source = open(
        dxf(
            "",
            "0 CIRCLE 8 Plate 10 0 20 0 40 3 0 CIRCLE 8 PLATE 10 10 20 0 40 2",
        )
        .as_bytes(),
    );
    assert_eq!(source.inspect().definitions.known, 2);
    let (svg, report) = convert(&source, Selection::Whole, Target::Svg(SvgLook::Cut));
    let layers = read_svg(&svg, SvgScale::FromFile).unwrap().shapes;
    assert_eq!(layers.len(), 2);
    assert_ne!(
        layers[0].layer.as_deref().unwrap().to_lowercase(),
        layers[1].layer.as_deref().unwrap().to_lowercase()
    );
    let id = source
        .inspect()
        .items
        .iter()
        .find(|i| i.name == "Plate")
        .unwrap()
        .id
        .clone();
    assert!(
        report["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["item"] == id && t["reason"] == "layer_name_disambiguated")
    );
    let (subset, _) = convert(
        &source,
        Selection::Subset(vec![id]),
        Target::Svg(SvgLook::Cut),
    );
    assert_eq!(
        read_svg(&subset, SvgScale::FromFile).unwrap().shapes[0].layer,
        layers[1].layer
    );
}

#[test]
fn transfers_use_inventory_ids_even_for_reserved_looking_names() {
    let source = svg_layer("document", r#"<line x2="0.0005"/>"#);
    let (_, report) = convert(&source, Selection::Whole, Target::Dxf);
    for reason in ["vector_paths", "dxf_short_entity"] {
        let t = report["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["reason"] == reason)
            .unwrap();
        assert_eq!(t["item"], source.inspect().items[0].id);
        assert!(t["consequence"].as_str().unwrap().contains("document"));
    }
}

#[test]
fn a_hundred_nine_sixty_fourths_inch_holes_keep_their_size() {
    use std::fmt::Write;
    let mut holes = String::new();
    for i in 0..100 {
        writeln!(
            holes,
            "0 CIRCLE 8 drill 10 {} 20 {} 40 0.0703125",
            i % 10,
            i / 10
        )
        .unwrap();
    }
    let inch = dxf("", &holes).replace("$INSUNITS\n70\n4\n", "$INSUNITS\n70\n1\n");
    let source = open(inch.as_bytes());
    assert_eq!(source.inspect().millimeters_per_unit, Some(25.4));
    for look in [SvgLook::Cut, SvgLook::Picture] {
        let (bytes, _) = convert(&source, Selection::Whole, Target::Svg(look));
        let svg = read_svg(&bytes, SvgScale::FromFile).unwrap();
        assert_eq!(svg.shapes.len(), 100);
        for shape in svg.shapes {
            assert_eq!(shape.layer.as_deref(), Some("drill"));
            let length: f64 = shape.chains[0].curves().iter().map(|c| c.length()).sum();
            assert!((length - std::f64::consts::PI * 25.4 * 9. / 64.).abs() < 3.2e-6);
        }
    }
}

#[test]
fn dxf_joins_across_layers_by_default_but_exchange_keeps_both() {
    let input = dxf(
        "",
        "0 LINE 8 a 10 0 20 0 11 3 21 0
        0 LINE 8 a 10 3 20 0 11 0 21 4 0 LINE 8 b 10 0 20 4 11 0 21 0",
    );
    let joined = read_dxf(input.as_bytes(), &DxfOptions::default()).unwrap();
    assert_eq!(joined.joined, 3);
    assert_eq!(joined.drawing().unwrap().profiles()[0].area(), 6.);
    let session = open(input.as_bytes());
    assert_eq!(session.inspect().definitions.known, 2);
    let (bytes, _) = convert(&session, Selection::Whole, Target::Svg(SvgLook::Cut));
    let shapes = read_svg(&bytes, SvgScale::FromFile).unwrap().shapes;
    assert_eq!(shapes.len(), 2);
    for (shape, name, edges) in [(&shapes[0], "a", 2), (&shapes[1], "b", 1)] {
        assert_eq!(shape.layer.as_deref(), Some(name));
        assert!(matches!(&shape.chains[..], [Chain::Open(path)] if path.curves().len()==edges));
    }
}

#[test]
fn unreadable_dxf_display_values_leave_geometry_intact() {
    let input = dxf(
        "0 TABLE 2 LAYER 70 1 0 LAYER 2 plate 70 -1 62 red 370 heavy 0 ENDTAB",
        "0 LINE 8 plate 62 red 370 wide 420 blue 60 unknown 10 0 20 0 11 3 21 4",
    );
    let file = read_dxf(input.as_bytes(), &DxfOptions::default()).unwrap();
    assert_eq!(file.presentation.unreadable, 7);
    assert_eq!(file.outlines[0].chain.curves()[0].length(), 5.);
    let source = open(input.as_bytes());
    let (bytes, report) = convert(&source, Selection::Whole, Target::Svg(SvgLook::Cut));
    let svg = read_svg(&bytes, SvgScale::FromFile).unwrap();
    assert_eq!(svg.shapes[0].chains[0].curves()[0].length(), 5.);
    let warning = report["transfers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["reason"] == "dxf_unreadable_presentation")
        .unwrap();
    assert_eq!(warning["outcome"], "unsupported");
    assert!(warning["consequence"].as_str().unwrap().starts_with("7 "));
    let bad = input.replace("\n11\n3\n", "\n11\nbad\n");
    assert!(read_dxf(bad.as_bytes(), &DxfOptions::default()).is_err());
}

#[test]
fn spaces_in_drawing_names_change_only_the_exported_label() {
    let cut = dxf("", "0 LINE 8 Cut_Lines 10 0 20 0 11 5 21 0").replace("Cut_Lines", "Cut Lines");
    for (session, name, expected, target) in [
        (
            open(cut.as_bytes()),
            "Cut Lines",
            "Cut_Lines",
            Target::Svg(SvgLook::Cut),
        ),
        (
            svg_layer("Frame 1", r#"<line x2="5"/>"#),
            "Frame 1",
            "Frame_1",
            Target::Dxf,
        ),
    ] {
        let item = &session.inspect().items[0];
        assert_eq!(item.name, name);
        let (bytes, report) = convert(&session, Selection::Whole, target);
        let rename = report["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["reason"] == "layer_renamed")
            .unwrap();
        assert_eq!(rename["item"], item.id);
        assert_eq!(rename["outcome"], "translated");
        let detail = rename["consequence"].as_str().unwrap();
        assert!(detail.contains(name) && detail.contains(expected));
        assert_eq!(open(&bytes).inspect().items[0].name, expected);
    }
}

#[test]
fn sanitized_names_do_not_take_a_real_layer_name() {
    let source = open(
        br#"<svg width="20mm" viewBox="0 0 20 20">
        <g id="Cut Lines"><line x2="4"/></g>
        <g id="Cut_Lines"><line x2="6"/></g>
        <g id="layer-1"><line x2="8"/></g></svg>"#,
    );
    let (bytes, _) = convert(&source, Selection::Whole, Target::Dxf);
    let file = read_dxf_entities(&bytes, &DxfOptions::default()).unwrap();
    let mut lengths: Vec<_> = file
        .outlines
        .iter()
        .map(|o| (o.layer.as_str(), o.chain.curves()[0].length()))
        .collect();
    lengths.sort_by_key(|(name, _)| *name);
    assert_eq!(
        lengths,
        [("Cut_Lines", 6.), ("layer-1", 8.), ("layer-1-1", 4.)]
    );
}

#[test]
fn svg_reports_dashes_transparency_and_other_presentation_settings() {
    for attribute in [
        r#"stroke-dasharray="2 1""#,
        r#"stroke-opacity="0""#,
        r#"fill-opacity="0.2""#,
        r#"stroke-linejoin="round""#,
        r#"paint-order="stroke""#,
        r#"vector-effect="non-scaling-stroke""#,
        r#"display="inline""#,
        r#"visibility="visible""#,
    ] {
        let session = svg_layer("fold", &format!(r#"<line x2="5" {attribute}/>"#));
        let (bytes, report) = convert(&session, Selection::Whole, Target::Dxf);
        assert_eq!(
            read_dxf(&bytes, &DxfOptions::default())
                .unwrap()
                .outlines
                .len(),
            1
        );
        assert!(
            report["transfers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["reason"] == "svg_presentation" && t["outcome"] == "unsupported"),
            "{attribute}"
        );
    }
    let plain = svg_layer("fold", r#"<line x2="5"/>"#);
    assert!(
        !plain
            .inspect()
            .transfers
            .iter()
            .any(|t| t.reason == "svg_presentation")
    );
}

const MESH_TARGETS: [Target; 4] = [Target::Threemf, Target::Glb, Target::StlBinary, Target::Obj];

fn mesh_session(bytes: &[u8], target: Target, unit: FileUnit) -> Session {
    let mut inputs = Inputs::new("source", bytes);
    if matches!(target, Target::Obj | Target::StlBinary) {
        inputs.unit = Some(unit);
    }
    Exchange::open(inputs, Limits::default()).unwrap()
}

fn assert_boxes(bytes: &[u8], target: Target, high: feruscad_kernel::V3, copies: usize) {
    use feruscad_files::{read_obj, read_threemf};
    let meshes: Vec<_> = match target {
        Target::Threemf => read_threemf(bytes)
            .unwrap()
            .parts
            .into_iter()
            .map(|p| p.mesh.mesh().clone())
            .collect(),
        Target::Obj => read_obj(bytes, FileUnit::Millimeter)
            .unwrap()
            .into_iter()
            .map(|p| p.mesh)
            .collect(),
        Target::Glb => read_glb(bytes, FileUnit::Meter)
            .unwrap()
            .parts
            .into_iter()
            .map(|p| p.mesh.mesh().clone())
            .collect(),
        Target::StlBinary => vec![read_stl(bytes, FileUnit::Millimeter).unwrap()],
        _ => unreachable!(),
    };
    let bounds = meshes
        .iter()
        .map(|m| m.bounds().unwrap())
        .reduce(Bounds::join)
        .unwrap();
    assert!((bounds.high - high).len() < 1e-5, "{bounds:?}");
    assert_eq!(
        meshes.iter().map(|m| m.triangles().len()).sum::<usize>(),
        12 * copies
    );
    assert!((meshes.iter().map(|m| m.volume()).sum::<f64>() - copies as f64 * 6.).abs() < 0.0001);
    if !matches!(target, Target::StlBinary) {
        assert_eq!(meshes.len(), copies);
    }
}

#[test]
fn touching_boxes_keep_all_faces_across_the_full_mesh_matrix() {
    let file = step::boxes_at([v3(0., 0., 0.), v3(1., 0., 0.)]);
    let source = open(file.as_bytes());
    for first in MESH_TARGETS {
        let (bytes, report) = convert(&source, Selection::Whole, first);
        assert_boxes(&bytes, first, v3(2., 2., 3.), 2);
        assert!(
            report["transfers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["item"] == "body-1" && t["outcome"] == "approximated")
        );
        let mesh = mesh_session(&bytes, first, FileUnit::Millimeter);
        for next in MESH_TARGETS {
            let (result, _) = convert(&mesh, Selection::Whole, next);
            assert_boxes(&result, next, v3(2., 2., 3.), 2);
        }
    }
}

#[test]
fn copies_remain_selectable_through_glb_and_core_and_losses_are_per_item() {
    let (core, _) = convert(
        &open(step::boxes(3).as_bytes()),
        Selection::Whole,
        Target::Threemf,
    );
    let (glb, _) = convert(&open(&core), Selection::Whole, Target::Glb);
    assert_eq!(glb_json(&glb)["meshes"].as_array().unwrap().len(), 1);
    for session in [open(&core), open(&glb)] {
        assert_eq!(session.inspect().definitions.known, 1);
        assert_eq!(session.inspect().occurrences.known, 3);
        let (obj, _) = convert(
            &session,
            Selection::Subset(vec!["mesh-1.2".into()]),
            Target::Obj,
        );
        assert_boxes(&obj, Target::Obj, v3(11., 2., 3.), 1);
        let (stl, report) = convert(&session, Selection::Whole, Target::StlBinary);
        for property in ["instances", "name", "color"] {
            assert!(
                report["transfers"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|t| t["item"] == "mesh-1"
                        && t["property"] == property
                        && t["outcome"] == "unsupported")
            );
        }
        let reread = mesh_session(&stl, Target::StlBinary, FileUnit::Millimeter);
        let (roundtrip, _) = convert(&reread, Selection::Whole, Target::Threemf);
        assert_boxes(&roundtrip, Target::Threemf, v3(21., 2., 3.), 3);
    }
    let (roundtrip, report) = convert(&open(&glb), Selection::Whole, Target::Threemf);
    let scene = feruscad_files::read_threemf_scene(&roundtrip).unwrap();
    assert_eq!(scene.instances[0].definition, scene.instances[2].definition);
    assert_eq!(scene.instances[2].place.origin, v3(20., 0., 0.));
    for reason in ["physical_scale_to_mm", "y_up_to_z_up"] {
        assert!(
            report["transfers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["reason"] == reason)
        );
    }
}

#[test]
fn unitless_inputs_need_an_explicit_scale_even_for_identity_conversions() {
    use feruscad_exchange::ExchangeError;
    let source = open(step::boxes(1).as_bytes());
    for target in [Target::StlBinary, Target::Obj] {
        let (bytes, _) = convert(&source, Selection::Whole, target);
        assert!(matches!(
            Exchange::open(Inputs::new("source", &bytes), Limits::default()),
            Err(ExchangeError::Refused(Refusal::UnspecifiedUnits {
                remedy: "Specify --unit um|mm|cm|m|in|ft"
            }))
        ));
        for (unit, scale) in [(FileUnit::Millimeter, 1.), (FileUnit::Inch, 25.4)] {
            let session = mesh_session(&bytes, target, unit);
            assert_eq!(session.inspect().millimeters_per_unit, Some(scale));
            let (core, _) = convert(&session, Selection::Whole, Target::Threemf);
            let mesh = &feruscad_files::read_threemf(&core).unwrap().parts[0].mesh;
            assert_eq!(mesh.mesh().bounds().unwrap().high, v3(1., 2., 3.) * scale);
            assert!((mesh.mesh().volume() - 6. * scale * scale * scale).abs() < 1e-8);
        }
    }
}

#[test]
fn open_obj_part_blocks_the_whole_but_a_closed_subset_needs_no_repair() {
    let (mut bytes, _) = convert(
        &open(step::boxes(1).as_bytes()),
        Selection::Whole,
        Target::Obj,
    );
    bytes.extend_from_slice(
        b"\nmtllib cover.mtl\no cover\nusemtl foil\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf -3 -2 -1\n",
    );
    let session = mesh_session(&bytes, Target::Obj, FileUnit::Millimeter);
    let inventory = session.inspect();
    assert_eq!(inventory.definitions.incomplete, 1);
    assert!(
        inventory
            .transfers
            .iter()
            .any(|t| t.reason == "obj_material_library_omitted")
    );
    assert!(
        inventory
            .transfers
            .iter()
            .any(|t| t.item == "mesh-2" && t.reason == "mesh_edge_faults")
    );
    assert!(matches!(
        session.select(Selection::Whole),
        Err(Refusal::IncompleteAssembly { .. })
    ));
    assert!(matches!(
        session.select(Selection::Subset(vec!["mesh-2".into()])),
        Err(Refusal::UnavailableItem { .. })
    ));
    let (bytes, report) = convert(
        &session,
        Selection::Subset(vec!["mesh-1".into()]),
        Target::Glb,
    );
    assert_eq!(
        report["selection"]["excluded"],
        json!(["mesh-2.1", "mesh-2"])
    );
    assert_boxes(&bytes, Target::Glb, v3(1., 2., 3.), 1);
}

#[test]
fn every_mesh_target_checks_limits_and_cancellation_before_publication() {
    use feruscad_kernel::{Budget, Limit};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let (source, _) = convert(
        &open(step::boxes(2).as_bytes()),
        Selection::Whole,
        Target::Threemf,
    );
    for target in MESH_TARGETS {
        let stop = Arc::new(AtomicBool::new(false));
        let session = Exchange::open(
            Inputs::new("source", &source),
            Limits {
                triangles: 12,
                budget: Budget {
                    stop: Some(stop.clone()),
                    ..Budget::default()
                },
                ..Limits::default()
            },
        )
        .unwrap();
        let plan =
            |selection| session.plan(session.select(selection).unwrap(), target, Policy::Standard);
        assert_eq!(plan(Selection::Whole).unwrap_err(), Refusal::LimitExceeded);
        let mut original = vec![42];
        let result = plan(Selection::Subset(vec!["mesh-1.2".into()]))
            .unwrap()
            .execute(&mut original, |event| {
                if event == Progress::Readback {
                    stop.store(true, Ordering::Relaxed);
                }
            });
        assert!(matches!(
            result,
            Err(feruscad_exchange::ExchangeError::Budget(Limit::Stopped))
        ));
        assert_eq!(original, [42]);
        let tiny = Exchange::open(
            Inputs::new("source", &source),
            Limits {
                output_bytes: 10,
                ..Limits::default()
            },
        )
        .unwrap();
        let result = tiny
            .plan(
                tiny.select(Selection::Whole).unwrap(),
                target,
                Policy::Standard,
            )
            .unwrap()
            .execute(&mut original, |_| {});
        assert!(matches!(
            result,
            Err(feruscad_exchange::ExchangeError::Refused(
                Refusal::LimitExceeded
            ))
        ));
        assert_eq!(original, [42]);
    }
}

/// Whether each mesh target can be planned within these triangle limits
fn admitted(source: &[u8], triangles: usize, encoded_triangles: usize) -> [bool; 4] {
    let limits = Limits {
        triangles,
        encoded_triangles,
        ..Limits::default()
    };
    let session = Exchange::open(Inputs::new("source", source), limits).unwrap();
    MESH_TARGETS.map(|target| {
        let selected = session.select(Selection::Whole).unwrap();
        match session.plan(selected, target, Policy::Standard) {
            Ok(_) => true,
            Err(Refusal::LimitExceeded) => false,
            Err(other) => panic!("{other}"),
        }
    })
}

#[test]
fn shared_shapes_and_placed_copies_have_separate_triangle_limits() {
    use feruscad_files::{ThreeMfObject, write_threemf};
    use feruscad_kernel::{Affine, BoxPosition, ORIGIN, block};
    // three copies of a box with 12 triangles. The order is 3MF, GLB, STL and OBJ
    let boxes = step::boxes(3);
    let boxes = boxes.as_bytes();
    assert_eq!(admitted(boxes, 36, 36), [true; 4]);
    assert_eq!(admitted(boxes, 36, 35), [true, true, false, false]);
    assert_eq!(admitted(boxes, 36, 12), [true, true, false, false]);
    assert_eq!(admitted(boxes, 36, 11), [false; 4]);
    // sharing a shape does not lift the limit on placed work
    assert_eq!(admitted(boxes, 35, 36), [false; 4]);

    #[cfg(feature = "inventor")]
    for (encoded_triangles, planned) in [(12, true), (11, false)] {
        let limits = Limits {
            encoded_triangles,
            ..Limits::default()
        };
        let one = step::boxes(1);
        let session = Exchange::open(Inputs::new("box", one.as_bytes()), limits).unwrap();
        let selected = session.select(Selection::Whole).unwrap();
        let plan = session.plan(selected, Target::Ipt, Policy::Standard);
        assert_eq!(plan.is_ok(), planned);
        assert!(planned || matches!(plan, Err(Refusal::LimitExceeded)));
    }

    // a stretched copy cannot share its GLB mesh, but a rounded rotation can
    let shape = block(v3(1., 2., 3.), BoxPosition::Corner(ORIGIN))
        .unwrap()
        .painted();
    let stretch = Affine {
        x: v3(2., 0., 0.),
        ..Affine::shift(v3(9., 0., 0.))
    };
    // as a 3MF file with six decimal places has it
    let c = (std::f64::consts::FRAC_1_SQRT_2 * 1e6).round() / 1e6;
    let turn = Affine {
        x: v3(c, c, 0.),
        y: v3(-c, c, 0.),
        ..Affine::shift(v3(9., 0., 0.))
    };
    for (place, glb) in [(stretch, 24), (turn, 12)] {
        let file = write_threemf(&[ThreeMfObject {
            name: "box",
            shape: &shape,
            places: &[Affine::IDENTITY, place],
        }])
        .unwrap();
        assert_eq!(admitted(&file, 24, glb), [true, true, glb == 24, glb == 24]);
        assert_eq!(
            admitted(&file, 24, glb - 1),
            [glb == 24, false, false, false]
        );
    }
}

#[test]
fn mirrored_3mf_copies_have_outward_meshes_and_only_positive_placements() {
    use feruscad_files::{ThreeMfObject, read_threemf_scene, write_threemf};
    use feruscad_kernel::{Affine, BoxPosition, ORIGIN, block};

    let shape = block(v3(1., 2., 3.), BoxPosition::Corner(ORIGIN))
        .unwrap()
        .painted();
    let mirror = |x| Affine {
        x: v3(-1., 0., 0.),
        ..Affine::shift(v3(x, 0., 0.))
    };
    let shift = Affine::shift(v3(10., 0., 0.));
    let bytes = write_threemf(&[ThreeMfObject {
        name: "box",
        shape: &shape,
        places: &[mirror(21.), Affine::IDENTITY, mirror(31.), shift],
    }])
    .unwrap();
    assert!(
        read_threemf_scene(&bytes).unwrap().instances[0]
            .place
            .mirrors()
    );
    // one shared box and two independently baked boxes
    assert!(!admitted(&bytes, 48, 35)[0]);
    assert!(admitted(&bytes, 48, 36)[0]);
    let session = open(&bytes);
    let (output, report) = convert(&session, Selection::Whole, Target::Threemf);
    let scene = read_threemf_scene(&output).unwrap();
    assert_eq!(scene.instances.len(), 4);
    let mut copies = Vec::new();
    for copy in &scene.instances {
        let at = copy.place;
        assert!(at.x.cross(at.y).dot(at.z) > 0.);
        let solid = copy.mesh.mesh().clone().to_solid().unwrap();
        assert_eq!(solid.volume(), 6.);
        copies.push((at.point(solid.bounds().low).x, copy.definition, at));
    }
    copies.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(
        copies.iter().map(|c| c.0).collect::<Vec<_>>(),
        [0., 10., 20., 30.]
    );
    assert_eq!(copies[0].1, copies[1].1);
    assert_eq!(copies[1].2, shift);
    assert_ne!(copies[2].1, copies[3].1);
    assert_eq!(copies[2].2, Affine::IDENTITY);
    assert_eq!(copies[3].2, Affine::IDENTITY);
    let transfers = report["transfers"].as_array().unwrap();
    for (outcome, reason) in [
        ("translated", "mirrored_transform_baked"),
        ("preserved", "shared_meshes_and_placements"),
    ] {
        assert!(transfers.iter().any(|t| t["item"] == "mesh-1"
            && t["property"] == "instances"
            && t["outcome"] == outcome
            && t["reason"] == reason));
    }
}

#[test]
fn rotated_shared_mesh_keeps_world_axes_through_glb() {
    use feruscad_files::{ThreeMfObject, read_threemf, write_threemf};
    use feruscad_kernel::{Affine, BoxPosition, ORIGIN, block};
    let shape = block(v3(1., 2., 3.), BoxPosition::Corner(ORIGIN))
        .unwrap()
        .painted();
    let turn = Affine::turn_x(90.).then(Affine::shift(v3(5., 6., 7.)));
    let bytes = write_threemf(&[ThreeMfObject {
        name: "corner",
        shape: &shape,
        places: &[Affine::IDENTITY, turn],
    }])
    .unwrap();
    let (glb, _) = convert(&open(&bytes), Selection::Whole, Target::Glb);
    let (core, _) = convert(&open(&glb), Selection::Whole, Target::Threemf);
    let file = read_threemf(&core).unwrap();
    assert_eq!(file.parts.len(), 2);
    let bounds = file.parts[1].mesh.mesh().bounds().unwrap();
    assert!((bounds.low - v3(5., 3., 7.)).len() < 1e-5);
    assert!((bounds.high - v3(6., 6., 9.)).len() < 1e-5);
}

#[test]
fn hidden_nodes_require_selection_and_do_not_change_the_available_copy() {
    let (glb, _) = convert(
        &open(step::boxes(2).as_bytes()),
        Selection::Whole,
        Target::Glb,
    );
    let mut scene = glb_json(&glb);
    scene["nodes"][2]["scale"] = json!([0, 0, 0]);
    let bytes = with_scene(&glb, &scene);
    let session = open(&bytes);
    assert!(matches!(
        session.select(Selection::Whole),
        Err(Refusal::IncompleteAssembly {
            missing_occurrences: 1,
            ..
        })
    ));
    assert!(
        session
            .inspect()
            .transfers
            .iter()
            .any(|t| t.reason == "hidden_or_non_triangle_mesh")
    );
    let (result, _) = convert(
        &session,
        Selection::Subset(vec!["mesh-1".into()]),
        Target::Threemf,
    );
    assert_boxes(&result, Target::Threemf, v3(1., 2., 3.), 1);
}

fn with_scene(glb: &[u8], scene: &Value) -> Vec<u8> {
    let mut json = serde_json::to_vec(scene).unwrap();
    json.resize(json.len().next_multiple_of(4), b' ');
    let old = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let mut bytes = glb[..20].to_vec();
    bytes[12..16].copy_from_slice(&(json.len() as u32).to_le_bytes());
    bytes.extend(json);
    bytes.extend_from_slice(&glb[20 + old..]);
    let size = bytes.len() as u32;
    bytes[8..12].copy_from_slice(&size.to_le_bytes());
    bytes
}

#[path = "shared/mesh_cases.rs"]
mod mesh_cases;

#[test]
fn step_face_colors_in_the_glb_and_loss_report() {
    use feruscad_files::{RoundFaces, StepChild, StepGroup, StepPart, StepSchema, write_step};
    use feruscad_kernel::{BoxPosition, ORIGIN, Placement, block};

    let solid = block(v3(10., 8., 6.), BoxPosition::Corner(ORIGIN)).unwrap();
    let top: Vec<_> = solid
        .triangles()
        .filter(|&t| solid.triangle(t).iter().all(|p| p.z == 6.))
        .collect();
    let base = "#123456".parse().unwrap();
    let accent = "#00ff00".parse().unwrap();
    let shape = solid
        .painted()
        .with_color(base)
        .with_face_color(&solid.choose_faces(&top).unwrap(), accent)
        .unwrap();
    let group = StepGroup {
        name: "assembly".parse().unwrap(),
        children: vec![StepChild::Part(StepPart {
            name: "bracket".parse().unwrap(),
            shape: &shape,
            places: vec![Placement::STILL],
        })],
    };
    let color = |report: &Value| {
        let transfers: Vec<_> = report["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["property"] == "color")
            .collect();
        assert_eq!(transfers.len(), 1);
        transfers[0].clone()
    };
    for schema in [StepSchema::Ap214, StepSchema::Ap242] {
        let text = write_step(&group, RoundFaces::Exact, schema)
            .unwrap()
            .into_text();
        let (bytes, report) = convert(&open(text.as_bytes()), Selection::Whole, Target::Glb);
        assert_eq!(color(&report)["outcome"], "preserved");
        let glb = read_glb(&bytes, FileUnit::Meter).unwrap();
        assert_eq!(glb.parts.len(), 1);
        let parts = glb.parts[0].mesh.to_painted().unwrap();
        assert_eq!(parts.len(), 1);
        let mut areas = [0.; 2];
        for (t, &c) in parts[0].triangle_colors().numbered() {
            let [a, b, d] = parts[0].solid().triangle(t);
            let top = [a, b, d].iter().all(|p| (p.z - 6.).abs() < 1e-5);
            assert_eq!(c, Some(if top { accent } else { base }));
            areas[usize::from(top)] += (b - a).cross(d - a).len() / 2.;
        }
        assert!((areas[0] - 296.).abs() < 1e-4 && (areas[1] - 80.).abs() < 1e-4);

        let damaged = text.replace("COLOUR_RGB('',0.,1.,0.)", "UNKNOWN_COLOUR('',0.,1.,0.)");
        assert_ne!(damaged, text);
        let session = open(damaged.as_bytes());
        for target in [Target::Glb, Target::Threemf] {
            let (_, report) = convert(&session, Selection::Whole, target);
            let loss = color(&report);
            assert_eq!(loss["outcome"], "missing");
            assert_eq!(loss["reason"], "step_face_color_lost");
            assert_eq!(
                loss["consequence"],
                "Could not apply the assigned color to 1 STEP face"
            );
        }
        #[cfg(feature = "inventor")]
        {
            let (_, report) = convert(&session, Selection::Whole, Target::Ipt);
            let loss = report["transfers"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["reason"] == "step_face_color_lost")
                .expect("IPT report must preserve missing STEP face color");
            assert_eq!(loss["outcome"], "missing");
            assert_eq!(
                loss["consequence"],
                "Could not apply the assigned color to 1 STEP face"
            );
        }
    }
}

#[test]
fn a_fixed_inventor_part_requires_the_inventor_feature() {
    let session = open(step::boxes(1).as_bytes());
    let plan = |target| {
        session.plan(
            session.select(Selection::Whole).unwrap(),
            target,
            Policy::default(),
        )
    };
    assert!(plan(Target::Step).is_ok());
    assert!(plan(Target::Glb).is_ok());
    if cfg!(feature = "inventor") {
        let (bytes, report) = convert(&session, Selection::Whole, Target::Ipt);
        assert!(bytes.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1"));
        assert_eq!(report["target"]["native_inventor_runs"], 0);
        assert_eq!(report["target"]["editable_timeline"], false);
    } else {
        assert!(matches!(plan(Target::Ipt), Err(Refusal::UnsupportedPair)));
    }
}

#[cfg(feature = "inventor")]
#[test]
fn obliquely_rotated_round_parts_write_valid_ipt_ellipses() {
    use feruscad_files::{RoundFaces, StepChild, StepGroup, StepPart, StepSchema, write_step};
    use feruscad_kernel::{Affine, Axis, Direction, Placement, RoundOptions, cylinder};

    let outer = cylinder(12., 18., RoundOptions::default()).unwrap();
    let bore = cylinder(5., 24., RoundOptions::default())
        .unwrap()
        .moved(Affine::shift(v3(0., 0., -3.)))
        .unwrap();
    let ring = outer.cut(&bore).unwrap().painted();
    let axes = [
        v3(1., 2., 3.),
        v3(-3., 1., 2.),
        v3(2., -5., 1.),
        v3(7., 3., -4.),
        v3(-1., -4., 6.),
        v3(5., 8., 11.),
    ];
    for (i, dir) in axes.into_iter().enumerate() {
        let axis = Axis {
            through: v3(0., 0., 0.),
            direction: Direction::new(dir).unwrap(),
        };
        for angle in [17., 43., 71., 127.] {
            let place = Placement::new(
                Affine::turn(angle + i as f64, axis).then(Affine::shift(v3(15., -8., 22.))),
            )
            .unwrap();
            let group = StepGroup {
                name: "assembly".parse().unwrap(),
                children: vec![StepChild::Part(StepPart {
                    name: "ring".parse().unwrap(),
                    shape: &ring,
                    places: vec![place],
                })],
            };
            let step = write_step(&group, RoundFaces::Exact, StepSchema::Ap242)
                .unwrap()
                .into_text();
            let (bytes, _) = convert(&open(step.as_bytes()), Selection::Whole, Target::Ipt);
            assert!(bytes.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1"));
        }
    }
}

#[test]
fn mixed_step_units_follow_each_body_in_both_orders() {
    use feruscad_files::{RoundFaces, StepChild, StepGroup, StepPart, StepSchema, write_step};
    use feruscad_kernel::{BoxPosition, ORIGIN, Placement, block};

    let boxes = [1., 2.].map(|width| {
        block(v3(width, 2., 3.), BoxPosition::Corner(ORIGIN))
            .unwrap()
            .painted()
    });
    let group = StepGroup {
        children: boxes
            .iter()
            .enumerate()
            .map(|(i, shape)| {
                StepChild::Part(StepPart {
                    name: format!("box{i}").parse().unwrap(),
                    shape,
                    places: vec![Placement::STILL],
                })
            })
            .collect(),
        ..StepGroup::default()
    };
    let step = write_step(&group, RoundFaces::Exact, StepSchema::Ap242)
        .unwrap()
        .into_text();
    let step = step.replacen(
        "DATA;",
        "DATA;
#90001=DIMENSIONAL_EXPONENTS(1.,0.,0.,0.,0.,0.,0.);
#90002=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#5);
#90003=(CONVERSION_BASED_UNIT('INCH',#90002)LENGTH_UNIT()NAMED_UNIT(#90001));",
        1,
    );
    for inch in [0, 1] {
        let mut input = step.clone();
        let marker = "GLOBAL_UNIT_ASSIGNED_CONTEXT((";
        let start = input.match_indices(marker).nth(inch).unwrap().0 + marker.len();
        assert!(input[start..].starts_with("#5,"));
        input.replace_range(start..start + 2, "#90003");
        let session = open(input.as_bytes());
        let inv = session.inspect();
        assert_eq!(inv.unit, Some("mm"));
        assert_eq!(inv.millimeters_per_unit, None);
        let (bytes, report) = convert(&session, Selection::Whole, Target::Glb);
        let transfers = report["transfers"].as_array().unwrap();
        assert!(
            transfers
                .iter()
                .any(|t| t["item"] == "document" && t["reason"] == "mixed_source_units")
        );
        let parts = read_glb(&bytes, FileUnit::Meter).unwrap().parts;
        assert_eq!(parts.len(), 2);
        for (i, part) in parts.iter().enumerate() {
            let id = format!("body-{}", i + 1);
            let (scale, reason, detail) = if i == inch {
                (25.4, "physical_scale_to_mm", "25.4 mm per inch")
            } else {
                (1., "source_mm", "Source coordinates use mm")
            };
            assert!(
                transfers.iter().any(|t| t["item"] == id
                    && t["reason"] == reason
                    && t["consequence"] == detail)
            );
            let expected = boxes[i].solid().bounds().size() * scale;
            assert!((part.mesh.mesh().bounds().unwrap().size() - expected).len() < 1e-5);
        }
    }
}
