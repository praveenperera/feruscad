//! STEP surface frames and face colors in both supported schemas

use feruscad_files::{
    RoundFaces, StepChild, StepGroup, StepPart, StepSchema, read_step, write_step,
};
use feruscad_kernel::{
    Affine, BoxPosition, Color, ORIGIN, Painted, Placement, RingOptions, RoundOptions, Tolerance,
    V3, block, cone, cylinder, sphere, v3,
};

const SCHEMAS: [StepSchema; 2] = [StepSchema::Ap214, StepSchema::Ap242];

fn export(name: &str, shape: &Painted, schema: StepSchema) -> String {
    let group = StepGroup {
        name: "assembly".parse().unwrap(),
        children: vec![StepChild::Part(StepPart {
            name: name.parse().unwrap(),
            shape,
            places: vec![Placement::STILL],
        })],
    };
    let file = write_step(&group, RoundFaces::Exact, schema).unwrap();
    assert_eq!(file.curved.facets, 0);
    file.into_text()
}

fn orientations() -> [(&'static str, Affine); 2] {
    [
        ("upright", Affine::IDENTITY),
        ("tilted", Affine::turn_x(31.).then(Affine::turn_z(23.))),
    ]
}

fn pole(text: &str) -> V3 {
    let record = |id: &str| {
        let prefix = format!("{id}=");
        text.lines().find_map(|l| l.strip_prefix(&prefix)).unwrap()
    };
    let surface = text
        .lines()
        .find(|l| l.contains("SPHERICAL_SURFACE("))
        .unwrap();
    let frame = record(surface.split(',').nth(1).unwrap());
    let axis = record(frame.split(',').nth(2).unwrap());
    let xyz: Vec<f64> = axis
        .split_once(",(")
        .unwrap()
        .1
        .split_once(')')
        .unwrap()
        .0
        .split(',')
        .map(|x| x.parse().unwrap())
        .collect();
    v3(xyz[0], xyz[1], xyz[2])
}

#[test]
fn sphere_pole_is_inside_the_seven_octants_even_for_a_void() {
    let tool = block(v3(12., 12., 12.), BoxPosition::Corner(ORIGIN)).unwrap();
    let cut = sphere(5., RingOptions::default())
        .unwrap()
        .cut(&tool)
        .unwrap();
    let cavity = block(v3(14., 14., 14.), BoxPosition::Corner(v3(-7., -7., -7.)))
        .unwrap()
        .cut(&cut)
        .unwrap();
    for (name, part) in [("octant", cut), ("cavity", cavity)] {
        for (orientation, map) in orientations() {
            let shape = part.moved(map).unwrap().painted();
            for schema in SCHEMAS {
                let text = export(&format!("{name}-{orientation}"), &shape, schema);
                let z = pole(&text);
                assert!(z.dot(map.vector(v3(-1., -1., -1.).unit())) > 0.99, "{z:?}");
            }
        }
    }
}

#[test]
fn cone_has_a_seam_from_the_rim_to_the_tip_clear_of_the_cross_drill() {
    let round = RoundOptions::default();
    let base = cylinder(5., 20., round).unwrap();
    let tip = cone(5., 0., 10., round)
        .unwrap()
        .moved(Affine::shift(v3(0., 0., 20.)))
        .unwrap();
    let drill = cylinder(0.8, 20., round)
        .unwrap()
        .moved(Affine::turn_x(-90.).then(Affine::shift(v3(0., -10., 23.))))
        .unwrap();
    let pin = base.union(&tip).unwrap().cut(&drill).unwrap();
    for (orientation, map) in orientations() {
        let shape = pin.moved(map).unwrap().painted();
        for schema in SCHEMAS {
            let text = export(&format!("cone-{orientation}"), &shape, schema);
            assert_eq!(text.matches("CONICAL_SURFACE(").count(), 1);
            assert_eq!(text.matches("SEAM_CURVE(").count(), 1);
            check_cone_pcurves(&text);
            let model = read_step(text.as_bytes(), Tolerance::STANDARD).unwrap();
            let solid = model.bodies[0].solid().unwrap();
            let height = solid
                .points()
                .iter()
                .map(|p| p.dot(map.z))
                .fold(0., f64::max);
            assert!((height - 30.).abs() < 1e-6);
        }
    }
}

#[test]
fn face_color_covers_only_the_accent() {
    let solid = block(v3(10., 8., 6.), BoxPosition::Corner(ORIGIN)).unwrap();
    let triangles: Vec<_> = solid
        .triangles()
        .filter(|&t| solid.triangle(t).iter().all(|p| p.z == 6.))
        .collect();
    let top = solid.choose_faces(&triangles).unwrap();
    let base: Color = "#123456".parse().unwrap();
    let accent: Color = "#fa4080".parse().unwrap();
    let shape = solid
        .painted()
        .with_color(base)
        .with_face_color(&top, accent)
        .unwrap();
    for schema in SCHEMAS {
        let text = export("bracket", &shape, schema);
        assert!(text.contains("OVER_RIDING_STYLED_ITEM("));
        let model = read_step(text.as_bytes(), Tolerance::STANDARD).unwrap();
        let painted = model.bodies[0].painted().unwrap();
        assert_eq!(model.bodies[0].shape.as_ref().unwrap().lost_face_colors, 0);
        assert_eq!(painted.color(), Some(base));
        let mut area = 0.;
        for (t, &color) in painted.triangle_colors().numbered() {
            let points = painted.solid().triangle(t);
            if points.iter().all(|p| p.z == 6.) {
                assert_eq!(color, Some(accent));
                let [a, b, c] = points;
                area += (b - a).cross(c - a).len() / 2.;
            } else {
                assert_eq!(color, Some(base));
            }
        }
        assert_eq!(area, 80.);
    }
}

#[test]
fn adjoining_regions_on_the_same_plane_keep_separate_styles() {
    let solid = block(v3(10., 8., 6.), BoxPosition::Corner(ORIGIN)).unwrap();
    let triangle = solid
        .triangles()
        .find(|&t| solid.triangle(t).iter().all(|p| p.z == 6.))
        .unwrap();
    let patch = solid.choose_faces(&[triangle]).unwrap();
    let base = "#123456".parse().unwrap();
    let accent = "#fa4080".parse().unwrap();
    let patch = solid.painted().with_face_color(&patch, accent).unwrap();
    let other: Vec<_> = solid.triangles().filter(|&t| t != triangle).collect();
    let rest = patch.solid().choose_faces(&other).unwrap();
    let shape = patch.with_face_color(&rest, base).unwrap();
    for schema in SCHEMAS {
        let text = export("patch", &shape, schema);
        assert!(text.contains("=STYLED_ITEM("));
        assert!(!text.contains("OVER_RIDING_STYLED_ITEM("));
        let model = read_step(text.as_bytes(), Tolerance::STANDARD).unwrap();
        let painted = model.bodies[0].painted().unwrap();
        assert_eq!(painted.color(), Some(base));
        let mut area = 0.;
        for (t, &color) in painted.triangle_colors().numbered() {
            if color == Some(accent) {
                let [a, b, c] = painted.solid().triangle(t);
                area += (b - a).cross(c - a).len() / 2.;
            }
        }
        assert_eq!(area, 40.);
    }
}

#[test]
fn unreadable_face_color_is_reported_without_losing_the_shape() {
    let solid = block(v3(10., 8., 6.), BoxPosition::Corner(ORIGIN)).unwrap();
    let top = solid
        .choose_faces(&[solid.triangles().next().unwrap()])
        .unwrap();
    let accent = "#fa4080".parse().unwrap();
    let shape = solid.painted().with_face_color(&top, accent).unwrap();
    for schema in SCHEMAS {
        let text = export("styled", &shape, schema);
        assert!(text.contains("STYLED_ITEM("));
        let broken = text.replace("COLOUR_RGB(", "UNKNOWN_COLOUR(");
        let model = read_step(broken.as_bytes(), Tolerance::STANDARD).unwrap();
        let shape = model.bodies[0].shape.as_ref().unwrap();
        assert_eq!(shape.lost_face_colors, 1);
        assert!((shape.painted.solid().volume() - 480.).abs() < 1e-6);
    }
}

#[test]
fn curve_style_does_not_erase_the_body_color() {
    let red = "#fa4080".parse().unwrap();
    let solid = block(v3(10., 8., 6.), BoxPosition::Corner(ORIGIN)).unwrap();
    for schema in SCHEMAS {
        let mut text = export("styled", &solid.painted().with_color(red), schema);
        let item = text.lines().find(|l| l.contains("=STYLED_ITEM(")).unwrap();
        let body = item.rsplit_once(',').unwrap().1.trim_end_matches(");");
        let extra = format!(
            "#90001=CURVE_STYLE('',$,$,$);\n#90002=PRESENTATION_STYLE_ASSIGNMENT((#90001));\n#90003=STYLED_ITEM('',(#90002),{body});\n"
        );
        text.insert_str(text.rfind("ENDSEC;").unwrap(), &extra);
        let model = read_step(text.as_bytes(), Tolerance::STANDARD).unwrap();
        assert_eq!(model.bodies[0].painted().unwrap().color(), Some(red));
    }
}

#[test]
fn a_uniform_color_on_individual_faces_can_be_changed() {
    let red = "#fa4080".parse().unwrap();
    let blue = "#0000ff".parse().unwrap();
    let solid = block(v3(10., 8., 6.), BoxPosition::Corner(ORIGIN)).unwrap();
    let shape = solid.painted().with_color(red);
    for schema in SCHEMAS {
        let text = export("paint", &shape, schema);
        // some writers repeat the same assignment on each face instead of styling the body
        let item = text.lines().find(|l| l.contains("=STYLED_ITEM(")).unwrap();
        let assignment = item.split_once(",(").unwrap().1.split_once(')').unwrap().0;
        let mut styles = String::new();
        for (i, line) in text
            .lines()
            .filter(|l| l.contains("=ADVANCED_FACE("))
            .enumerate()
        {
            use std::fmt::Write;
            let face = line.split_once('=').unwrap().0;
            writeln!(
                styles,
                "#{}=STYLED_ITEM('',({assignment}),{face});",
                91000 + i
            )
            .unwrap();
        }
        assert_eq!(styles.lines().count(), 6);
        let text = text.replace(item, &styles);
        let model = read_step(text.as_bytes(), Tolerance::STANDARD).unwrap();
        let paint = model.bodies[0].painted().unwrap();
        assert_eq!(paint.color(), Some(red));
        let changed = paint.with_color(blue).triangle_colors();
        assert_eq!(changed.len(), 12);
        assert!(changed.iter().all(|&c| c == Some(blue)));
    }
}

fn side_bore(radius: f64, height: f64, turn: f64) -> feruscad_kernel::Solid {
    cylinder(radius, 20., RoundOptions::default())
        .unwrap()
        .moved(
            Affine::turn_x(-90.)
                .then(Affine::shift(v3(0., 0., height)))
                .then(Affine::turn_z(turn)),
        )
        .unwrap()
}

fn pointed_cone() -> feruscad_kernel::Solid {
    cone(5., 0., 10., RoundOptions::default()).unwrap()
}

fn check_cones(name: &str, part: &feruscad_kernel::Solid, seams: usize) {
    for (orientation, map) in orientations() {
        let shape = part.moved(map).unwrap().painted();
        let group = StepGroup {
            name: "assembly".parse().unwrap(),
            children: vec![StepChild::Part(StepPart {
                name: name.parse().unwrap(),
                shape: &shape,
                places: vec![Placement::STILL],
            })],
        };
        for schema in SCHEMAS {
            let file = write_step(&group, RoundFaces::Exact, schema).unwrap();
            let facets = file.curved.facets;
            let text = file.into_text();
            if seams == 0 {
                assert!(facets > 0, "{name} {orientation}");
                assert!(!text.contains("CONICAL_SURFACE("));
            } else {
                assert_eq!(facets, 0);
                assert_eq!(
                    text.matches("=SEAM_CURVE(").count(),
                    seams,
                    "{name} {orientation}"
                );
            }
            let model = read_step(text.as_bytes(), Tolerance::STANDARD).unwrap();
            let volume = model.bodies[0].solid().unwrap().volume();
            assert!((volume / part.volume() - 1.).abs() < 0.005);
        }
    }
}

#[test]
fn both_tips_on_a_shared_rim_have_a_seam() {
    let cone = pointed_cone();
    let below = cone.moved(Affine::turn_x(180.)).unwrap();
    let both = cone
        .union(&below)
        .unwrap()
        .cut(&side_bore(0.8, 3., 45.))
        .unwrap()
        .cut(&side_bore(0.8, -3., 45.))
        .unwrap();
    check_cones("shared", &both, 2);
}

#[test]
fn slot_across_a_cone_rim_is_reported_as_faceted() {
    let slot = block(v3(10., 1., 2.), BoxPosition::Corner(v3(3., -0.5, -1.))).unwrap();
    let part = pointed_cone().cut(&slot).unwrap();
    check_cones("slot", &part, 0);
    check_cones(
        "slotted-drilled",
        &part.cut(&side_bore(0.8, 4., 90.)).unwrap(),
        0,
    );
}

#[test]
fn holes_blocking_all_meridians_are_reported_as_faceted() {
    let mut part = pointed_cone();
    for (radius, height, offset) in [(1.2, 2.5, 0.), (0.6, 5.5, 30.)] {
        for i in 0..6 {
            part = part
                .cut(&side_bore(radius, height, f64::from(i) * 60. + offset))
                .unwrap();
        }
    }
    check_cones("blocked", &part, 0);
}

#[test]
fn through_pocket_on_the_inside_of_a_clevis_cuts_only_one_flange() {
    use feruscad_files::parametric::{
        Depth, FirstFeature, FirstWork, Formula, Key, ModelParts, OutputFormat, ParametricModel,
        PlannedFeature, PlannedLoop, PlannedOutput, PlannedPart, PlannedPlane, PlannedPoint,
        PlannedRule, PlannedSketch, StepOrigin, Support, Work,
    };
    use feruscad_kernel::{FaceName, PlaneName, v2};
    use std::io::{Cursor, Read};
    use zip::ZipArchive;

    let key = |n: &str| n.parse::<Key>().unwrap();
    let at = |p, x, y| PlannedRule::At {
        point: key(p),
        x: Formula::mm(x),
        y: Formula::mm(y),
    };
    let pts = [
        ("a", 0., 0.),
        ("b", 40., 0.),
        ("c", 40., 8.),
        ("d", 8., 8.),
        ("e", 8., 22.),
        ("f", 40., 22.),
        ("g", 40., 30.),
        ("h", 0., 30.),
    ];
    let sk = PlannedSketch::new(
        pts.map(|(n, x, y)| PlannedPoint {
            name: key(n),
            near: v2(x, y),
        })
        .to_vec(),
        pts.map(|(n, x, y)| at(n, x, y)).to_vec(),
        PlannedLoop::Polygon(pts.map(|p| key(p.0)).to_vec()),
        vec![],
    )
    .unwrap();
    let hole = PlannedSketch::new(
        vec![PlannedPoint {
            name: key("m"),
            near: v2(25., -10.),
        }],
        vec![at("m", 25., -10.)],
        PlannedLoop::Circle {
            center: key("m"),
            radius: Formula::mm(3.),
        },
        vec![],
    )
    .unwrap();
    let own = ModelParts {
        parts: vec![PlannedPart::single(
            key("clevis"),
            FirstFeature {
                name: key("base"),
                work: FirstWork::Pad {
                    on: PlannedPlane::canonical(PlaneName::Xz),
                    sketch: sk,
                    height: Formula::mm(20.),
                    origin: StepOrigin::Authored,
                },
            },
            vec![PlannedFeature {
                name: key("hole"),
                origin: StepOrigin::Authored,
                work: Work::Pocket {
                    on: Support::Face(FaceName::feature("base").side(2, 8)),
                    sketch: hole,
                    depth: Depth::Through,
                },
            }],
        )],
        outputs: vec![PlannedOutput {
            name: key("freecad"),
            format: OutputFormat::FreeCad,
        }],
        ..ModelParts::default()
    };
    let built = ParametricModel::new(key("model"), own)
        .unwrap()
        .rebuild()
        .unwrap();
    let volume = built.part(&key("clevis")).unwrap().volume();
    let removed = (40. * 30. - 32. * 14.) * 20. - volume;
    assert!((removed - std::f64::consts::PI * 72.).abs() < 1.);
    let file = built.write(&key("freecad")).unwrap();
    let mut archive = ZipArchive::new(Cursor::new(file.bytes)).unwrap();
    let mut xml = String::new();
    archive
        .by_name("Document.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    let object = |name| {
        xml.split_once(&format!("<Object name=\"{name}\""))
            .unwrap()
            .1
            .split_once("</Object>")
            .unwrap()
            .0
    };
    let pocket = object("Pocket");
    assert!(
        pocket.contains("name=\"Type\" type=\"App::PropertyEnumeration\">\n<Integer value=\"1\"/>")
    );
    for flag in ["Midplane", "Reversed"] {
        assert!(
            pocket.contains(&format!(
                "name=\"{flag}\" type=\"App::PropertyBool\">\n<Bool value=\"false\"/>"
            )),
            "{flag}"
        );
    }
    assert!(object("Sketch001").contains("Pz=\"8\""));
}

#[test]
fn one_styled_face_leaves_the_other_five_unpainted() {
    let solid = block(v3(10., 8., 6.), BoxPosition::Corner(ORIGIN)).unwrap();
    let top = solid
        .triangles()
        .filter(|&t| solid.triangle(t).iter().all(|p| p.z == 6.))
        .collect::<Vec<_>>();
    let red = "#ff0000".parse().unwrap();
    let shape = solid
        .painted()
        .with_face_color(&solid.choose_faces(&top).unwrap(), red)
        .unwrap();
    for schema in SCHEMAS {
        let text = export("top", &shape, schema);
        let model = read_step(text.as_bytes(), Tolerance::STANDARD).unwrap();
        let body = model.bodies[0].shape.as_ref().unwrap();
        assert_eq!(body.lost_face_colors, 0);
        assert_eq!(body.painted.color(), None);
        let colors = body.painted.triangle_colors();
        assert_eq!(colors.iter().filter(|&&c| c == Some(red)).count(), 2);
        assert_eq!(colors.iter().filter(|c| c.is_none()).count(), 10);
    }
}

#[test]
fn curve_style_alone_is_not_a_missing_surface_color() {
    let solid = block(v3(10., 8., 6.), BoxPosition::Corner(ORIGIN)).unwrap();
    let red = "#ff0000".parse().unwrap();
    for schema in SCHEMAS {
        let mut text = export("lines", &solid.painted().with_color(red), schema);
        let face = text
            .lines()
            .find(|l| l.contains("=ADVANCED_FACE("))
            .unwrap()
            .split_once('=')
            .unwrap()
            .0;
        let extra = format!(
            "#90000=COLOUR_RGB('',0.,0.,1.);\n#90001=CURVE_STYLE('',$,$,#90000);\n#90002=PRESENTATION_STYLE_ASSIGNMENT((#90001));\n#90003=STYLED_ITEM('',(#90002),{face});\n"
        );
        text.insert_str(text.rfind("ENDSEC;").unwrap(), &extra);
        let model = read_step(text.as_bytes(), Tolerance::STANDARD).unwrap();
        let body = model.bodies[0].shape.as_ref().unwrap();
        assert_eq!(body.lost_face_colors, 0);
        let colors = body.painted.triangle_colors();
        assert_eq!(colors.iter().filter(|&&c| c == Some(red)).count(), 12);
    }
}

#[test]
fn many_slotted_cones_keep_the_plain_hole_exact() {
    use feruscad_kernel::Solid;
    let plate = block(v3(120., 60., 3.), BoxPosition::Corner(v3(-6., -6., -3.))).unwrap();
    let slot = block(v3(10., 1., 2.), BoxPosition::Corner(v3(3., -0.5, -1.))).unwrap();
    let cut = pointed_cone().cut(&slot).unwrap();
    let mut parts: Vec<_> = (0..45)
        .map(|i| {
            let at = v3(f64::from(i % 9) * 12., f64::from(i / 9) * 12., 0.);
            cut.moved(Affine::shift(at)).unwrap()
        })
        .collect();
    parts.push(plate);
    let hole = cylinder(
        2.,
        5.,
        RoundOptions {
            at: v3(108., 0., -4.),
            ..Default::default()
        },
    )
    .unwrap();
    let part = Solid::join_all(&parts.iter().collect::<Vec<_>>())
        .unwrap()
        .cut(&hole)
        .unwrap()
        .painted();
    let group = StepGroup {
        name: "plate".parse().unwrap(),
        children: vec![StepChild::Part(StepPart {
            name: "array".parse().unwrap(),
            shape: &part,
            places: vec![Placement::STILL],
        })],
    };
    for schema in SCHEMAS {
        let file = write_step(&group, RoundFaces::Exact, schema).unwrap();
        assert_eq!(file.curved.exact, 1);
        assert_eq!(file.curved.facets, 45);
        assert_eq!(file.text().matches("=CYLINDRICAL_SURFACE(").count(), 1);
    }
}

/// Both longitudes must start at the apex and reach the rim at the same parameter
/// as the unit line in space, even when the reference plane moves with the cone
fn check_cone_pcurves(text: &str) {
    use feruscad_kernel::trig::sin_cos;
    use std::f64::consts::TAU;

    let record = |id: &str| {
        let prefix = format!("{id}=");
        text.lines().find_map(|l| l.strip_prefix(&prefix)).unwrap()
    };
    fn link(line: &str, index: usize) -> &str {
        line.split(',')
            .nth(index)
            .unwrap()
            .trim_matches(['(', ')', ';'])
    }
    let xyz = |id| {
        let r = record(id);
        let [x, y, z] = [1, 2, 3].map(|i| link(r, i).parse().unwrap());
        v3(x, y, z)
    };
    let seam = text.lines().find(|l| l.contains("=SEAM_CURVE(")).unwrap();
    let line = record(link(seam, 1));
    let tip = xyz(link(line, 1));
    let vector = record(link(line, 2));
    let along = xyz(link(vector, 1));
    assert_eq!(link(vector, 2), "1.");
    let length = v3(5., 0., 10.).len();
    for (i, longitude) in [(2, TAU), (3, 0.)] {
        let curve = record(link(seam, i));
        let cone = record(link(curve, 1));
        let frame = record(link(cone, 1));
        let [center, z, x] = [1, 2, 3].map(|i| xyz(link(frame, i)));
        let radius: f64 = link(cone, 2).parse().unwrap();
        let (sin, cos) = sin_cos(link(cone, 3).parse().unwrap());
        let def = record(link(curve, 2));
        let line = record(link(def, 1));
        let origin = record(link(line, 1));
        let vector = record(link(line, 2));
        let u: f64 = link(origin, 1).parse().unwrap();
        assert!((u - longitude).abs() < 1e-12);
        let v: f64 = link(origin, 2).parse().unwrap();
        assert_eq!(record(link(vector, 1)), "DIRECTION('',(0.,1.));");
        assert_eq!(link(vector, 2), "1.");
        for distance in [0., length] {
            let at = v + distance;
            let on_surface = center + x * (radius + at * sin) + z * (at * cos);
            assert!(on_surface.distance_to(tip + along * distance) < 1e-9);
        }
    }
}
