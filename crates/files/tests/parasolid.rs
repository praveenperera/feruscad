//! Text and neutral binary exchange through the public library

use feruscad_files::{
    ParasolidAssembly as Assembly, ParasolidModel, ParasolidName, ParasolidReadError,
    ParasolidSchema::{self, V12006, V13006},
    ParasolidWriteError,
    parasolid::{
        ParasolidRefusal,
        intent::{Changed, Kept, Lost},
    },
    read_parasolid, write_parasolid_xb, write_parasolid_xt,
};
use feruscad_kernel::{
    Affine, BoxPosition, Color, LoftCourse, LoftOptions, Loop, ORIGIN, Placement, Profile,
    RingOptions, RoundOptions, Section, Solid, Tolerance, block, cone, cylinder, loft_shaped,
    sphere, torus, v3,
};

fn brick() -> Solid {
    block(v3(20., 12., 8.), BoxPosition::Corner(ORIGIN)).unwrap()
}

fn pair(input: &Assembly<'_>, schema: ParasolidSchema) -> ParasolidModel {
    let text = write_parasolid_xt(input, schema).unwrap();
    let binary = write_parasolid_xb(input, schema).unwrap();
    assert_eq!(text.report, binary.report);
    let read = |bytes: &[u8]| {
        for label in ["APPL=FerusCAD", "unverified by a licensed Parasolid kernel"] {
            assert!(bytes.windows(label.len()).any(|w| w == label.as_bytes()));
        }
        let model = read_parasolid(bytes).unwrap();
        assert!(model.report.missing.is_empty(), "{:?}", model.report);
        assert!(model.report.missing_occurrences.is_empty());
        assert!(model.report.missing_names.is_empty());
        assert!(model.report.missing_colors.is_empty());
        assert!(!model.bodies.is_empty());
        assert_eq!(model.bodies.len(), text.report.intent.kept(Kept::Bodies));
        model
    };
    let xt = read(text.data.as_bytes());
    let xb = read(&binary.data);
    assert_eq!(xt.names, xb.names);
    assert_eq!(xt.instances, xb.instances);
    assert_eq!(xt.occurrences, xb.occurrences);
    assert_eq!(xt.report.schema, xb.report.schema);
    assert_eq!(xt.bodies.len(), xb.bodies.len());
    for (a, b) in xt.bodies.iter().zip(xb.bodies) {
        assert_eq!(a.id, b.id);
        assert_eq!(a.faces, b.faces);
        assert_eq!(a.color, b.color);
        assert_eq!(a.solid.bounds(), b.solid.bounds());
        assert_eq!(a.solid.volume(), b.solid.volume());
    }
    xt
}

#[test]
fn editable_box_with_two_face_colors() {
    let shape = brick();
    let first = *shape.face_numbers().iter().next().unwrap();
    let triangles: Vec<_> = shape
        .face_numbers()
        .numbered()
        .filter_map(|(t, &f)| (f == first).then_some(t))
        .collect();
    let red: Color = "#fa4080".parse().unwrap();
    let gray: Color = "#123456".parse().unwrap();
    let paint = shape
        .painted()
        .with_color(gray)
        .with_face_color(&shape.choose_faces(&triangles).unwrap(), red)
        .unwrap();
    for schema in [V12006, V13006] {
        let name = format!("box\\{}", "x".repeat(251));
        let input = Assembly::part(&name, &paint).unwrap();
        let model = pair(&input, schema);
        let body = &model.bodies[0];
        assert_eq!(body.name.as_deref(), Some(name.as_str()));
        assert_eq!(
            body.faces.iter().filter(|(_, c)| *c == Some(red)).count(),
            1
        );
        assert_eq!(
            body.faces.iter().filter(|(_, c)| *c == Some(gray)).count(),
            5
        );
        let imported = &body.solid;
        assert_eq!(imported.bounds(), shape.bounds());
        assert!((imported.volume() - 1920.).abs() < 1e-8);
        let tool = block(v3(4., 4., 10.), BoxPosition::Corner(v3(4., 4., -1.))).unwrap();
        let cut = imported.cut(&tool).unwrap();
        assert!((cut.volume() - 1792.).abs() < 1e-8);
        let topology = cut.topology().unwrap();
        let edge = topology
            .edges()
            .iter()
            .find(|e| {
                e.points()
                    .iter()
                    .all(|p| p.z.abs() < 1e-8 && p.y.abs() < 1e-8)
            })
            .unwrap();
        let rounded = cut.fillet(&edge.chosen(), 1., Tolerance::STANDARD).unwrap();
        assert!((1786.0..1788.0).contains(&rounded.volume()));
    }
}

