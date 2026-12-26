//! From printable fit gauges to predictions on independent physical prints

use feruscad::feedback::{
    CalibrationStatus, CheckKind, CouponSpec, FitResult, KnownSetup, Label, MeasuredSummary,
    Orientation, Outcome, PrintLog, PrintRun, PriorPrediction, Reading, RunCounts, Setup, Size,
    Unpredictable, calibrate, validate_calibration,
};
use feruscad::{Design, Exceptions, FaultCode, Part, Printer, mm};
use feruscad_check::{Limits, Verdict, read_file};
use feruscad_kernel::{Plane, PlaneName, v3};
use serde_json::{Value, json};
use tempfile::tempdir;

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-9, "{actual} vs {expected}");
}

fn section_widths(part: &Part, height: f64) -> Vec<f64> {
    let bodies = part.bodies();
    assert_eq!(bodies.len(), 1);
    let plane = Plane::named(PlaneName::Xy, height).unwrap();
    let sheet = bodies[0].solid().kernel().section(plane).unwrap().unwrap();
    assert_eq!(sheet.drawing().profiles().len(), 1);
    let mut widths: Vec<_> = sheet
        .drawing()
        .loops()
        .map(|l| l.bounds().width())
        .collect();
    widths.sort_by(f64::total_cmp);
    widths
}

fn check_coupon(
    spec: CouponSpec,
    targets: &[f64],
    width: f64,
    span: f64,
    kind: CheckKind,
    peg: bool,
) {
    let coupon = spec.build().unwrap();
    let plate = &coupon.parts[0];
    let size = plate.bounds().size();
    near(size.x.in_mm(), width);
    near(size.y.in_mm(), span);
    near(size.z.in_mm(), 4.0);
    let widths = section_widths(plate, 2.0);
    assert_eq!(widths.len(), targets.len() + 1);
    let manifest = &coupon.manifest;
    assert_eq!(manifest.targets.len(), targets.len() + usize::from(peg));
    let bodies = plate.bodies();
    let solid = bodies[0].solid().kernel();
    assert!(!solid.contains(v3(1.0, span / 2.0, 2.0)));
    assert!(solid.contains(v3(width - 1.0, span / 2.0, 2.0)));
    assert!(!solid.contains(v3(width - 0.1, span / 2.0, 0.05)));
    let mut x = 4.4;
    for (i, &target) in targets.iter().enumerate() {
        let entry = &manifest.targets[i];
        assert_eq!(entry.kind, kind);
        near(entry.target_mm.into(), target);
        // round facets can fall 0.01 mm inside the circle on each side
        assert!((widths[i] - target).abs() < 0.021);
        assert!(!solid.contains(v3(x + target - 0.03, span / 2.0, 2.0)));
        assert!(solid.contains(v3(x + target + 0.03, span / 2.0, 2.0)));
        assert!(!solid.contains(v3(x + target + 0.1, span / 2.0, 0.05)));
        x += target + 2.4;
    }
    let reading = manifest.targets[0].measured(
        PriorPrediction::Uncalibrated,
        Reading::try_from(5.86).unwrap(),
        Some(FitResult::Snug),
    );
    near(reading.nominal_mm.into(), targets[0]);
    near(reading.actual_mm.into(), 5.86);
    assert_eq!(reading.kind, kind);
    assert_eq!(reading.prediction, PriorPrediction::Uncalibrated);
    assert_eq!(coupon.parts.len(), 1 + usize::from(peg));
    if peg {
        let pin = &coupon.parts[1];
        let size = pin.bounds().size();
        near(size.x.in_mm(), 10.0);
        near(size.y.in_mm(), 10.0);
        near(size.z.in_mm(), 8.0);
        let shaft = section_widths(pin, 5.0);
        assert_eq!(shaft.len(), 1);
        near(shaft[0], 6.0);
        assert_eq!(
            manifest.targets[3].kind,
            CheckKind::OuterWidth(Orientation::Upright)
        );
        near(manifest.targets[3].target_mm.into(), 6.0);
    }

    let printer = Printer::unmeasured().with_nozzle(mm(0.4)).unwrap();
    let design = Design::new(&printer, coupon.parts, vec![], vec![]).unwrap();
    let verified = design
        .verify(&Exceptions::none())
        .unwrap_or_else(|e| panic!("{e}"));
    let folder = tempdir().unwrap();
    verified.export(folder.path()).unwrap();
    let check = |path: &str, count| {
        let meshes = read_file(&folder.path().join(path), &Limits::USUAL).unwrap();
        assert_eq!(meshes.len(), count);
        for mesh in meshes {
            let Verdict::Clean(sound) = mesh.mesh.report().verdict() else {
                panic!("bad mesh in {path}");
            };
            assert_eq!((sound.pieces(), sound.hollows()), (1, 0));
        }
    };
    check("plate-1.3mf", 1 + usize::from(peg));
    check("parts/gauge.stl", 1);
    if peg {
        check("parts/peg.stl", 1);
    }
}

