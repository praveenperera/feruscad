//! Synthetic snap clips. The core ends at X = 0 and the arms point along X.

use feruscad::{
    Basis, CantileverBeam, CantileverSizes, Direction, FailingTravel, FlexCheck, FlexError,
    FlexEvidence, FlexInstall, Length, MIN_FILLET_RATIO, PathChain, PathCheck, PathLeg, Plane,
    Pressure, RootStress, RootTransition, ServiceRelease, Solid, SpringMaterial, StrainBasis,
    Verdict, mm,
};

const PASS: Verdict = Verdict::Holds(Basis::Bounded);
const FAIL: Verdict = Verdict::Fails(Basis::Bounded);

fn block(x: f64, y: f64, length: f64, thickness: f64) -> Solid {
    Solid::block(
        mm(length),
        mm(thickness),
        mm(4.0),
        (mm(x), mm(y), Length::ZERO),
    )
    .unwrap()
}

fn core() -> Solid {
    block(-1.5, 0.0, 3.0, 14.0)
}

fn lip() -> Solid {
    block(15.0, 6.8, 2.0, 2.0)
}

fn sizes() -> CantileverSizes {
    CantileverSizes {
        length: mm(20.0),
        thickness: mm(1.0),
        width: mm(2.0),
        grip: mm(1.2),
        deflection: mm(1.5),
    }
}

fn root(side: f64) -> Plane {
    Plane::facing(
        (Length::ZERO, mm(side * 5.0), Length::ZERO),
        if side > 0.0 {
            Direction::Z
        } else {
            -Direction::Z
        },
    )
    .unwrap()
}

fn arm() -> CantileverBeam {
    CantileverBeam::new(root(1.0), sizes(), -Direction::Y).unwrap()
}

fn screening() -> FlexEvidence {
    FlexEvidence::AnalyticScreening {
        material: SpringMaterial {
            allowed_strain: 0.02,
            modulus: Pressure::mpa(2000.0),
        },
    }
}

fn coupon(limit: f64, travel: f64) -> FlexEvidence {
    FlexEvidence::CouponCalibrated {
        material: "coupon polymer".into(),
        print_orientation: "layers along beam".into(),
        max_safe_strain: limit,
        tested_cycles: 250,
        required_cycles: 1,
        coupon_length: sizes().length,
        coupon_thickness: sizes().thickness,
        max_tested_deflection: mm(travel),
    }
}

fn clip(core: Solid, beams: Vec<CantileverBeam>, evidence: FlexEvidence) -> FlexInstall {
    FlexInstall::new(core, beams, Direction::X, mm(36.0), evidence).unwrap()
}

#[test]
fn paired_clip_clears_both_lips_only_when_pinched() {
    let right = arm().with_release_access(mm(0.6)).unwrap();
    let left = CantileverBeam::new(root(-1.0), sizes(), Direction::Y)
        .unwrap()
        .with_release_access(mm(0.6))
        .unwrap();
    let (a, b) = (lip(), block(15.0, -6.8, 2.0, 2.0));
    let obstacles = [("right lip", &a), ("left lip", &b)];
    let path = PathChain::new(vec![PathLeg::Slide {
        direction: Direction::X,
        distance: mm(36.0),
    }])
    .unwrap();
    let rest = right.rest().moved(-Direction::X * mm(36.0)).unwrap();
    assert!(matches!(
        path.verify(&rest, &obstacles, Length::ZERO).unwrap(),
        PathCheck::Collides { .. }
    ));

    let calibrated = clip(core(), vec![right.clone(), left.clone()], coupon(0.01, 1.5))
        .with_removal()
        .check(&obstacles)
        .unwrap();
    assert_eq!(calibrated.service_release, ServiceRelease::Checked(PASS));
    assert_eq!(calibrated.verdict(), PASS);

    let report = clip(core(), vec![right, left], screening())
        .with_removal()
        .check(&obstacles)
        .unwrap();
    assert_eq!(report.rigid_core, FlexCheck::Clear);
    assert_eq!(report.beams.len(), 2);
    for beam in &report.beams {
        assert_eq!(beam.beam_entry, FlexCheck::Clear);
        assert_eq!(beam.spring_room, FlexCheck::Clear);
        assert_eq!(beam.seated_return, FlexCheck::Clear);
        assert!((beam.strain.peak - 0.005625).abs() < 1e-12);
        assert_eq!(beam.strain.basis, StrainBasis::AnalyticScreening);
        let note = beam.strain.note;
        assert!(note.contains("unverified without a physical coupon"));
        assert!(beam.strain.screening_passed());
        assert_eq!(beam.strain.verdict, Verdict::NotClear);
    }
    assert_eq!(
        report.service_release,
        ServiceRelease::Checked(Verdict::NotClear)
    );
    assert_eq!(report.verdict(), Verdict::NotClear);
}