#[test]
fn nested_copies_share_one_body_and_keep_local_names() {
    let paint = brick().painted();
    let wide = "輪".repeat(255);
    let name = |s| ParasolidName::new(s).unwrap();
    let shift = Placement::shift(v3(15., 0., 0.)).unwrap();
    let turn = Placement::new(Affine::turn_z(90.)).unwrap();
    let group = Assembly::Group {
        name: name("inside"),
        children: vec![(shift, Assembly::part("copy", &paint).unwrap())],
    };
    let empty = Assembly::Group {
        name: name("empty"),
        children: vec![],
    };
    let input = Assembly::Group {
        name: name("root"),
        children: vec![
            (Placement::STILL, Assembly::part(&wide, &paint).unwrap()),
            (turn, group),
            (shift, empty),
        ],
    };
    assert!(matches!(
        write_parasolid_xt(&input, V12006),
        Err(ParasolidWriteError::Refused(ParasolidRefusal::WideName))
    ));
    let model = pair(&input, V13006);
    assert_eq!(model.bodies.len(), 1);
    assert_eq!(model.bodies[0].name.as_deref(), Some(wide.as_str()));
    assert_eq!(model.occurrences.len(), 2);
    let copy = &model.occurrences[1];
    assert_eq!(copy.body, model.bodies[0].id);
    assert_eq!(copy.path.len(), 2);
    let outer = model.instances[&copy.path[0]];
    let inner = model.instances[&copy.path[1]];
    assert_eq!(outer.parent, 1);
    assert_eq!(model.names[&outer.part], "inside");
    assert_eq!(outer.part, inner.parent);
    assert_eq!(inner.part, copy.body);
    assert_eq!(outer.placement, turn);
    assert_eq!(inner.placement, shift);
    assert_eq!(model.names[&copy.path[1]], "copy");
    assert_eq!(model.names[&1], "root");
    assert!(
        copy.placement
            .point(v3(2., 3., 0.))
            .distance_to(v3(-3., 17., 0.))
            < 1e-9
    );
    let report = write_parasolid_xb(&input, V13006).unwrap().report;
    assert_eq!(report.intent.kept(Kept::Instances), 3);
    assert_eq!(report.intent.lost(Lost::EmptyGroups), 1);
    assert_eq!(report.intent.kept(Kept::InstanceNames), 1);
    assert!(ParasolidName::new(&"輪".repeat(256)).is_err());
    assert!(ParasolidName::new("bad\nname").is_err());
    let spaced = format!("a{}b", " ".repeat(253));
    let text = write_parasolid_xt(&Assembly::part(&spaced, &paint).unwrap(), V13006)
        .unwrap()
        .data;
    assert!(text.lines().all(|line| line.len() <= 80));
    let model = pair(&Assembly::part(&spaced, &paint).unwrap(), V13006);
    assert_eq!(model.names[&1], spaced);
}

