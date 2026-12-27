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
