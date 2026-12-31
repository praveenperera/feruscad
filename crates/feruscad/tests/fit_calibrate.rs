//! Fits in the hand by designed gap and size, from synthetic trials

use feruscad::feedback::{
    CalibrationStatus, CheckKind, DesiredFit, FitAnswer, FitGeometry, FitResult, FitTrial,
    GapVerdict, KnownSetup, ObservedFit, Orientation, PrintLog, PrintRun, Setup, Size, SizeBasis,
    SizeVariation, calibrate, observed_fit, query_fit, review_gap,
};
use feruscad::{DesignedFit, DesignedGap, Fit, GapBasis, mm};
use serde_json::{Value, json};

use ObservedFit::{Loose, PressRequired, Sliding, Snug, WontFit};

const PIN: FitGeometry = FitGeometry::PinInHole(Orientation::Upright);

fn size(mm: f64) -> Size {
    Size::try_from(mm).unwrap()
}

fn per_side(mm: f64) -> DesignedGap {
    DesignedGap::new(mm, GapBasis::PerSide).unwrap()
}

fn trial(nominal: f64, gap: f64, observed: ObservedFit) -> Value {
    json!({"feature": format!("{nominal}@{gap}"), "kind": {"PinInHole": "Upright"},
        "nominal_mm": nominal, "designed_gap": {"value_mm": gap, "basis": "per_side"},
        "observed_fit": observed})
}

fn setup() -> Value {
    json!({"printer": "printer-a", "profile_digest": "profile-1", "filament": "PLA Pro",
        "slicer": "slicer 2", "nozzle_mm": 0.4, "layer_mm": 0.2, "walls": 3,
        "flow_percent": 100, "temperature_c": 215})
}

fn run(id: &str, trials: &[Value]) -> Value {
    json!({"id": id, "date": "2026-01-02", "model": "fit-coupon", "revision": "1",
        "setup": setup(), "outcome": "Worked", "checks": [], "trials": trials})
}

fn log(runs: &[Value]) -> PrintLog {
    let lines: Vec<_> = runs.iter().map(Value::to_string).collect();
    PrintLog::from_jsonl(&lines.join("\n")).unwrap()
}

fn known(setup: Value) -> KnownSetup {
    let setup: Setup = serde_json::from_value(setup).unwrap();
    setup.try_into().unwrap()
}

fn four_mm() -> Vec<Value> {
    [
        (-0.06, WontFit),
        (-0.03, WontFit),
        (0.0, Snug),
        (0.01, Snug),
        (0.02, Snug),
        (0.03, Snug),
        (0.05, Loose),
        (0.1, Loose),
    ]
    .map(|(gap, observed)| trial(4.0, gap, observed))
    .to_vec()
}

/// A pin of 4 mm that is snug without any gap, and one of 10 mm that is loose there
fn two_sizes() -> PrintLog {
    let mut trials = four_mm();
    trials.push(trial(10.0, 0.0, Loose));
    log(&[run("plate-1", &trials)])
}

fn status<S>(answer: &FitAnswer<S>) -> &'static str {
    match answer {
        FitAnswer::Supported { .. } => "supported",
        FitAnswer::UncertainAcrossSizes { .. } => "uncertain",
        FitAnswer::OutsideMeasuredRange { .. } => "outside",
        FitAnswer::ConflictingEvidence { .. } => "conflicting",
        FitAnswer::InsufficientEvidence { .. } => "insufficient",
        FitAnswer::NoMatchingEvidence { .. } => "none",
    }
}

#[test]
fn a_tried_size_answers_with_its_own_gaps_and_their_neighbors() {
    let log = two_sizes();
    let answer = query_fit(&log, &known(setup()), PIN, size(4.0), DesiredFit::Snug);
    let own = answer.supported().unwrap();
    let gaps: Vec<_> = own.evidence.iter().map(|e| e.gap.per_side_mm()).collect();
    assert_eq!(gaps, [0.0, 0.01, 0.02, 0.03]);
    let nominal = &own.evidence[0].gap;
    assert_eq!((nominal.per_side_mm(), nominal.total_mm()), (0.0, 0.0));
    assert_eq!(nominal.designed(), DesignedFit::LineToLine);
    let tighter = own.tighter.as_ref().unwrap();
    assert_eq!(
        (tighter.gap.per_side_mm(), tighter.agreed()),
        (-0.03, Some(WontFit))
    );
    let looser = own.looser.as_ref().unwrap();
    assert_eq!(
        (looser.gap.per_side_mm(), looser.agreed()),
        (0.05, Some(Loose))
    );
    // the middle between the two that gave another fit
    assert_eq!(own.recommended.per_side_mm(), 0.01);
    assert_eq!(own.recommended.total_mm(), 0.02);
    assert_eq!((own.runs(), answer.counts().worked), (1, 1));
    assert_eq!(own.evidence[0].trials[0].run.as_str(), "plate-1");
    assert_eq!(
        own.sizes,
        SizeBasis::Tried {
            nominal_mm: size(4.0)
        }
    );

    // 0.05 mm of size is the same pin, and more is another one
    let near = query_fit(&log, &known(setup()), PIN, size(4.05), DesiredFit::Snug);
    assert_eq!(status(&near), "supported");
    let far = query_fit(&log, &known(setup()), PIN, size(4.06), DesiredFit::Snug);
    assert_eq!(status(&far), "uncertain");
}

