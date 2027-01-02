//! Integration tests for worst-case latch catch overlap erosion and contact line-of-action checks.

use std::fs;

use feruscad::{
    Basis, CatchContact, CatchOverlap, ContactAction, Design, Direction, Exceptions, FaultCode,
    LatchCatch, OpeningSense, OverlapStatus, Part, PlaneDirection, Point2, Point3, Printer,
    Requirement, Solid, Subject, Verdict, mm,
};
use serde_json::Value;

fn clip_part(name: &str) -> Part {
    let solid = Solid::block(
        mm(24.0),
        mm(12.0),
        mm(8.0),
        Point3::new(mm(0.0), mm(0.0), mm(4.0)),
    )
    .expect("block");
    Part::new(name, &solid).expect("part")
}

#[test]
fn overlap_erosion_consumes_shallow_tooth_and_reports_breakdown() {
    let printer = Printer::unmeasured();
    let clip = clip_part("clip");

    let good = CatchOverlap::new(mm(1.2), mm(0.3))
        .unwrap()
        .with_wear(mm(0.1))
        .unwrap()
        .with_min_effective(mm(0.4))
        .unwrap();
    let good_report = LatchCatch::new(&clip, good).evaluate(&printer);
    assert_eq!(good_report.verdict, Verdict::Holds(Basis::Bounded));
    assert!(good_report.warnings.is_empty());
    assert_eq!(good_report.overlap.status, OverlapStatus::Sufficient);
    assert_eq!(good_report.overlap.nozzle_radius, mm(0.2));
    assert!(good_report.overlap.nozzle_from_printer);
    assert_eq!(good_report.overlap.effective_overlap, mm(0.6));
    assert_eq!(good_report.overlap.shortfall, mm(0.0));

    let wide_nozzle = Printer::unmeasured().with_nozzle(mm(0.6)).unwrap();
    let wide_report = LatchCatch::new(&clip, good).evaluate(&wide_nozzle);
    assert_eq!(wide_report.overlap.nozzle_radius, mm(0.3));
    assert_eq!(wide_report.overlap.effective_overlap, mm(0.5));
    assert_eq!(wide_report.overlap.status, OverlapStatus::Thin);
    assert_eq!(wide_report.verdict, Verdict::Holds(Basis::Bounded));
    assert!(!wide_report.warnings.is_empty());

    let shallow = CatchOverlap::new(mm(0.5), mm(0.25))
        .unwrap()
        .with_wear(mm(0.1))
        .unwrap();
    let shallow_catch = LatchCatch::new(&clip, shallow);
    let design = Design::new(
        &printer,
        vec![clip.clone()],
        vec![],
        vec![Requirement::from(shallow_catch)],
    )
    .unwrap();
    let refused = design.verify(&Exceptions::none()).unwrap_err();
    let answer = refused
        .report
        .answers
        .iter()
        .find(|a| a.subject == Subject::LatchCatch)
        .expect("latch-catch answer");
    assert_eq!(answer.id(), "latch-catch:clip");
    assert_eq!(answer.verdict, Verdict::Fails(Basis::Bounded));
    let report = answer.latch_catch.as_deref().expect("structured payload");
    assert_eq!(report.overlap.status, OverlapStatus::Insufficient);
    assert_eq!(report.overlap.effective_overlap, mm(-0.05));
    assert_eq!(report.overlap.shortfall, mm(0.05));
    assert!(answer.text.contains("nominal 0.5mm"), "{}", answer.text);
    assert!(answer.text.contains("play 0.25mm"), "{}", answer.text);
    assert!(
        answer.text.contains("nozzle_radius 0.2mm"),
        "{}",
        answer.text
    );
    assert!(answer.text.contains("wear 0.1mm"), "{}", answer.text);
    assert!(answer.text.contains("shortfall 0.05mm"), "{}", answer.text);

    let below_min = CatchOverlap::new(mm(0.9), mm(0.3))
        .unwrap()
        .with_wear(mm(0.1))
        .unwrap()
        .with_min_effective(mm(0.5))
        .unwrap();
    let below_report = LatchCatch::new(&clip, below_min).evaluate(&printer);
    assert_eq!(below_report.verdict, Verdict::Fails(Basis::Bounded));
    assert_eq!(below_report.overlap.status, OverlapStatus::Insufficient);
    assert_eq!(below_report.overlap.effective_overlap, mm(0.3));
    assert_eq!(below_report.overlap.shortfall, mm(0.2));

    let zero_nozzle = CatchOverlap::new(mm(0.8), mm(0.2))
        .unwrap()
        .with_nozzle_radius(mm(0.0))
        .unwrap();
    let zero_report = LatchCatch::new(&clip, zero_nozzle).evaluate(&printer);
    assert_eq!(zero_report.verdict, Verdict::Holds(Basis::Bounded));
    assert_eq!(zero_report.overlap.effective_overlap, mm(0.6));
    assert!(!zero_report.overlap.nozzle_from_printer);
    assert!(
        zero_report
            .warnings
            .iter()
            .any(|w| w.contains("nozzle_radius is explicitly 0mm")),
        "{:?}",
        zero_report.warnings
    );
}

