//! Readback at file precision and transfer of names, materials and shared meshes

use feruscad_exchange::{Outcome, Policy, Selection, Session, Target};
use feruscad_files::{
    FileUnit, RoundFaces, StepChild, StepGroup, StepPart, StepSchema, ThreeMfObject, read_glb,
    read_obj, read_stl, read_threemf, read_threemf_scene, write_glb, write_step, write_stl_text,
    write_threemf,
};
use feruscad_kernel::{
    Affine, BoxPosition, Loop, ORIGIN, Painted, Placement, Profile, Tolerance, V3, block, extrude,
    v2, v3,
};
use serde_json::{Value, json};

use super::{convert, glb_json, mesh_session, open, step, with_scene};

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
    assert_eq!(s.inspect().definitions.known, 3);
    for target in [Target::Threemf, Target::Glb] {
        let (_, report) = convert(&s, Selection::Whole, target);
        assert!(reported(&report, "mesh-1", "color", "approximated"));
        assert!(!reported(&report, "mesh-1", "color", "preserved"));
        assert!(reported(&report, "mesh-2", "appearance", "unsupported"));
        assert!(!reported(&report, "mesh-2", "color", "approximated"));
    }
}

#[test]
fn three_mf_color_preservation_requires_resolved_corner_paints() {
    use std::io::{Cursor, Write};
    use zip::{ZipWriter, write::SimpleFileOptions};

    for (properties, resolved) in [
        (r#"pid="2" p1="0" p2="999999999""#, false),
        (r#"pid="2" p1="0" p2="1""#, true),
        (r#"pid="7""#, false),
        (r#"pid="3" p3="0""#, false),
        (r#"pid="2""#, true),
        ("", true),
    ] {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("3D/3dmodel.model", SimpleFileOptions::default())
            .unwrap();
        write!(
            zip,
            r##"<model><resources>
              <colorgroup id="2"><color color="#00FF00"/><color color="#00ff00FF"/></colorgroup>
              <colorgroup id="3"><color color="#FF0000"/></colorgroup>
              <object id="1" pid="2" pindex="0"><mesh><vertices>
                <vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/>
                <vertex x="0" y="1" z="0"/><vertex x="0" y="0" z="1"/>
              </vertices><triangles>
                <triangle v1="0" v2="2" v3="1" {properties}/>
                <triangle v1="0" v2="1" v3="3"/>
                <triangle v1="0" v2="3" v3="2"/>
                <triangle v1="1" v2="2" v3="3"/>
              </triangles></mesh></object>
            </resources><build><item objectid="1"/></build></model>"##
        )
        .unwrap();
        let session = open(&zip.finish().unwrap().into_inner());
        for target in [Target::Threemf, Target::Glb] {
            let (bytes, report) = convert(&session, Selection::Whole, target);
            assert_eq!(
                reported(&report, "mesh-1", "appearance", "unsupported"),
                !resolved
            );
            assert_eq!(reported(&report, "mesh-1", "color", "preserved"), resolved);
            assert!(!reported(&report, "mesh-1", "color", "approximated"));
            let green = Some("#00FF00".parse().unwrap());
            assert_eq!(output_meshes(&bytes, target)[0].colors(), &[green; 4]);
        }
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

fn positions<'a>(glb: &'a mut [u8], scene: &Value) -> &'a mut [u8] {
    let accessor = &scene["accessors"][scene["meshes"][0]["primitives"][0]["attributes"]["POSITION"]
        .as_u64()
        .unwrap() as usize];
    let view = &scene["bufferViews"][accessor["bufferView"].as_u64().unwrap() as usize];
    let start = 28
        + u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize
        + view["byteOffset"].as_u64().unwrap() as usize
        + accessor["byteOffset"].as_u64().unwrap() as usize;
    let len = accessor["count"].as_u64().unwrap() as usize * 12;
    &mut glb[start..start + len]
}

#[test]
fn millimeter_vertices_under_a_glb_root_scale_keep_their_size() {
    let cube = block(v3(1200., 1200., 1200.), BoxPosition::Corner(ORIGIN))
        .unwrap()
        .painted();
    let (mut glb, _) = convert(
        &step_model(&cube, &[Affine::IDENTITY, Affine::shift(v3(2000., 0., 0.))]),
        Selection::Whole,
        Target::Glb,
    );
    let mut scene = glb_json(&glb);
    for word in positions(&mut glb, &scene).as_chunks_mut::<4>().0 {
        *word = (f32::from_le_bytes(*word) * 1000.).to_le_bytes();
    }
    scene["nodes"][0]["scale"] = json!([0.001, 0.001, 0.001]);
    scene["nodes"][2]["translation"] = json!([2000., 0., 0.]);
    let input = with_scene(&glb, &scene);
    let (output, _) = convert(&open(&input), Selection::Whole, Target::Threemf);
    let copies = read_threemf_scene(&output).unwrap().instances;
    assert_eq!(copies.len(), 2);
    assert_eq!(copies[0].definition, copies[1].definition);
    let bounds = read_threemf(&output).unwrap().parts[1]
        .mesh
        .mesh()
        .bounds()
        .unwrap();
    assert!(
        (bounds.high - v3(3200., 1200., 1200.)).len() < 0.001,
        "{bounds:?}"
    );
    scene["nodes"][2]["translation"] = json!([1000000., 0., 0.]);
    assert!(feruscad_files::read_glb_instances(&with_scene(&glb, &scene)).is_err());
}

#[test]
fn transparent_materials_report_lost_opacity_and_labels() {
    let (glb, _) = convert(
        &open(step::boxes(1).as_bytes()),
        Selection::Whole,
        Target::Glb,
    );
    let mut scene = glb_json(&glb);
    let mat = &mut scene["materials"][0];
    mat["name"] = json!("PETG Clear");
    mat["alphaMode"] = json!("BLEND");
    mat["pbrMetallicRoughness"]["baseColorFactor"][3] = json!(0.1);
    for (session, id) in [
        (open(&with_scene(&glb, &scene)), "mesh-1"),
        (open(APPEARANCE), "mesh-3"),
    ] {
        for target in [Target::Threemf, Target::Glb] {
            let (_, report) = convert(&session, Selection::Whole, target);
            assert!(reported(&report, id, "opacity", "unsupported"));
            assert!(reported(&report, id, "material_name", "unsupported"));
            assert!(reported(&report, id, "color", "approximated"));
            assert!(!reported(&report, id, "color", "preserved"));
        }
    }
    assert!(
        !open(&glb)
            .inspect()
            .transfers
            .iter()
            .any(|t| matches!(t.property, "material_name" | "opacity"))
    );
}

#[test]
fn absent_glb_material_is_distinct_from_vertex_colors() {
    let (glb, _) = convert(
        &open(step::boxes(1).as_bytes()),
        Selection::Whole,
        Target::Glb,
    );
    let mut scene = glb_json(&glb);
    scene.as_object_mut().unwrap().remove("materials");
    scene["meshes"][0]["primitives"][0]
        .as_object_mut()
        .unwrap()
        .remove("material");
    let has_loss = |scene: &Value| {
        open(&with_scene(&glb, scene))
            .inspect()
            .transfers
            .iter()
            .any(|t| t.property == "appearance" && t.outcome == Outcome::Unsupported)
    };
    assert!(!has_loss(&scene));
    scene["meshes"][0]["primitives"][0]["attributes"]["COLOR_0"] = json!(0);
    assert!(has_loss(&scene));
}

#[test]
fn rounded_three_mf_rotations_share_a_glb_mesh_but_stretches_do_not() {
    let shape = block(v3(1., 2., 3.), BoxPosition::Corner(ORIGIN))
        .unwrap()
        .painted();
    // match a 45-degree rotation written with six or eight decimal places
    let cosine = std::f64::consts::FRAC_1_SQRT_2;
    let rounded = |digits| format!("{cosine:.digits$}").parse::<f64>().unwrap();
    for (c, shared) in [(rounded(6), true), (rounded(8), true), (0.75, false)] {
        let at = Affine {
            x: v3(c, c, 0.),
            y: v3(-c, c, 0.),
            ..Affine::IDENTITY
        };
        let file = write_threemf(&[ThreeMfObject {
            name: "rotated",
            shape: &shape,
            places: &[Affine::IDENTITY, at],
        }])
        .unwrap();
        let (glb, report) = convert(&open(&file), Selection::Whole, Target::Glb);
        assert_eq!(
            glb_json(&glb)["meshes"].as_array().unwrap().len(),
            if shared { 1 } else { 2 }
        );
        assert_eq!(
            reported(&report, "mesh-1", "instances", "preserved"),
            shared
        );
        assert_eq!(
            reported(&report, "mesh-1", "rotation", "approximated"),
            shared
        );
        let high = read_glb(&glb, FileUnit::Meter).unwrap().parts[1]
            .mesh
            .mesh()
            .bounds()
            .unwrap()
            .high;
        assert!((high - v3(c, 3. * c, 3.)).len() < 0.00001);
    }
}

#[test]
fn text_stl_keeps_its_label_and_an_unnamed_mesh_has_no_preserved_label() {
    let shape = block(v3(1., 2., 3.), BoxPosition::Corner(ORIGIN)).unwrap();
    let stl = write_stl_text(&[shape], &"left bracket".parse().unwrap()).unwrap();
    for name in ["left bracket", ""] {
        let input = stl.replace("left bracket", name);
        let s = mesh_session(input.as_bytes(), Target::StlBinary, FileUnit::Millimeter);
        let (out, report) = convert(&s, Selection::Whole, Target::Threemf);
        assert_eq!(read_threemf(&out).unwrap().parts[0].name, name);
        assert_eq!(
            reported(&report, "mesh-1", "name", "preserved"),
            !name.is_empty()
        );
    }
}

#[test]
fn a_long_label_is_reported_once_for_five_hundred_placements() {
    let input = step::boxes(500).replace("'block'", &format!("'{}'", "a".repeat(80)));
    let s = open(input.as_bytes());
    assert_eq!(s.inspect().occurrences.known, 500);
    for target in [Target::Glb, Target::Obj] {
        let plan = s
            .plan(
                s.select(Selection::Whole).unwrap(),
                target,
                Policy::Standard,
            )
            .unwrap();
        assert_eq!(
            plan.report()
                .transfers()
                .iter()
                .filter(|t| t.reason == "part_name_sanitized")
                .count(),
            1
        );
    }
}

// mesh-1 has two touching cubes in one object, mesh-2 has a fine ridge and
// two placement scales, mesh-3 overrides its transparent default on every face
const BODIES: &[u8] = include_bytes!("../fixtures/bodies.3mf");

fn only(id: &str) -> Selection {
    Selection::Subset(vec![id.to_owned()])
}

fn output_meshes(data: &[u8], target: Target) -> Vec<feruscad_files::ColoredMesh> {
    match target {
        Target::Threemf => read_threemf(data)
            .unwrap()
            .parts
            .into_iter()
            .map(|part| part.mesh)
            .collect(),
        Target::Glb => read_glb(data, FileUnit::Meter)
            .unwrap()
            .parts
            .into_iter()
            .map(|part| part.mesh)
            .collect(),
        Target::Obj => read_obj(data, FileUnit::Millimeter)
            .unwrap()
            .into_iter()
            .map(|part| part.mesh.into())
            .collect(),
        Target::StlBinary => vec![read_stl(data, FileUnit::Millimeter).unwrap().into()],
        _ => unreachable!(),
    }
}

#[test]
fn touching_cubes_in_one_mesh_keep_both_shells_and_their_face_colors() {
    let core = open(BODIES);
    assert_eq!(core.inspect().items[0].missing, None);
    let (obj, _) = convert(&core, only("mesh-1"), Target::Obj);
    let one = format!(
        "o both\n{}",
        String::from_utf8(obj).unwrap().replace("o joined\n", "")
    );
    let obj = mesh_session(one.as_bytes(), Target::Obj, FileUnit::Millimeter);
    assert_eq!(obj.inspect().definitions.known, 1);

    // combine the two primitive lists into one GLB mesh at the same origin
    let (glb, _) = convert(&core, only("mesh-1"), Target::Glb);
    let mut scene = glb_json(&glb);
    let second = scene["meshes"].as_array_mut().unwrap().pop().unwrap();
    scene["meshes"][0]["primitives"]
        .as_array_mut()
        .unwrap()
        .extend(second["primitives"].as_array().unwrap().iter().cloned());
    scene["nodes"][2].as_object_mut().unwrap().remove("mesh");
    let glb = open(&with_scene(&glb, &scene));
    assert_eq!(glb.inspect().definitions.known, 1);
    for (session, painted) in [(&core, true), (&obj, false), (&glb, true)] {
        for target in super::MESH_TARGETS {
            let (data, _) = convert(session, only("mesh-1"), target);
            let bodies = output_meshes(&data, target);
            assert_eq!(
                bodies.len(),
                if matches!(target, Target::StlBinary) {
                    1
                } else {
                    2
                }
            );
            let volume: f64 = bodies.iter().map(|p| p.mesh().volume()).sum();
            assert!((volume - 2.).abs() < 0.00001);
            let colors: Vec<_> = bodies
                .iter()
                .flat_map(|p| p.colors().iter().copied())
                .collect();
            assert_eq!(colors.len(), 24);
            if painted && matches!(target, Target::Glb | Target::Threemf) {
                for (rgb, count) in [("#00FF00", 6), ("#0000FF", 18)] {
                    let tint = Some(rgb.parse().unwrap());
                    assert_eq!(colors.iter().filter(|&&c| c == tint).count(), count);
                }
            }
        }
    }
}

#[test]
fn three_mf_uses_one_physical_basis_for_scaled_ridge_copies() {
    let session = open(BODIES);
    let (core, _) = convert(&session, only("mesh-2"), Target::Threemf);
    let copies = read_threemf_scene(&core).unwrap().instances;
    assert_eq!(copies.len(), 2);
    assert_eq!(copies[0].definition, copies[1].definition);
    assert_eq!(copies[0].place, Affine::IDENTITY);
    assert_eq!(copies[1].place.x, v3(2., 0., 0.));
    assert_eq!(copies[1].place.origin, v3(20., 0., 0.));
    for target in super::MESH_TARGETS {
        let (data, _) = convert(&session, only("mesh-2.1"), target);
        let meshes = output_meshes(&data, target);
        let mesh = meshes[0].mesh();
        assert_eq!(mesh.triangles().len(), 28);
        assert!((mesh.volume() - 120.0032).abs() < 0.0001);
        assert!((mesh.bounds().unwrap().high - v3(10., 3.04, 4.)).len() < 0.00001);
    }
}

#[test]
fn three_mf_out_of_reach_copy_fails_during_inspection() {
    use feruscad_exchange::{Exchange, Inputs, Limits};
    let bytes = include_bytes!("../fixtures/far-copy.3mf");
    assert!(read_threemf(bytes).is_err());
    assert!(read_threemf_scene(bytes).is_err());
    let error = Exchange::open(Inputs::new("far.3mf", bytes), Limits::default()).unwrap_err();
    assert!(error.to_string().contains("1 km"), "{error}");
}

#[test]
fn unused_three_mf_object_paint_does_not_change_the_report() {
    let session = open(BODIES);
    let (bytes, report) = convert(&session, only("mesh-3"), Target::Threemf);
    assert!(reported(&report, "mesh-3", "color", "preserved"));
    assert!(!reported(&report, "mesh-3", "color", "approximated"));
    for property in ["opacity", "material_name"] {
        assert!(!reported(&report, "mesh-3", property, "unsupported"));
    }
    let green = Some("#00FF00".parse().unwrap());
    assert_eq!(
        read_threemf(&bytes).unwrap().parts[0].mesh.colors(),
        &[green; 12]
    );
}

#[test]
fn obj_reports_vertex_colors_and_named_groups_but_not_weights() {
    let (bytes, _) = convert(
        &open(step::boxes(1).as_bytes()),
        Selection::Whole,
        Target::Obj,
    );
    let text = String::from_utf8(bytes).unwrap();
    for (extra, group, lost) in [
        ("1 0 0", "left_bracket", true),
        ("1 0 0 0.2", "left_bracket", true),
        ("1", "# comment", false),
    ] {
        let mut input = format!("g {group}\n");
        for line in text.lines() {
            input.push_str(line);
            if line.starts_with("v ") {
                input.push(' ');
                input.push_str(extra);
            }
            input.push('\n');
        }
        let session = mesh_session(input.as_bytes(), Target::Obj, FileUnit::Millimeter);
        assert_eq!(session.inspect().definitions.known, 1);
        for reason in ["obj_vertex_colors_omitted", "obj_groups_omitted"] {
            assert_eq!(
                session
                    .inspect()
                    .transfers
                    .iter()
                    .any(|t| t.reason == reason && t.outcome == Outcome::Unsupported),
                lost
            );
        }
    }
}

#[test]
fn seven_digit_glb_matrix_keeps_three_nodes_on_one_mesh() {
    let (data, _) = convert(
        &open(step::boxes(3).as_bytes()),
        Selection::Whole,
        Target::Glb,
    );
    let mut scene = glb_json(&data);
    let cosine = std::f64::consts::FRAC_1_SQRT_2;
    let c = format!("{cosine:.7}").parse::<f64>().unwrap();
    scene["nodes"][2] =
        json!({"name":"turned","mesh":0,"matrix":[c,0.,-c,0.,0.,1.,0.,0.,c,0.,c,0.,0.01,0.,0.,1.]});
    let (bytes, report) = convert(
        &open(&with_scene(&data, &scene)),
        Selection::Whole,
        Target::Glb,
    );
    assert_eq!(glb_json(&bytes)["meshes"].as_array().unwrap().len(), 1);
    let placed = read_glb(&bytes, FileUnit::Meter).unwrap().parts;
    assert_eq!(placed.len(), 3);
    assert!(
        (placed[1].mesh.mesh().bounds().unwrap().high - v3(10. + c, 3. * c, 3.)).len() < 0.00001
    );
    assert!(reported(&report, "mesh-1", "instances", "preserved"));
    assert!(
        report["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["reason"] == "rounded_rotation_normalized"
                && t["consequence"].as_str().unwrap().contains("GLB"))
    );
}

#[test]
fn a_single_stl_item_reports_its_facts_once_for_five_hundred_bodies() {
    let (data, _) = convert(
        &open(step::boxes(500).as_bytes()),
        Selection::Whole,
        Target::StlBinary,
    );
    let session = mesh_session(&data, Target::StlBinary, FileUnit::Millimeter);
    assert_eq!(session.inspect().definitions.known, 1);
    for target in [Target::Threemf, Target::Glb] {
        let (bytes, report) = convert(&session, Selection::Whole, target);
        let facts: Vec<_> = report["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["item"] == "mesh-1")
            .collect();
        assert_eq!(
            facts
                .iter()
                .filter(|t| t["property"] == "surface_geometry")
                .count(),
            1
        );
        assert_eq!(
            facts
                .iter()
                .filter(|t| t["reason"] == "separate_closed_bodies")
                .count(),
            1
        );
        let mut unique = std::collections::HashSet::new();
        assert!(facts.iter().all(|t| unique.insert(t.to_string())));
        assert_eq!(output_meshes(&bytes, target).len(), 500);
    }
}

fn check_rebased_copies(input: &[u8], target: Target) {
    let direct = output_meshes(input, target);
    let session = open(input);
    assert_eq!(session.inspect().definitions.known, 1);
    let (bytes, _) = convert(&session, Selection::Whole, Target::Threemf);
    let scene = read_threemf_scene(&bytes).unwrap();
    assert_eq!(scene.instances.len(), 2);
    assert_eq!(scene.instances[0].definition, scene.instances[1].definition);
    let converted = output_meshes(&bytes, Target::Threemf);
    assert_eq!((direct.len(), converted.len()), (2, 2));
    for (i, (source, copy)) in direct.iter().zip(&converted).enumerate() {
        let bounds = source.mesh().bounds().unwrap();
        assert_eq!(bounds.low, v3(i as f64 * 2000., 0., 0.));
        assert_eq!(bounds.size(), v3(1000., 1000., 1000.));
        assert_eq!(copy.mesh().bounds().unwrap(), bounds);
    }
}

fn two_cubes() -> Vec<u8> {
    let cube = block(v3(1000., 1000., 1000.), BoxPosition::Corner(ORIGIN))
        .unwrap()
        .painted();
    convert(
        &step_model(&cube, &[Affine::IDENTITY, Affine::shift(v3(2000., 0., 0.))]),
        Selection::Whole,
        Target::Glb,
    )
    .0
}

#[test]
fn glb_uses_placed_bounds_for_a_distant_shared_mesh() {
    let mut glb = two_cubes();
    let mut scene = glb_json(&glb);
    for point in positions(&mut glb, &scene).as_chunks_mut::<12>().0 {
        let x = f32::from_le_bytes(point[..4].try_into().unwrap());
        point[..4].copy_from_slice(&(x + 1100.).to_le_bytes());
    }
    scene["accessors"][0]["min"][0] = json!(1100.);
    scene["accessors"][0]["max"][0] = json!(1101.);
    scene["nodes"][1]["translation"] = json!([-1100., 0., 0.]);
    scene["nodes"][2]["translation"] = json!([-1098., 0., 0.]);
    check_rebased_copies(&with_scene(&glb, &scene), Target::Glb);
    scene["nodes"][2]["translation"] = json!([0., 0., 0.]);
    assert!(feruscad_files::read_glb_instances(&with_scene(&glb, &scene)).is_err());
}

#[test]
fn three_mf_uses_placed_bounds_for_a_distant_shared_mesh() {
    use std::io::{Cursor, Write};
    use zip::{ZipWriter, write::SimpleFileOptions};

    let file = |second| {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("3D/3dmodel.model", SimpleFileOptions::default())
            .unwrap();
        write!(zip, r#"<model unit="meter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
          <resources><object id="1" type="model"><mesh><vertices>
          <vertex x="1100" y="0" z="0"/><vertex x="1101" y="0" z="0"/>
          <vertex x="1100" y="1" z="0"/><vertex x="1100" y="0" z="1"/>
          </vertices><triangles>
          <triangle v1="0" v2="2" v3="1"/><triangle v1="0" v2="1" v3="3"/>
          <triangle v1="0" v2="3" v3="2"/><triangle v1="1" v2="2" v3="3"/>
          </triangles></mesh></object></resources><build>
          <item objectid="1" transform="1 0 0 0 1 0 0 0 1 -1100 0 0"/>
          <item objectid="1" transform="1 0 0 0 1 0 0 0 1 {second} 0 0"/>
          </build></model>"#).unwrap();
        zip.finish().unwrap().into_inner()
    };
    check_rebased_copies(&file(-1098), Target::Threemf);
    assert!(read_threemf_scene(&file(0)).is_err());
}

#[test]
fn glb_keeps_an_explicit_scale_on_the_second_copy() {
    let glb = two_cubes();
    let mut scene = glb_json(&glb);
    scene["nodes"][2]["scale"] = json!([1.0000015, 1., 1.]);
    let input = with_scene(&glb, &scene);
    let (bytes, report) = convert(&open(&input), Selection::Whole, Target::Glb);
    assert!(!reported(&report, "mesh-1", "rotation", "approximated"));
    assert!(reported(&report, "mesh-1", "instances", "translated"));
    let source = output_meshes(&input, Target::Glb);
    let written = output_meshes(&bytes, Target::Glb);
    assert_eq!((source.len(), written.len()), (2, 2));
    for (i, (original, copy)) in source.iter().zip(&written).enumerate() {
        let bounds = original.mesh().bounds().unwrap();
        assert!((bounds.size().x - [1000., 1000.0015][i]).abs() < 1e-9);
        let actual = copy.mesh().bounds().unwrap();
        assert!((actual.low - bounds.low).len() < 0.0002);
        assert!((actual.high - bounds.high).len() < 0.0002);
    }
}

fn check_long_box_matrix(format: Target, cosine: f64, sine: f64, scale: f64) {
    let shape = block(v3(1000., 10., 10.), BoxPosition::Corner(ORIGIN))
        .unwrap()
        .painted();
    let x = cosine * scale;
    let y = sine * scale;
    let input = match format {
        Target::Threemf => {
            let at = Affine {
                x: v3(x, y, 0.),
                y: v3(-sine, cosine, 0.),
                ..Affine::IDENTITY
            };
            write_threemf(&[ThreeMfObject {
                name: "beam",
                shape: &shape,
                places: &[Affine::IDENTITY, at],
            }])
            .unwrap()
        }
        Target::Glb => {
            let (glb, _) = convert(
                &step_model(&shape, &[Affine::IDENTITY; 2]),
                Selection::Whole,
                Target::Glb,
            );
            let mut scene = glb_json(&glb);
            scene["nodes"][2] = json!({
                "mesh": 0,
                "matrix": [x, 0., -y, 0., 0., 1., 0., 0., sine, 0., cosine, 0., 0., 0., 0., 1.]
            });
            with_scene(&glb, &scene)
        }
        _ => unreachable!(),
    };
    let (output, report) = convert(&open(&input), Selection::Whole, Target::Glb);
    let copies = output_meshes(&output, Target::Glb);
    assert_eq!(copies.len(), 2);
    let bounds = copies[1].mesh().bounds().unwrap();
    let expected = v3(1000. * x, 1000. * y + 10. * cosine, 10.);
    assert!((bounds.low - v3(-10. * sine, 0., 0.)).len() < 0.0001);
    assert!((bounds.high - expected).len() < 0.0001, "{bounds:?}");
    assert!(reported(&report, "mesh-1", "instances", "translated"));
    assert!(!reported(&report, "mesh-1", "rotation", "approximated"));
}

fn rounded_3d_turn(angle: f64, round: fn(f64) -> f64) -> Affine {
    let turn = Affine::turn_x(17.)
        .then(Affine::turn_y(31.))
        .then(Affine::turn_z(angle));
    let axis = |v: V3| v3(round(v.x), round(v.y), round(v.z));
    Affine {
        x: axis(turn.x),
        y: axis(turn.y),
        z: axis(turn.z),
        origin: ORIGIN,
    }
}

fn float32(n: f64) -> f64 {
    f64::from(n as f32)
}

fn check_shared_rotations(shape: &Painted, places: &[Affine], tolerance: f64) {
    use feruscad_files::read_glb_placements;

    let input = write_threemf(&[ThreeMfObject {
        name: "rotated",
        shape,
        places,
    }])
    .unwrap();
    let (glb, report) = convert(&open(&input), Selection::Whole, Target::Glb);
    assert_eq!(glb_json(&glb)["meshes"].as_array().unwrap().len(), 1);
    assert!(reported(&report, "mesh-1", "instances", "preserved"));
    assert!(reported(&report, "mesh-1", "rotation", "approximated"));
    assert!(
        !report["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["reason"] == "non_rigid_transform_baked")
    );
    let (copies, skipped) = read_glb_placements(&glb, FileUnit::Meter).unwrap();
    assert_eq!((copies.len(), skipped), (places.len(), 0));
    let direct = read_threemf(&input).unwrap();
    assert_eq!(direct.parts.len(), copies.len());
    for (source, copy) in direct.parts.iter().zip(&copies) {
        assert_eq!(copy.triangles, shape.solid().triangle_count());
        let expected = source.mesh.mesh().bounds().unwrap();
        assert!((copy.bounds.low - expected.low).len() < tolerance);
        assert!((copy.bounds.high - expected.high).len() < tolerance);
    }
}

#[test]
fn rounded_3d_rotations_share_one_mesh_for_a_hundred_copies() {
    let shape = block(v3(0.5, 0.4, 0.3), BoxPosition::Center(ORIGIN))
        .unwrap()
        .painted();
    let six_digits = |n: f64| (n * 1e6).round() / 1e6;
    for round in [float32 as fn(f64) -> f64, six_digits] {
        let places: Vec<_> = (0..100)
            .map(|i| rounded_3d_turn(1.7 * f64::from(i), round))
            .collect();
        check_shared_rotations(&shape, &places, 1e-6);
    }
}

#[test]
fn rounded_3d_rotations_keep_fine_detail_far_from_the_origin() {
    let profile = Profile::new(Loop::regular(40., 5000).unwrap()).unwrap();
    let disc = extrude(&profile, 2., Tolerance::STANDARD)
        .unwrap()
        .painted();
    assert_eq!(disc.solid().triangle_count(), 19_996);
    let places = [5000., 20000., 50000.]
        .map(|x| rounded_3d_turn(43., float32).then(Affine::shift(v3(x, 0., 0.))));
    check_shared_rotations(&disc, &places, 1e-5);
}

#[test]
fn stretches_and_shears_beyond_the_movement_limit_are_baked() {
    let shape = block(v3(1000., 10., 10.), BoxPosition::Corner(ORIGIN))
        .unwrap()
        .painted();
    let rotation = Affine::turn_x(17.)
        .then(Affine::turn_y(31.))
        .then(Affine::turn_z(45.));
    let stretch = Affine::scale(1.0000015, 1., 1., ORIGIN);
    let shear = Affine {
        x: v3(1., 0.0000015, 0.),
        ..Affine::IDENTITY
    };
    for map in [stretch, shear] {
        let bytes = write_threemf(&[ThreeMfObject {
            name: "beam",
            shape: &shape,
            places: &[Affine::IDENTITY, map.then(rotation)],
        }])
        .unwrap();
        let (glb, report) = convert(&open(&bytes), Selection::Whole, Target::Glb);
        assert_eq!(glb_json(&glb)["meshes"].as_array().unwrap().len(), 2);
        assert!(reported(&report, "mesh-1", "instances", "translated"));
        assert!(!reported(&report, "mesh-1", "rotation", "approximated"));
    }
}

#[test]
fn three_mf_six_decimal_rotation_keeps_the_end_of_a_long_box() {
    check_long_box_matrix(Target::Threemf, 0.866025, 0.5, 1.);
}

#[test]
fn three_mf_truncated_rotation_keeps_the_end_of_a_long_box() {
    let truncated = (std::f64::consts::FRAC_1_SQRT_2 * 1e6).trunc() / 1e6;
    check_long_box_matrix(Target::Threemf, truncated, truncated, 1.);
}

#[test]
fn glb_six_decimal_rotation_keeps_the_end_of_a_long_box() {
    check_long_box_matrix(Target::Glb, 0.866025, 0.5, 1.);
}

#[test]
fn three_mf_keeps_a_small_stretch_along_a_rotated_axis() {
    let c = std::f64::consts::FRAC_1_SQRT_2;
    check_long_box_matrix(Target::Threemf, c, c, 1.0000015);
}

#[test]
fn glb_keeps_a_small_stretch_along_a_rotated_axis() {
    let c = std::f64::consts::FRAC_1_SQRT_2;
    check_long_box_matrix(Target::Glb, c, c, 1.0000015);
}

#[test]
fn three_mf_rebases_extreme_finite_vertices_without_flattening_the_other_axes() {
    use std::io::{Cursor, Write};
    use zip::{ZipWriter, write::SimpleFileOptions};

    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("3D/3dmodel.model", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(br#"<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
      <resources><object id="1" type="model"><mesh><vertices>
      <vertex x="1e308" y="0" z="0"/><vertex x="1.5e308" y="0" z="0"/>
      <vertex x="1e308" y="10" z="0"/><vertex x="1e308" y="0" z="10"/>
      </vertices><triangles>
      <triangle v1="0" v2="2" v3="1"/><triangle v1="0" v2="1" v3="3"/>
      <triangle v1="0" v2="3" v3="2"/><triangle v1="1" v2="2" v3="3"/>
      </triangles></mesh></object></resources><build>
      <item objectid="1" transform="1e-305 0 0 0 1 0 0 0 1 0 0 0"/>
      </build></model>"#).unwrap();
    let input = zip.finish().unwrap().into_inner();
    let direct = read_threemf(&input).unwrap().parts[0]
        .mesh
        .mesh()
        .bounds()
        .unwrap();
    assert!((direct.low - v3(1000., 0., 0.)).len() < 1e-9);
    assert!((direct.high - v3(1500., 10., 10.)).len() < 1e-9);
    let (bytes, _) = convert(&open(&input), Selection::Whole, Target::Threemf);
    let result = read_threemf(&bytes).unwrap().parts[0]
        .mesh
        .mesh()
        .bounds()
        .unwrap();
    assert!((result.low - direct.low).len() < 1e-9);
    assert!((result.high - direct.high).len() < 1e-9);
}

#[test]
fn mixed_rounded_3d_and_rigid_copies_share_one_mesh_in_threemf() {
    let profile = Profile::new(Loop::regular(40., 5000).unwrap()).unwrap();
    let disc = extrude(&profile, 2., Tolerance::STANDARD)
        .unwrap()
        .painted();
    assert_eq!(disc.solid().triangle_count(), 19_996);

    let under_one = (0..360)
        .map(|a| rounded_3d_turn(f64::from(a), float32))
        .find(|t| t.x.len().max(t.y.len()).max(t.z.len()) < 1.)
        .unwrap();
    let over_one = (0..360)
        .map(|a| rounded_3d_turn(f64::from(a), float32))
        .find(|t| t.x.len().min(t.y.len()).min(t.z.len()) > 1.)
        .unwrap();

    for first in [under_one, over_one] {
        let places = [
            first.then(Affine::shift(v3(5000., 0., 0.))),
            Affine::shift(v3(50000., 0., 0.)),
            Affine::IDENTITY,
        ];
        check_shared_rotations(&disc, &places, 1e-5);
    }

    let chip = block(v3(0.5, 0.4, 0.3), BoxPosition::Center(ORIGIN))
        .unwrap()
        .painted();
    let six_digits = |n: f64| (n * 1e6).round() / 1e6;
    let under_six = (0..360)
        .map(|a| rounded_3d_turn(f64::from(a), six_digits))
        .find(|t| t.x.len().max(t.y.len()).max(t.z.len()) < 1.)
        .unwrap();
    let over_six = (0..360)
        .map(|a| rounded_3d_turn(f64::from(a), six_digits))
        .find(|t| t.x.len().min(t.y.len()).min(t.z.len()) > 1.)
        .unwrap();
    for first in [under_six, over_six] {
        let places = [
            first.then(Affine::shift(v3(5000., 0., 0.))),
            Affine::shift(v3(50000., 0., 0.)),
            Affine::IDENTITY,
        ];
        check_shared_rotations(&chip, &places, 1e-5);
    }
}

#[test]
fn mixed_rounded_3d_and_rigid_copies_share_one_mesh_in_glb() {
    use feruscad_files::read_glb_placements;

    let profile = Profile::new(Loop::regular(40., 5000).unwrap()).unwrap();
    let disc = extrude(&profile, 2., Tolerance::STANDARD)
        .unwrap()
        .painted();
    let (glb, _) = convert(
        &step_model(&disc, &[Affine::IDENTITY; 4]),
        Selection::Whole,
        Target::Glb,
    );
    let under_one = (0..360)
        .map(|a| rounded_3d_turn(f64::from(a), float32))
        .find(|t| t.x.len().max(t.y.len()).max(t.z.len()) < 1.)
        .unwrap();
    let mut scene = glb_json(&glb);
    // In glTF Y-up space, node 1 gets the rounded 3D matrix and nodes 2..=4 stay rigid shifts
    scene["nodes"][1] = json!({
        "mesh": 0,
        "matrix": [
            under_one.x.x, under_one.x.y, under_one.x.z, 0.,
            under_one.y.x, under_one.y.y, under_one.y.z, 0.,
            under_one.z.x, under_one.z.y, under_one.z.z, 0.,
            5., 0., 0., 1.
        ]
    });
    scene["nodes"][2] = json!({ "mesh": 0, "translation": [20., 0., 0.] });
    scene["nodes"][3] = json!({ "mesh": 0, "translation": [50., 0., 0.] });
    scene["nodes"][4] = json!({ "mesh": 0 });
    let input = with_scene(&glb, &scene);

    let (output, report) = convert(&open(&input), Selection::Whole, Target::Glb);
    assert_eq!(glb_json(&output)["meshes"].as_array().unwrap().len(), 1);
    assert!(reported(&report, "mesh-1", "instances", "preserved"));
    assert!(reported(&report, "mesh-1", "rotation", "approximated"));
    assert!(
        !report["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["reason"] == "non_rigid_transform_baked")
    );
    let (copies, skipped) = read_glb_placements(&output, FileUnit::Meter).unwrap();
    assert_eq!((copies.len(), skipped), (4, 0));
    for copy in &copies {
        assert_eq!(copy.triangles, 19_996);
    }
}

#[test]
fn glb_millimeter_root_scale_shares_mesh_with_rounded_3d_matrix_child() {
    let shape = block(v3(20., 12., 8.), BoxPosition::Center(ORIGIN))
        .unwrap()
        .painted();
    let (glb, _) = convert(
        &step_model(&shape, &[Affine::IDENTITY; 2]),
        Selection::Whole,
        Target::Glb,
    );
    let six_digits = |n: f64| (n * 1e6).round() / 1e6;
    let turn = rounded_3d_turn(37., six_digits);
    let mut scene = glb_json(&glb);
    scene["nodes"][0]["scale"] = json!([0.001, 0.001, 0.001]);
    scene["nodes"][1] = json!({
        "mesh": 0,
        "matrix": [
            turn.x.x, turn.x.y, turn.x.z, 0.,
            turn.y.x, turn.y.y, turn.y.z, 0.,
            turn.z.x, turn.z.y, turn.z.z, 0.,
            0., 0., 0., 1.
        ]
    });
    scene["nodes"][2] = json!({ "mesh": 0, "translation": [40., 0., 0.] });
    let input = with_scene(&glb, &scene);

    let (output, report) = convert(&open(&input), Selection::Whole, Target::Glb);
    assert_eq!(glb_json(&output)["meshes"].as_array().unwrap().len(), 1);
    assert!(reported(&report, "mesh-1", "instances", "preserved"));
    assert!(reported(&report, "mesh-1", "rotation", "approximated"));
    assert!(
        !report["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["reason"] == "non_rigid_transform_baked")
    );
}