#[test]
fn more_prints_of_one_gap_beat_the_middle() {
    let again = run("plate-2", &[trial(4.0, 0.0, Snug)]);
    let log = log(&[run("plate-1", &four_mm()), again]);
    let answer = query_fit(&log, &known(setup()), PIN, size(4.0), DesiredFit::Snug);
    let own = answer.supported().unwrap();
    assert_eq!((own.recommended.per_side_mm(), own.runs()), (0.0, 2));
    assert_eq!(own.recommended.designed(), DesignedFit::LineToLine);
}

#[test]
fn a_larger_size_keeps_its_own_fit() {
    let log = two_sizes();
    let known = known(setup());
    let seen = observed_fit(&log, &known, PIN, size(10.0), per_side(0.0));
    assert_eq!(seen.supported().unwrap().observed_fit, Loose);
    let seen = observed_fit(&log, &known, PIN, size(4.0), per_side(0.0));
    assert_eq!(seen.supported().unwrap().observed_fit, Snug);
    // the same gap by its total
    let total = DesignedGap::new(0.06, GapBasis::Total).unwrap();
    let seen = observed_fit(&log, &known, PIN, size(4.0), total);
    assert_eq!(seen.supported().unwrap().observed_fit, Snug);
    let total = DesignedGap::new(0.1, GapBasis::Total).unwrap();
    let seen = observed_fit(&log, &known, PIN, size(4.0), total);
    assert_eq!(seen.supported().unwrap().observed_fit, Loose);
    assert_eq!(
        status(&observed_fit(&log, &known, PIN, size(4.0), per_side(0.04))),
        "insufficient"
    );

    let answer = query_fit(&log, &known, PIN, size(10.0), DesiredFit::Snug);
    let FitAnswer::InsufficientEvidence { sizes, .. } = &answer else {
        panic!("{answer:?}")
    };
    assert_eq!(sizes.len(), 1);
    assert_eq!(sizes[0].gaps[0].agreed(), Some(Loose));
    // it was loose without a gap, so only tighter ones are worth a try
    let next = answer.next_trials(DesiredFit::Snug);
    assert_eq!(next.len(), 5);
    assert!(next.iter().all(|own| own.per_side_mm() < 0.0), "{next:?}");
}

#[test]
fn a_size_between_two_that_disagree_has_no_answer() {
    let log = two_sizes();
    let known = known(setup());
    let answer = query_fit(&log, &known, PIN, size(7.0), DesiredFit::Snug);
    let FitAnswer::UncertainAcrossSizes { lower, upper, .. } = &answer else {
        panic!("{answer:?}")
    };
    assert_eq!(
        (lower.nominal_mm, upper.nominal_mm),
        (size(4.0), size(10.0))
    );
    assert!(lower.gaps.iter().any(|own| own.agreed() == Some(Snug)));
    assert_eq!(upper.gaps[0].agreed(), Some(Loose));
    let seen = observed_fit(&log, &known, PIN, size(7.0), per_side(0.0));
    assert_eq!(status(&seen), "uncertain");
    for asked in [2.0, 20.0] {
        let answer = query_fit(&log, &known, PIN, size(asked), DesiredFit::Snug);
        let FitAnswer::OutsideMeasuredRange { measured, .. } = &answer else {
            panic!("{answer:?}")
        };
        assert_eq!(measured.min_nominal_mm(), size(4.0));
        assert_eq!(measured.max_nominal_mm(), size(10.0));
        assert_eq!(
            status(&observed_fit(&log, &known, PIN, size(asked), per_side(0.0))),
            "outside"
        );
    }
}