#[test]
fn analytic_faces_and_internal_shells() {
    let cavity = brick()
        .cut(&block(v3(2., 3., 4.), BoxPosition::Corner(v3(1., 1., 1.))).unwrap())
        .unwrap();
    for (label, solid) in [
        ("cavity", cavity),
        (
            "cylinder",
            cylinder(5., 10., RoundOptions::default()).unwrap(),
        ),
        (
            "frustum",
            cone(6., 3., 10., RoundOptions::default()).unwrap(),
        ),
        ("tip", cone(6., 0., 10., RoundOptions::default()).unwrap()),
        ("ball", sphere(5., RingOptions::default()).unwrap()),
        ("ring", torus(8., 2., RingOptions::default()).unwrap()),
    ] {
        let painted = solid.painted();
        for schema in [V12006, V13006] {
            let model = pair(&Assembly::part(label, &painted).unwrap(), schema);
            let copy = &model.bodies[0].solid;
            assert!(
                (copy.volume() / solid.volume() - 1.).abs() < 0.02,
                "{label}"
            );
            assert!(
                copy.bounds().low.distance_to(solid.bounds().low) < 0.1,
                "{label}"
            );
            assert!(
                copy.bounds().high.distance_to(solid.bounds().high) < 0.1,
                "{label}"
            );
        }
    }
}

fn loft() -> Solid {
    let sections: Vec<_> = [8., 9.75, 10.5, 9.75, 8.]
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            Section::at_height(
                Profile::new(Loop::circle(r).unwrap()).unwrap(),
                i as f64 * 4.,
            )
        })
        .collect();
    loft_shaped(
        &sections,
        &LoftOptions {
            course: LoftCourse::SMOOTH,
            ..Default::default()
        },
    )
    .unwrap()
}

#[test]
fn rational_conic_and_spline_patch() {
    let cut = cone(5., 0., 10., RoundOptions::default())
        .unwrap()
        .cut(&block(v3(20., 20., 20.), BoxPosition::Corner(v3(1., -10., -5.))).unwrap())
        .unwrap();
    for (label, solid) in [("hyperbola", cut), ("loft", loft())] {
        let paint = solid.painted();
        let input = Assembly::part(label, &paint).unwrap();
        let report = write_parasolid_xt(&input, V13006).unwrap().report;
        if label == "hyperbola" {
            assert!(report.intent.changed(Changed::ConicsAsSplines) > 0);
            assert_eq!(report.intent.changed(Changed::EdgesFromCuts), 3);
        }
        let model = pair(&input, V13006);
        assert!((model.bodies[0].solid.volume() / solid.volume() - 1.).abs() < 0.02);
    }
}

fn stream(text: &str) -> String {
    let start = text.find("T51 : TRANSMIT").unwrap();
    text[start..].replace('\n', "")
}

#[test]
fn refuses_truncation_invalid_lengths_and_assembly_cycles() {
    let paint = brick().painted();
    let input = Assembly::Group {
        name: ParasolidName::new("root").unwrap(),
        children: vec![(Placement::STILL, Assembly::part("box", &paint).unwrap())],
    };
    let text = write_parasolid_xt(&input, V13006).unwrap().data;
    let bytes = write_parasolid_xb(&input, V13006).unwrap().data;
    for data in [text.as_bytes(), &bytes] {
        for n in [0, 10, data.len() / 2, data.len() - 4] {
            assert!(read_parasolid(&data[..n]).is_err());
        }
    }
    let raw = stream(&text);
    let wrong = raw.replace("SCH_1300000_13006", "SCH_1300000_99999");
    assert!(matches!(
        read_parasolid(wrong.as_bytes()),
        Err(ParasolidReadError::Header)
    ));
    let prefix = "11 2 1 0 1 ";
    let (start, tail) = raw.split_once(prefix).unwrap();
    let (_, rest) = tail.split_once(' ').unwrap();
    let cycle = format!("{start}{prefix}1 {rest}");
    assert!(matches!(
        read_parasolid(cycle.as_bytes()),
        Err(ParasolidReadError::Cycle(2))
    ));
    let bad = raw.replacen("84 4 ", "84 2147483647 ", 1);
    assert!(matches!(
        read_parasolid(bad.as_bytes()),
        Err(ParasolidReadError::Limit)
    ));
    assert!(read_parasolid(format!("{raw}2").as_bytes()).is_err());
}

