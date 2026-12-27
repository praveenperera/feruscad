//! Readback at file precision and transfer of names, materials and shared meshes

use feruscad_exchange::{Outcome, Policy, Selection, Session, Target};
use feruscad_files::{
    FileUnit, RoundFaces, StepChild, StepGroup, StepPart, StepSchema, ThreeMfObject, read_glb,
    read_obj, read_stl, read_threemf, read_threemf_scene, write_glb, write_step, write_threemf,
};
use feruscad_kernel::{
    Affine, BoxPosition, Loop, ORIGIN, Painted, Placement, Profile, Tolerance, block, extrude, v2,
    v3,
};
use serde_json::Value;

use super::{convert, glb_json, mesh_session, open, step};

fn step_model(shape: &Painted, places: &[Affine]) -> Session {
    let group = StepGroup {
        children: vec![StepChild::Part(StepPart {
            name: "block".parse().unwrap(),
            shape,
            places: places.iter().map(|&p| Placement::new(p).unwrap()).collect(),
        })],
        ..StepGroup::default()
    };
    let text = write_step(&group, RoundFaces::Exact, StepSchema::Ap242)
        .unwrap()
        .into_text();
    open(text.as_bytes())
}

#[test]
fn local_glb_rounding_precedes_placement_near_the_origin() {
    for x in [500.123, 1000., 5000.] {
        let solid = block(v3(10., 10., 10.), BoxPosition::Corner(v3(x, 0., 0.))).unwrap();
        let s = step_model(&solid.painted(), &[Affine::shift(v3(-x, 0., 0.))]);
        let (glb, _) = convert(&s, Selection::Whole, Target::Glb);
        let file = read_glb(&glb, FileUnit::Meter).unwrap();
        let bounds = file.parts[0].mesh.mesh().bounds().unwrap();
        assert!(
            bounds.low.len() < 0.0005 && (bounds.high - v3(10., 10., 10.)).len() < 0.0005,
            "{bounds:?}"
        );
    }
}

fn bevel(width: f64) -> Painted {
    let outline = Loop::polygon(&[
        v2(width, 0.),
        v2(10., 0.),
        v2(10., 10.),
        v2(0., 10.),
        v2(0., width),
    ])
    .unwrap();
    let solid = extrude(&Profile::new(outline).unwrap(), 10., Tolerance::STANDARD).unwrap();
    assert_eq!(solid.triangle_count(), 16);
    solid.painted()
}

#[test]
fn step_to_stl_counts_the_facets_left_after_rounding() {
    for (width, offset) in [(0.00002, 1000.), (0.0005, 20000.)] {
        let s = step_model(
            &bevel(width),
            &[Affine::shift(v3(offset, offset, 0.)), Affine::IDENTITY],
        );
        let (stl, _) = convert(&s, Selection::Whole, Target::StlBinary);
        let mesh = read_stl(&stl, FileUnit::Millimeter).unwrap();
        assert_eq!(mesh.triangles().len(), 12 + 16);
        assert!((mesh.volume() - 2000.).abs() < 0.001);
    }
}

fn placed_bevel() -> Session {
    let bytes = write_threemf(&[ThreeMfObject {
        shape: &bevel(0.0005),
        name: "edge",
        places: &[Affine::shift(v3(20000., 20000., 0.)), Affine::IDENTITY],
    }])
    .unwrap();
    open(&bytes)
}

#[test]
fn obj_checks_the_emitted_count_of_each_copy() {
    let (obj, report) = convert(&placed_bevel(), Selection::Whole, Target::Obj);
    assert_reduced_copy(&report);
    let parts = read_obj(&obj, FileUnit::Millimeter).unwrap();
    assert_eq!(
        parts
            .iter()
            .map(|p| p.mesh.triangles().len())
            .collect::<Vec<_>>(),
        [12, 16]
    );
}

#[test]
fn stl_slices_the_emitted_facets_of_each_copy() {
    let (stl, report) = convert(&placed_bevel(), Selection::Whole, Target::StlBinary);
    assert_reduced_copy(&report);
    assert_eq!(stl.len(), 84 + 50 * 28);
}