#[test]
fn two_sizes_answer_for_one_between_them_only_where_both_agree() {
    let known = known(setup());
    let ask = |trials: &[(f64, f64, ObservedFit)]| {
        let trials: Vec<_> = trials
            .iter()
            .map(|(n, g, fit)| trial(*n, *g, *fit))
            .collect();
        query_fit(
            &log(&[run("plate-1", &trials)]),
            &known,
            PIN,
            size(5.0),
            DesiredFit::Snug,
        )
    };
    let same = [
        (4.0, 0.0, Snug),
        (4.0, 0.02, Snug),
        (4.0, 0.05, Loose),
        (6.0, 0.0, Snug),
    ];
    let answer = ask(&same);
    let own = answer.supported().unwrap();
    // the smaller one alone tried 0.02 mm
    assert_eq!(own.evidence.len(), 1);
    assert_eq!(own.recommended.per_side_mm(), 0.0);
    assert_eq!(own.evidence[0].trials.len(), 2);
    assert_eq!(own.looser.as_ref().unwrap().gap.per_side_mm(), 0.05);
    assert_eq!(
        own.sizes,
        SizeBasis::Between {
            lower_mm: size(4.0),
            upper_mm: size(6.0)
        }
    );

    // the larger one is looser at a gap that both tried
    let trend = [&same[..], &[(6.0, 0.02, Sliding)]].concat();
    assert_eq!(status(&ask(&trend)), "uncertain");
    // and at one that only it tried, between two that are snug
    let trend = [
        (4.0, 0.0, Snug),
        (4.0, 0.02, Snug),
        (6.0, 0.0, Snug),
        (6.0, 0.01, Sliding),
    ];
    assert_eq!(status(&ask(&trend)), "uncertain");
    // both snug, and never at the same gap
    assert_eq!(
        status(&ask(&[(4.0, 0.0, Snug), (6.0, 0.02, Snug)])),
        "uncertain"
    );
    assert_eq!(
        status(&ask(&[(4.0, 0.0, Loose), (6.0, 0.0, Loose)])),
        "insufficient"
    );
}

#[test]
fn distinct_half_nanometer_steps_have_distinct_evidence() {
    let total = DesignedGap::new(0.000001, GapBasis::Total).unwrap();
    let side = per_side(0.000001);
    assert_eq!(total.per_side_mm(), 0.0000005);
    assert_eq!(side.total_mm(), 0.000002);
    let log = log(&[run("plate", &[trial(4., 0.000001, Snug)])]);
    let known = known(setup());
    assert!(
        observed_fit(&log, &known, PIN, size(4.), side)
            .supported()
            .is_some()
    );
    assert!(
        observed_fit(&log, &known, PIN, size(4.), total)
            .supported()
            .is_none()
    );
}

#[test]
fn conflicts_precede_band_selection() {
    let known = known(setup());
    let first = run("one", &[trial(4., -0.06, WontFit), trial(4., 0., Snug)]);
    let second = run("two", &[trial(4., -0.06, PressRequired)]);
    let answer = query_fit(
        &log(&[first, second]),
        &known,
        PIN,
        size(4.),
        DesiredFit::Snug,
    );
    assert_eq!(status(&answer), "conflicting");
    let both = run(
        "both",
        &[trial(4., -0.06, WontFit), trial(8., -0.06, PressRequired)],
    );
    let answer = query_fit(&log(&[both]), &known, PIN, size(6.), DesiredFit::Snug);
    assert_eq!(status(&answer), "uncertain");
}

#[test]
fn trials_that_contradict_each_other_are_all_reported() {
    let known = known(setup());
    let ask = |runs: &[Value]| query_fit(&log(runs), &known, PIN, size(4.0), DesiredFit::Snug);
    let twice = [
        run("plate-1", &[trial(4.0, 0.0, Snug)]),
        run("plate-2", &[trial(4.0, 0.0, WontFit)]),
    ];
    let answer = ask(&twice);
    let FitAnswer::ConflictingEvidence { sizes, counts } = &answer else {
        panic!("{answer:?}")
    };
    assert_eq!(
        (
            sizes[0].gaps[0].runs(),
            sizes[0].gaps[0].agreed(),
            counts.worked
        ),
        (2, None, 2)
    );
    // a tighter gap that is looser
    let turned = [trial(4.0, 0.0, Snug), trial(4.0, -0.03, Loose)];
    assert_eq!(status(&ask(&[run("plate-1", &turned)])), "conflicting");
    let hole = [
        trial(4.0, 0.0, Snug),
        trial(4.0, 0.02, Sliding),
        trial(4.0, 0.03, Snug),
    ];
    assert_eq!(status(&ask(&[run("plate-1", &hole)])), "conflicting");
}