#[test]
fn coupon_range_is_inclusive_and_safe_strain_caps_the_pass() {
    let run = |limit, travel| {
        clip(core(), vec![arm()], coupon(limit, travel))
            .check(&[("lip", &lip())])
            .unwrap()
    };
    let measured = run(0.01, 1.5);
    assert_eq!(measured.verdict(), PASS);
    assert_eq!(measured.evidence, coupon(0.01, 1.5));
    assert_eq!(
        measured.beams[0].strain.basis,
        StrainBasis::CouponCalibrated
    );
    let outside = run(0.01, 1.49);
    assert_eq!(outside.verdict(), Verdict::NotClear);
    assert_eq!(
        outside.beams[0].strain.basis,
        StrainBasis::OutsideMeasuredRange
    );
    assert_eq!(run(0.005, 1.49).verdict(), FAIL);
    assert_eq!(run(0.005, 1.5).verdict(), FAIL);
}

#[test]
fn strain_above_coupon_measurement_but_below_safe_limit_is_inconclusive() {
    let mut evidence = coupon(0.005, 2.4);
    if let FlexEvidence::CouponCalibrated { coupon_length, .. } = &mut evidence {
        *coupon_length = mm(30.0);
    }
    let sizes = CantileverSizes {
        deflection: mm(1.2),
        ..sizes()
    };
    let beam = CantileverBeam::new(root(1.0), sizes, -Direction::Y).unwrap();
    let report = clip(core(), vec![beam], evidence)
        .check(&[("remote", &block(30.0, 20.0, 1.0, 1.0))])
        .unwrap();
    let strain = &report.beams[0].strain;
    assert!((strain.allowable - 0.004).abs() < 1e-12);
    assert!((strain.peak - 0.0045).abs() < 1e-12);
    assert_eq!(strain.basis, StrainBasis::OutsideMeasuredRange);
    assert_eq!(strain.verdict, Verdict::NotClear);
}

#[test]
fn rigid_alignment_peg_cannot_disappear_during_entry_or_removal() {
    let peg = block(3.5, 0.0, 9.0, 1.0)
        .moved(Direction::Z * mm(2.0))
        .unwrap();
    let body = core().join(&peg).unwrap();
    // The stop sits above the main body. Only the peg reaches it.
    let center = (mm(-7.0), mm(0.0), mm(3.0));
    let stop = Solid::block(mm(1.0), mm(1.0), mm(0.5), center).unwrap();
    let lip = lip();
    let obstacles = [("lip", &lip), ("stop", &stop)];
    let plain = clip(core(), vec![arm()], coupon(0.01, 1.5));
    assert_eq!(plain.check(&obstacles).unwrap().verdict(), PASS);
    let beam = arm().with_release_access(mm(0.6)).unwrap();
    let report = clip(body, vec![beam], screening())
        .with_removal()
        .check(&obstacles)
        .unwrap();
    assert_eq!(report.beams[0].beam_entry, FlexCheck::Clear);
    assert!(matches!(
        &report.rigid_core,
        FlexCheck::CoreCollision { obstacle, travel }
            if obstacle == "stop" && (travel.in_mm() - 20.5).abs() < 0.001
    ));
    assert_eq!(report.verdict(), FAIL);
    assert_eq!(report.service_release, ServiceRelease::Checked(FAIL));
}

