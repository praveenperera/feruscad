//! Whole conversions through the worker, as a page asks for them

use feruscad_files::{
    FileUnit, PartName, RoundFaces, StepChild, StepGroup, StepPart, StepSchema, read_glb,
    read_step, write_step,
};
use feruscad_kernel::{
    Affine, BoxPosition, Color, Edge, LoftCourse, LoftOptions, Loop, Painted, Placement, Profile,
    RingOptions, RoundOptions, Section, Solid, Tolerance, block, cone, cylinder, loft_shaped,
    sphere, torus, v3,
};
use serde_json::{Value, json};

use super::{Name, Schema, Selected, write};
use crate::{Reply, Worker};

fn ask(worker: &mut Worker, request: &Value, input: &[u8]) -> (Value, Reply) {
    let reply = worker.dispatch(&serde_json::to_vec(request).unwrap(), input);
    (serde_json::from_slice(&reply.json).unwrap(), reply)
}

fn open(worker: &mut Worker, name: &str, bytes: &[u8]) -> Value {
    let request = json!({"op": "open", "name": name, "experimental": true});
    ask(worker, &request, bytes).0
}

fn job(file: &Value, op: &str, target: Value) -> Value {
    json!({"op": op, "handle": file["handle"], "selection": {"kind": "whole"}, "target": target})
}

/// Opens a file and converts all of it
fn convert(name: &str, bytes: &[u8], target: Value) -> (Value, Reply) {
    let mut worker = Worker::default();
    let file = open(&mut worker, name, bytes);
    assert!(file["handle"].is_u64(), "{file}");
    let (data, reply) = ask(&mut worker, &job(&file, "convert", target), &[]);
    assert_eq!(data["report"]["status"], "written", "{name}: {data}");
    assert_eq!(data["report"]["checks"]["output_readback"], "passed");
    (data, reply)
}

fn step(parts: &[(&str, &Painted, Vec<Placement>)]) -> Vec<u8> {
    let children = parts.iter().map(|(name, shape, places)| {
        StepChild::Part(StepPart {
            name: name.parse().unwrap(),
            shape,
            places: places.clone(),
        })
    });
    let group = StepGroup {
        name: PartName::default(),
        children: children.collect(),
    };
    let file = write_step(&group, RoundFaces::Exact, StepSchema::Ap242).unwrap();
    file.into_text().into_bytes()
}

fn brick() -> Solid {
    block(v3(10., 12., 16.), BoxPosition::Corner(v3(0., 0., 0.))).unwrap()
}

fn round() -> RoundOptions {
    RoundOptions::default()
}

fn loft() -> Solid {
    let radii = [8., 9.75, 10.5, 9.75, 8.];
    let sections: Vec<_> = radii
        .iter()
        .enumerate()
        .map(|(i, &r)| {
            let circle = Profile::new(Loop::circle(r).unwrap()).unwrap();
            Section::at_height(circle, i as f64 * 4.)
        })
        .collect();
    let options = LoftOptions {
        course: LoftCourse::SMOOTH,
        ..Default::default()
    };
    loft_shaped(&sections, &options).unwrap()
}

fn reasons(data: &Value) -> Vec<&str> {
    let transfers = data["report"]["transfers"].as_array().unwrap();
    transfers
        .iter()
        .filter_map(|t| t["reason"].as_str())
        .collect()
}

