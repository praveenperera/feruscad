//! Measurements of the finished part and their editable limits.
use std::sync::Arc;

use feruscad_files::graph::FeatureGraph;
use feruscad_files::parametric::{
    Check, FirstFeature, FirstWork, Formula, FormulaExpr, FormulaOp, Key, Limit, Measurement,
    ModelError, ModelParts, Parameters, ParametricModel, PlannedPart, PlannedRequirement, Purpose,
    Status,
};
use feruscad_kernel::{BoxPosition, ORIGIN, block, v3};
use feruscad_units::Volume;

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

#[test]
fn every_formula_node_round_trips_through_the_public_view() {
    fn rebuild(expr: &FormulaExpr) -> Formula {
        match expr {
            FormulaExpr::Value(value) => Formula::value(*value),
            FormulaExpr::Parameter(name) => Formula::parameter(name.clone()),
            FormulaExpr::Negative(inner) => -rebuild(inner),
            FormulaExpr::Absolute(inner) => rebuild(inner).abs(),
            FormulaExpr::Sin(inner) => rebuild(inner).sin(),
            FormulaExpr::Cos(inner) => rebuild(inner).cos(),
            FormulaExpr::Tan(inner) => rebuild(inner).tan(),
            FormulaExpr::PositiveLength(inner) => rebuild(inner).positive_length(),
            FormulaExpr::Sqrt(inner) => rebuild(inner).sqrt(),
            FormulaExpr::Floor(inner) => rebuild(inner).floor(),
            FormulaExpr::Squared(inner) => rebuild(inner).squared(),
            FormulaExpr::Both(left, op, right) => {
                let left = rebuild(left);
                let right = rebuild(right);
                match op {
                    FormulaOp::Plus => left + right,
                    FormulaOp::Minus => left - right,
                    FormulaOp::Times => left * right,
                    FormulaOp::Over => left / right,
                    FormulaOp::Minimum => left.min(right),
                    FormulaOp::Maximum => left.max(right),
                }
            }
        }
    }

    let width = Formula::of(&key("width"));
    let gap = (-(width / 2. - Formula::mm(3.))).abs();
    let area = Formula::mm(4.) * Formula::mm(5.);
    let original = (gap + Formula::mm(1.)).squared().maximum(area);
    let a = Formula::of(&key("angle"));
    let original =
        original.sqrt().min(Formula::mm(8.)) * (a.clone().sin() + a.clone().tan() - a.cos());
    let rebuilt = rebuild(original.view());
    assert_eq!(rebuilt, original);
}

#[test]
fn roots_and_trig_check_units_and_domain() {
    let p = Parameters::default();
    for bad in [
        Formula::number(-1.).sqrt(),
        Formula::mm(1.).sqrt(),
        Formula::mm(1.).sin(),
        Formula::number(2.).cos(),
        Formula::degrees(90.).tan(),
        Formula::mm(1.).min(Formula::degrees(1.)),
    ] {
        assert!(p.value_of(&bad).is_err(), "{bad}");
    }
    for (expr, want) in [
        (Formula::mm(4.).squared().sqrt(), Formula::mm(4.)),
        (Formula::number(9.).sqrt(), Formula::number(3.)),
        (
            Formula::degrees(45.).squared().sqrt(),
            Formula::degrees(45.),
        ),
        (
            Formula::mm(2.).squared().squared().sqrt(),
            Formula::mm(2.).squared(),
        ),
        (Formula::degrees(90.).sin(), Formula::number(1.)),
        (Formula::degrees(180.).cos(), Formula::number(-1.)),
    ] {
        assert_eq!(p.value_of(&expr).unwrap(), p.value_of(&want).unwrap());
    }
}

fn measured(part: &str, size: Formula) -> Result<ParametricModel, ModelError> {
    let solid = block(v3(2., 3., 4.), BoxPosition::Corner(ORIGIN)).unwrap();
    let plan = ModelParts {
        parameters: Parameters::new(vec![(key("cap"), Formula::fixed(Volume::mm3(25.)))]).unwrap(),
        parts: vec![PlannedPart::single(
            key("stock"),
            FirstFeature {
                name: key("base"),
                work: FirstWork::Imported(Arc::new(solid)),
            },
            vec![],
        )],
        requirements: vec![PlannedRequirement {
            name: key("material"),
            purpose: Purpose::Functional,
            reason: "Limit the material used".into(),
            check: Check::Measured {
                part: key(part),
                measurement: Measurement::Volume,
                limit: Limit::LessOrEqual,
                size,
            },
        }],
        ..ModelParts::default()
    };
    ParametricModel::new(key("plate"), plan)
}

