//! Gauges that are drawn for a fit, with their marks and their sheet

use feruscad::feedback::{
    CheckKind, Coupon, CouponManifest, CouponSpec, FitGeometry, ObservedFit, Orientation, Reading,
};
use feruscad::{
    BlockedArea, DesignedFit, DesignedGap, Exceptions, FaultCode, GapBasis, Printer, Result, Solid,
    mm,
};
use serde_json::{Value, json};

const UP: Orientation = Orientation::Upright;
const SIDE: Orientation = Orientation::Sideways;
const STEPS: [f64; 5] = [-0.06, -0.03, 0.0, 0.03, 0.05];

fn coupon(geometry: FitGeometry, sizes: &[f64], steps: &[f64], basis: GapBasis) -> Result<Coupon> {
    let gap = |own: &f64| DesignedGap::new(*own, basis);
    CouponSpec::Fit {
        geometry,
        nominals: sizes.iter().copied().map(mm).collect(),
        steps: steps.iter().map(gap).collect::<Result<_>>()?,
        depth: mm(5.0),
    }
    .build()
}

#[test]
fn every_kind_and_orientation_passes_all_checks() {
    let clips = BlockedArea::new([mm(0.0), mm(18.0)], [mm(0.0), mm(28.0)]).unwrap();
    let printer = Printer::unmeasured().with_blocked_areas([clips]).unwrap();
    for (geometry, sizes) in [
        (FitGeometry::PinInHole(UP), &[4.0, 10.0][..]),
        (FitGeometry::TabInSlot(UP), &[4.0, 10.0]),
        (FitGeometry::HoleGauge(UP), &[2.5, 6.0]),
        (FitGeometry::PinInHole(SIDE), &[4.0]),
        (FitGeometry::TabInSlot(SIDE), &[4.0, 10.0]),
        (FitGeometry::HoleGauge(SIDE), &[6.0]),
    ] {
        let made = coupon(geometry, sizes, &STEPS, GapBasis::PerSide).unwrap();
        let mates = match geometry {
            FitGeometry::HoleGauge(_) => 0,
            _ => sizes.len(),
        };
        assert_eq!(made.parts.len(), 1 + mates);
        let openings = sizes.len() * STEPS.len();
        assert_eq!(made.manifest.targets.len(), openings + mates);
        let verified = made
            .design(&printer)
            .unwrap()
            .verify(&Exceptions::none())
            .unwrap_or_else(|e| panic!("{geometry:?} {sizes:?}: {e}"));

        // a gauge with sideways openings stands on its edge
        let high = verified.pieces()[0].size.z.in_mm();
        if geometry.orientation() == SIDE {
            assert!(high > 12.0, "{geometry:?} is {high} mm high");
        } else {
            assert!((high - 5.0).abs() < 1e-6, "{geometry:?} is {high} mm high");
        }
    }
}

#[test]
fn the_sheet_has_both_numbers_of_every_gap() {
    let pins = FitGeometry::PinInHole(UP);
    let made = coupon(pins, &[10.0, 4.0], &STEPS, GapBasis::PerSide).unwrap();
    let sheet = serde_json::to_value(&made.manifest).unwrap();
    let targets = sheet["targets"].as_array().unwrap();
    let marks: Vec<_> = targets
        .iter()
        .map(|own| own["mark"].as_str().unwrap())
        .collect();
    let steps = ["-06", "-03", "0", "03", "05"];
    assert_eq!(marks, [&steps[..], &steps, &["4", "10"]].concat());
    assert_eq!(
        targets[0],
        json!({"feature": "4@-06", "mark": "-06", "kind": {"PinInHole": "Upright"},
            "orientation": "Upright", "nominal_mm": 4.0,
            "designed_gap": {"per_side_mm": -0.06, "total_mm": -0.12, "basis": "per_side",
                "designed": "interference"},
            "target_mm": 3.88, "depth_mm": 5.0})
    );
    let designed = |i: usize| &targets[i]["designed_gap"]["designed"];
    assert_eq!(designed(2), "line_to_line");
    assert_eq!(designed(3), "clearance");
    assert_eq!(targets[7]["target_mm"], 10.0);
    assert_eq!(targets[10]["kind"], json!({"OuterWidth": "Upright"}));
    assert_eq!(targets[10].get("designed_gap"), None);

    // the same steps change an opening by half as much when they count both sides
    let total = coupon(pins, &[4.0], &STEPS, GapBasis::Total).unwrap();
    let first = &total.manifest.targets[0];
    assert_eq!(first.mark.as_deref(), Some("-06"));
    assert_eq!(f64::from(first.target_mm), 3.94);
    let gap = first.designed_gap.unwrap();
    assert_eq!((gap.per_side_mm(), gap.total_mm()), (-0.03, -0.06));
}