#[test]
fn boundary_and_parse_validation_rejects_invalid_inputs() {
    let printer = Printer::unmeasured();
    let clip = clip_part("clip");

    let exact_min = CatchOverlap::new(mm(1.0), mm(0.3))
        .unwrap()
        .with_nozzle_radius(mm(0.2))
        .unwrap()
        .with_min_effective(mm(0.5))
        .unwrap();
    let exact_report = LatchCatch::new(&clip, exact_min).evaluate(&printer);
    assert_eq!(exact_report.overlap.effective_overlap, mm(0.5));
    assert_eq!(exact_report.overlap.status, OverlapStatus::Sufficient);
    assert_eq!(exact_report.verdict, Verdict::Holds(Basis::Bounded));
    assert!(exact_report.warnings.is_empty());

    let just_below = CatchOverlap::new(mm(0.999), mm(0.3))
        .unwrap()
        .with_nozzle_radius(mm(0.2))
        .unwrap()
        .with_min_effective(mm(0.5))
        .unwrap();
    let below_report = LatchCatch::new(&clip, just_below).evaluate(&printer);
    assert_eq!(below_report.verdict, Verdict::Fails(Basis::Bounded));
    assert_eq!(below_report.overlap.shortfall, mm(0.001));

    let exact_zero = CatchOverlap::new(mm(0.5), mm(0.3))
        .unwrap()
        .with_nozzle_radius(mm(0.2))
        .unwrap();
    let zero_report = LatchCatch::new(&clip, exact_zero).evaluate(&printer);
    assert_eq!(zero_report.overlap.effective_overlap, mm(0.0));
    assert_eq!(zero_report.overlap.status, OverlapStatus::Insufficient);
    assert_eq!(zero_report.verdict, Verdict::Fails(Basis::Bounded));

    assert_eq!(
        CatchOverlap::new(mm(0.0), mm(0.1)).unwrap_err().code,
        FaultCode::NotPositive
    );
    assert_eq!(
        CatchOverlap::new(mm(-0.5), mm(0.1)).unwrap_err().code,
        FaultCode::NotPositive
    );
    assert_eq!(
        CatchOverlap::new(mm(f64::NAN), mm(0.1)).unwrap_err().code,
        FaultCode::NotPositive
    );
    assert_eq!(
        CatchOverlap::new(mm(1.0), mm(-0.1)).unwrap_err().code,
        FaultCode::OutOfRange
    );
    assert_eq!(
        CatchOverlap::new(mm(1.0), mm(0.1))
            .unwrap()
            .with_nozzle_radius(mm(-0.01))
            .unwrap_err()
            .code,
        FaultCode::OutOfRange
    );
    assert_eq!(
        CatchOverlap::new(mm(1.0), mm(0.1))
            .unwrap()
            .with_wear(mm(-0.01))
            .unwrap_err()
            .code,
        FaultCode::OutOfRange
    );
    assert_eq!(
        CatchOverlap::new(mm(1.0), mm(0.1))
            .unwrap()
            .with_min_effective(mm(-0.01))
            .unwrap_err()
            .code,
        FaultCode::OutOfRange
    );

    let origin = Point2::ORIGIN;
    let tip = Point2::new(mm(20.0), mm(0.0));
    assert_eq!(
        CatchContact::new(origin, origin, [1.0, 0.0], [0.0, 1.0])
            .unwrap_err()
            .code,
        FaultCode::Degenerate
    );
    assert_eq!(
        CatchContact::new(origin, tip, [0.0, 0.0], [0.0, 1.0])
            .unwrap_err()
            .code,
        FaultCode::Degenerate
    );
    assert_eq!(
        CatchContact::new(origin, tip, [f64::NAN, 1.0], [0.0, 1.0])
            .unwrap_err()
            .code,
        FaultCode::OutOfRange
    );
    assert_eq!(
        CatchContact::new(origin, tip, [1.0, 0.0], [0.0, 0.0])
            .unwrap_err()
            .code,
        FaultCode::Degenerate
    );
    assert_eq!(
        CatchContact::new(origin, tip, [1.0, 0.0], [1.0, 0.0])
            .unwrap_err()
            .code,
        FaultCode::ParallelDirections
    );
    assert_eq!(
        CatchContact::new(origin, tip, [1.0, 0.0], [0.0, 1.0])
            .unwrap()
            .with_friction(-0.05)
            .unwrap_err()
            .code,
        FaultCode::OutOfRange
    );
    assert_eq!(
        CatchContact::new(origin, tip, [1.0, 0.0], [0.0, 1.0])
            .unwrap()
            .with_friction(f64::INFINITY)
            .unwrap_err()
            .code,
        FaultCode::OutOfRange
    );
    assert_eq!(
        PlaneDirection::from_xy(Direction::Z).unwrap_err().code,
        FaultCode::BadOptions
    );
}