#[test]
fn no_setting_and_no_orientation_borrows_from_another() {
    let log = two_sizes();
    for (field, value) in [
        ("printer", json!("printer-b")),
        ("profile_digest", json!("profile-2")),
        ("filament", json!("PETG")),
        ("slicer", json!("slicer 3")),
        ("nozzle_mm", json!(0.6)),
        ("layer_mm", json!(0.12)),
        ("walls", json!(4)),
        ("flow_percent", json!(98)),
        ("temperature_c", json!(225)),
    ] {
        let mut other = setup();
        other[field] = value;
        let answer = query_fit(&log, &known(other), PIN, size(4.0), DesiredFit::Snug);
        assert_eq!(status(&answer), "none", "{field}");
        assert_eq!(answer.counts().used(), 0);
    }
    for other in [
        FitGeometry::PinInHole(Orientation::Sideways),
        FitGeometry::TabInSlot(Orientation::Upright),
        FitGeometry::HoleGauge(Orientation::Upright),
    ] {
        let answer = query_fit(&log, &known(setup()), other, size(4.0), DesiredFit::Snug);
        assert_eq!(status(&answer), "none", "{other:?}");
    }
}

#[test]
fn failed_prints_and_unknown_settings_are_counted_and_left_out() {
    let snug = [trial(4.0, 0.0, Snug)];
    let mut failed = run("failed", &[trial(4.0, 0.0, Loose)]);
    failed["outcome"] = json!({"Failed": {"modes": ["WarpedOrBedLift"]}});
    let mut unknown = run("unknown", &[trial(4.0, 0.0, Loose)]);
    unknown["setup"]
        .as_object_mut()
        .unwrap()
        .remove("flow_percent");
    let mut partial = run("partial", &snug);
    partial["outcome"] = json!("Partial");
    let answer = |runs: &[Value]| {
        query_fit(
            &log(runs),
            &known(setup()),
            PIN,
            size(4.0),
            DesiredFit::Snug,
        )
    };
    let own = answer(&[
        run("worked", &snug),
        partial,
        failed.clone(),
        unknown.clone(),
    ]);
    let counts = own.counts();
    assert_eq!(
        (
            counts.worked,
            counts.partial,
            counts.failed,
            counts.unrecorded
        ),
        (1, 1, 1, 1)
    );
    assert_eq!(own.supported().unwrap().runs(), 2);
    let none = answer(&[failed, unknown]);
    assert_eq!(status(&none), "none");
    assert_eq!((none.counts().failed, none.counts().unrecorded), (1, 1));
}

#[test]
fn old_logs_and_old_names_still_read() {
    let mut old = run("old", &[]);
    old.as_object_mut().unwrap().remove("trials");
    let read = log(&[old.clone()]);
    assert_eq!(read.runs()[0].trials, []);
    assert_eq!(serde_json::to_value(&read.runs()[0]).unwrap(), old);

    for (name, observed) in [
        ("Pressed", PressRequired),
        ("TooTight", WontFit),
        ("TooLoose", Loose),
        ("Snug", Snug),
    ] {
        let mut own = trial(4.0, 0.0, Snug);
        own["observed_fit"] = json!(name);
        let own: FitTrial = serde_json::from_value(own).unwrap();
        assert_eq!(own.observed_fit, observed);
        let result: FitResult = serde_json::from_value(json!(name)).unwrap();
        assert_eq!(ObservedFit::from(result), observed);
    }
    for own in ObservedFit::ALL {
        assert_eq!(own.as_str().parse::<ObservedFit>().unwrap(), own);
    }
}

#[test]
fn trials_that_cannot_be_are_refused() {
    let read = |own: Value| PrintLog::from_jsonl(&own.to_string());
    let twice = run("plate-1", &[trial(4.0, 0.0, Snug), trial(4.0, 0.0, Loose)]);
    assert!(read(twice).unwrap_err().reason.contains("twice"));
    let closed = run("plate-1", &[trial(0.1, -0.05, WontFit)]);
    assert!(read(closed).unwrap_err().reason.contains("no opening"));
    let mut thread = trial(4.0, 0.0, Snug);
    thread["kind"] = json!({"ThreadFit": "Upright"});
    assert!(read(run("plate-1", &[thread])).is_err());
    let mut bare = trial(4.0, 0.0, Snug);
    bare["designed_gap"] = json!({"value_mm": 0.0});
    assert!(
        read(run("plate-1", &[bare])).is_err(),
        "a gap needs its basis"
    );

    let one = log(&[run("plate-1", &[])]);
    let again: PrintRun = serde_json::from_value(run("plate-1", &[])).unwrap();
    assert!(one.with_run(again).is_err());
}