#[test]
fn periodic_knots_and_creased_edges_omit_the_entire_body() {
    let paint = brick().painted();
    let file = write_parasolid_xt(&Assembly::part("test", &paint).unwrap(), V13006).unwrap();
    let raw = stream(&file.data);
    // replace a line by a degree-one spline with a right angle at the middle knot
    let start = raw
        .match_indices(" 30 ")
        .find_map(|(i, _)| {
            let fields: Vec<_> = raw[i + 1..].split(' ').take(9).collect();
            (fields.len() == 9 && fields[8].starts_with('+')).then_some(i + 1)
        })
        .unwrap();
    let (prefix, record) = raw.split_at(start);
    let (header, points) = record.split_once('+').unwrap();
    let rest = points.splitn(7, ' ').last().unwrap();
    for flags in ["FFF", "TTF"] {
        let changed = format!(
            "{prefix}134 {}+901 0 136 901 1 3 3 3 1 {flags}1 902 903 904 45 9 902 0 0 0 .01 0 0 .01 .01 0 127 3 903 2 1 2 128 3 904 0 .5 1 {rest}",
            &header[3..]
        );
        let model = read_parasolid(changed.as_bytes()).unwrap();
        assert!(model.bodies.is_empty());
        assert!(model.occurrences.is_empty());
        assert_eq!(model.report.missing.len(), 1);
        assert_eq!(model.report.missing[0].faces.len(), 6);
        assert!(matches!(
            model.report.missing[0].reason,
            ParasolidReadError::Spline
        ));
        assert_eq!(model.report.missing_occurrences.len(), 1);
    }
}

// these streams exercise layouts that the writer does not produce
fn synthetic(records: &[&str]) -> String {
    format!(
        "T51 : TRANSMIT FILE created by modeller version 130000017 SCH_1300000_130060 {}1 0 ",
        records.concat()
    )
}

#[test]
fn a_general_body_does_not_hide_a_solid_in_the_same_list() {
    let text = synthetic(&[
        "74 2 1 2 0 2 12 ",
        "12 2 7 0 0 0 0 0 0 1e3 1e-8 0 0 0 1 0 1 1 5 8 0 0 3 0 0 ",
        "19 3 1 0 2 4 0 6 V19 4 2 0 2 0 3 5 S",
        "13 5 3 0 2 0 7 0 0 4 0 13 6 4 0 0 0 0 0 0 3 7 ",
        "14 7 5 0 ?0 0 0 5 8 +0 0 0 0 6 53 8 6 0 7 0 0 0 +0 0 0 .005 0 0 1 1 0 0 ",
        // neither shell in this general body points directly to the body
        "12 12 7 0 0 0 0 0 0 1e3 1e-8 0 0 0 1 0 6 1 0 18 0 0 13 0 0 ",
        "19 13 1 0 12 14 0 16 V19 14 2 0 12 0 13 15 S",
        "13 15 3 0 0 0 17 0 0 14 0 13 16 4 0 0 0 0 0 0 13 17 ",
        "14 17 5 0 ?0 0 0 15 18 +0 0 0 0 16 53 18 6 0 17 0 0 0 +.02 0 0 .005 0 0 1 1 0 0 ",
    ]);
    let model = read_parasolid(text.as_bytes()).unwrap();
    assert_eq!(model.bodies.len(), 1);
    assert_eq!(model.bodies[0].id, 2);
    assert!((model.bodies[0].solid.volume() - 500. * std::f64::consts::PI / 3.).abs() < 10.);
    assert_eq!(model.report.missing.len(), 1);
    let omitted = &model.report.missing[0];
    assert_eq!(omitted.id, 12);
    assert_eq!(omitted.faces, [17]);
    assert!(matches!(omitted.reason, ParasolidReadError::NonSolid));
    assert_eq!(model.report.missing_occurrences.len(), 1);
    assert_eq!(model.report.missing_occurrences[0].body, 12);
}

