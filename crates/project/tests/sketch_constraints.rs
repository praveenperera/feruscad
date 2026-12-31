//! Edit a constrained sketch after reopening a project.

use feruscad_files::parametric::*;
use feruscad_kernel::v2;
use feruscad_project::{Project, ProjectParts, Sources, open_project_bytes, save_project_bytes};

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

#[test]
fn slot_constraints_survive_save_reopen_and_edit() {
    use PlannedRule::*;
    let points = [
        ("a", 0., 0.),
        ("b", 8., 0.),
        ("c", 8., 3.),
        ("d", 0., 3.),
        ("m", 4., 0.),
        ("n", 4., 3.),
    ]
    .map(|(name, x, y)| PlannedPoint {
        name: key(name),
        near: v2(x, y),
    });
    let radius = || Formula::of(&key("radius"));
    let rules = vec![
        At {
            point: key("a"),
            x: Formula::mm(0.),
            y: Formula::mm(0.),
        },
        DistanceX {
            a: key("a"),
            b: key("b"),
            offset: Formula::of(&key("width")),
        },
        DistanceY {
            a: key("a"),
            b: key("b"),
            offset: Formula::mm(0.),
        },
        Parallel {
            a: key("a"),
            b: key("b"),
            c: key("c"),
            d: key("d"),
        },
        Perpendicular {
            a: key("a"),
            b: key("b"),
            c: key("a"),
            d: key("d"),
        },
        Midpoint {
            point: key("m"),
            a: key("a"),
            b: key("b"),
        },
        Midpoint {
            point: key("n"),
            a: key("c"),
            b: key("d"),
        },
        Symmetric {
            a: key("a"),
            b: key("b"),
            axis_a: key("m"),
            axis_b: key("n"),
        },
        PointOnCircle {
            point: key("a"),
            center: key("d"),
            radius: radius(),
        },
        TangentLineCircle {
            a: key("a"),
            b: key("b"),
            center: key("d"),
            radius: radius(),
        },
    ];
    let outline = PlannedLoop::Polygon(["a", "b", "c", "d"].map(key).to_vec());
    let sketch = PlannedSketch::new(points.to_vec(), rules, outline, vec![]).unwrap();
    let first = FirstFeature {
        name: key("pad"),
        work: FirstWork::Pad {
            on: PlannedPlane::xy(),
            sketch,
            height: Formula::mm(2.),
            origin: StepOrigin::Authored,
        },
    };
    let model = ParametricModel::new(
        key("slot"),
        ModelParts {
            parameters: Parameters::new(vec![
                (key("width"), Formula::mm(8.)),
                (key("radius"), Formula::mm(3.)),
            ])
            .unwrap(),
            parts: vec![PlannedPart::single(key("plate"), first, vec![])],
            ..Default::default()
        },
    )
    .unwrap();
    let project = Project::new(ProjectParts {
        sources: Sources::new(
            "main.fcad".parse().unwrap(),
            [("main.fcad".parse().unwrap(), b"// slot".to_vec())],
        )
        .unwrap(),
        model,
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap();
    let reopen = |project: &Project| {
        let saved = save_project_bytes(project).unwrap();
        let back = open_project_bytes(&saved.bytes).unwrap();
        assert!(back.report.is_clean());
        assert_eq!(back.project.model().parts(), project.model().parts());
        back.project
    };
    let back = reopen(&project);
    let edited = back
        .model()
        .with_parameter(&key("width"), Formula::mm(10.))
        .unwrap()
        .with_parameter(&key("radius"), Formula::mm(4.))
        .unwrap();
    let again = reopen(&back.with_model(edited, Default::default()).unwrap());
    let rebuilt = again.model().rebuild().unwrap();
    assert!((rebuilt.parts()[0].volume() - 80.).abs() < 1e-6);
}