#[test]
fn a_calibration_says_when_sizes_are_off_by_different_amounts() {
    let hole = CheckKind::HoleDiameter(Orientation::Upright);
    let ask = |rows: &[&[(f64, f64)]]| {
        let runs: Vec<_> = rows
            .iter()
            .enumerate()
            .map(|(i, holes)| {
                let mut own = run(&format!("plate-{i}"), &[]);
                let checks = holes.iter().map(|(nominal, actual)| {
                    json!({"feature": "bore", "kind": {"HoleDiameter": "Upright"},
                        "nominal_mm": nominal, "prediction": "Uncalibrated",
                        "actual_mm": actual, "fit": null})
                });
                own["checks"] = checks.collect();
                own
            })
            .collect();
        match calibrate(&log(&runs), &known(setup()), hole).unwrap() {
            CalibrationStatus::Calibrated(own) => own.size_variation().clone(),
            other => panic!("{other:?}"),
        }
    };
    let small = [(4.0, 3.75), (10.0, 9.95)];
    let differs = ask(&[&small, &small, &small]);
    assert!(matches!(differs, SizeVariation::Differs(_)), "{differs:?}");
    let biases: Vec<_> = differs
        .sizes()
        .iter()
        .map(|own| (own.runs, own.bias_mm))
        .collect();
    assert_eq!(biases.len(), 2);
    assert!((biases[0].1 + 0.25).abs() < 1e-9 && (biases[1].1 + 0.05).abs() < 1e-9);
    assert_eq!((biases[0].0, biases[1].0), (3, 3));
    let once = ask(&[&small, &small[1..], &small[1..]]);
    assert!(matches!(once, SizeVariation::Unclear(_)), "{once:?}");
    let same = ask(&[&[(4.0, 3.9), (10.0, 9.9)], &[(4.0, 3.88)], &[(10.0, 9.91)]]);
    assert!(matches!(same, SizeVariation::NotSeen(_)), "{same:?}");
    let one = ask(&[&small[..1], &small[..1], &small[..1]]);
    assert!(matches!(one, SizeVariation::OneSize(_)), "{one:?}");
}

#[test]
fn a_wish_is_neither_a_gap_nor_what_a_trial_gave() {
    let names = DesiredFit::ALL.map(|own| (own.as_str(), own.shown_by().as_str()));
    assert_eq!(
        names,
        [
            ("press", "press-required"),
            ("snug", "snug"),
            ("sliding", "sliding"),
            ("loose", "loose")
        ]
    );
    for own in DesiredFit::ALL {
        assert_eq!(own.as_str().parse::<DesiredFit>().unwrap(), own);
        assert_eq!(serde_json::to_value(own).unwrap(), own.as_str());
    }
    // nobody asks for what only a trial can give
    assert!("press-required".parse::<DesiredFit>().is_err());
    assert!("wont-fit".parse::<DesiredFit>().is_err());
    assert_eq!(DesiredFit::from(Fit::Press), DesiredFit::PressFit);
}

#[test]
fn a_supported_wish_has_the_size_to_draw() {
    let log = log(&[run(
        "plate-1",
        &[trial(4.0, 0.0, PressRequired), trial(4.0, 0.03, Snug)],
    )]);
    let known = known(setup());
    let draw = |desired| {
        let answer = query_fit(&log, &known, PIN, size(4.0), desired);
        answer.supported().map(|own| own.opening(size(4.0)))
    };
    assert_eq!(draw(DesiredFit::Snug), Some(mm(4.06)));
    assert_eq!(draw(DesiredFit::PressFit), Some(mm(4.0)));
    assert_eq!(draw(DesiredFit::Loose), None);
}

#[test]
fn a_chosen_gap_is_compared_and_never_replaced() {
    let log = two_sizes();
    let known = known(setup());
    let review = |nominal, gap| {
        let own = review_gap(
            &log,
            &known,
            PIN,
            size(nominal),
            DesiredFit::Snug,
            per_side(gap),
        );
        assert_eq!(own.gap, per_side(gap));
        own
    };
    let good = review(4.0, 0.03);
    assert_eq!(good.verdict(), GapVerdict::GivesDesiredFit);
    let loose = review(4.0, 0.1);
    assert_eq!(loose.verdict(), GapVerdict::GivesAnotherFit);
    assert_eq!(loose.observed.supported().unwrap().observed_fit, Loose);
    // the other gap is told beside it
    let told = loose.recommended.supported().unwrap().recommended;
    assert_eq!(told, per_side(0.01));
    assert_eq!(review(4.0, 0.07).verdict(), GapVerdict::Unknown);
    assert_eq!(review(7.0, 0.0).verdict(), GapVerdict::Unknown);
}
