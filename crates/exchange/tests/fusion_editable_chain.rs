//! Balls on a string that runs straight, around a wheel and straight again, with one file for all
//! values. The rods between them start and end a fixed way from the centers, along a unit vector
#![cfg(feature = "fusion")]

#[path = "shared/fusion_replay.rs"]
mod replay;

use std::f64::consts::PI;

use feruscad_exchange::{FusionEditability::EditableHistory, FusionExportError, write_fusion};
use feruscad_files::parametric::{
    Boolean, Check, FirstFeature, FirstWork, Formula, HistoryMode, Key, Limit, ModelParts, Operand,
    Parameters, ParametricModel, PlannedDirection, PlannedFeature, PlannedLoop, PlannedPart,
    PlannedPlane, PlannedPoint, PlannedRequirement, PlannedRule, PlannedShape, PlannedSketch,
    Purpose, StepOrigin, Work,
};
use feruscad_kernel::{Solid, v2};
use replay::Archive as Design;

/// Three coordinates along x, y and z
type Place = [Formula; 3];

const BALLS: usize = 8;

/// The way along the string from one ball to the next, in mm
const PITCH: f64 = 14.;

/// The length of the first straight run, in mm
const RUN: f64 = 25.;

/// How far from the centers of its balls a rod ends
const INSET: f64 = 3.;

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn of(name: &str) -> Formula {
    Formula::of(&key(name))
}

fn mm(value: f64) -> Formula {
    Formula::mm(value)
}

fn number(value: f64) -> Formula {
    Formula::number(value)
}

/// A place on the path, by the length of string before it
fn on_path(along: Formula) -> Place {
    let bend = of("wheel") * number(PI);
    let before = along.clone().min(mm(RUN));
    let around = mm(0.).max((along.clone() - mm(RUN)).min(bend.clone()));
    let after = mm(0.).max(along - mm(RUN) - bend);
    let turned = around / of("wheel") * Formula::degrees(180. / PI);
    [
        before - mm(RUN) + of("wheel") * turned.clone().sin() - after,
        of("wheel") * (number(1.) - turned.cos()),
        mm(0.),
    ]
}

/// The places of a ball and its neighbor. Links past the last one that counts share its place
fn link(index: usize) -> [Place; 2] {
    let last = number(index as f64).min(of("balls") - number(1.));
    let seat = |index: Formula| on_path(of("phase") + mm(PITCH) * index);
    [seat(last.clone() - number(1.)), seat(last)]
}

fn distance([from, to]: &[Place; 2]) -> Formula {
    let [x, y, z]: Place = std::array::from_fn(|i| to[i].clone() - from[i].clone());
    (x.squared() + y.squared() + z.squared()).sqrt()
}

fn ball(center: Place) -> PlannedShape {
    PlannedShape::Sphere {
        center,
        radius: mm(4.),
    }
}

fn join(name: &str, tool: Operand) -> PlannedFeature {
    PlannedFeature {
        name: key(name),
        work: Work::Boolean {
            op: Boolean::Join,
            tool,
        },
        origin: StepOrigin::Authored,
    }
}

/// A round rod that stays away from two places, the way the language writes one
fn rod(ends: &[Place; 2]) -> Operand {
    let [from, to] = ends;
    let share = number(1.) / (distance(ends) / mm(1.));
    let inset = |i: usize| (to[i].clone() - from[i].clone()) * share.clone() * number(INSET);
    let start: Place = std::array::from_fn(|i| from[i].clone() + inset(i));
    let end: Place = std::array::from_fn(|i| to[i].clone() - inset(i));
    let way: Place = std::array::from_fn(|i| end[i].clone() - start[i].clone());
    let middle = key("m");
    let sketch = PlannedSketch::new(
        vec![PlannedPoint {
            name: middle.clone(),
            near: v2(0., 0.),
        }],
        vec![PlannedRule::At {
            point: middle.clone(),
            x: mm(0.),
            y: mm(0.),
        }],
        PlannedLoop::Circle {
            center: middle,
            radius: mm(1.2),
        },
        vec![],
    )
    .unwrap();
    let height = distance(&[start.clone(), end]);
    Operand::Prism {
        on: PlannedPlane::Axial {
            origin: Box::new(start),
            normal: Box::new(PlannedDirection::Vector(way)),
        },
        sketch,
        height,
    }
}

/// The chain with one check for each pair of neighbors
fn chain(check: impl Fn(Formula) -> Option<Check>) -> ParametricModel {
    let mut steps = Vec::new();
    let mut requirements = Vec::new();
    for index in 1..BALLS {
        let ends = link(index);
        let [_, next] = ends.clone();
        steps.push(join(&format!("rod_{index}"), rod(&ends)));
        steps.push(join(&format!("ball_{index}"), Operand::Shape(ball(next))));
        if let Some(check) = check(distance(&ends)) {
            requirements.push(PlannedRequirement {
                name: key(&format!("apart_{index}")),
                purpose: Purpose::Functional,
                reason: "neighbors stay apart".into(),
                check,
            });
        }
    }
    let first = FirstFeature {
        name: key("stock"),
        work: FirstWork::Shape(ball(on_path(of("phase")))),
    };
    let sizes = vec![
        (key("wheel"), mm(20.)),
        (key("phase"), mm(3.)),
        (key("balls"), number(BALLS as f64)),
    ];
    let limits = [
        ("wheel", Limit::GreaterOrEqual, mm(12.)),
        ("balls", Limit::GreaterOrEqual, number(2.)),
    ];
    requirements.extend(
        limits
            .into_iter()
            .map(|(name, limit, right)| PlannedRequirement {
                name: key(&format!("least_{name}")),
                purpose: Purpose::Functional,
                reason: "the range of the input".into(),
                check: Check::Formula {
                    left: of(name),
                    limit,
                    right,
                },
            }),
    );
    ParametricModel::new(
        key("design"),
        ModelParts {
            requirements,
            parameters: Parameters::new(sizes).unwrap(),
            parts: vec![PlannedPart::single(key("part"), first, steps)],
            ..Default::default()
        },
    )
    .unwrap()
}