#[test]
fn every_kind_of_face_goes_to_both_forms_and_back() {
    let cavity = brick()
        .cut(&block(v3(2., 3., 4.), BoxPosition::Corner(v3(1., 1., 1.))).unwrap())
        .unwrap();
    let hyperbola = cone(5., 0., 10., round())
        .unwrap()
        .cut(&block(v3(20., 20., 20.), BoxPosition::Corner(v3(1., -10., -5.))).unwrap())
        .unwrap();
    let bored = brick()
        .cut(
            &cylinder(3., 40., round())
                .unwrap()
                .moved(Affine::shift(v3(5., 6., -5.)))
                .unwrap(),
        )
        .unwrap();
    for (label, solid) in [
        ("cavity", cavity),
        ("bored", bored),
        ("cylinder", cylinder(5., 10., round()).unwrap()),
        ("frustum", cone(6., 3., 10., round()).unwrap()),
        ("tip", cone(6., 0., 10., round()).unwrap()),
        ("ball", sphere(5., RingOptions::default()).unwrap()),
        ("ring", torus(8., 2., RingOptions::default()).unwrap()),
        ("hyperbola", hyperbola),
        ("loft", loft()),
    ] {
        let source = step(&[(label, &solid.painted(), vec![Placement::STILL])]);
        let mut volumes = Vec::new();
        for (format, schema) in [
            ("xt", "13006"),
            ("xb", "13006"),
            ("xt", "12006"),
            ("xb", "12006"),
        ] {
            let target = json!({"format": format, "schema": schema});
            let (data, made) = convert("part.step", &source, target);
            assert_eq!(data["preview_format"], "glb", "{label}: {data}");
            assert!(made.preview.starts_with(b"glTF"));
            assert!(reasons(&data).contains(&"exact_closed_solid"), "{label}");
            let head = String::from_utf8_lossy(&made.artifact[..700]).into_owned();
            assert!(head.contains("STATUS=unverified by a licensed Parasolid kernel"));
            assert!(head.contains(&format!("SCH_{}00000_{schema}", &schema[..2])));

            let (data, back) = convert("part.x", &made.artifact, json!({"format": "step"}));
            assert!(
                reasons(&data).contains(&"exact_closed_solid"),
                "{label}: {data}"
            );
            let model = read_step(&back.artifact, Tolerance::STANDARD).unwrap();
            assert_eq!(
                (model.bodies.len(), model.bodies[0].name.as_str()),
                (1, label)
            );
            let copy = model.bodies[0].solid().unwrap();
            // facets of a round face can lie elsewhere after a face was split
            assert!(
                copy.bounds().low.distance_to(solid.bounds().low) < 0.05,
                "{label}"
            );
            assert!(
                copy.bounds().high.distance_to(solid.bounds().high) < 0.05,
                "{label}"
            );
            let off = (copy.volume() - solid.volume()).abs();
            assert!(off <= 0.02 * solid.area(), "{label}: {off}");
            volumes.push(copy.volume());
        }
        assert!(
            volumes.iter().all(|v| *v == volumes[0]),
            "{label}: {volumes:?}"
        );
    }
}

#[test]
fn copies_share_one_body_and_keep_names_colors_and_places() {
    let blue: Color = "#336699".parse().unwrap();
    let paint = brick().painted().with_color(blue);
    let pin = cylinder(2., 5., round()).unwrap().painted();
    let turn = Placement::new(Affine::turn_z(90.).then(Affine::shift(v3(40., 0., 0.)))).unwrap();
    let places = vec![Placement::STILL, turn];
    let source = step(&[
        ("Näbe", &paint, places),
        (
            "pin",
            &pin,
            vec![Placement::shift(v3(0., 0., 30.)).unwrap()],
        ),
    ]);
    let (data, made) = convert("set.step", &source, json!({"format": "xb"}));
    assert_eq!(data["report"]["selection"]["occurrences"], 3);

    let mut worker = Worker::default();
    let file = open(&mut worker, "set.x_b", &made.artifact);
    let inventory = &file["inventory"];
    assert_eq!(inventory["format"], "xb");
    assert_eq!(inventory["stability"], "experimental");
    assert_eq!(inventory["definitions"]["known"], 2);
    assert_eq!(inventory["occurrences"]["known"], 3);
    assert_eq!(inventory["items"][0]["name"], "Näbe");
    assert_eq!(
        inventory["items"][0]["occurrences"],
        json!(["body-1.1", "body-1.2"])
    );
    assert!(!inventory["omissions"].as_array().unwrap().is_empty());

    // one copy alone goes where it was
    let mut one = job(&file, "convert", json!({"format": "step"}));
    one["selection"] = json!({"kind": "subset", "ids": ["body-1.2"]});
    let (data, made) = ask(&mut worker, &one, &[]);
    assert_eq!(
        data["report"]["selection"]["excluded"],
        json!(["body-1.1", "body-2.1", "body-2"])
    );
    let model = read_step(&made.artifact, Tolerance::STANDARD).unwrap();
    let body = &model.bodies[0];
    assert_eq!(model.bodies.len(), 1);
    assert_eq!(body.painted().unwrap().color(), Some(blue));
    let there = body.copies[0].place.point(v3(1., 2., 3.));
    assert!(
        there.distance_to(turn.point(v3(1., 2., 3.))) < 1e-9,
        "{there:?}"
    );

    let (data, glb) = ask(
        &mut worker,
        &job(&file, "convert", json!({"format": "glb"})),
        &[],
    );
    assert_eq!(data["report"]["target"]["unit"], "m");
    assert!(glb.artifact.starts_with(b"glTF") && glb.preview.is_empty());
    let (data, stl) = ask(
        &mut worker,
        &job(&file, "convert", json!({"format": "stl"})),
        &[],
    );
    let count = u32::from_le_bytes(stl.artifact[80..84].try_into().unwrap()) as usize;
    // both meshes have every copy, with the facets of the solids that were read
    let placed = read_glb(&glb.artifact, FileUnit::Meter).unwrap().parts;
    let triangles: usize = placed.iter().map(|p| p.mesh.mesh().triangles().len()).sum();
    assert_eq!((placed.len(), stl.artifact.len()), (3, 84 + 50 * count));
    assert_eq!(count, triangles);
    assert!(count > 2 * 12, "{count}");
    assert!(reasons(&data).contains(&"stl_has_no_metadata"));
    let dxf = ask(
        &mut worker,
        &job(&file, "plan", json!({"format": "dxf"})),
        &[],
    )
    .0;
    assert_eq!(dxf["report"]["code"], "unsupported_pair");
}