#[test]
fn two_material_regions_make_one_body() {
    // two disjoint balls of radius 5 share the outside void
    let text = synthetic(&[
        "12 1 12 0 0 0 0 0 0 1e3 1e-8 0 0 0 1 0 1 1 5 11 0 0 2 0 0 ",
        "19 2 1 0 1 3 0 7 V19 3 2 0 1 4 2 5 S19 4 3 0 1 0 3 6 S",
        "13 5 4 0 1 0 9 0 0 3 0 13 6 5 0 1 0 10 0 0 4 0 ",
        "13 7 6 0 0 8 0 0 0 2 9 13 8 7 0 0 0 0 0 0 2 10 ",
        "14 9 8 0 ?0 0 0 5 11 +0 0 0 0 7 14 10 9 0 ?0 0 0 6 12 +0 0 0 0 8 ",
        "53 11 10 0 9 12 0 0 +0 0 0 .005 0 0 1 1 0 0 ",
        "53 12 11 0 10 0 11 0 +.02 0 0 .005 0 0 1 1 0 0 ",
    ]);
    let model = read_parasolid(text.as_bytes()).unwrap();
    assert!(model.report.missing.is_empty(), "{:?}", model.report);
    assert_eq!(model.bodies.len(), 1);
    let body = &model.bodies[0];
    assert_eq!(body.faces, [(9, None), (10, None)]);
    assert!((body.solid.volume() - 1000. * std::f64::consts::PI / 3.).abs() < 20.);
    assert!((body.solid.bounds().high.x - 25.).abs() < 0.1);
    assert!((body.solid.bounds().low.x + 5.).abs() < 0.1);
    let cycle = text.replace("1 0 3 6 S", "1 3 3 6 S");
    assert!(matches!(
        read_parasolid(cycle.as_bytes()),
        Err(ParasolidReadError::Cycle(3))
    ));
}

#[test]
fn a_bad_color_loses_only_that_face_color() {
    let red = "#ff0000".parse().unwrap();
    let paint = brick().painted().with_color(red);
    let input = Assembly::part("red", &paint).unwrap();
    let raw = stream(&write_parasolid_xt(&input, V13006).unwrap().data);
    let (before, after) = raw.split_once("83 3 ").unwrap();
    let (owner_fields, value) = before.trim_end().rsplit_once(' ').unwrap();
    let rest = after.strip_prefix(&format!("{value} 1 0 0 ")).unwrap();
    for bad in [
        format!("{owner_fields} 0 {rest}"),
        format!("{before}83 2 {value} 1 0 {rest}"),
        format!("{before}83 3 {value} 1 0 -0.1 {rest}"),
    ] {
        let model = read_parasolid(bad.as_bytes()).unwrap();
        assert!(model.report.missing.is_empty());
        assert_eq!(model.bodies.len(), 1);
        let body = &model.bodies[0];
        assert!((body.solid.volume() - 1920.).abs() < 1e-8);
        assert_eq!(model.report.missing_colors, [body.faces[0].0]);
        assert_eq!(body.faces[0].1, None);
        assert_eq!(
            body.faces.iter().filter(|(_, c)| *c == Some(red)).count(),
            5
        );
    }
}

