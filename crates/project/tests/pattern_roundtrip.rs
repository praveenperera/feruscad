//! Version 1 model text retains editable patterns and integer bounds.

#[path = "project/zipped.rs"]
mod zipped;

use feruscad_files::parametric::*;
use feruscad_kernel::{PlaneName, v2};
use feruscad_project::{Project, ProjectParts, Sources, open_project_bytes, save_project_bytes};
use serde_json::json;
use zipped::{relist, swap, unzipped, zipped};

fn key(s: &str) -> Key {
    s.parse().unwrap()
}

fn circle(r: f64) -> PlannedSketch {
    PlannedSketch::new(
        vec![PlannedPoint {
            name: key("c"),
            near: v2(0., 0.),
        }],
        vec![PlannedRule::At {
            point: key("c"),
            x: Formula::mm(0.),
            y: Formula::mm(0.),
        }],
        PlannedLoop::Circle {
            center: key("c"),
            radius: Formula::mm(r),
        },
        vec![],
    )
    .unwrap()
}

fn project(layout: PatternLayout, op: PatternOp) -> Project {
    let first = FirstFeature {
        name: key("seed"),
        work: FirstWork::Pad {
            on: PlaneName::Xy.into(),
            sketch: circle(1.),
            height: Formula::mm(3.),
            origin: StepOrigin::Authored,
        },
    };
    let step = PlannedFeature {
        name: key("pattern"),
        origin: StepOrigin::Authored,
        work: Work::Pattern(PlannedPattern::new(layout, op)),
    };
    let parameters = Parameters::new(vec![(key("count"), Formula::number(3.))])
        .unwrap()
        .with_integer(&key("count"), 1..=8)
        .unwrap();
    let model = ParametricModel::new(
        key("test"),
        ModelParts {
            parameters,
            parts: vec![PlannedPart::single(key("part"), first, vec![step])],
            ..Default::default()
        },
    )
    .unwrap();
    let entry = "main.fcad".parse().unwrap();
    Project::new(ProjectParts {
        sources: Sources::new(
            entry,
            [("main.fcad".parse().unwrap(), b"// pattern".to_vec())],
        )
        .unwrap(),
        model,
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap()
}

fn linear() -> Project {
    project(
        PatternLayout::Linear {
            count: Formula::of(&key("count")),
            step: [4., 0., 0.].map(Formula::mm),
            centered: true,
        },
        PatternOp::Body,
    )
}

fn reopen(project: &Project) -> Project {
    let saved = save_project_bytes(project).unwrap();
    let back = open_project_bytes(&saved.bytes).unwrap();
    assert!(back.report.is_clean());
    assert_eq!(back.project.model().parts(), project.model().parts());
    assert_eq!(
        back.project.model().parameters(),
        project.model().parameters()
    );
    back.project
}

#[test]
fn save_reopen_edit_rebuild() {
    let back = reopen(&linear());
    let volume = |model: &ParametricModel| {
        model.rebuild().unwrap().parts()[0]
            .single_body()
            .unwrap()
            .solid
            .volume()
    };
    let before = volume(back.model());
    for bad in [0., 2.5, 9.] {
        assert!(
            back.model()
                .with_parameter(&key("count"), Formula::number(bad))
                .is_err()
        );
    }
    let edited = back
        .model()
        .with_parameter(&key("count"), Formula::number(6.))
        .unwrap();
    let again = reopen(&back.with_model(edited, Default::default()).unwrap());
    assert!((volume(again.model()) - 2. * before).abs() < 1e-7);
}

#[test]
fn layout_and_operand_equations_survive() {
    let count = Formula::of(&key("count"));
    let grid = PatternLayout::Grid {
        cols: count.clone(),
        rows: Formula::number(2.),
        step_x: [4., 0., 0.].map(Formula::mm),
        step_y: [0., 5., 0.].map(Formula::mm),
        centered: true,
        row_stagger: Some(Formula::mm(2.)),
    };
    let prism = Operand::Prism {
        on: PlaneName::Xy.into(),
        sketch: circle(0.25),
        height: Formula::mm(4.),
    };
    reopen(&project(grid, PatternOp::Cut(prism)));
    let seed = linear().model().parts()[0]
        .single_body()
        .unwrap()
        .first
        .clone();
    let tool = PlannedBody {
        name: key("tool"),
        first: FirstFeature {
            name: key("boss"),
            ..seed
        },
        then: vec![],
    };
    for step_angle in [None, Some(Formula::degrees(180.) / count.clone())] {
        let layout = PatternLayout::Circular {
            count: count.clone(),
            origin: [2., 1., 0.].map(Formula::mm),
            axis: PlannedDirection::Vector([0., 0., 1.].map(Formula::mm)),
            start_angle: Formula::degrees(10.),
            step_angle,
        };
        reopen(&project(
            layout,
            PatternOp::Join(Operand::Construction(Box::new(tool.clone()))),
        ));
    }
    let ring = PatternLayout::Ring {
        count: count.clone(),
        radius: Formula::mm(3.),
        start_angle: Formula::degrees(10.),
        step_angle: Formula::degrees(360.) / count.clone(),
    };
    reopen(&project(
        ring,
        PatternOp::Join(Operand::Construction(Box::new(tool))),
    ));
}

#[test]
fn tampering_is_rejected_even_with_updated_manifest() {
    let original = unzipped(&save_project_bytes(&linear()).unwrap().bytes);
    for bad in [0., -1., 2.5, 9.] {
        let mut files = original.clone();
        let mut model: serde_json::Value = serde_json::from_slice(&files["model.json"]).unwrap();
        model["parameters"][0]["formula"][0]["value"]["amount"] = json!(bad);
        files.insert("model.json".into(), serde_json::to_vec(&model).unwrap());
        relist(&mut files, "model.json");
        let err = open_project_bytes(&zipped(&files)).unwrap_err();
        assert!(err.to_string().contains("integer"), "{err}");
    }
    let mut files = original;
    let text = String::from_utf8(files["model.json"].clone()).unwrap();
    let start = text.find("\"parameter\"").unwrap();
    let end = start + text[start..].find('}').unwrap();
    swap(
        &mut files,
        "model.json",
        &text[start..end],
        r#""value":{"amount":257}"#,
    );
    relist(&mut files, "model.json");
    let err = open_project_bytes(&zipped(&files)).unwrap_err();
    assert!(err.to_string().contains("integer"), "{err}");
}