#[test]
fn a_sheet_that_somebody_changed_does_not_read_back() {
    let made = coupon(
        FitGeometry::TabInSlot(SIDE),
        &[4.0],
        &STEPS,
        GapBasis::Total,
    )
    .unwrap();
    let sheet = serde_json::to_value(&made.manifest).unwrap();
    let read = |own: &Value| serde_json::from_value::<CouponManifest>(own.clone());
    assert_eq!(read(&sheet).unwrap(), made.manifest);
    for (place, value) in [
        ("/targets/0/designed_gap/per_side_mm", json!(-0.06)),
        ("/targets/0/designed_gap/per_side_mm", json!(-0.0300005)),
        ("/targets/0/designed_gap/designed", json!("clearance")),
        ("/targets/0/designed_gap/basis", json!("both")),
        ("/targets/0/orientation", json!("Upright")),
        ("/targets/0/target_mm", json!(4.0)),
        ("/targets/0/nominal_mm", json!(-4.0)),
    ] {
        let mut changed = sheet.clone();
        *changed.pointer_mut(place).unwrap() = value;
        assert!(read(&changed).is_err(), "{place}");
    }
}

#[test]
fn only_an_opening_takes_a_trial() {
    let made = coupon(
        FitGeometry::TabInSlot(SIDE),
        &[4.0],
        &STEPS,
        GapBasis::Total,
    )
    .unwrap();
    let targets = &made.manifest.targets;
    let actual = Reading::try_from(3.91).unwrap();
    let trial = targets[1].tried(ObservedFit::Snug, Some(actual)).unwrap();
    assert_eq!(trial.kind, FitGeometry::TabInSlot(SIDE));
    assert_eq!(trial.designed_gap.designed(), DesignedFit::Interference);
    assert_eq!(f64::from(trial.engagement_mm.unwrap()), 5.0);

    let tab = targets.last().unwrap();
    assert_eq!(tab.kind, CheckKind::OuterWidth(UP));
    let fault = tab.tried(ObservedFit::Snug, None).unwrap_err();
    assert_eq!(fault.code, FaultCode::BadOptions);
}

/// The area of all strokes on the top face of a gauge with one row, between two places along it
fn engraved(steps: &[f64], basis: GapBasis, between: Option<[f64; 2]>) -> f64 {
    let made = coupon(FitGeometry::HoleGauge(UP), &[4.0], steps, basis).unwrap();
    let solid = made.parts[0].placed_solid().unwrap();
    let [from, to] = between.unwrap_or([-1.0, 200.0]);
    let material = |from_floor: f64| {
        let middle = (mm((from + to) / 2.0), mm(0.0), mm(from_floor));
        let layer = Solid::block(mm(to - from), mm(200.0), mm(0.2), middle).unwrap();
        solid.common(&layer).unwrap().volume().in_mm3() / 0.2
    };
    // marks are 0.6 mm deep in a plate of 5 mm, and the bevel is above both layers
    material(4.1) - material(4.55)
}

#[test]
fn every_size_step_and_basis_is_engraved() {
    // each stroke of a digit is 1.2 x 0.6 mm, the bar under a letter is twice as long
    const STROKE: f64 = 0.72;
    let is_near = |own: f64, strokes: f64| {
        assert!((own - strokes * STROKE).abs() < 1e-6, "{own} for {strokes}");
    };
    let (four, per_side) = (4.0, 5.0 + 2.0);
    is_near(
        engraved(&[0.0], GapBasis::PerSide, None),
        four + per_side + 6.0,
    );
    is_near(
        engraved(&[0.08], GapBasis::PerSide, None),
        four + per_side + 13.0,
    );
    is_near(
        engraved(&[-0.08], GapBasis::PerSide, None),
        four + per_side + 14.0,
    );
    // 2.4 and 3.9 mm of a T, and its bar
    let total = 2.0 + 3.25 + 2.0;
    is_near(engraved(&[0.0], GapBasis::Total, None), four + total + 6.0);

    // the columns start after the size and are as wide as their widest mark
    let steps = [-0.11, 0.0, 0.08];
    let first = 3.4 + 3.0;
    let wide = 3.0 * 3.4 + 1.5;
    for (i, strokes) in [1.0 + 2.0 + 2.0, 6.0, 13.0].into_iter().enumerate() {
        let from = first + wide * i as f64;
        let own = engraved(&steps, GapBasis::PerSide, Some([from, from + wide]));
        is_near(own, strokes);
    }
}

#[test]
fn steps_that_no_mark_can_tell_are_refused() {
    let pins = FitGeometry::PinInHole(UP);
    let fails = |sizes: &[f64], steps: &[f64]| {
        coupon(pins, sizes, steps, GapBasis::PerSide)
            .unwrap_err()
            .code
    };
    assert_eq!(fails(&[4.0], &[]), FaultCode::BadCount);
    assert_eq!(fails(&[], &[0.0]), FaultCode::BadCount);
    assert_eq!(fails(&[4.0], &[0.0, 0.0]), FaultCode::BadOptions);
    assert_eq!(fails(&[4.0, 4.0], &[0.0]), FaultCode::BadOptions);
    assert_eq!(fails(&[4.0], &[0.015]), FaultCode::BadOptions);
    assert_eq!(fails(&[4.0], &[-2.0]), FaultCode::OutOfRange);
    assert_eq!(fails(&[4.0], &[f64::NAN]), FaultCode::OutOfRange);

    let mixed = CouponSpec::Fit {
        geometry: pins,
        nominals: vec![mm(4.0)],
        steps: vec![
            DesignedGap::new(0.0, GapBasis::PerSide).unwrap(),
            DesignedGap::new(0.1, GapBasis::Total).unwrap(),
        ],
        depth: mm(5.0),
    };
    assert_eq!(mixed.build().unwrap_err().code, FaultCode::BadOptions);
}
