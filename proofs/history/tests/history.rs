//! Ties to the complete implementation, including counterexamples to stronger rules

use feruscad_files::parametric::{
    Check, FirstFeature, FirstWork, Formula, FormulaError, IntentKind, ItemId, Key, Limit,
    ModelError, ModelParts, Origin, Outcome, Parameters, ParametricModel, PlannedFeature,
    PlannedLoop, PlannedPart, PlannedPoint, PlannedRequirement, PlannedRule, PlannedSketch,
    Purpose, Status, StepOrigin, Transfer, Work,
};
use feruscad_kernel::{PlaneName, v2};
use feruscad_units::{Dimension, Quantity};

fn key(s: &str) -> Key {
    s.parse().unwrap()
}

#[test]
fn every_three_parameter_graph_agrees_with_path_search() {
    let names = ["a", "b", "c"].map(key);
    for mask in 0..512 {
        let mut reach = [[false; 3]; 3];
        let mut formulas = Vec::new();
        for (i, name) in names.iter().enumerate() {
            let mut f = Formula::number(1.0);
            for (j, other) in names.iter().enumerate() {
                if mask & (1 << (3 * i + j)) != 0 {
                    reach[j][i] = true;
                    f = f + Formula::of(other);
                }
            }
            formulas.push((name.clone(), f));
        }
        for k in 0..3 {
            for i in 0..3 {
                for j in 0..3 {
                    reach[i][j] |= reach[i][k] && reach[k][j];
                }
            }
        }
        let p = Parameters::new(formulas);
        if (0..3).any(|i| reach[i][i]) {
            assert!(matches!(p, Err(FormulaError::Circle { .. })), "{mask}");
        } else {
            let p = p.unwrap();
            for (i, name) in names.iter().enumerate() {
                let found = p.driven_by(name);
                for (j, other) in names.iter().enumerate() {
                    assert_eq!(found.contains(other), i == j || reach[i][j], "{mask}");
                }
            }
        }
    }
}

fn design(left: Formula, right: Formula) -> ParametricModel {
    let radius = key("r");
    let sketch = PlannedSketch::new(
        vec![PlannedPoint {
            name: key("p"),
            near: v2(0.0, 0.0),
        }],
        vec![PlannedRule::At {
            point: key("p"),
            x: Formula::mm(0.0),
            y: Formula::mm(0.0),
        }],
        PlannedLoop::Circle {
            center: key("p"),
            radius: Formula::of(&radius),
        },
        vec![],
    )
    .unwrap();
    let first = FirstFeature {
        name: key("disc"),
        work: FirstWork::Pad {
            on: PlaneName::Xy,
            sketch,
            height: Formula::mm(3.0),
            origin: StepOrigin::Inferred,
        },
    };
    let requirement = |name, check| PlannedRequirement {
        name: key(name),
        purpose: Purpose::Functional,
        reason: String::new(),
        check,
    };
    let parts = ModelParts {
        parameters: Parameters::new(vec![(radius, Formula::mm(5.0))]).unwrap(),
        parts: vec![PlannedPart {
            name: key("part"),
            first,
            then: vec![],
        }],
        requirements: vec![
            requirement(
                "mass",
                Check::Formula {
                    left,
                    limit: Limit::AtLeast,
                    right,
                },
            ),
            requirement("review", Check::Outside),
        ],
        ..ModelParts::default()
    };
    ParametricModel::new(key("test"), parts).unwrap()
}

#[test]
fn real_edits_discard_both_kinds_of_answer_and_keep_live_notes() {
    let r = key("r");
    let name = key("mass");
    let part = key("part");
    let model = design(Formula::of(&r), Formula::mm(1.0));
    let built = model.rebuild().unwrap();
    let current = built
        .model()
        .with_claim(&key("review"), "test", Ok(()))
        .unwrap();
    assert_eq!(current.status(&name).unwrap(), &Status::Measured);
    assert!(matches!(
        current.with_claim(&name, "test", Ok(())),
        Err(ModelError::Measured { .. })
    ));
    let changed = current.affected_by(&r).unwrap();
    assert!(changed.features.contains(&(part.clone(), key("disc"))));
    assert!(changed.requirements.contains(&name));
    let note = Transfer {
        what: IntentKind::Sketches,
        of: ItemId::Param(current.param_id(&r).unwrap()),
        origin: Origin::Imported,
        outcome: Outcome::Unsupported,
        why: "lost".into(),
    };
    let current = current.with_note(note.clone()).unwrap();
    let next = current
        .with_parameter(&r, Formula::mm(6.0))
        .unwrap()
        .with_parameter_renamed(&r, &key("width"))
        .unwrap();
    assert_eq!(next.requirements().len(), 2);
    assert!(next.requirements().all(|(_, v)| matches!(
        v,
        Status::Invalidated {
            held_before: true,
            ..
        }
    )));
    assert_eq!(next.parts()[0].first.origin(), Origin::Inferred);
    assert!(next.transfers().contains(&note));
    assert_eq!(
        next.transfers()
            .iter()
            .filter(|t| t.outcome == Outcome::Invalidated)
            .count(),
        2
    );
    let extra = PlannedFeature {
        name: key("round"),
        work: Work::Round {
            edges: vec![],
            radius: Formula::mm(1.0),
        },
        origin: StepOrigin::Inferred,
    };
    let added = current.with_feature(&part, extra).unwrap();
    assert!(matches!(
        added.status(&name),
        Ok(Status::Invalidated { .. })
    ));
    let of = ItemId::Feature(added.feature_id(&part, &key("round")).unwrap());
    let lost = Transfer { of, ..note };
    let noted = added.with_note(lost.clone()).unwrap();
    assert!(noted.transfers().contains(&lost));
    let removed = noted.without_feature(&part, &key("round")).unwrap();
    assert!(!removed.transfers().contains(&lost));
}

#[test]
fn limits_of_rounding_protection() {
    let plain = Formula::number;
    let rest = plain(0.3) - plain(0.1) - plain(0.2);
    let p = Parameters::default();
    assert!(p.value_of(&(plain(1.0) / plain(0.0))).is_err());
    assert!(p.value_of(&(plain(1.0) / rest.clone())).unwrap().value < -1e15);
    let holds = |a, b| {
        let built = design(a, b).rebuild().unwrap();
        built.model().status(&key("mass")).unwrap() == &Status::Measured
    };
    assert!(!holds(plain(1.0) / rest.clone(), plain(1.0)));
    assert!(holds(plain(1.0) / (-rest), plain(1.0)));
    let mass = |t| Formula::fixed(Quantity::new(t, Dimension::MASS));
    assert!(!holds(mass(0.0), mass(0.5e-6)));
    assert!(holds(mass(1e6) - mass(1e6), mass(0.5e-6)));
}
