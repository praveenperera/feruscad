//! Differential checks against full parametric rebuilds.
use std::sync::Arc;

use feruscad_files::parametric::terms::On;
use feruscad_files::parametric::*;
use feruscad_kernel::{FaceName, Placement, v2};

fn key(s: &str) -> Key {
    s.parse().unwrap()
}
fn mm(x: f64) -> Formula {
    Formula::mm(x)
}
fn of(s: &str) -> Formula {
    Formula::of(&key(s))
}
fn sizes(values: &[(&str, f64)]) -> Parameters {
    Parameters::new(values.iter().map(|&(k, v)| (key(k), mm(v))).collect()).unwrap()
}
fn rectangle(width: Formula) -> PlannedSketch {
    let center = key("center");
    PlannedSketch::new(
        vec![PlannedPoint {
            name: center.clone(),
            near: v2(0., 0.),
        }],
        vec![PlannedRule::Coordinates {
            point: center.clone(),
            x: mm(0.),
            y: mm(0.),
        }],
        PlannedLoop::RoundedRectangle {
            center,
            width,
            height: mm(10.),
            radius: mm(0.),
        },
        vec![],
    )
    .unwrap()
}
fn slab(name: &str, width: Formula, height: Formula, z: Formula) -> PlannedPart {
    PlannedPart::single(
        key(name),
        FirstFeature {
            name: key("pad"),
            work: FirstWork::Pad {
                on: PlannedPlane::xy_offset(z),
                sketch: rectangle(width),
                height,
                origin: StepOrigin::Authored,
            },
        },
        vec![],
    )
}
fn needs(name: &str, check: Check) -> PlannedRequirement {
    PlannedRequirement {
        name: key(name),
        purpose: Purpose::Functional,
        reason: String::new(),
        check,
    }
}
fn fits(part: &str) -> PlannedRequirement {
    needs(
        &format!("{part}_fits"),
        Check::Measured {
            part: key(part),
            measurement: Measurement::SizeX,
            limit: Limit::AtMost,
            size: mm(12.),
        },
    )
}
fn range(name: &str) -> PlannedRequirement {
    needs(
        &format!("{name}_range"),
        Check::Formula {
            left: of(name),
            limit: Limit::AtMost,
            right: mm(12.),
        },
    )
}
fn model(own: ModelParts) -> ParametricModel {
    ParametricModel::new(key("design"), own).unwrap()
}

fn compare(next: &ParametricModel, prior: &Rebuilt) -> (Rebuilt, RebuildReport) {
    let (actual, report) = next.rebuild_from(prior).unwrap();
    let fresh = next.rebuild().unwrap();
    assert_eq!(actual.placed(), fresh.placed());
    assert!(
        actual
            .model()
            .requirements()
            .eq(fresh.model().requirements())
    );
    assert_eq!(actual.parts().len(), fresh.parts().len());
    for (a, b) in actual.parts().iter().zip(fresh.parts()) {
        assert_eq!(a.name, b.name);
        assert_eq!(a.print, b.print);
        assert_eq!(a.body_count(), b.body_count());
        for (x, y) in a.bodies().zip(b.bodies()) {
            assert_eq!(x.name, y.name);
            assert_eq!(x.sketches, y.sketches);
            if report.reused_parts.contains(&a.name) {
                let old = prior.part(&a.name).unwrap().body(&x.name).unwrap();
                assert!(Arc::ptr_eq(&x.solid, &old.solid));
            }
            let (x, y) = (&x.solid, &y.solid);
            assert_eq!(x.volume().to_bits(), y.volume().to_bits());
            assert_eq!(x.bounds(), y.bounds());
            assert_eq!(x.centroid(), y.centroid());
            assert_eq!(x.triangle_count(), y.triangle_count());
            assert_eq!(x, y);
        }
    }
    (actual, report)
}
fn edit(prior: &Rebuilt, name: &str, value: f64) -> (Rebuilt, RebuildReport) {
    compare(
        &prior.model().with_parameter(&key(name), mm(value)).unwrap(),
        prior,
    )
}
fn independent() -> ModelParts {
    ModelParts {
        parameters: sizes(&[("w1", 8.), ("w2", 10.)]),
        parts: vec![
            slab("bracket", of("w1"), mm(2.), mm(0.)),
            slab("spacer", of("w2"), mm(3.), mm(0.)),
        ],
        requirements: vec![fits("bracket"), fits("spacer"), range("w1"), range("w2")],
        ..Default::default()
    }
}