#[test]
fn short_stroke_cannot_skip_a_thin_obstacle_or_hide_a_failure_behind_unknown_strain() {
    let stop = block(-8.0, 0.0, 0.1, 2.0);
    let evidence = coupon(0.02, 1.0);
    let report = FlexInstall::new(core(), vec![arm()], Direction::X, mm(1.0), evidence)
        .unwrap()
        .check(&[("stop", &stop), ("lip", &lip())])
        .unwrap();
    assert!(report.stroke > mm(30.0));
    assert_eq!(report.beams[0].strain.verdict, Verdict::NotClear);
    assert_eq!(report.rigid_core.verdict(), FAIL);
    assert_eq!(report.verdict(), FAIL);
}

#[test]
fn inward_rib_blocks_spring_room_with_clear_entry() {
    let rib = block(9.5, 3.5, 21.0, 0.8);
    let body = core().join(&rib).unwrap();
    let report = clip(body, vec![arm()], screening())
        .check(&[("lip", &lip())])
        .unwrap();
    assert_eq!(report.rigid_core, FlexCheck::Clear);
    assert_eq!(report.beams[0].beam_entry, FlexCheck::Clear);
    assert_eq!(
        report.beams[0].spring_room,
        FlexCheck::SpringRoomBlocked("rigid core".into())
    );
    assert_eq!(report.verdict(), FAIL);
}

#[test]
fn a_stationary_backing_wall_can_also_bottom_out_the_arm() {
    // Enter across the width so the nose never passes the backing.
    // At x = 19 the pinched arm ends below y = 4.2 and rest starts at 4.5.
    let backing = block(19.0, 4.35, 0.3, 0.15);
    let report = FlexInstall::new(core(), vec![arm()], Direction::Z, mm(10.0), screening())
        .unwrap()
        .check(&[("lip", &lip()), ("backing", &backing)])
        .unwrap();
    assert_eq!(report.rigid_core, FlexCheck::Clear);
    assert_eq!(report.beams[0].beam_entry, FlexCheck::Clear);
    assert_eq!(
        report.beams[0].spring_room,
        FlexCheck::SpringRoomBlocked("backing".into())
    );
    assert_eq!(report.verdict(), FAIL);
}

#[test]
fn paired_arms_cannot_reserve_the_same_spring_room() {
    // Opposing arms start 3 mm apart. Each moves 1.5 mm to the center.
    let right = CantileverBeam::new(root(0.3), sizes(), -Direction::Y).unwrap();
    let left = CantileverBeam::new(root(-0.3), sizes(), Direction::Y).unwrap();
    let report = clip(core(), vec![right, left], screening())
        .check(&[("lip", &lip())])
        .unwrap();
    for beam in &report.beams {
        assert_eq!(beam.beam_entry, FlexCheck::Clear);
        assert_eq!(beam.spring_room.verdict(), FAIL);
    }
    assert_eq!(report.verdict(), FAIL);
}

#[test]
fn return_wall_traps_the_hook_past_the_lip() {
    let wall = block(20.6, 6.2, 0.6, 0.5);
    let report = clip(core(), vec![arm()], screening())
        .check(&[("lip", &lip()), ("wall", &wall)])
        .unwrap();
    assert_eq!(report.beams[0].beam_entry, FlexCheck::Clear);
    assert_eq!(
        report.beams[0].seated_return,
        FlexCheck::TrappedReturn("wall".into())
    );
    assert_eq!(report.verdict(), FAIL);
}

#[test]
fn return_sweep_detects_a_rib_between_two_clear_endpoints() {
    let sizes = CantileverSizes {
        deflection: mm(3.0),
        thickness: mm(0.6),
        ..sizes()
    };
    let beam = CantileverBeam::new(root(1.0), sizes, -Direction::Y).unwrap();
    let rib = block(19.0, 4.0, 0.3, 0.3);
    for end in [beam.pinched(), beam.rest()] {
        assert!(end.kernel().gap_to(rib.kernel()).unwrap().is_some());
    }
    let report = clip(core(), vec![beam], screening())
        .check(&[("rib", &rib)])
        .unwrap();
    assert_eq!(report.beams[0].beam_entry, FlexCheck::Clear);
    assert_eq!(report.beams[0].seated_return.verdict(), FAIL);
    assert_eq!(report.verdict(), FAIL);
}