fn assert_reduced_copy(report: &Value) {
    let changes: Vec<_> = report["transfers"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["reason"] == "float32_triangles_collapsed")
        .collect();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["item"], "mesh-1");
    assert_eq!(changes[0]["outcome"], "approximated");
    assert_eq!(
        changes[0]["consequence"],
        "Rounding reduced one copy from 16 triangles to 12"
    );
}

const APPEARANCE: &[u8] = include_bytes!("../fixtures/appearance.3mf");

fn reported(report: &Value, item: &str, property: &str, outcome: &str) -> bool {
    report["transfers"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["item"] == item && t["property"] == property && t["outcome"] == outcome)
}

#[test]
fn three_mf_reports_gradient_flattening_and_texture_loss_separately() {
    let s = open(APPEARANCE);
    assert_eq!(s.inspect().definitions.known, 2);
    for target in [Target::Threemf, Target::Glb] {
        let (_, report) = convert(&s, Selection::Whole, target);
        assert!(reported(&report, "mesh-1", "color", "approximated"));
        assert!(!reported(&report, "mesh-1", "color", "preserved"));
        assert!(reported(&report, "mesh-2", "appearance", "unsupported"));
        assert!(!reported(&report, "mesh-2", "color", "approximated"));
    }
}

#[test]
fn three_mf_reports_neutral_fill_only_for_partial_color() {
    let (bytes, report) = convert(&open(APPEARANCE), Selection::Whole, Target::Threemf);
    assert!(
        report["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["item"] == "mesh-2"
                && t["property"] == "appearance"
                && t["outcome"] == "translated"
                && t["reason"] == "unpainted_faces_light_gray")
    );
    assert!(!reported(&report, "mesh-1", "appearance", "translated"));
    let file = read_threemf(&bytes).unwrap();
    let gray = Some("#C8C8C8".parse().unwrap());
    assert_eq!(
        file.parts[1]
            .mesh
            .colors()
            .iter()
            .filter(|&&c| c == gray)
            .count(),
        3
    );
}

fn check_name(source: &Session, expected: &str) {
    let plan = source
        .plan(
            source.select(Selection::Whole).unwrap(),
            Target::Threemf,
            Policy::Standard,
        )
        .unwrap();
    assert!(
        plan.report()
            .transfers()
            .iter()
            .any(|t| t.property == "name"
                && t.outcome == Outcome::Translated
                && t.reason == "part_name_sanitized")
    );
    let planned = serde_json::to_value(plan.report()).unwrap();
    let mut out = Vec::new();
    let done = plan.execute(&mut out, |_| {}).unwrap();
    assert_eq!(
        serde_json::to_value(done.report()).unwrap()["transfers"],
        planned["transfers"]
    );
    assert_eq!(read_threemf(&out).unwrap().parts[0].name, expected);
}

#[test]
fn step_newline_is_cleaned_before_three_mf_planning() {
    let text = step::boxes(1).replace("'block'", r"'left\X\0Atop'");
    let source = open(text.as_bytes());
    assert_eq!(source.inspect().items[0].name, "left\ntop");
    check_name(&source, "left_top");
}

#[test]
fn obj_tab_and_long_unicode_names_are_cleaned_for_three_mf() {
    let (obj, _) = convert(
        &open(step::boxes(1).as_bytes()),
        Selection::Whole,
        Target::Obj,
    );
    let obj = String::from_utf8(obj).unwrap();
    for (label, expected) in [
        ("left\ttop".to_owned(), "left_top".to_owned()),
        ("a\u{fffe}b\u{ffff}c".to_owned(), "a_b_c".to_owned()),
        (format!("{}é", "x".repeat(999)), "x".repeat(999)),
    ] {
        let text = obj.replace("o block\n", &format!("o {label}\n"));
        check_name(
            &mesh_session(text.as_bytes(), Target::Obj, FileUnit::Millimeter),
            &expected,
        );
    }
}

fn bolts() -> Session {
    let shape = block(v3(1., 2., 3.), BoxPosition::Corner(ORIGIN))
        .unwrap()
        .painted();
    let group = StepGroup {
        children: (0..3)
            .map(|i| {
                StepChild::Part(StepPart {
                    name: format!("bolt {i}").parse().unwrap(),
                    shape: &shape,
                    places: vec![Placement::shift(v3(5. * f64::from(i), 0., 0.)).unwrap()],
                })
            })
            .collect(),
        ..StepGroup::default()
    };
    let file = write_glb(&group).unwrap();
    assert_eq!(file.meshes, 1);
    open(file.bytes())
}