#[test]
fn contact_regimes_self_wedging_friction_dependent_and_opens_under_load() {
    let root = Point2::ORIGIN;
    let undercut_angle = 15.0_f64.to_radians();
    let wedging = CatchContact::new(
        root,
        Point2::new(mm(20.0), mm(-2.0)),
        [
            feruscad_trig::cos(undercut_angle),
            -feruscad_trig::sin(undercut_angle),
        ],
        [0.0, 1.0],
    )
    .unwrap()
    .evaluate();
    assert_eq!(wedging.opening_sense, OpeningSense::Ccw);
    assert_eq!(wedging.verdict, Verdict::Holds(Basis::Bounded));
    assert!(wedging.warning.is_none());
    assert!(wedging.frictionless_lever_arm.in_mm() < -3.0);
    assert!(wedging.line_of_action_angle.in_degrees() < -9.0);
    match wedging.action {
        ContactAction::SelfWedging {
            closing_lever_arm,
            is_neutral,
        } => {
            assert!(!is_neutral);
            assert!(
                (closing_lever_arm.in_mm() - (-wedging.frictionless_lever_arm.in_mm())).abs()
                    < 1e-9
            );
        }
        other => panic!("expected SelfWedging, got {other:?}"),
    }

    let neutral = CatchContact::from_lever(Point2::new(mm(20.0), mm(0.0)), [1.0, 0.0], [0.0, 1.0])
        .unwrap()
        .evaluate();
    assert_eq!(neutral.verdict, Verdict::Holds(Basis::Bounded));
    assert!(neutral.warning.is_some());
    assert!(matches!(
        neutral.action,
        ContactAction::SelfWedging {
            is_neutral: true,
            ..
        }
    ));

    let curved_opening = CatchContact::new(
        root,
        Point2::new(mm(15.0), mm(-10.0)),
        [1.0, 0.0],
        [0.0, 1.0],
    )
    .unwrap()
    .evaluate();
    assert_eq!(curved_opening.opening_sense, OpeningSense::Ccw);
    assert_eq!(curved_opening.verdict, Verdict::Fails(Basis::Bounded));
    assert!((curved_opening.frictionless_lever_arm.in_mm() - 10.0).abs() < 1e-9);
    match curved_opening.action {
        ContactAction::OpensUnderLoad {
            frictionless_opening_arm,
            net_opening_arm,
            required_friction,
            required_undercut,
            required_root_shift,
        } => {
            assert!((frictionless_opening_arm.in_mm() - 10.0).abs() < 1e-9);
            assert!((net_opening_arm.in_mm() - 10.0).abs() < 1e-9);
            assert!((required_friction.unwrap() - (10.0 / 15.0)).abs() < 1e-9);
            assert!(
                (required_undercut.in_degrees() - feruscad_trig::atan(10.0 / 15.0).to_degrees())
                    .abs()
                    < 1e-6
            );
            assert!((required_root_shift.in_mm() - 10.0).abs() < 1e-9);
        }
        other => panic!("expected OpensUnderLoad, got {other:?}"),
    }

    let friction_dep = CatchContact::new(
        root,
        Point2::new(mm(20.0), mm(-2.0)),
        [1.0, 0.0],
        [0.0, 1.0],
    )
    .unwrap()
    .with_friction(0.25)
    .unwrap()
    .evaluate();
    assert_eq!(friction_dep.verdict, Verdict::Holds(Basis::Bounded));
    assert!(friction_dep.warning.is_some());
    match friction_dep.action {
        ContactAction::FrictionDependent {
            frictionless_opening_arm,
            required_friction,
            friction_margin,
        } => {
            assert!((frictionless_opening_arm.in_mm() - 2.0).abs() < 1e-9);
            assert!((required_friction - 0.1).abs() < 1e-9);
            assert!((friction_margin - 0.15).abs() < 1e-9);
        }
        other => panic!("expected FrictionDependent, got {other:?}"),
    }

    let low_mu = CatchContact::new(
        root,
        Point2::new(mm(20.0), mm(-2.0)),
        [1.0, 0.0],
        [0.0, 1.0],
    )
    .unwrap()
    .with_friction(0.05)
    .unwrap()
    .evaluate();
    assert_eq!(low_mu.verdict, Verdict::Fails(Basis::Bounded));
    match low_mu.action {
        ContactAction::OpensUnderLoad {
            net_opening_arm,
            required_friction,
            ..
        } => {
            assert!((net_opening_arm.in_mm() - 1.0).abs() < 1e-9);
            assert!((required_friction.unwrap() - 0.1).abs() < 1e-9);
        }
        other => panic!("expected OpensUnderLoad, got {other:?}"),
    }

    let pure_prying = CatchContact::with_sense(
        root,
        Point2::new(mm(20.0), mm(0.0)),
        [0.0, 1.0],
        OpeningSense::Ccw,
    )
    .unwrap()
    .with_friction(5.0)
    .unwrap()
    .evaluate();
    assert_eq!(pure_prying.verdict, Verdict::Fails(Basis::Bounded));
    match pure_prying.action {
        ContactAction::OpensUnderLoad {
            net_opening_arm,
            required_friction,
            required_undercut,
            ..
        } => {
            assert!((net_opening_arm.in_mm() - 20.0).abs() < 1e-9);
            assert!(required_friction.is_none());
            assert!((required_undercut.in_degrees() - 90.0).abs() < 1e-6);
        }
        other => panic!("expected OpensUnderLoad, got {other:?}"),
    }

    let compressive_friction = CatchContact::new(
        root,
        Point2::new(mm(20.0), mm(2.0)),
        [-1.0, 0.0],
        [0.0, 1.0],
    )
    .unwrap()
    .with_friction(0.15)
    .unwrap()
    .evaluate();
    assert_eq!(compressive_friction.verdict, Verdict::Holds(Basis::Bounded));
    assert!(matches!(
        compressive_friction.action,
        ContactAction::FrictionDependent {
            required_friction,
            ..
        } if (required_friction - 0.1).abs() < 1e-9
    ));

    let cw_wedging = CatchContact::new(
        root,
        Point2::new(mm(20.0), mm(2.0)),
        [
            feruscad_trig::cos(undercut_angle),
            feruscad_trig::sin(undercut_angle),
        ],
        [0.0, -1.0],
    )
    .unwrap()
    .evaluate();
    assert_eq!(cw_wedging.opening_sense, OpeningSense::Cw);
    assert_eq!(cw_wedging.verdict, Verdict::Holds(Basis::Bounded));
    assert!(matches!(
        cw_wedging.action,
        ContactAction::SelfWedging {
            is_neutral: false,
            ..
        }
    ));
}