#[test]
fn reversed_pinch_drives_the_hook_into_the_lip() {
    let wrong = CantileverBeam::new(root(1.0), sizes(), Direction::Y).unwrap();
    let report = clip(core(), vec![wrong], screening())
        .check(&[("lip", &lip())])
        .unwrap();
    assert!(matches!(
        &report.beams[0].beam_entry,
        FlexCheck::BeamCollision { obstacle, .. } if obstacle == "lip"
    ));
    assert_eq!(report.verdict(), FAIL);
}

#[test]
fn stubby_arm_fails_even_when_there_is_room() {
    let sizes = CantileverSizes {
        length: mm(8.0),
        thickness: mm(2.0),
        ..sizes()
    };
    let beam = CantileverBeam::new(root(1.0), sizes, -Direction::Y).unwrap();
    let report = clip(core(), vec![beam], screening())
        .check(&[("lip", &block(6.0, 7.3, 1.0, 2.0))])
        .unwrap();
    assert_eq!(report.beams[0].beam_entry, FlexCheck::Clear);
    assert_eq!(report.beams[0].seated_return, FlexCheck::Clear);
    assert_eq!(report.beams[0].strain.verdict, FAIL);
    assert_eq!(report.verdict(), FAIL);
}

#[test]
fn missing_release_path_never_verifies_removal() {
    let install = clip(core(), vec![arm()], coupon(0.01, 1.5));
    let entry = install.check(&[("lip", &lip())]).unwrap();
    assert_eq!(entry.verdict(), PASS);
    assert!(matches!(
        entry.service_release,
        ServiceRelease::Unchecked { .. }
    ));
    let report = install.with_removal().check(&[("lip", &lip())]).unwrap();
    assert_eq!(report.installation_verdict(), PASS);
    assert!(matches!(
        report.service_release,
        ServiceRelease::Unchecked { .. }
    ));
    assert_eq!(report.verdict(), Verdict::NotClear);
}

#[test]
fn pusher_must_reach_the_hook_from_outside() {
    let beam = arm().with_release_access(mm(0.6)).unwrap();
    let cover = block(20.6, 10.0, 3.0, 0.5);
    let report = clip(core(), vec![beam], coupon(0.01, 1.5))
        .with_removal()
        .check(&[("lip", &lip()), ("cover", &cover)])
        .unwrap();
    assert_eq!(report.installation_verdict(), PASS);
    assert_eq!(report.service_release, ServiceRelease::Checked(FAIL));
    assert_eq!(report.verdict(), FAIL);
}

#[test]
fn invalid_geometry_evidence_and_empty_scenes_are_rejected() {
    for length in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let bad = CantileverSizes {
            length: mm(length),
            ..sizes()
        };
        assert!(matches!(
            CantileverBeam::new(root(1.0), bad, -Direction::Y),
            Err(FlexError::InvalidLength)
        ));
    }
    let impossible = CantileverSizes {
        length: mm(1.0),
        ..sizes()
    };
    assert!(matches!(
        CantileverBeam::new(root(1.0), impossible, -Direction::Y),
        Err(FlexError::ImpossibleStrain)
    ));
    assert!(matches!(
        CantileverBeam::new(root(1.0), sizes(), Direction::X),
        Err(FlexError::FlexDirection)
    ));
    assert!(matches!(
        arm().with_release_access(mm(2.0)),
        Err(FlexError::ProbeSize)
    ));
    let make =
        |core, beams, evidence| FlexInstall::new(core, beams, Direction::X, mm(36.0), evidence);
    assert!(matches!(
        make(core(), vec![], screening()),
        Err(FlexError::NoBeams)
    ));
    assert!(matches!(
        make(core(), vec![arm()], coupon(0.0, 1.5)),
        Err(FlexError::InvalidEvidence)
    ));
    assert!(matches!(
        make(block(-5.0, 0.0, 1.0, 1.0), vec![arm()], screening()),
        Err(FlexError::Unanchored(0))
    ));
    let install = clip(core(), vec![arm()], screening());
    assert!(matches!(install.check(&[]), Err(FlexError::NoObstacles)));
    assert!(matches!(
        install.check(&[("lip", &lip()), ("lip", &lip())]),
        Err(FlexError::ObstacleName)
    ));
}