#[test]
fn independent_checks_fail_reuse_and_recover() {
    let prior = model(independent()).rebuild().unwrap();
    let (_, same) = compare(prior.model(), &prior);
    assert_eq!(same.reused_parts, ["bracket", "spacer"].map(key));
    assert_eq!(
        same.reused_requirements,
        ["bracket_fits", "spacer_fits", "w1_range", "w2_range"].map(key)
    );
    assert!(
        same.rebuilt_parts.is_empty()
            && same.rechecked_requirements.is_empty()
            && !same.solved_mates
    );

    let (broken, report) = edit(&prior, "w1", 15.);
    assert_eq!(
        report,
        RebuildReport {
            rebuilt_parts: vec![key("bracket")],
            reused_parts: vec![key("spacer")],
            solved_mates: false,
            rechecked_requirements: vec![key("bracket_fits"), key("w1_range")],
            reused_requirements: vec![key("spacer_fits"), key("w2_range")],
        }
    );
    let (_, same) = compare(broken.model(), &broken);
    assert!(same.rechecked_requirements.is_empty());
    assert_eq!(same.reused_requirements.len(), 4);
    let (fixed, again) = edit(&broken, "w1", 8.);
    assert_eq!(report, again);
    for name in &report.rechecked_requirements {
        assert_eq!(prior.model().status(name).unwrap(), &Status::Measured);
        assert!(matches!(
            broken.model().status(name),
            Ok(Status::Failed { .. })
        ));
        assert_eq!(fixed.model().status(name).unwrap(), &Status::Measured);
    }
}

#[test]
fn choice_and_recalibration_reach_a_derived_height_and_fit() {
    let printer = Parameters::calibration(0.4, 0.2, 0.1, [-0.1, 0.1, 0.25, 0.4]).unwrap();
    let mut parameters = Parameters::for_printer(vec![], printer, vec![])
        .unwrap()
        .with_choice(key("fit"), vec!["Snug".into(), "Sliding".into()], "Snug")
        .unwrap()
        .with_fit_gap(key("gap"), key("fit"))
        .unwrap()
        .with_equations(vec![(key("bottom"), mm(3.) + of("gap"))])
        .unwrap();
    let fit = parameters
        .fit_of(
            key("joint"),
            [key("part_b"), key("part_a")],
            key("gap"),
            None,
        )
        .unwrap();
    let prior = model(ModelParts {
        parameters,
        parts: vec![
            slab("part_a", mm(10.), mm(1.), of("bottom")),
            slab("part_b", mm(10.), mm(3.), mm(0.)),
        ],
        requirements: vec![fit, fits("part_b")],
        ..Default::default()
    })
    .rebuild()
    .unwrap();
    let sliding = prior.model().with_choice(&key("fit"), "Sliding").unwrap();
    let (changed, report) = compare(&sliding, &prior);
    let mut new_printer = printer;
    new_printer.sliding = 0.35;
    let (calibrated, again) = compare(&sliding.with_printer(new_printer).unwrap(), &changed);
    assert_eq!(again, report);
    assert_eq!(report.rebuilt_parts, [key("part_a")]);
    assert_eq!(report.reused_parts, [key("part_b")]);
    assert_eq!(report.rechecked_requirements, [key("joint")]);
    assert_eq!(report.reused_requirements, [key("part_b_fits")]);
    assert_eq!(
        calibrated.model().status(&key("joint")).unwrap(),
        &Status::Measured
    );
}

fn occurrence(name: &str, part: &str, is_held: bool) -> Occurrence {
    Occurrence {
        name: key(name),
        part: key(part),
        is_held,
        place: Placement::STILL,
    }
}
fn clearance(a: &str, b: &str, gap: f64) -> Check {
    Check::Clearance {
        between: [key(a), key(b)],
        gap: mm(gap),
        within: mm(0.05),
        pulled: None,
    }
}