fn apart(limit: Limit, least: f64) -> impl Fn(Formula) -> Option<Check> {
    move |left| {
        Some(Check::Formula {
            left,
            limit,
            right: mm(least),
        })
    }
}

fn solid(model: &ParametricModel) -> Solid {
    let rebuilt = model.rebuild().unwrap();
    Solid::clone(&rebuilt.parts()[0].single_body().unwrap().solid)
}

fn refusal(model: &ParametricModel) -> String {
    match write_fusion(&model.rebuild().unwrap(), &key("part"), HistoryMode::Strict) {
        Err(FusionExportError::StrictHistoryRefused { reasons, .. }) => format!("{reasons:?}"),
        Err(other) => panic!("{other:?}"),
        Ok(_) => panic!("the file has an editable history"),
    }
}

/// Compares a part from the equations of a file with one from the source for the same value
fn assert_follows(file: &Design, model: &ParametricModel, name: &str, value: Formula) {
    let label = format!("{name} = {value}");
    let edit = model.parameters().value_of(&value).unwrap().value;
    let own = file.solid(&[(name, edit)]);
    let wanted = solid(&model.with_parameter(&key(name), value).unwrap());
    let (a, b) = (wanted.volume(), own.volume());
    // facets of round faces start at other angles in the two solids
    assert!((a - b).abs() < a * 5e-4, "{label}: volume {b} and not {a}");
    let both = wanted.intersect(&own).unwrap().volume();
    assert!(
        (a - both).abs() < a * 2.5e-3,
        "{label}: only {both} of {a} is shared"
    );
    let (a, b) = (wanted.bounds(), own.bounds());
    let off = a.low.distance_to(b.low).max(a.high.distance_to(b.high));
    assert!(off < 0.03, "{label}: {b:?} and not {a:?}");
    println!(
        "{label}: volume {:.3}, bounds {:?}",
        wanted.volume(),
        wanted.bounds()
    );
}

#[test]
fn rods_follow_a_chain_around_a_wheel() {
    let model = chain(apart(Limit::GreaterOrEqual, 1.));
    let rebuilt = model.rebuild().unwrap();
    let file = write_fusion(&rebuilt, &key("part"), HistoryMode::Strict).unwrap();
    assert_eq!(file.editability, EditableHistory);
    let limits = file.transfers.iter().filter(|own| {
        own.reason == "source_limits"
            && own
                .consequence
                .as_deref()
                .is_some_and(|why| why.contains("stays away from 0"))
    });
    // the path divides by the wheel. Each rod divides by the distance between its balls, and its
    // direction by its own length
    assert_eq!(limits.count(), 1 + 2 * (BALLS - 1));
    if let Some(dir) = std::env::var_os("FUSION_SAMPLES") {
        std::fs::write(std::path::Path::new(&dir).join("chain.f3d"), &file.bytes).unwrap();
    }
    let file = Design::read(&file.bytes);
    for phase in [3., -10., 11., 22., 36.5, 60., 90.] {
        assert_follows(&file, &model, "phase", mm(phase));
    }
    for wheel in [12., 17.5, 30.] {
        assert_follows(&file, &model, "wheel", mm(wheel));
    }
    for balls in [7., 3.] {
        assert_follows(&file, &model, "balls", number(balls));
    }
}

#[test]
fn a_limit_above_zero_is_enough() {
    let model = chain(apart(Limit::Greater, 0.));
    let rebuilt = model.rebuild().unwrap();
    let file = write_fusion(&rebuilt, &key("part"), HistoryMode::Strict).unwrap();
    assert_eq!(file.editability, EditableHistory);
}

#[test]
fn points_that_can_meet_are_refused_with_the_missing_requirement() {
    let why = refusal(&chain(|_| None));
    assert!(
        why.contains("a limit on `from.distance_to(to)` says the same"),
        "{why}"
    );
    // the model has no source whose words a line could take
    assert!(!why.contains("such as"), "{why}");
}

#[test]
fn a_requirement_that_proves_nothing_is_no_fact() {
    let unchecked = |_| Some(Check::Outside);
    for (label, model) in [
        ("0 is allowed", chain(apart(Limit::GreaterOrEqual, 0.))),
        ("upper limit", chain(apart(Limit::LessOrEqual, 100.))),
        ("nobody checks it", chain(unchecked)),
        ("broken now", chain(apart(Limit::GreaterOrEqual, 50.))),
        (
            "another distance",
            chain(|own| apart(Limit::GreaterOrEqual, 1.)(own + of("wheel"))),
        ),
    ] {
        let why = refusal(&model);
        assert!(why.contains("keeps away from 0"), "{label}: {why}");
    }
}