#[test]
fn tip_shortening_brings_the_nose_into_a_narrow_rib() {
    let sizes = CantileverSizes {
        deflection: mm(4.0),
        ..sizes()
    };
    let beam = CantileverBeam::new(root(1.0), sizes, -Direction::Y).unwrap();
    // Rotation alone starts the nose at x = 19.85. Shortening brings it
    // back to x = 19.33, below the cubic arm's lower edge at the rib.
    let rib = block(19.4, 0.59, 0.04, 0.06);
    let report = clip(core(), vec![beam], screening())
        .check(&[("rib", &rib)])
        .unwrap();
    assert_eq!(
        report.beams[0].spring_room,
        FlexCheck::SpringRoomBlocked("rib".into())
    );
}

#[test]
fn rotating_nose_reaches_inside_the_translated_tip() {
    // Translation alone bottoms out at y = 3.0. The 2.4 mm nose
    // rotates by 0.1125 rad, reaching below 2.8 near its far end.
    let rib = block(10.6, 2.8, 23.2, 0.2);
    let report = clip(core().join(&rib).unwrap(), vec![arm()], coupon(0.01, 1.5))
        .check(&[("lip", &lip())])
        .unwrap();
    assert_eq!(report.beams[0].beam_entry, FlexCheck::Clear);
    assert_eq!(
        report.beams[0].spring_room,
        FlexCheck::SpringRoomBlocked("rigid core".into())
    );
    assert_eq!(report.verdict(), FAIL);
}

#[test]
fn low_strain_cannot_validate_a_stubby_or_overdeflected_arm() {
    for (length, thickness, travel, reason) in [
        (20.0, 0.3, 15.0, StrainBasis::OutsideSmallDeflectionLimit),
        (5.0, 2.0, 0.1, StrainBasis::BeamTooStubby),
    ] {
        let sizes = CantileverSizes {
            length: mm(length),
            thickness: mm(thickness),
            deflection: mm(travel),
            ..sizes()
        };
        let beam = CantileverBeam::new(root(1.0), sizes, -Direction::Y).unwrap();
        let report = clip(core(), vec![beam], screening())
            .check(&[("remote", &block(30.0, 20.0, 1.0, 1.0))])
            .unwrap();
        let strain = &report.beams[0].strain;
        assert!(strain.peak < strain.allowable);
        assert_eq!(strain.basis, reason);
        assert!(!strain.screening_passed());
        assert_eq!(report.verdict(), Verdict::NotClear);
    }
}

#[test]
fn coupon_must_cover_strain_cycles_and_model_limits() {
    let run = |length, thickness, required| {
        let mut evidence = coupon(0.03, 3.0);
        if let FlexEvidence::CouponCalibrated {
            coupon_length,
            coupon_thickness,
            required_cycles,
            ..
        } = &mut evidence
        {
            *coupon_length = mm(length);
            *coupon_thickness = mm(thickness);
            *required_cycles = required;
        }
        let candidate = CantileverSizes {
            length: mm(15.0),
            deflection: mm(3.0),
            ..sizes()
        };
        let beam = CantileverBeam::new(root(1.0), candidate, -Direction::Y).unwrap();
        clip(core(), vec![beam], evidence)
            .check(&[("remote", &block(30.0, 20.0, 1.0, 1.0))])
            .unwrap()
    };
    let long = run(40.0, 1.0, 250);
    assert!((long.beams[0].strain.peak - 0.02).abs() < 1e-12);
    assert!((long.beams[0].strain.allowable - 0.0028125).abs() < 1e-12);
    assert_eq!(run(15.0, 1.0, 250).verdict(), PASS);
    for report in [
        long,
        run(15.0, 1.0, 251),
        run(14.0, 1.0, 250),
        run(15.0, 6.0, 250),
    ] {
        assert_eq!(
            report.beams[0].strain.basis,
            StrainBasis::OutsideMeasuredRange
        );
        assert_eq!(report.verdict(), Verdict::NotClear);
    }
}

#[test]
fn a_blocked_probe_decides_release_in_either_beam_order() {
    let blocked = arm().with_release_access(mm(0.6)).unwrap();
    let unprobed = CantileverBeam::new(root(-1.0), sizes(), Direction::Y).unwrap();
    let cover = block(20.6, 10.0, 3.0, 0.5);
    for beams in [
        vec![blocked.clone(), unprobed.clone()],
        vec![unprobed, blocked],
    ] {
        let report = clip(core(), beams, coupon(0.01, 1.5))
            .with_removal()
            .check(&[("lip", &lip()), ("cover", &cover)])
            .unwrap();
        assert_eq!(report.installation_verdict(), PASS);
        assert_eq!(report.service_release, ServiceRelease::Checked(FAIL));
        assert_eq!(report.verdict(), FAIL);
    }
}