#[test]
fn moved_lid_hits_a_fixed_clip_without_rebuilding_either_solid() {
    let mut parameters = sizes(&[("height", 2.), ("lift", 1.), ("travel", 2.), ("width", 10.)]);
    let sweep = parameters
        .keeps_clear(
            key("slide"),
            [key("ground"), key("top")],
            [mm(0.), mm(0.), of("travel")],
            mm(0.5),
        )
        .unwrap();
    let down = PlannedDirection::Cardinal(CardinalAxis::NegZ);
    let prior = model(ModelParts {
        parameters,
        parts: vec![
            slab("base", mm(10.), of("height"), mm(0.)),
            slab("lid", mm(10.), mm(2.), mm(0.)),
            slab("clip", of("width"), mm(2.), mm(7.5)),
        ],
        occurrences: vec![
            occurrence("ground", "base", true),
            occurrence("top", "lid", false),
            occurrence("stop", "clip", true),
        ],
        mates: vec![PlannedMate {
            name: key("above"),
            stays: OccurrenceFace {
                of: key("ground"),
                face: FaceName::feature("pad").end(),
            },
            moves: OccurrenceFace {
                of: key("top"),
                face: FaceName::feature("pad").start(),
            },
            rule: PlannedMateRule::Distance(of("lift")),
        }],
        requirements: vec![
            needs("gap", clearance("ground", "top", 1.)),
            needs("room", clearance("top", "stop", 2.5)),
            sweep,
            needs(
                "rests",
                Check::RestsOn {
                    upper: key("top"),
                    lower: key("ground"),
                    down: down.clone(),
                    within: mm(1.1),
                },
            ),
            needs(
                "order",
                Check::AssemblyOrder {
                    base: vec![key("ground")],
                    steps: vec![PlannedInsertStep {
                        part: key("top"),
                        approach: down,
                        distance: of("travel"),
                    }],
                },
            ),
            fits("clip"),
        ],
        ..Default::default()
    })
    .rebuild()
    .unwrap();
    assert_eq!(
        prior.model().status(&key("room")).unwrap(),
        &Status::Measured
    );
    let (changed, report) = edit(&prior, "height", 5.);
    assert!(report.solved_mates);
    assert_ne!(prior.place(&key("top")), changed.place(&key("top")));
    assert_eq!(report.rebuilt_parts, [key("base")]);
    assert_eq!(report.reused_parts, ["lid", "clip"].map(key));
    assert_eq!(
        report.rechecked_requirements,
        ["gap", "room", "slide", "rests", "order"].map(key)
    );
    assert_eq!(report.reused_requirements, [key("clip_fits")]);
    assert!(matches!(
        changed.model().status(&key("room")),
        Ok(Status::Failed { .. })
    ));
    let (_, moved) = edit(&prior, "lift", 2.);
    assert!(moved.solved_mates && moved.rebuilt_parts.is_empty());
    assert_eq!(moved.rechecked_requirements, report.rechecked_requirements);
    let (_, travel) = edit(&prior, "travel", 3.);
    assert!(!travel.solved_mates && travel.rebuilt_parts.is_empty());
    assert_eq!(travel.rechecked_requirements, ["slide", "order"].map(key));
    let (_, clip) = edit(&prior, "width", 11.);
    assert!(!clip.solved_mates);
    assert_eq!(clip.rechecked_requirements, ["room", "clip_fits"].map(key));
}

#[test]
fn a_recipe_and_its_later_step_have_separate_drivers() {
    let recipe = PlannedPart::from_steps(
        key("recipe"),
        key("stock"),
        PlannedSolid::stock(Operand::Prism {
            on: PlannedPlane::xy_offset(mm(0.)),
            sketch: rectangle(mm(10.)),
            height: of("p1"),
        }),
        vec![(
            key("split"),
            SolidEdit::Split {
                plane: On(PlannedPlane::xy_offset(of("cut"))),
                positive: true,
            },
        )],
    );
    let prior = model(ModelParts {
        parameters: sizes(&[("p1", 8.), ("p2", 5.), ("cut", 2.)]),
        parts: vec![recipe, slab("plain", of("p2"), mm(1.), mm(0.))],
        ..Default::default()
    })
    .rebuild()
    .unwrap();
    for (name, value) in [("p1", 9.), ("cut", 3.)] {
        let (next, report) = edit(&prior, name, value);
        assert_ne!(prior.parts()[0].volume(), next.parts()[0].volume());
        assert_eq!(report.rebuilt_parts, [key("recipe")]);
        assert_eq!(report.reused_parts, [key("plain")]);
    }
    assert_eq!(edit(&prior, "p2", 6.).1.reused_parts, [key("recipe")]);
    let empty = prior.model().with_parameter(&key("cut"), mm(12.)).unwrap();
    assert_eq!(
        empty.rebuild_from(&prior).unwrap_err(),
        empty.rebuild().unwrap_err()
    );
}

#[test]
fn print_inputs_invalidate_only_their_owner() {
    let mut own = independent();
    own.parameters = sizes(&[
        ("w1", 8.),
        ("w2", 10.),
        ("offset", 0.),
        ("brim", 2.),
        ("gap", 1.),
    ]);
    let part = &mut own.parts[0];
    part.print = Some(PlannedTransform::Translate([of("offset"), mm(0.), mm(0.)]));
    part.print_settings = Some(PlannedPrintSettings {
        brim: Some(of("brim")),
        ..Default::default()
    });
    part.manufacturing.body_gap = Some(of("gap"));
    let prior = model(own).rebuild().unwrap();
    for name in ["offset", "brim", "gap"] {
        let (_, report) = edit(&prior, name, 3.);
        assert_eq!(report.rebuilt_parts, [key("bracket")]);
        assert_eq!(report.rechecked_requirements, [key("bracket_fits")]);
    }
    assert_eq!(
        edit(&prior, "offset", -0.).1.rebuilt_parts,
        [key("bracket")]
    );
}

