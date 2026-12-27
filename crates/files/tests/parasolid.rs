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