#[test]
fn root_fillet_computes_monotonic_kt_and_sharp_root_flags_warning() {
    let sharp = arm();
    assert_eq!(sharp.root_transition(), RootTransition::Sharp);
    let sharp_report = clip(core(), vec![sharp], screening())
        .check(&[("lip", &lip())])
        .unwrap();
    let sharp_strain = &sharp_report.beams[0].strain;
    assert_eq!(sharp_strain.root_stress, RootStress::SharpCorner);
    assert_eq!(sharp_strain.concentrated_peak, None);
    assert!(sharp_strain.has_root_warning());
    assert!(sharp_strain.note.contains("sharp 90-degree root"));
    assert_eq!(sharp_strain.verdict, Verdict::NotClear);

    // Check monotonic decrease of K_t across r/t >= 0.05
    let radii = [0.05, 0.1, 0.2, 0.5, 1.0, 2.0];
    let mut factors = Vec::new();
    for r in radii {
        let beam = arm().with_root_fillet(mm(r)).unwrap();
        assert_eq!(beam.root_transition(), RootTransition::Filleted(mm(r)));
        let report = clip(core(), vec![beam], screening())
            .check(&[("lip", &lip())])
            .unwrap();
        let strain = &report.beams[0].strain;
        let RootStress::Filleted { ratio, factor } = strain.root_stress else {
            panic!("expected Filleted for r={r}, got {:?}", strain.root_stress);
        };
        assert!((ratio - r).abs() < 1e-12);
        assert!(factor > 1.0);
        assert!(!strain.has_root_warning());
        let conc = strain.concentrated_peak.expect("concentrated peak");
        assert!((conc - strain.peak * factor).abs() < 1e-12);
        factors.push(factor);
    }
    for pair in factors.windows(2) {
        assert!(
            pair[0] > pair[1],
            "K_t must decrease monotonically: {factors:?}"
        );
    }
    assert!(
        (factors[0] - 2.30).abs() < 0.05,
        "r/t=0.05 K_t={}",
        factors[0]
    );
    assert!(
        (1.10..=1.25).contains(&factors[4]),
        "r/t=1.0 K_t={}",
        factors[4]
    );
}

#[test]
fn root_concentration_can_fail_an_arm_that_nominally_passes() {
    // L = 20, t = 1, y = 1.5 -> nominal peak = 0.005625.
    // With r = 0.1 -> r/t = 0.10 -> K_t ~= 1.823 -> concentrated ~= 0.01025 > 0.008.
    let tight_limit = FlexEvidence::AnalyticScreening {
        material: SpringMaterial {
            allowed_strain: 0.008,
            modulus: Pressure::mpa(2000.0),
        },
    };
    let filleted = arm().with_root_fillet(mm(0.1)).unwrap();
    let report = clip(core(), vec![filleted], tight_limit.clone())
        .check(&[("lip", &lip())])
        .unwrap();
    let strain = &report.beams[0].strain;
    assert!(strain.peak < 0.008);
    assert!(strain.concentrated_peak.unwrap() > 0.008);
    assert_eq!(strain.failing_travel, Some(FailingTravel::Nominal));
    assert!(!strain.screening_passed());
    assert_eq!(strain.verdict, FAIL);
    assert_eq!(report.verdict(), FAIL);

    // Increasing fillet to r = 0.5 (r/t = 0.50, K_t ~= 1.284 -> concentrated ~= 0.00722 <= 0.008) passes screening
    let larger_fillet = arm().with_root_fillet(mm(0.5)).unwrap();
    let ok_report = clip(core(), vec![larger_fillet], tight_limit)
        .check(&[("lip", &lip())])
        .unwrap();
    let ok_strain = &ok_report.beams[0].strain;
    assert!(ok_strain.concentrated_peak.unwrap() < 0.008);
    assert_eq!(ok_strain.failing_travel, None);
    assert!(ok_strain.screening_passed());
    assert_eq!(ok_strain.verdict, Verdict::NotClear);
}