#[test]
fn hole_gauge_prints_in_ascending_order() {
    check_coupon(
        CouponSpec::HoleGauge {
            nominal: mm(6.0),
            offsets_mm: vec![0.2, -0.2, 0.0],
            depth: mm(4.0),
        },
        &[5.8, 6.0, 6.2],
        29.6,
        11.0,
        HOLE,
        false,
    );
}

#[test]
fn one_loose_peg_tests_three_holes() {
    check_coupon(
        CouponSpec::PegInHole {
            nominal: mm(6.0),
            clearances_mm: vec![0.2, 0.1, 0.3],
            depth: mm(4.0),
        },
        &[6.1, 6.2, 6.3],
        30.2,
        11.1,
        HOLE,
        true,
    );
}

#[test]
fn slot_coupon_prints_three_rectangular_openings() {
    check_coupon(
        CouponSpec::SlotFit {
            width: mm(3.0),
            clearances_mm: vec![0.3, 0.1, 0.2],
            depth: mm(4.0),
        },
        &[3.1, 3.2, 3.3],
        21.2,
        14.8,
        CheckKind::SlotWidth(Orientation::Upright),
        false,
    );
}

#[test]
fn invalid_brackets_have_no_manifest() {
    for offsets_mm in [
        vec![],
        vec![-6.0],
        vec![0.1, 0.1],
        vec![f64::NAN],
        vec![f64::INFINITY],
    ] {
        assert!(
            CouponSpec::HoleGauge {
                nominal: mm(6.0),
                offsets_mm,
                depth: mm(4.0)
            }
            .build()
            .is_err()
        );
    }
    assert!(
        CouponSpec::SlotFit {
            width: mm(4.0),
            clearances_mm: vec![-0.1],
            depth: mm(3.0)
        }
        .build()
        .is_err()
    );
}

#[test]
fn coupons_keep_a_straight_wall_to_measure() {
    let gauge = |depth| {
        CouponSpec::HoleGauge {
            nominal: mm(6.0),
            offsets_mm: vec![0.0],
            depth: mm(depth),
        }
        .build()
    };
    for depth in [0.2, 0.61, 1.59] {
        let fault = gauge(depth).unwrap_err();
        assert_eq!(fault.code, FaultCode::NoRoom);
        assert_eq!(fault.subject, "coupon depth");
        assert_eq!(fault.measured, Some(mm(depth).into()));
        near(fault.required.unwrap().value, 1.6);
    }
    let thinnest = gauge(1.6).unwrap();
    for height in [0.31, 1.29] {
        assert!((section_widths(&thinnest.parts[0], height)[0] - 6.0).abs() < 0.021);
    }
}

fn record() -> Value {
    json!({
        "id":"sample-1","date":"2026-12-15","model":"hinge","revision":"f6da320",
        "setup":{"printer":"bench","profile_digest":"abc123","filament":"PLA white",
            "slicer":"Orca 2.3","nozzle_mm":0.4,"layer_mm":0.2,"walls":3,
            "flow_percent":98,"temperature_c":210},
        "outcome":{"Failed":{"modes":["HoleTooTight",{"Other":"stringing"}]}},
        "checks":[{"feature":"pin bore","kind":{"HoleDiameter":"Upright"},
            "nominal_mm":6.0,"prediction":{"Predicted":{"mm":5.9,"source":"spring runs"}},
            "actual_mm":5.82,"fit":"TooTight"}]
    })
}