#[test]
fn the_older_schema_says_which_name_it_changed() {
    let source = step(&[("Näbe", &brick().painted(), vec![Placement::STILL])]);
    let target = json!({"format": "xt", "schema": "12006"});
    let (data, _) = convert("hub.step", &source, target);
    let transfers = data["report"]["transfers"].as_array().unwrap();
    let name = transfers.iter().find(|t| t["property"] == "name").unwrap();
    assert_eq!(name["outcome"], "translated");
    assert_eq!(name["consequence"], "The name in the file is N_be");
    assert!(Name::new("bad\nname").is_err());
}

/// One text file with all of its records in a single line
fn records(shape: &Painted) -> String {
    let part = Selected {
        id: "body-1".into(),
        name: "part",
        shape,
        places: vec![Placement::STILL],
    };
    let made = write("part", &[part], Schema::V13006, true).unwrap();
    let text = String::from_utf8(made.bytes).unwrap();
    let start = text.find("T51 : TRANSMIT").unwrap();
    text[start..].replace('\n', "")
}

#[test]
fn an_unsupported_curve_leaves_out_its_whole_body_with_a_reason() {
    let raw = records(&brick().painted());
    // the record of a line becomes a curve of a kind that is only known by its layout
    let start = raw
        .match_indices(" 30 ")
        .find_map(|(i, _)| {
            let fields: Vec<_> = raw[i + 1..].split(' ').take(9).collect();
            (fields.len() == 9 && fields[8].starts_with('+')).then_some(i + 1)
        })
        .unwrap();
    let (before, record) = raw.split_at(start);
    let (header, points) = record.split_once('+').unwrap();
    let rest = points.splitn(7, ' ').last().unwrap();
    let changed = format!("{before}137 {}+0 0 0 0 {rest}", &header[3..]);

    let mut worker = Worker::default();
    let file = open(&mut worker, "odd.x_t", changed.as_bytes());
    let inventory = &file["inventory"];
    assert_eq!(
        inventory["definitions"],
        json!({"known": 0, "incomplete": 1, "unknown": 0})
    );
    assert_eq!(inventory["occurrences"]["incomplete"], 1);
    assert_eq!(inventory["targets"], json!([]));
    let missing = inventory["items"][0]["missing"].as_str().unwrap();
    assert!(missing.contains("no supported shared curve"), "{missing}");
    assert!(missing.contains("6 faces left out"), "{missing}");
    let data = ask(
        &mut worker,
        &job(&file, "convert", json!({"format": "step"})),
        &[],
    )
    .0;
    assert_eq!(data["report"]["code"], "incomplete_assembly");
    assert_eq!(data["report"]["artifact"], Value::Null);
    let mut subset = job(&file, "convert", json!({"format": "step"}));
    subset["selection"] = json!({"kind": "subset", "ids": ["body-1"]});
    let data = ask(&mut worker, &subset, &[]).0;
    assert_eq!(data["report"]["code"], "unavailable_item");
}

#[test]
fn a_round_without_exact_borders_is_refused_but_still_a_mesh() {
    // the ring of the rim touches the flat top in a circle, which no reader finds again yet
    let rod = cylinder(10., 30., round()).unwrap();
    let topology = rod.topology().unwrap();
    let is_top = |e: &&Edge| e.points().iter().all(|p| (p.z - 30.).abs() < 1e-9);
    let rim = topology.edges().iter().find(is_top).unwrap().chosen();
    let solid = rod.fillet(&rim, 3., Tolerance::STANDARD).unwrap().painted();
    let text = records(&solid);
    let source = step(&[("rod", &solid, vec![Placement::STILL])]);
    for (name, bytes, target) in [
        ("rod.x_t", text.as_bytes(), "step"),
        ("rod.step", &source[..], "xt"),
    ] {
        let mut worker = Worker::default();
        let file = open(&mut worker, name, bytes);
        for op in ["plan", "convert"] {
            let (data, made) = ask(&mut worker, &job(&file, op, json!({"format": target})), &[]);
            assert_eq!(data["report"]["code"], "encoding_failed", "{name}: {data}");
            let message = data["message"].as_str().unwrap();
            assert!(message.starts_with("body-1: "), "{message}");
            assert!(message.contains("no exact borders"), "{message}");
            assert!(made.artifact.is_empty());
        }
        let (data, made) = ask(
            &mut worker,
            &job(&file, "convert", json!({"format": "glb"})),
            &[],
        );
        assert_eq!(data["report"]["status"], "written", "{name}");
        assert!(made.artifact.starts_with(b"glTF"));
    }
}