#[test]
fn contact_line_of_action_is_invariant_under_2d_rotation_and_translation() {
    let cases = [
        (
            Point2::new(mm(2.0), mm(-1.5)),
            Point2::new(mm(22.0), mm(-3.5)),
            [0.95, -0.3122498999],
            [0.0, 1.0],
            0.0,
        ),
        (
            Point2::new(mm(-4.0), mm(3.0)),
            Point2::new(mm(16.0), mm(1.0)),
            [1.0, 0.0],
            [0.0, 1.0],
            0.25,
        ),
        (
            Point2::new(mm(1.0), mm(2.0)),
            Point2::new(mm(16.0), mm(-8.0)),
            [0.92, 0.3919183588],
            [-0.1, 0.9949874371],
            0.15,
        ),
    ];

    let transforms = [
        (17.3_f64, 125.4, -83.2),
        (90.0, -40.0, 19.7),
        (143.5, 0.0, 55.5),
        (-61.2, -12.3, -99.1),
        (270.0, 310.0, 42.0),
    ];

    for (root, contact, normal, open, mu) in cases {
        let base = CatchContact::new(root, contact, normal, open)
            .unwrap()
            .with_friction(mu)
            .unwrap()
            .evaluate();

        for (deg, tx, ty) in transforms {
            let rad = deg.to_radians();
            let (s, c) = feruscad_trig::sin_cos(rad);
            let rot_vec = |[x, y]: [f64; 2]| [c * x - s * y, s * x + c * y];
            let rot_pt = |p: Point2| {
                let [x, y] = rot_vec([p.x.in_mm(), p.y.in_mm()]);
                Point2::new(mm(x + tx), mm(y + ty))
            };

            let transformed = CatchContact::new(
                rot_pt(root),
                rot_pt(contact),
                rot_vec(normal),
                rot_vec(open),
            )
            .unwrap()
            .with_friction(mu)
            .unwrap()
            .evaluate();

            assert_eq!(transformed.opening_sense, base.opening_sense);
            assert_eq!(transformed.verdict, base.verdict);
            assert_eq!(transformed.action.as_str(), base.action.as_str());
            assert!((transformed.lever_length.in_mm() - base.lever_length.in_mm()).abs() < 1e-9);
            assert!(
                (transformed.frictionless_lever_arm.in_mm() - base.frictionless_lever_arm.in_mm())
                    .abs()
                    < 1e-9
            );
            assert!(
                (transformed.radial_projection.in_mm() - base.radial_projection.in_mm()).abs()
                    < 1e-9
            );
            assert!(
                (transformed.line_of_action_angle.in_degrees()
                    - base.line_of_action_angle.in_degrees())
                .abs()
                    < 1e-9
            );
            assert!(
                (transformed.friction_angle.in_degrees() - base.friction_angle.in_degrees()).abs()
                    < 1e-9
            );

            match (base.action, transformed.action) {
                (
                    ContactAction::SelfWedging {
                        closing_lever_arm: a,
                        is_neutral: na,
                    },
                    ContactAction::SelfWedging {
                        closing_lever_arm: b,
                        is_neutral: nb,
                    },
                ) => {
                    assert_eq!(na, nb);
                    assert!((a.in_mm() - b.in_mm()).abs() < 1e-9);
                }
                (
                    ContactAction::FrictionDependent {
                        frictionless_opening_arm: da,
                        required_friction: ma,
                        friction_margin: fa,
                    },
                    ContactAction::FrictionDependent {
                        frictionless_opening_arm: db,
                        required_friction: mb,
                        friction_margin: fb,
                    },
                ) => {
                    assert!((da.in_mm() - db.in_mm()).abs() < 1e-9);
                    assert!((ma - mb).abs() < 1e-9);
                    assert!((fa - fb).abs() < 1e-9);
                }
                (
                    ContactAction::OpensUnderLoad {
                        frictionless_opening_arm: da,
                        net_opening_arm: na,
                        required_friction: ma,
                        required_undercut: ua,
                        required_root_shift: sa,
                    },
                    ContactAction::OpensUnderLoad {
                        frictionless_opening_arm: db,
                        net_opening_arm: nb,
                        required_friction: mb,
                        required_undercut: ub,
                        required_root_shift: sb,
                    },
                ) => {
                    assert!((da.in_mm() - db.in_mm()).abs() < 1e-9);
                    assert!((na.in_mm() - nb.in_mm()).abs() < 1e-9);
                    assert!((ma.unwrap() - mb.unwrap()).abs() < 1e-9);
                    assert!((ua.in_degrees() - ub.in_degrees()).abs() < 1e-9);
                    assert!((sa.in_mm() - sb.in_mm()).abs() < 1e-9);
                }
                (a, b) => panic!("regime mismatch after rigid motion: {a:?} vs {b:?}"),
            }
        }
    }
}