#[test]
fn print_history_round_trips_and_rejects_duplicate_runs() {
    let line = record().to_string();
    let run: PrintRun = serde_json::from_str(&line).unwrap();
    assert_eq!(serde_json::to_value(&run).unwrap(), record());
    let Outcome::Failed { modes } = &run.outcome else {
        panic!()
    };
    assert_eq!(modes.modes().len(), 2);
    let second = line.replace("sample-1", "sample-2");
    let log = PrintLog::from_jsonl(&format!("{line}\n{second}\n")).unwrap();
    assert_eq!(log.runs().len(), 2);
    assert_eq!(
        serde_json::from_value::<PrintLog>(serde_json::to_value(&log).unwrap()).unwrap(),
        log
    );
    assert!(PrintLog::from_jsonl(&format!("{line}\n{line}")).is_err());
    assert!(serde_json::from_value::<PrintLog>(json!([record(), record()])).is_err());
    assert!(PrintLog::from_jsonl(&format!("{line}\n{{}}")).is_err());
}

#[test]
fn guesses_and_invalid_observations_cannot_enter_the_log() {
    for (path, bad) in [
        ("/id", json!(" ")),
        ("/date", json!("2026-02-29")),
        ("/model", json!("")),
        ("/revision", json!("")),
        ("/setup/printer", json!("")),
        ("/setup/profile_digest", json!("")),
        ("/setup/filament", json!("")),
        ("/setup/slicer", json!("")),
        ("/setup/nozzle_mm", json!(0)),
        ("/setup/layer_mm", json!(-1)),
        ("/setup/walls", json!(0)),
        ("/setup/flow_percent", json!(0)),
        ("/outcome/Failed/modes", json!([])),
        ("/outcome/Failed/modes/1/Other", json!(" ")),
        ("/checks/0/feature", json!("")),
        ("/checks/0/nominal_mm", json!(0)),
        ("/checks/0/actual_mm", json!(-1)),
        ("/checks/0/actual_mm", json!(0)),
        ("/checks/0/actual_mm", json!(null)),
        ("/checks/0/prediction", json!(5.9)),
        ("/checks/0/prediction", json!(null)),
        ("/checks/0/prediction/Predicted/mm", json!(-1)),
        ("/checks/0/prediction/Predicted/source", json!(" ")),
        ("/checks/0/kind", json!("HoleDiameter")),
        ("/checks/0/kind", json!({"Height":"Upright"})),
        ("/checks/0/kind/HoleDiameter", json!({"Leaning":0})),
        ("/checks/0/kind/HoleDiameter", json!({"Leaning":90})),
    ] {
        let mut data = record();
        *data.pointer_mut(path).unwrap() = bad;
        assert!(serde_json::from_value::<PrintRun>(data).is_err(), "{path}");
    }
    for field in ["actual_mm", "prediction"] {
        let mut missing = record();
        let check = missing["checks"][0].as_object_mut().unwrap();
        assert!(check.remove(field).is_some());
        assert!(
            serde_json::from_value::<PrintRun>(missing).is_err(),
            "{field}"
        );
    }
    for bad in ["NaN", "Infinity", "1e999"] {
        assert!(PrintLog::from_jsonl(&record().to_string().replace("5.82", bad)).is_err());
    }
    assert!(Size::try_from(f64::NAN).is_err());
    assert!(Reading::try_from(f64::INFINITY).is_err());
}

#[test]
fn blank_lines_keep_line_numbers() {
    let first = record().to_string();
    let second = first.replace("sample-1", "sample-2");
    let log = PrintLog::from_jsonl(&format!("\n{first}\r\n  \t\n{second}\n\n\n")).unwrap();
    let ids: Vec<_> = log.runs().iter().map(|run| run.id.as_str()).collect();
    assert_eq!(ids, ["sample-1", "sample-2"]);
    let fault = PrintLog::from_jsonl(&format!("{first}\n\n \n{{}}\n")).unwrap_err();
    assert_eq!(fault.subject, "print log line 4");
    assert_eq!(PrintLog::from_jsonl(" \n\n").unwrap().runs().len(), 0);
}