#[test]
fn damaged_files_are_refused_without_a_part_of_them() {
    let raw = records(&brick().painted());
    let mut worker = Worker::default();
    for n in [1, 10, raw.len() / 2, raw.len() - 4] {
        let data = open(&mut worker, "cut.x_t", &raw.as_bytes()[..n]);
        assert_eq!(data["report"]["code"], "invalid_input", "{n}: {data}");
        assert!(data["handle"].is_null());
    }
    let wrong = raw.replace("SCH_1300000_13006", "SCH_1300000_99999");
    let data = open(&mut worker, "new.x_t", wrong.as_bytes());
    assert_eq!(data["message"], "unsupported Parasolid transmission header");
    let huge = raw.replacen("84 4 ", "84 2147483647 ", 1);
    assert_ne!(huge, raw);
    let data = open(&mut worker, "huge.x_t", huge.as_bytes());
    assert_eq!(data["report"]["code"], "limit_exceeded");
}

#[test]
fn both_files_stay_closed_until_a_request_asks_for_them() {
    let raw = records(&brick().painted());
    let mut worker = Worker::default();
    // the contents count too, so another name is no way around it
    for name in ["part.x_t", "part.step", "part"] {
        let request = json!({"op": "open", "name": name});
        let data = ask(&mut worker, &request, raw.as_bytes()).0;
        assert_eq!(data["report"]["code"], "experimental_disabled", "{data}");
        let message = data["message"].as_str().unwrap();
        assert!(message.contains("Set `experimental`"), "{message}");
    }
    let source = step(&[("part", &brick().painted(), vec![Placement::STILL])]);
    let request = json!({"op": "open", "name": "part.step"});
    let file = ask(&mut worker, &request, &source).0;
    assert!(file["inventory"]["stability"].is_null());
    let data = ask(
        &mut worker,
        &job(&file, "plan", json!({"format": "xt"})),
        &[],
    )
    .0;
    assert_eq!(data["report"]["code"], "unsupported_pair");
}

#[test]
fn a_step_file_keeps_its_standard_outputs_and_closes_once() {
    let source = step(&[("part", &brick().painted(), vec![Placement::STILL])]);
    let mut plain = Worker::default();
    let request = json!({"op": "open", "name": "part.step"});
    let file = ask(&mut plain, &request, &source).0;
    let standard = ask(
        &mut plain,
        &job(&file, "convert", json!({"format": "stl"})),
        &[],
    )
    .1;
    let mut worker = Worker::default();
    let file = open(&mut worker, "part.step", &source);
    let own = ask(
        &mut worker,
        &job(&file, "convert", json!({"format": "stl"})),
        &[],
    )
    .1;
    assert_eq!(own.json, standard.json);
    assert_eq!(own.artifact, standard.artifact);
    let plan = ask(
        &mut worker,
        &job(&file, "plan", json!({"format": "xt"})),
        &[],
    )
    .0;
    assert_eq!(plan["report"]["status"], "planned");
    assert_eq!(plan["report"]["checks"]["native_kernel"], "not_run");
    let close = json!({"op": "close", "handle": file["handle"]});
    assert_eq!(ask(&mut worker, &close, &[]).0["closed"], file["handle"]);
    for op in ["plan", "convert"] {
        let data = ask(&mut worker, &job(&file, op, json!({"format": "xt"})), &[]).0;
        assert_eq!(data["report"]["code"], "wrong_session");
    }
}

#[test]
fn faces_keep_their_own_colors_in_the_preview() {
    let solid = brick();
    let first = *solid.face_numbers().iter().next().unwrap();
    let numbers = solid.face_numbers().numbered();
    let own: Vec<_> = numbers
        .filter(|(_, f)| **f == first)
        .map(|(t, _)| t)
        .collect();
    let red: Color = "#fa4080".parse().unwrap();
    let mut transfers = Vec::new();
    let colors = |n: u32| (n, (n == 1).then_some(red));
    let body = super::read::Body {
        id: 1,
        faces: (1..=6).map(colors).collect(),
        solid,
    };
    let paint = super::painted("body-1", body, &mut transfers);
    assert!(transfers.is_empty());
    let shown = paint.triangle_colors();
    assert!(own.iter().all(|&t| shown[t] == Some(red)));
    assert_eq!(shown.iter().flatten().count(), own.len());
}