#[test]
fn glb_and_obj_keep_each_node_name_without_splitting_the_mesh() {
    let s = bolts();
    let (bytes, _) = convert(&s, Selection::Whole, Target::Glb);
    assert_eq!(glb_json(&bytes)["meshes"].as_array().unwrap().len(), 1);
    let glb = read_glb(&bytes, FileUnit::Meter).unwrap();
    let (bytes, _) = convert(&s, Selection::Whole, Target::Obj);
    let obj = read_obj(&bytes, FileUnit::Millimeter).unwrap();
    for (i, label) in ["bolt 0", "bolt 1", "bolt 2"].iter().enumerate() {
        assert_eq!(glb.parts[i].name, *label);
        assert_eq!(obj[i].name, *label);
    }
    let (one, _) = convert(&s, Selection::Subset(vec!["mesh-1.3".into()]), Target::Glb);
    assert_eq!(
        read_glb(&one, FileUnit::Meter).unwrap().parts[0].name,
        "bolt 2"
    );
}

#[test]
fn three_mf_uses_one_shared_name_and_reports_renamed_copies() {
    let s = bolts();
    let (bytes, report) = convert(&s, Selection::Whole, Target::Threemf);
    let scene = read_threemf_scene(&bytes).unwrap();
    assert_eq!(scene.instances.len(), 3);
    assert!(
        scene
            .instances
            .iter()
            .all(|p| p.definition == scene.instances[0].definition && p.name == "bolt 0")
    );
    assert!(reported(&report, "mesh-1", "instances", "preserved"));
    assert!(reported(&report, "mesh-1", "name", "translated"));
    assert_eq!(s.inspect().definitions.known, 1);
    assert_eq!(s.inspect().occurrences.known, 3);
}

#[test]
fn touching_stl_parts_keep_their_inner_cavities() {
    let cube =
        |x, y, z, size| block(v3(size, size, size), BoxPosition::Corner(v3(x, y, z))).unwrap();
    let hollow = cube(0., 0., 0., 10.)
        .cut(&cube(1., 1., 1., 8.))
        .unwrap()
        .painted();
    let solid = cube(10., 0., 0., 10.).painted();
    let input = write_threemf(&[
        ThreeMfObject {
            name: "hollow",
            shape: &hollow,
            places: &[Affine::IDENTITY],
        },
        ThreeMfObject {
            name: "solid",
            shape: &solid,
            places: &[Affine::IDENTITY],
        },
    ])
    .unwrap();
    let (stl, _) = convert(&open(&input), Selection::Whole, Target::StlBinary);
    let s = mesh_session(&stl, Target::StlBinary, FileUnit::Millimeter);
    assert_eq!(s.inspect().definitions.known, 1, "{:?}", s.inspect());
    let (bytes, _) = convert(&s, Selection::Whole, Target::Threemf);
    let mut volumes = read_threemf(&bytes)
        .unwrap()
        .parts
        .iter()
        .map(|p| p.mesh.mesh().volume())
        .collect::<Vec<_>>();
    volumes.sort_by(f64::total_cmp);
    assert_eq!(volumes, [488., 1000.]);
}

#[test]
fn touching_stl_rejects_an_inward_shell_outside_both_boxes() {
    let source = step::boxes_at([ORIGIN, v3(1., 0., 0.), v3(3., 0., 0.)]);
    let (mut stl, _) = convert(
        &open(source.as_bytes()),
        Selection::Whole,
        Target::StlBinary,
    );
    // reverse the last box by exchanging two vertices of each binary facet
    assert_eq!(stl.len(), 84 + 36 * 50);
    for facet in stl[84 + 24 * 50..].as_chunks_mut::<50>().0 {
        facet[12..36].rotate_left(12);
    }
    let s = mesh_session(&stl, Target::StlBinary, FileUnit::Millimeter);
    assert_eq!(s.inspect().definitions.incomplete, 1);
    assert!(s.inspect().items[0].missing.is_some());
    assert!(s.select(Selection::Whole).is_err());
}