#[test]
fn the_log_in_the_guide_is_valid() {
    let page = include_str!("../../../docs/feedback.md");
    let (_, rest) = page.split_once("```jsonl\n").unwrap();
    let (text, _) = rest.split_once("```").unwrap();
    let log = PrintLog::from_jsonl(text).unwrap();
    let [first, later] = log.runs() else {
        panic!("{} runs", log.runs().len())
    };
    assert_eq!(first.checks[0].prediction, PriorPrediction::Uncalibrated);
    near(first.checks[0].actual_mm.into(), 5.92);
    let PriorPrediction::Predicted { mm, source } = &later.checks[0].prediction else {
        panic!()
    };
    near((*mm).into(), 6.02);
    assert_eq!(source.as_str(), "calibration of bench-017 to bench-020");
    let setup = KnownSetup::try_from(first.setup.clone()).unwrap();
    let counts = RunCounts {
        worked: 1,
        failed: 1,
        ..RunCounts::default()
    };
    assert_eq!(
        calibrate(&log, &setup, HOLE).unwrap(),
        CalibrationStatus::InsufficientSamples { counts }
    );
}

const HOLE: CheckKind = CheckKind::HoleDiameter(Orientation::Upright);

/// One worked print for each pair of a nominal size and a reading
fn prints(readings: &[(f64, f64)]) -> Vec<PrintRun> {
    readings
        .iter()
        .enumerate()
        .map(|(i, (nominal, actual))| {
            let mut data = record();
            data["id"] = json!(format!("run-{i}"));
            data["outcome"] = json!("Worked");
            data["checks"][0]["nominal_mm"] = json!(nominal);
            data["checks"][0]["prediction"] = json!("Uncalibrated");
            data["checks"][0]["actual_mm"] = json!(actual);
            serde_json::from_value(data).unwrap()
        })
        .collect()
}

fn with_errors(nominal: f64, errors: &[f64]) -> Vec<PrintRun> {
    let readings: Vec<_> = errors.iter().map(|e| (nominal, nominal + e)).collect();
    prints(&readings)
}

fn log(runs: &[PrintRun]) -> PrintLog {
    PrintLog::try_from(runs.to_vec()).unwrap()
}

fn known() -> KnownSetup {
    let run: PrintRun = serde_json::from_value(record()).unwrap();
    run.setup.try_into().unwrap()
}

fn summary(log: &PrintLog, kind: CheckKind) -> MeasuredSummary {
    match calibrate(log, &known(), kind).unwrap() {
        CalibrationStatus::Calibrated(summary) => summary,
        other => panic!("{other:?}"),
    }
}

fn size(mm: f64) -> Size {
    mm.try_into().unwrap()
}

fn label(text: &str) -> Label {
    text.to_owned().try_into().unwrap()
}

fn failed(modes: &Value) -> Outcome {
    serde_json::from_value(json!({"Failed":{"modes":modes}})).unwrap()
}

#[test]
fn only_distinct_matching_prints_count() {
    let mut runs = with_errors(6.0, &[-0.18; 8]);
    runs[0].checks.clear();
    runs[1].setup.filament = label("PETG");
    runs[2].setup.printer = label("spare");
    runs[3].setup.profile_digest = label("updated");
    runs[4].checks[0].kind = CheckKind::Height;
    runs[5].checks = vec![runs[5].checks[0].clone(); 10];
    let used = |worked| RunCounts {
        worked,
        ..RunCounts::default()
    };
    assert_eq!(
        calibrate(&log(&runs[..5]), &known(), HOLE).unwrap(),
        CalibrationStatus::Uncalibrated { counts: used(0) }
    );
    for n in [1, 2] {
        assert_eq!(
            calibrate(&log(&runs[..5 + n]), &known(), HOLE).unwrap(),
            CalibrationStatus::InsufficientSamples { counts: used(n) }
        );
    }
    let all = log(&runs);
    assert_eq!(summary(&all, HOLE).counts(), used(3));
    let score = validate_calibration(&all, &known(), HOLE).unwrap();
    assert!(score.is_none());
}