fn nested(mut part: Assembly<'_>, levels: usize) -> Assembly<'_> {
    for _ in 0..levels {
        part = Assembly::Group {
            name: ParasolidName::new("level").unwrap(),
            children: vec![(Placement::STILL, part)],
        };
    }
    part
}

#[test]
fn a_multi_body_part_uses_one_placement_level_even_when_shared() {
    let paint = brick().painted();
    let one = Assembly::part("one", &paint).unwrap();
    assert_eq!(pair(&nested(one, 64), V13006).occurrences[0].path.len(), 64);
    let other = brick().moved(Affine::shift(v3(30., 0., 0.))).unwrap();
    let paint = brick().union(&other).unwrap().painted();
    let two = Assembly::part("two", &paint).unwrap();
    let model = pair(&nested(two.clone(), 63), V13006);
    assert_eq!(model.occurrences.len(), 2);
    assert!(model.occurrences.iter().all(|p| p.path.len() == 64));
    let shared = Assembly::Group {
        name: ParasolidName::new("root").unwrap(),
        children: vec![
            (Placement::STILL, two.clone()),
            (Placement::STILL, nested(two.clone(), 63)),
        ],
    };
    for input in [nested(two, 64), shared] {
        assert!(matches!(
            write_parasolid_xt(&input, V13006),
            Err(ParasolidWriteError::Refused(ParasolidRefusal::TooLarge))
        ));
        assert!(matches!(
            write_parasolid_xb(&input, V13006),
            Err(ParasolidWriteError::Refused(ParasolidRefusal::TooLarge))
        ));
    }
}

#[test]
fn swept_wall_reaches_the_peak_between_the_top_corners() {
    // a parabolic section between y = -x(20-x)/10 and y = 0, cut at z = 10 - y/2
    let text = synthetic(&[
        "12 1 60 0 0 0 0 0 0 1e3 1e-8 0 0 0 1 0 1 1 4 14 40 24 2 30 20 ",
        "19 2 1 0 1 3 0 5 V19 3 2 0 1 0 2 4 S",
        "13 4 3 0 1 0 6 0 0 3 0 13 5 4 0 0 0 0 0 0 2 6 ",
        // bottom, swept wall, flat wall and sloping lid
        "14 6 5 0 ?7 0 10 4 14 +0 0 7 0 5 15 10 9 0 51 6 0 ",
        "14 7 6 0 ?8 6 11 4 15 +0 0 8 6 5 15 11 10 0 50 7 0 ",
        "14 8 7 0 ?9 7 12 4 16 +0 0 9 7 5 15 12 11 0 59 8 0 ",
        "14 9 8 0 ?0 8 13 4 17 +0 0 0 8 5 15 13 12 0 52 9 0 ",
        "50 14 13 0 6 15 0 0 +0 0 0 0 0 -1 1 0 0 ",
        "67 15 14 0 7 16 14 0 +40 0 0 1 0 ",
        "50 16 15 0 8 17 15 0 +0 0 0 0 1 0 1 0 0 ",
        "50 17 16 0 9 0 16 0 +0 0 .01 0 .4472135954999579 .8944271909999159 1 0 0 ",
        // four corners, all at y = 0
        "18 20 17 0 51 0 21 24 ?1 29 24 21 0 20 25 0 0 0 0 ",
        "18 21 18 0 50 20 22 25 ?1 29 25 22 0 21 26 24 .02 0 0 ",
        "18 22 19 0 53 21 23 26 ?1 29 26 23 0 22 27 25 0 0 .01 ",
        "18 23 20 0 52 22 0 27 ?1 29 27 24 0 23 0 26 .02 0 .01 ",
        // two quadratic edges with the same knots, and four lines
        "16 30 25 0 ?50 0 31 40 0 0 1 134 40 31 0 30 41 0 0 +70 0 ",
        "16 31 26 0 ?52 30 32 41 0 0 1 134 41 32 0 31 42 40 0 +71 0 ",
        "16 32 27 0 ?54 31 33 42 0 0 1 30 42 33 0 32 43 41 0 +0 0 0 0 0 1 ",
        "16 33 28 0 ?56 32 34 43 0 0 1 30 43 34 0 33 44 42 0 +.02 0 0 0 0 1 ",
        "16 34 29 0 ?58 33 35 44 0 0 1 30 44 35 0 34 45 43 0 +0 0 0 1 0 0 ",
        "16 35 30 0 ?60 34 0 45 0 0 1 30 45 36 0 35 0 44 0 +0 0 .01 1 0 0 ",
        "136 70 2 3 3 2 1 FFF1 72 74 75 136 71 2 3 3 2 1 FFF1 73 74 75 ",
        "45 9 72 0 0 0 .01 -.02 0 .02 0 0 45 9 73 0 0 .01 .01 -.02 .02 .02 0 .01 ",
        "127 2 74 3 3 128 2 75 0 1 ",
        // opposite uses of each shared edge
        "17 50 0 11 56 55 21 51 30 0 0 +17 51 0 10 58 58 20 50 30 0 0 -",
        "17 52 0 13 61 61 23 53 31 0 0 +17 53 0 11 55 56 22 52 31 0 0 -",
        "17 54 0 12 60 59 22 55 32 0 0 +17 55 0 11 50 53 20 54 32 0 0 -",
        "17 56 0 11 53 50 23 57 33 0 0 +17 57 0 12 59 60 21 56 33 0 0 -",
        "17 58 0 10 51 51 21 59 34 0 0 +17 59 0 12 54 57 20 58 34 0 0 -",
        "17 60 0 12 57 54 23 61 35 0 0 +17 61 0 13 52 52 22 60 35 0 0 -",
    ]);
    let model = read_parasolid(text.as_bytes()).unwrap();
    assert!(model.report.missing.is_empty(), "{:?}", model.report);
    assert_eq!(model.bodies.len(), 1);
    let solid = &model.bodies[0].solid;
    assert!((solid.bounds().high.z - 15.).abs() < 0.01);
    assert!((solid.volume() - 1600.).abs() < 2., "{}", solid.volume());
}

// add attributes to a generated block without relying on the writer to emit them
fn with_attributes(extra: &str) -> ParasolidModel {
    let shape = brick().painted();
    let part = Assembly::part("Base", &shape).unwrap();
    let text = stream(&write_parasolid_xt(&part, V13006).unwrap().data);
    let records = text.trim_end().strip_suffix("1 0").unwrap();
    let model = read_parasolid(format!("{records}{extra}1 0 ").as_bytes()).unwrap();
    assert!(model.report.missing.is_empty(), "{:?}", model.report);
    assert_eq!(model.bodies.len(), 1);
    assert!((model.bodies[0].solid.volume() - 1920.).abs() < 1e-8);
    model
}

#[test]
fn body_color_is_the_base_and_a_face_overrides_it() {
    let blue = "#0000ff".parse::<Color>().unwrap();
    let red = "#ff0000".parse::<Color>().unwrap();
    for kind in [8001, 8040] {
        let model = with_attributes(&format!(
            "80 1 901 0 0 {kind} 0 0 0 0 3 5 0 0 0 TTTFFFFFFFFFFF2 \
             81 1 902 1 901 1 0 0 0 0 903 83 3 903 0 0 1 \
             81 1 904 2 901 6 0 0 0 0 905 83 3 905 1 0 0 "
        ));
        assert!(model.report.missing_colors.is_empty());
        let body = &model.bodies[0];
        assert_eq!(body.color, Some(blue));
        assert_eq!(body.faces[0], (6, Some(red)));
        assert!(body.faces[1..].iter().all(|(_, c)| c.is_none()));
        let paint = body.painted().unwrap();
        assert_eq!(paint.color(), Some(blue));
        let colors = paint.triangle_colors();
        assert_eq!(colors.iter().filter(|&&c| c == Some(red)).count(), 2);
        assert_eq!(colors.iter().filter(|&&c| c == Some(blue)).count(), 10);
        let copy = pair(&Assembly::part("copy", &paint).unwrap(), V13006);
        let faces = &copy.bodies[0].faces;
        assert_eq!(faces.iter().filter(|(_, c)| *c == Some(red)).count(), 1);
        assert_eq!(faces.iter().filter(|(_, c)| *c == Some(blue)).count(), 5);
    }
}

#[test]
fn empty_unicode_name_keeps_the_plain_name_and_zero_fields_are_reported() {
    let model = with_attributes(
        "80 1 901 0 0 8038 0 0 0 0 0 0 0 0 0 TTTTTTTTTTTTTF10 \
         81 1 902 1 901 1 0 0 0 0 903 98 0 903 \
         81 0 904 2 901 6 0 0 0 0 \
         80 1 905 0 0 8040 0 0 0 0 3 5 0 0 0 TTTFFFFFFFFFFF2 \
         81 0 906 3 905 1 0 0 0 0 \
         81 1 907 4 905 7 0 0 0 0 908 83 3 908 .1 1.1 0 ",
    );
    assert_eq!(model.bodies[0].name.as_deref(), Some("Base"));
    assert_eq!(model.names[&1], "Base");
    assert_eq!(model.report.missing_names, [6]);
    assert_eq!(model.report.missing_colors, [1, 7]);
}

#[test]
fn an_overlong_name_does_not_discard_the_body() {
    let name = "a".repeat(1024);
    let model = with_attributes(&format!(
        "80 1 901 0 0 8017 0 0 0 0 0 0 0 0 0 TTTTTTTTTTTTTF3 \
         81 1 902 1 901 6 0 0 0 0 903 84 1024 903 {name}\
         81 1 904 2 901 7 0 0 0 0 905 84 1025 905 {name}b"
    ));
    assert_eq!(model.names[&6], name);
    assert!(!model.names.contains_key(&7));
    assert_eq!(model.report.missing_names, [7]);
}

#[test]
fn fixed_and_embedded_layouts_read_the_same_ball() {
    let ball = |embedded: bool, fields: usize| {
        let schema = if embedded {
            "SCH_3801231_38101_13006"
        } else {
            "SCH_3801231_38101"
        };
        let extension = if embedded { "249 " } else { "" };
        let layout = |count: usize| {
            if !embedded {
                String::new()
            } else if count == 0 {
                "255 ".to_owned()
            } else {
                format!("{count} {}Z", "C".repeat(count))
            }
        };
        let (body, region, same) = (layout(fields), layout(9), layout(0));
        format!(
            "T51 : TRANSMIT FILE created by modeller version 3801231{} {schema}{extension}0 \
             12 {body}1 7 0 0 0 0 0 0 0 0 0 1e3 1e-8 0 0 0 1 0 1 1 4 0 7 0 0 0 0 2 0 0 0 0 0 0 0 0 0 \
             19 {region}2 1 0 1 3 0 5 0 V0 19 3 2 0 1 0 2 4 0 S0 \
             13 {same}4 3 0 1 0 6 0 0 3 0 13 5 4 0 0 0 0 0 0 2 6 \
             14 {same}6 5 0 ?0 0 0 4 7 +0 0 0 0 5 \
             53 {same}7 6 0 6 0 0 0 +0 0 0 .005 0 0 1 1 0 0 1 0 ",
            schema.len()
        )
    };
    for embedded in [false, true] {
        let model = read_parasolid(ball(embedded, 36).as_bytes()).unwrap();
        assert!(model.report.missing.is_empty());
        assert_eq!(model.bodies.len(), 1);
        let body = &model.bodies[0];
        assert_eq!(body.faces, [(6, None)]);
        assert!((body.solid.volume() - 500. * std::f64::consts::PI / 3.).abs() < 10.);
    }
    let older = ball(true, 34).replace("38101", "31001");
    assert!(matches!(
        read_parasolid(older.as_bytes()),
        Err(ParasolidReadError::Unsupported(12))
    ));
    let broken = ball(true, 36).replacen("36 C", "36 !", 1);
    assert!(matches!(
        read_parasolid(broken.as_bytes()),
        Err(ParasolidReadError::Malformed(_))
    ));
}
