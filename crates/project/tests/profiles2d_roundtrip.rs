//! The archive must preserve the operations that built a profile, including its drivers.

#[path = "project/zipped.rs"]
mod zipped;

use feruscad_files::parametric::{
    FirstFeature, FirstWork, Formula, Key, ModelParts, Parameters, ParametricModel,
    PlannedCornerJoin, PlannedLoop, PlannedPart, PlannedPlane, PlannedPoint,
    PlannedProfile2d as Profile2d, PlannedRule,
    PlannedSegment2d::{ArcTo, LineTo},
    PlannedSketch, ProfileBoolOp, StepOrigin,
};
use feruscad_kernel::{Drawing, Loop, Path, Plane, PlaneName, Profile, Tolerance, v2};
use feruscad_project::{
    FileName, OpenError, Project, ProjectParts, Sources, open_project_bytes, save_project_bytes,
};

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn xy(x: f64, y: f64) -> [Formula; 2] {
    [Formula::mm(x), Formula::mm(y)]
}

fn combine(op: ProfileBoolOp, left: Profile2d, right: Profile2d) -> Profile2d {
    Profile2d::Boolean {
        op,
        left: Box::new(left),
        right: Box::new(right),
    }
}

fn project(join: PlannedCornerJoin) -> Project {
    use ProfileBoolOp::*;
    let mm = Formula::mm;
    let w = Formula::of(&key("width"));
    let path = Profile2d::Path {
        start: xy(-5., -4.),
        segments: vec![
            LineTo {
                x: mm(8.),
                y: mm(-4.),
            },
            ArcTo {
                through: xy(12., 0.),
                x: mm(8.),
                y: mm(4.),
            },
            LineTo {
                x: mm(-5.),
                y: mm(4.),
            },
        ],
        closed: true,
    };
    let tab = Profile2d::Slot {
        from: xy(-8., 0.),
        to: xy(-2., 0.),
        width: w.clone(),
    };
    let mask = Profile2d::RegularPolygon {
        center: xy(0., 0.),
        radius: mm(11.),
        sides: Formula::of(&key("count")),
        rotation: Formula::degrees(0.),
    };
    let bore = Profile2d::Loop(Box::new(PlannedLoop::Circle {
        center: key("c"),
        radius: w / 4.,
    }));
    let base = combine(
        Difference,
        combine(Intersection, combine(Union, path, tab), mask),
        bore,
    );
    let outline = Profile2d::Offset {
        base: Box::new(base),
        distance: mm(0.25),
        join,
    };
    let sketch = PlannedSketch::new(
        vec![PlannedPoint {
            name: key("c"),
            near: v2(0., 0.),
        }],
        vec![PlannedRule::Coordinates {
            point: key("c"),
            x: mm(0.),
            y: mm(0.),
        }],
        PlannedLoop::Profile2d(Box::new(outline)),
        vec![],
    )
    .unwrap();
    let first = FirstFeature {
        name: key("pad"),
        work: FirstWork::Pad {
            on: PlannedPlane::xy(),
            sketch,
            height: mm(3.),
            origin: StepOrigin::Authored,
        },
    };
    let model = ParametricModel::new(
        key("design"),
        ModelParts {
            parameters: Parameters::new(vec![
                (key("width"), mm(4.)),
                (key("count"), Formula::number(8.)),
            ])
            .unwrap(),
            parts: vec![PlannedPart::single(key("plate"), first, vec![])],
            ..Default::default()
        },
    )
    .unwrap();
    let entry: FileName = "profile.fcad".parse().unwrap();
    Project::new(ProjectParts {
        sources: Sources::new(entry.clone(), [(entry, vec![])]).unwrap(),
        model,
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap()
}

fn reopen(p: &Project) -> Project {
    let bytes = save_project_bytes(p).unwrap().bytes;
    let opened = open_project_bytes(&bytes).unwrap();
    assert!(opened.report.is_clean());
    let back = opened.project;
    assert_eq!(back.model().parts(), p.model().parts());
    assert_eq!(
        back.model().parameters().formulas(),
        p.model().parameters().formulas()
    );
    assert_eq!(save_project_bytes(&back).unwrap().bytes, bytes);
    back
}

fn check(p: &Project, w: f64, n: usize, join: PlannedCornerJoin) {
    let draw = |l| Drawing::from(Profile::new(l).unwrap());
    let mut path = Path::start(v2(-5., -4.)).unwrap();
    path.line_to(v2(8., -4.))
        .unwrap()
        .tangent_arc_to(v2(8., 4.))
        .unwrap()
        .line_to(v2(-5., 4.))
        .unwrap();
    let mut tab = Path::start(v2(-8., -w / 2.)).unwrap();
    tab.line_to(v2(-2., -w / 2.))
        .unwrap()
        .tangent_arc_to(v2(-2., w / 2.))
        .unwrap()
        .line_to(v2(-8., w / 2.))
        .unwrap()
        .tangent_arc_to(v2(-8., -w / 2.))
        .unwrap();
    let direct = draw(path.close().unwrap())
        .join(&draw(tab.close().unwrap()))
        .unwrap()
        .common(&draw(Loop::polysides(11., n, 0.).unwrap()))
        .unwrap()
        .cut(&draw(Loop::circle(w / 4.).unwrap()))
        .unwrap()
        .offset(0.25, join)
        .unwrap()
        .on(Plane::named(PlaneName::Xy, 0.).unwrap())
        .extrude(3., Tolerance::STANDARD)
        .unwrap();
    let built = p.model().rebuild().unwrap();
    let solid = &built
        .part(&key("plate"))
        .unwrap()
        .single_body()
        .unwrap()
        .solid;
    assert!((solid.volume() - direct.volume()).abs() < 1e-8);
    assert!(solid.centroid().distance_to(direct.centroid()) < 1e-9);
    assert!(solid.bounds().low.distance_to(direct.bounds().low) < 1e-9);
    assert!(solid.bounds().high.distance_to(direct.bounds().high) < 1e-9);
}

#[test]
fn nested_profile_survives_reopen_edit_rebuild_and_resave() {
    use PlannedCornerJoin::*;
    for join in [Round, Bevel, Miter] {
        let back = reopen(&project(join));
        check(&back, 4., 8, join);
        let model = back
            .model()
            .with_parameter(&key("width"), Formula::mm(5.))
            .unwrap()
            .with_parameter(&key("count"), Formula::number(7.))
            .unwrap();
        let edited = back.with_model(model, Default::default()).unwrap();
        check(&edited, 5., 7, join);
        check(&reopen(&edited), 5., 7, join);
    }
}

#[test]
fn malformed_profiles_fail_even_with_an_updated_manifest() {
    let bytes = save_project_bytes(&project(PlannedCornerJoin::Round))
        .unwrap()
        .bytes;
    for (from, to) in [
        (r#""closed": true"#, r#""closed": false"#),
        (r#""closed": true"#, r#""closed": true, "extra": 1"#),
        (r#""arc_to""#, r#""unknown_segment""#),
        (r#""through""#, r#""radius""#),
        (r#""union""#, r#""xor""#),
        (r#""round""#, r#""unknown_join""#),
        (r#""parameter": "count""#, r#""parameter": "width""#),
    ] {
        let mut files = zipped::unzipped(&bytes);
        zipped::swap(&mut files, "model.json", from, to);
        zipped::relist(&mut files, "model.json");
        assert!(
            matches!(
                open_project_bytes(&zipped::zipped(&files)),
                Err(OpenError::Model(_))
            ),
            "{to}"
        );
    }
}

#[test]
fn excessive_profile_nesting_is_rejected() {
    let bytes = save_project_bytes(&project(PlannedCornerJoin::Round))
        .unwrap()
        .bytes;
    let mut files = zipped::unzipped(&bytes);
    let mut model: serde_json::Value = serde_json::from_slice(&files["model.json"]).unwrap();
    let profile = &mut model["parts"][0]["first"]["work"]["pad"]["sketch"]["outline"]["profile2d"];
    let mut wrapper = profile.clone();
    for _ in 0..32 {
        wrapper["offset"]["base"] = profile.take();
        *profile = wrapper.clone();
    }
    files.insert("model.json".into(), serde_json::to_vec(&model).unwrap());
    zipped::relist(&mut files, "model.json");
    assert!(matches!(
        open_project_bytes(&zipped::zipped(&files)),
        Err(OpenError::Model(feruscad_project::ModelReadError::Sketch(
            feruscad_files::parametric::SketchPlanError::ProfileNesting
        )))
    ));
}