#[test]
fn orientations_never_share_a_bias() {
    let sideways = CheckKind::HoleDiameter(Orientation::Sideways);
    let mut runs = with_errors(6.0, &[-0.1, -0.1, -0.1, -0.4, -0.4, -0.4]);
    for run in &mut runs[3..] {
        run.checks[0].kind = sideways;
    }
    let log = log(&runs);
    for (kind, bias) in [(HOLE, -0.1), (sideways, -0.4)] {
        let summary = summary(&log, kind);
        assert_eq!((summary.runs(), summary.kind()), (3, kind));
        near(summary.bias_mm(), bias);
    }
    let lean =
        |degrees: u8| CheckKind::HoleDiameter(Orientation::Leaning(degrees.try_into().unwrap()));
    assert_ne!(lean(30), lean(45));
}

#[test]
fn unrecorded_settings_never_match() {
    let mut runs = with_errors(6.0, &[-0.1, -0.1, -0.1, -0.5, -0.5, -0.5]);
    runs[3].setup.flow_percent = None;
    runs[4].setup.temperature_c = None;
    runs[4].outcome = failed(&json!(["WarpedOrBedLift"]));
    runs[4].checks.clear();
    // the recorded temperature already differs
    runs[5].setup.flow_percent = None;
    runs[5].setup.temperature_c = 230.try_into().ok();
    let summary = summary(&log(&runs), HOLE);
    assert_eq!(
        summary.counts(),
        RunCounts {
            worked: 3,
            unrecorded: 2,
            ..RunCounts::default()
        }
    );
    near(summary.bias_mm(), -0.1);

    let bare = Setup {
        flow_percent: None,
        temperature_c: None,
        ..runs[0].setup.clone()
    };
    let fault = KnownSetup::try_from(bare).unwrap_err();
    assert!(fault.reason.contains("flow_percent and temperature_c"));
    assert!(KnownSetup::try_from(runs[3].setup.clone()).is_err());
}

#[test]
fn failed_prints_are_counted_and_never_fitted() {
    let good = [(6.0, 5.80), (6.0, 5.82), (6.0, 5.83), (6.0, 5.81)];
    let expected = summary(&log(&prints(&good)), HOLE);
    let mut readings = good.to_vec();
    readings.extend([(6.0, 2.0), (60.0, 5.0), (6.0, 5.82)]);
    for mode in ["FusedClearance", "WarpedOrBedLift", "HoleTooTight"] {
        let mut runs = prints(&readings);
        runs[3].outcome = Outcome::Partial;
        for run in &mut runs[4..] {
            run.outcome = failed(&json!([mode]));
        }
        runs[6].checks.clear();
        let log = log(&runs);
        let counts = RunCounts {
            worked: 3,
            partial: 1,
            failed: 3,
            unrecorded: 0,
        };
        let summary = summary(&log, HOLE);
        assert_eq!((summary.counts(), summary.runs()), (counts, 4));
        near(summary.bias_mm(), -0.185);
        assert_eq!(summary.predict(size(6.0)), expected.predict(size(6.0)));
        assert_eq!(summary.measured_range(), expected.measured_range());
        let score = validate_calibration(&log, &known(), HOLE).unwrap().unwrap();
        assert_eq!((score.counts(), score.readings()), (counts, 4));
        assert_eq!(
            calibrate(
                &PrintLog::try_from(runs[4..].to_vec()).unwrap(),
                &known(),
                HOLE
            )
            .unwrap(),
            CalibrationStatus::Uncalibrated {
                counts: RunCounts {
                    failed: 3,
                    ..RunCounts::default()
                }
            }
        );
    }
}

#[test]
fn models_and_revisions_share_a_fit_in_plain_sight() {
    let mut runs = with_errors(6.0, &[-0.1; 4]);
    runs[1].model = label("latch");
    runs[2].revision = label("0c41d7e");
    let summary = summary(&log(&runs), HOLE);
    let breadth = (summary.runs(), summary.models(), summary.revisions());
    assert_eq!(breadth, (4, 2, 3));
}

#[test]
fn equal_readings_leave_the_caliper_step_open() {
    let summary = summary(&log(&prints(&[(6.0, 5.82); 5])), HOLE);
    near(summary.measured_variation_mm(), 0.0);
    let forecast = summary.predict(size(6.0)).unwrap();
    near(forecast.printed_mm.into(), 5.82);
    near(forecast.low_mm, 5.81);
    near(forecast.high_mm.into(), 5.83);
    for (actual, is_covered) in [(5.80, false), (5.81, true), (5.83, true), (5.84, false)] {
        let reading = Reading::try_from(actual).unwrap();
        assert_eq!(forecast.covers(reading), is_covered, "{actual}");
    }
}