#[test]
fn design_integration_multiple_labeled_catches_digest_and_export() {
    let printer = Printer::unmeasured();
    let clip = clip_part("clip");

    let overlap = CatchOverlap::new(mm(1.2), mm(0.25))
        .unwrap()
        .with_wear(mm(0.05))
        .unwrap()
        .with_min_effective(mm(0.4))
        .unwrap();
    let contact = CatchContact::new(
        Point2::ORIGIN,
        Point2::new(mm(20.0), mm(-2.0)),
        [0.9659258263, -0.2588190451],
        [0.0, 1.0],
    )
    .unwrap();

    let left = LatchCatch::new(&clip, overlap)
        .with_contact(contact)
        .with_label("left-catch")
        .unwrap();
    let right = LatchCatch::new(&clip, overlap)
        .with_contact(contact)
        .with_label("right-catch")
        .unwrap();

    let design = Design::new(
        &printer,
        vec![clip.clone()],
        vec![],
        vec![Requirement::from(left.clone()), Requirement::from(right)],
    )
    .unwrap();

    let duplicate = Design::new(
        &printer,
        vec![clip.clone()],
        vec![],
        vec![Requirement::from(left.clone()), Requirement::from(left)],
    );
    assert_eq!(duplicate.unwrap_err().code, FaultCode::AskedTwice);

    let overlap_alt = CatchOverlap::new(mm(1.3), mm(0.25))
        .unwrap()
        .with_wear(mm(0.05))
        .unwrap()
        .with_min_effective(mm(0.4))
        .unwrap();
    let alt_design = Design::new(
        &printer,
        vec![clip.clone()],
        vec![],
        vec![
            Requirement::from(
                LatchCatch::new(&clip, overlap_alt)
                    .with_contact(contact)
                    .with_label("left-catch")
                    .unwrap(),
            ),
            Requirement::from(
                LatchCatch::new(&clip, overlap)
                    .with_contact(contact)
                    .with_label("right-catch")
                    .unwrap(),
            ),
        ],
    )
    .unwrap();
    assert_ne!(design.digest(), alt_design.digest());

    let parametric = design.to_parametric().expect("parametric capture succeeds");
    assert!(parametric.into_complete().is_err());

    let verified = design.verify(&Exceptions::none()).expect("design verifies");
    let catch_answers: Vec<_> = verified
        .report()
        .answers
        .iter()
        .filter(|a| a.subject == Subject::LatchCatch)
        .collect();
    assert_eq!(catch_answers.len(), 2);
    assert_eq!(catch_answers[0].id(), "latch-catch:clip/left-catch");
    assert_eq!(catch_answers[1].id(), "latch-catch:clip/right-catch");
    assert!(
        catch_answers
            .iter()
            .all(|a| a.verdict.is_holds() && !a.is_warning)
    );

    let dir = tempfile::tempdir().unwrap();
    verified.export(dir.path()).expect("export succeeds");
    let report_text = fs::read_to_string(dir.path().join("report.json")).unwrap();
    let report_json: Value = serde_json::from_str(&report_text).unwrap();
    let answers = report_json["answers"].as_array().unwrap();
    let left_json = answers
        .iter()
        .find(|a| a["id"] == "latch-catch:clip/left-catch")
        .expect("exported left-catch answer");
    assert_eq!(left_json["verdict"], "holds");
    assert_eq!(left_json["is_warning"], false);
    assert_eq!(left_json["latch_catch"]["effective_overlap_mm"], 0.7);
    assert_eq!(left_json["latch_catch"]["overlap_status"], "sufficient");
    assert_eq!(
        left_json["latch_catch"]["contact"]["action"],
        "self-wedging"
    );
    assert_eq!(left_json["latch_catch"]["contact"]["opening_sense"], "ccw");
}