#[test]
fn small_fillet_below_domain_flags_warning_and_extrapolates_kt() {
    let tiny = arm().with_root_fillet(mm(0.02)).unwrap();
    let report = clip(core(), vec![tiny], screening())
        .check(&[("lip", &lip())])
        .unwrap();
    let strain = &report.beams[0].strain;
    let RootStress::SmallFillet { ratio, factor } = strain.root_stress else {
        panic!("expected SmallFillet, got {:?}", strain.root_stress);
    };
    assert!(ratio < MIN_FILLET_RATIO);
    assert!(factor > 2.5);
    assert!(strain.has_root_warning());
    assert!(strain.note.contains("r/t < 0.05"));
    assert!(strain.concentrated_peak.unwrap() > strain.peak * 2.5);
}

#[test]
fn dual_envelope_passes_nominal_but_fails_excessive_max_travel() {
    // L = 20, t = 1, y_nom = 1.5, r = 0.5 (K_t ~= 1.284):
    // nominal conc ~= 0.00722 <= 0.010, max_travel = 3.0 -> conc ~= 0.01445 > 0.010 -> FAIL.
    let limit = FlexEvidence::AnalyticScreening {
        material: SpringMaterial {
            allowed_strain: 0.010,
            modulus: Pressure::mpa(2000.0),
        },
    };
    let beam = arm()
        .with_root_fillet(mm(0.5))
        .unwrap()
        .with_max_travel(mm(3.0))
        .unwrap();
    assert_eq!(beam.max_travel(), Some(mm(3.0)));
    let report = clip(core(), vec![beam], limit.clone())
        .check(&[("lip", &lip())])
        .unwrap();
    let strain = &report.beams[0].strain;
    assert!(strain.concentrated_peak.unwrap() < 0.010);
    let max_t = strain.max_travel.expect("max_travel strain");
    assert_eq!(max_t.deflection, mm(3.0));
    assert!(max_t.within_small_deflection);
    assert!(max_t.concentrated_peak.unwrap() > 0.010);
    assert_eq!(strain.failing_travel, Some(FailingTravel::MaxTravel));
    assert!(strain.note.contains("Maximum over-travel"));
    assert!(!strain.screening_passed());
    assert_eq!(strain.verdict, FAIL);
    assert_eq!(report.verdict(), FAIL);

    // Adding a travel stop at 2.0 mm (conc ~= 0.00963 <= 0.010) passes screening
    let stopped = arm()
        .with_root_fillet(mm(0.5))
        .unwrap()
        .with_max_travel(mm(2.0))
        .unwrap();
    let ok = clip(core(), vec![stopped], limit)
        .check(&[("lip", &lip())])
        .unwrap();
    assert_eq!(ok.beams[0].strain.failing_travel, None);
    assert!(!ok.beams[0].strain.is_unstopped());
    assert!(ok.beams[0].strain.screening_passed());
    assert_eq!(ok.beams[0].strain.verdict, Verdict::NotClear);
}

#[test]
fn root_fillet_and_max_travel_reject_invalid_inputs() {
    for bad_r in [0.0, -0.5, f64::NAN, f64::INFINITY] {
        assert!(matches!(
            arm().with_root_fillet(mm(bad_r)),
            Err(FlexError::InvalidLength)
        ));
    }
    assert!(matches!(
        arm().with_root_fillet(mm(20.0)),
        Err(FlexError::InvalidFillet)
    ));
    assert!(matches!(
        arm().with_root_fillet(mm(25.0)),
        Err(FlexError::InvalidFillet)
    ));

    for bad_t in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(matches!(
            arm().with_max_travel(mm(bad_t)),
            Err(FlexError::InvalidLength)
        ));
    }
    // Less than nominal deflection (1.5 mm)
    assert!(matches!(
        arm().with_max_travel(mm(1.0)),
        Err(FlexError::InvalidMaxTravel)
    ));
    // Reaches unit strain (1.5 * 1 * 300 / 400 = 1.125 >= 1.0)
    assert!(matches!(
        arm().with_max_travel(mm(300.0)),
        Err(FlexError::ImpossibleStrain)
    ));
}