#[test]
fn a_constant_bias_is_covered_at_every_size() {
    let once: Vec<_> = (0..8)
        .map(|i| 4.0 + f64::from(i) * 0.5)
        .map(|nominal| (nominal, nominal - 0.18))
        .collect();
    let score = |readings: &[(f64, f64)]| {
        let log = log(&prints(readings));
        validate_calibration(&log, &known(), HOLE).unwrap().unwrap()
    };

    // nothing else is as small as the first or as large as the last
    let ends = score(&once);
    let accuracy = ends.accuracy().unwrap();
    assert_eq!((accuracy.predicted, accuracy.covered), (6, 6));
    near(accuracy.coverage_of_predicted(), 1.0);
    near(accuracy.max_error_mm, 0.0);
    let left: Vec<_> = ends.unpredicted().iter().map(|u| u.run.as_str()).collect();
    assert_eq!(left, ["run-0", "run-7"]);
    near(ends.coverage_of_all(), 0.75);

    let twice = score(&[once.clone(), once].concat());
    assert_eq!((twice.readings(), twice.unpredicted().len()), (16, 0));
    near(twice.coverage_of_all(), 1.0);
}

#[test]
fn sizes_outside_the_measured_range_have_no_prediction() {
    let readings = [(6.0, 5.98), (6.0, 5.99), (6.1, 6.09), (6.3, 6.29)];
    let summary = summary(&log(&prints(&readings)), HOLE);
    let range = summary.measured_range();
    near(range.min_nominal_mm().into(), 6.0);
    near(range.max_nominal_mm().into(), 6.3);
    // the last one is a bit above 6.3 by addition alone
    for inside in [6.0, 6.2, 6.3, 6.1 + 0.2] {
        assert!(summary.predict(size(inside)).is_ok(), "{inside}");
    }
    for outside in [5.99, 6.31, 200.0] {
        let nominal = size(outside);
        let refusal = summary.predict(nominal).unwrap_err();
        let measured = range;
        assert_eq!(
            refusal,
            Unpredictable::OutsideMeasuredRange { nominal, measured }
        );
        let fault = feruscad::Fault::from(refusal);
        assert_eq!(fault.code, FaultCode::OutOfRange);
        assert!(fault.reason.contains("from 6 to 6.3 mm"), "{fault}");
    }
}

#[test]
fn one_tiny_feature_does_not_stop_the_validation() {
    let mut readings = vec![(6.0, 5.80), (6.0, 5.80), (6.0, 5.79), (0.15, 0.10)];
    let score = |readings: &[(f64, f64)]| {
        let log = log(&prints(readings));
        validate_calibration(&log, &known(), HOLE).unwrap().unwrap()
    };
    let alone = score(&readings);
    assert_eq!(
        (alone.readings(), alone.accuracy().unwrap().predicted),
        (4, 3)
    );
    let [left] = alone.unpredicted() else {
        panic!("{:?}", alone.unpredicted())
    };
    assert_eq!(
        (left.run.as_str(), left.feature.as_str()),
        ("run-3", "pin bore")
    );
    near(left.nominal_mm.into(), 0.15);
    assert!(matches!(
        left.reason,
        Unpredictable::OutsideMeasuredRange { .. }
    ));

    // now the size is in range, and the bias of the others is larger than the hole
    readings.push((0.15, 0.10));
    let pair = score(&readings);
    assert_eq!(
        (pair.readings(), pair.accuracy().unwrap().predicted),
        (5, 3)
    );
    let runs: Vec<_> = pair.unpredicted().iter().map(|u| u.run.as_str()).collect();
    assert_eq!(runs, ["run-3", "run-4"]);
    for left in pair.unpredicted() {
        let Unpredictable::NoSizeLeft { nominal, bias_mm } = left.reason else {
            panic!("{:?}", left.reason)
        };
        near(nominal.into(), 0.15);
        near(bias_mm, -0.165);
    }
    assert!(pair.coverage_of_all() <= 3.0 / 5.0);
}