#[test]
fn measurement_limits_follow_renames_in_the_graph_and_rebuild() {
    let cap = key("cap");
    let budget = key("budget");
    let m = measured("stock", Formula::of(&cap)).unwrap();
    let m = m.with_parameter_renamed(&cap, &budget).unwrap();
    assert_eq!(
        m.requirements().next().unwrap().0.check,
        Check::Measured {
            part: key("stock"),
            measurement: Measurement::Volume,
            limit: Limit::LessOrEqual,
            size: Formula::of(&budget),
        }
    );
    let affected = m.affected_by(&budget).unwrap();
    assert!(affected.features.is_empty());
    assert!(affected.requirements.contains("material"));
    let built = m.rebuild().unwrap();
    let graph = FeatureGraph::of_model(&built, &[]).unwrap();
    assert_eq!(graph.requirements[0].check, "volume of stock <= budget");
    assert_eq!(
        built.model().status(&key("material")),
        Ok(&Status::Measured)
    );
    let changed = built
        .model()
        .with_parameter(&budget, Formula::fixed(Volume::mm3(23.)))
        .unwrap();
    let rebuilt = changed.rebuild().unwrap();
    assert!(matches!(
        rebuilt.model().status(&key("material")),
        Ok(Status::Failed { .. })
    ));
}

#[test]
fn measurements_require_a_known_part_and_matching_units() {
    assert!(matches!(
        measured("absent", Formula::of(&key("cap"))),
        Err(ModelError::Missing { .. })
    ));
    assert!(matches!(
        measured("stock", Formula::mm(1.)),
        Err(ModelError::Formula { .. })
    ));
}

#[test]
fn rebuilt_stages_expose_intermediate_solids() {
    use feruscad_files::parametric::{
        Depth, PlannedFeature, PlannedLoop, PlannedPoint, PlannedRule, PlannedSketch, StepOrigin,
        Support, Work,
    };
    use feruscad_kernel::{FaceName, PlaneName, v2};

    let stock = block(v3(20., 20., 10.), BoxPosition::Corner(ORIGIN)).unwrap();
    let hole_sketch = PlannedSketch::new(
        vec![PlannedPoint {
            name: key("c"),
            near: v2(10., 10.),
        }],
        vec![PlannedRule::At {
            point: key("c"),
            x: Formula::mm(10.),
            y: Formula::mm(10.),
        }],
        PlannedLoop::Circle {
            center: key("c"),
            radius: Formula::mm(3.),
        },
        vec![],
    )
    .unwrap();
    let model = ParametricModel::new(
        key("stages"),
        ModelParts {
            parts: vec![PlannedPart::single(
                key("plate"),
                FirstFeature {
                    name: key("base"),
                    work: FirstWork::Imported(Arc::new(stock)),
                },
                vec![PlannedFeature {
                    name: key("bore"),
                    work: Work::Pocket {
                        on: Support::Face(FaceName::feature("base").end()),
                        sketch: hole_sketch,
                        depth: Depth::Through,
                    },
                    origin: StepOrigin::Authored,
                }],
            )],
            ..ModelParts::default()
        },
    )
    .unwrap();
    let built = model.rebuild().unwrap();
    let part = built.part(&key("plate")).unwrap().single_body().unwrap();
    assert_eq!(part.stage_count(), 2);
    let first = part.stage_solid(0).unwrap();
    let second = part.stage_solid(1).unwrap();
    assert!(part.stage_solid(2).is_none());
    assert!((first.volume() - 4000.).abs() < 1e-6);
    assert!(second.volume() < first.volume() - 250.);
    assert_eq!(second.volume(), part.solid.volume());
    let _ = PlaneName::Xy;
}

#[test]
fn rounded_corners_leave_room_for_straight_edges() {
    use feruscad_files::parametric::PlannedLoop;
    let mm = Formula::mm;
    let p = Parameters::default();
    let resolve = |w, h, r| PlannedLoop::rounded_dimensions(&p, &mm(w), &mm(h), &mm(r));
    assert_eq!(resolve(8., 10., 0.).unwrap(), [8., 10., 0.]);
    assert_eq!(resolve(8., 10., 3.).unwrap(), [8., 10., 3.]);
    for (w, h, r) in [
        (8., 10., 4.),
        (8., 6., 3.),
        (0., 2., 0.),
        (2., -1., 0.),
        (8., 8., -1.),
    ] {
        assert!(resolve(w, h, r).is_err());
    }
    assert!(PlannedLoop::rounded_dimensions(&p, &mm(8.), &mm(10.), &Formula::number(2.)).is_err());
}