#[test]
fn definitions_and_keys_survive_reordering_additions_and_removals() {
    let mut own = independent();
    let prior = model(own.clone()).rebuild().unwrap();
    own.parts[0]
        .single_body_mut()
        .unwrap()
        .then
        .push(PlannedFeature {
            name: key("raise"),
            origin: StepOrigin::Authored,
            work: Work::Move(PlannedTransform::Translate([mm(0.), mm(0.), mm(1.)])),
        });
    own.parts.reverse();
    own.requirements.remove(2);
    own.requirements.reverse();
    own.requirements[0].reason = "new reason".into();
    own.requirements
        .push(needs("added", clearance("bracket", "spacer", 1.)));
    let (_, report) = compare(&model(own), &prior);
    assert_eq!(report.rebuilt_parts, [key("bracket")]);
    assert_eq!(report.reused_parts, [key("spacer")]);
    assert_eq!(
        report.rechecked_requirements,
        ["w2_range", "bracket_fits", "added"].map(key)
    );
    assert_eq!(report.reused_requirements, [key("spacer_fits")]);
}

#[test]
fn external_evidence_is_taken_from_the_current_model() {
    let mut own = independent();
    own.requirements.push(needs("review", Check::Outside));
    let name = key("review");
    let original = model(own);
    let prior = original
        .with_claim(&name, "reviewer", Err("rejected".into()))
        .unwrap()
        .rebuild()
        .unwrap();
    let (plain, _) = compare(&original, &prior);
    assert_eq!(plain.model().status(&name).unwrap(), &Status::Unchecked);
    let (claimed, _) = compare(
        &original.with_claim(&name, "reviewer", Ok(())).unwrap(),
        &prior,
    );
    assert!(matches!(
        claimed.model().status(&name),
        Ok(Status::Claimed { .. })
    ));
    let (edited, _) = edit(&claimed, "w1", 9.);
    assert!(matches!(
        edited.model().status(&name),
        Ok(Status::Invalidated { .. })
    ));
}

#[test]
fn clearance_mode_changes_even_with_identical_check_fields() {
    let mut own = independent();
    let plain = own.parameters.clone();
    let sweep = own
        .parameters
        .keeps_clear(
            key("slide"),
            [key("bracket"), key("spacer")],
            [mm(0.), mm(0.), mm(4.)],
            mm(2.),
        )
        .unwrap();
    own.requirements = vec![sweep];
    let before = model(own.clone()).rebuild().unwrap();
    assert!(matches!(
        before.model().status(&key("slide")),
        Ok(Status::Failed { .. })
    ));
    own.parameters = plain;
    let (after, report) = compare(&model(own), &before);
    assert_eq!(report.rechecked_requirements, [key("slide")]);
    assert_eq!(
        after.model().status(&key("slide")).unwrap(),
        &Status::Measured
    );
}

#[test]
fn cancellation_changes_rounding_slack_without_changing_the_result() {
    let mut own = independent();
    own.parameters = own
        .parameters
        .with_equations(vec![(key("zero"), of("w1") - of("w1"))])
        .unwrap();
    own.requirements = vec![needs(
        "limit",
        Check::Formula {
            left: of("zero"),
            limit: Limit::AtMost,
            right: mm(-0.00001),
        },
    )];
    let prior = model(own).rebuild().unwrap();
    assert!(matches!(
        prior.model().status(&key("limit")),
        Ok(Status::Failed { .. })
    ));
    let next = prior
        .model()
        .with_parameter(&key("zero"), mm(1e9) - mm(1e9))
        .unwrap();
    let (after, report) = compare(&next, &prior);
    assert_eq!(report.rechecked_requirements, [key("limit")]);
    assert_eq!(
        after.model().status(&key("limit")).unwrap(),
        &Status::Measured
    );
}

#[test]
fn rebinding_an_occurrence_at_the_same_pose_changes_its_clearance() {
    let mut own = independent();
    own.parts.push(slab("stop", mm(10.), mm(1.), mm(4.)));
    own.occurrences = vec![
        occurrence("lower", "bracket", true),
        occurrence("upper", "stop", true),
    ];
    own.requirements = vec![needs("space", clearance("lower", "upper", 2.))];
    let prior = model(own.clone()).rebuild().unwrap();
    assert_eq!(
        prior.model().status(&key("space")).unwrap(),
        &Status::Measured
    );
    own.occurrences[0].part = key("spacer");
    let (after, report) = compare(&model(own), &prior);
    assert!(report.rebuilt_parts.is_empty());
    assert_eq!(report.rechecked_requirements, [key("space")]);
    assert!(matches!(
        after.model().status(&key("space")),
        Ok(Status::Failed { .. })
    ));
}