#[test]
fn whole_prints_are_withheld_even_with_many_readings() {
    let mut runs = with_errors(6.0, &[0.0, 0.0, 0.0, 0.4]);
    runs[3].checks = vec![runs[3].checks[0].clone(); 3];
    let log = log(&runs);
    let summary = summary(&log, HOLE);
    near(summary.bias_mm(), 0.1);
    near(summary.sample_std_dev_mm(), 0.2);
    near(summary.measured_variation_mm(), 0.3);
    let score = validate_calibration(&log, &known(), HOLE).unwrap().unwrap();
    assert_eq!((score.counts().used(), score.readings()), (4, 6));
    let accuracy = score.accuracy().unwrap();
    near(accuracy.mae_mm, 1.6 / 6.0);
    near(accuracy.max_error_mm, 0.4);
    near(accuracy.coverage_of_predicted(), 0.5);
    near(score.coverage_of_all(), 0.5);
}

#[test]
fn opposite_errors_on_one_coupon_still_widen_the_interval() {
    let mut runs = with_errors(5.0, &[0.0, 0.0, 0.1]);
    runs[2].outcome = Outcome::Partial;
    let mut second = runs[2].checks[0].clone();
    second.feature = label("second bore");
    second.actual_mm = Reading::try_from(4.9).unwrap();
    runs[2].checks.push(second);
    let summary = summary(&log(&runs), HOLE);
    near(summary.bias_mm(), 0.0);
    near(summary.sample_std_dev_mm(), 0.0);
    near(summary.measured_variation_mm(), 0.1);
    let forecast = summary.predict(size(5.0)).unwrap();
    near(forecast.low_mm, 4.9);
    near(forecast.high_mm.into(), 5.1);
}

#[test]
fn unseen_holes_capture_bias_and_run_to_run_noise() {
    let noise = [
        0.03, -0.04, 0.01, 0.04, -0.02, 0.0, -0.03, 0.02, -0.01, 0.04, -0.04, 0.0,
    ];
    let readings: Vec<_> = (0..)
        .map(|i| 4.0 + f64::from(i % 6) * 0.5)
        .zip(noise)
        .map(|(nominal, e)| (nominal, nominal - 0.18 + e))
        .collect();
    let log = log(&prints(&readings));
    let summary = summary(&log, HOLE);
    near(summary.bias_mm(), -0.18);
    near(summary.sample_std_dev_mm(), (0.0092_f64 / 11.0).sqrt());
    near(summary.measured_variation_mm(), 0.04);
    let forecast = summary.predict(size(6.2)).unwrap();
    near(forecast.printed_mm.into(), 6.02);
    assert!(forecast.low_mm <= 5.98 && f64::from(forecast.high_mm) >= 6.06);
    let score = validate_calibration(&log, &known(), HOLE).unwrap().unwrap();
    assert_eq!((score.counts().worked, score.readings()), (12, 12));
    let accuracy = score.accuracy().unwrap();
    near(accuracy.nominal_mae_mm, 0.18);
    near(accuracy.mae_mm, 0.28 / 11.0);
    near(accuracy.max_error_mm, 0.04 * 12.0 / 11.0);
    near(score.coverage_of_all(), 1.0);
}

#[test]
fn the_correction_of_a_bias_is_its_opposite() {
    let summary = summary(&log(&with_errors(6.0, &[-0.18; 3])), HOLE);
    let printer = Printer::unmeasured()
        .with_hole_allowance(mm(-summary.bias_mm()))
        .unwrap();
    near(printer.hole(mm(6.0)).in_mm(), 6.18);
    // equal profiles have equal digests, and a record can hold one
    let digest = printer.digest().to_string();
    assert_eq!(digest.len(), 64);
    assert_eq!(label(&digest).as_str(), digest);
    assert_eq!(digest, printer.clone().digest().to_string());
    assert_ne!(digest, Printer::unmeasured().digest().to_string());
    assert_ne!(digest, printer.named("bench").digest().to_string());
    // a change here makes every kept record miss its profile
    assert_eq!(
        Printer::unmeasured().digest().to_string(),
        "7a7eaf52d4c9ee3d6620b86b2a29befb94dcc705b6058720e0cfe83276bab00e"
    );
}
