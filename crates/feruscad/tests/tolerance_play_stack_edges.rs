//! Clearance at manufacturing limits and under load.

use feruscad::{
    Assembly, Basis, BearingPlay, Contributor, Design, Direction, Exceptions, FaultCode,
    GeometricStack, Length, LoadDisplacement, ManufacturingTolerance, Motion, Part, PartTolerance,
    PlayEnvelope, PlayEvidence, Point3, PrintEffect, Printer, Pushed, Requirement, RigidGroup,
    Solid, StackLimits, Subject, ToleranceChain, ToleranceStack, ToleranceValue, Verdict, degrees,
    mm,
};

fn at(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(mm(x), mm(y), mm(z))
}

fn block(size: [f64; 3], center: Point3) -> Solid {
    let [x, y, z] = size.map(mm);
    Solid::block(x, y, z, center).unwrap()
}

fn cylinder(radius: f64, height: f64, bottom: f64) -> Solid {
    Solid::cylinder(mm(radius), mm(height), at(0.0, 0.0, bottom)).unwrap()
}

fn assembly(parts: &[Part]) -> Assembly {
    parts
        .iter()
        .fold(Assembly::group("fixture").unwrap(), |all, part| {
            all.with(Assembly::of(part).unwrap()).unwrap()
        })
}

fn minimum(gap: f64) -> StackLimits {
    StackLimits::at_least(mm(gap)).unwrap()
}

#[track_caller]
fn near(actual: Length, expected: f64) {
    assert!(
        (actual.in_mm() - expected).abs() < 1e-6,
        "{actual} vs {expected} mm"
    );
}

#[test]
fn pinned_bracket_clears_at_every_diameter_corner_with_bearing_play() {
    let bracket = |lower, upper, radius| {
        let ear = |name, z, bore| {
            let hole = cylinder(bore, 28.0, -14.0);
            let plate = block([18.0, 18.0, 4.0], at(0.0, 0.0, z));
            Part::new(name, &plate.cut(&hole).unwrap()).unwrap()
        };
        [
            ear("lower", -8.0, lower),
            ear("upper", 8.0, upper),
            Part::reference("shaft", &cylinder(radius, 24.0, -12.0)).unwrap(),
        ]
    };
    let parts = bracket(3.6, 3.6, 3.0);
    let shaft = &parts[2];
    let printer = Printer::unmeasured();
    for ear in &parts[..2] {
        let stack = GeometricStack::clearance("running-gap", ear, shaft, minimum(0.4))
            .unwrap()
            .tolerance("bore", ear, PartTolerance::hole(mm(0.2), mm(0.2)).unwrap())
            .unwrap()
            .tolerance(
                "pin",
                shaft,
                PartTolerance::shaft(mm(0.1), mm(0.1)).unwrap(),
            )
            .unwrap();
        let report = ToleranceStack::from(stack)
            .judged(&parts, &printer)
            .unwrap();
        assert_eq!(report.verdict(), Verdict::Holds(Basis::Proof), "{report}");
        assert!((0.58..=0.61).contains(&report.nominal().unwrap().in_mm()));
        let bound = report.bound().unwrap();
        assert!((0.4..=0.45).contains(&bound.min.in_mm()));
        assert!((0.73..=0.79).contains(&bound.max.in_mm()));
    }

    let play =
        [PlayEnvelope::new("shaft", BearingPlay::new(Direction::Z, mm(0.1)).unwrap()).unwrap()];
    for lower in [3.5_f64, 3.7] {
        for upper in [3.5, 3.7] {
            for radius in [2.95, 3.05] {
                let found = assembly(&bracket(lower, upper, radius))
                    .check_clearance_with_play(mm(0.3), &[], &play)
                    .unwrap();
                let PlayEvidence::Proven {
                    first,
                    second,
                    nominal_min_gap,
                    max_displacement_margin,
                    proven_min_gap,
                    ..
                } = found
                else {
                    panic!("{found}");
                };
                if lower != upper {
                    let limiting = if lower < upper { "lower" } else { "upper" };
                    assert_eq!((first.as_str(), second.as_str()), (limiting, "shaft"));
                }
                assert!((nominal_min_gap.in_mm() - (lower.min(upper) - radius)).abs() < 0.02);
                near(max_displacement_margin, 0.1);
                assert!(proven_min_gap >= mm(0.3));
            }
        }
    }
}

#[test]
fn three_spacers_exhaust_end_float_only_in_combination() {
    let printer = Printer::unmeasured();
    let spacers = [("base", 4.0), ("sleeve", 6.0), ("washer", 2.0)];
    let mut top = 0.0;
    let parts = spacers.map(|(name, height)| {
        let center = at(0.0, 0.0, top + height / 2.0);
        top += height;
        Part::new(name, &block([8.0, 8.0, height], center)).unwrap()
    });
    let slot = 12.25;
    let chain = |only: Option<&str>| {
        let fixed = PartTolerance::bilateral(mm(0.0)).unwrap();
        let mut terms = vec![Contributor::new("slot", mm(slot), fixed).unwrap()];
        for ((name, height), part) in spacers.into_iter().zip(&parts) {
            let by = if only.is_none_or(|one| one == name) {
                0.1
            } else {
                0.0
            };
            let size = PartTolerance::bilateral(mm(by)).unwrap();
            terms.push(
                Contributor::new(name, mm(height), size)
                    .unwrap()
                    .of(part)
                    .times(-1.0)
                    .unwrap(),
            );
        }
        let chain = ToleranceChain::new("end-float", terms).unwrap();
        ToleranceStack::of_chain(chain, minimum(0.02))
            .judged(&parts, &printer)
            .unwrap()
    };
    for (name, _) in spacers {
        let single = chain(Some(name));
        assert_eq!(single.verdict(), Verdict::Holds(Basis::Proof));
        near(single.bound().unwrap().min, 0.15);
    }
    let combined = chain(None);
    assert_eq!(combined.verdict(), Verdict::Fails(Basis::Proof));
    near(combined.nominal().unwrap(), 0.25);
    near(combined.bound().unwrap().min, -0.05);
    near(combined.bound().unwrap().max, 0.55);
    near(combined.witness().unwrap().length, -0.05);

    let washer = &parts[2];
    let lid = Part::new("lid", &block([12.0, 12.0, 2.0], at(0.0, 0.0, slot + 1.0))).unwrap();
    // Every thickness change moves the top face of the washer.
    let mut gap = GeometricStack::clearance("end-float", washer, &lid, minimum(0.02)).unwrap();
    for (name, _) in spacers {
        let rise = PartTolerance::shift(Direction::Z, mm(0.1), mm(0.1)).unwrap();
        gap = gap.tolerance(name, washer, rise).unwrap();
    }
    let measured = ToleranceStack::from(gap)
        .judged(&[washer.clone(), lid], &printer)
        .unwrap();
    assert_eq!(
        measured.verdict(),
        Verdict::Fails(Basis::Sampled),
        "{measured}"
    );
    let samples = measured.samples().unwrap();
    assert_eq!(samples.corners_checked, 8);
    near(samples.observed_min, 0.0);
    near(samples.observed_max, 0.55);
    let clash = measured.witness().unwrap();
    near(clash.length, 0.0);
    assert_eq!(clash.values.len(), 3);
    for ((name, shift), (expected, _)) in clash.values.iter().zip(spacers) {
        assert_eq!(name.as_str(), expected);
        assert_eq!(*shift, ToleranceValue::Shift(at(0.0, 0.0, 0.1)));
    }
}

#[test]
fn loaded_shaft_binds_at_the_far_rim_only_when_the_bearing_rocks() {
    let housing = block([16.0, 16.0, 4.0], at(0.0, 0.0, 10.0))
        .cut(&cylinder(3.475, 6.0, 7.0))
        .unwrap();
    let fixture = assembly(&[
        Part::new("housing", &housing).unwrap(),
        Part::reference("shaft", &cylinder(3.0, 28.0, -14.0)).unwrap(),
    ]);
    fixture.check_clearance(mm(0.4), &[]).unwrap();
    let bearing = BearingPlay::new(Direction::Z, mm(0.14)).unwrap();
    let max_load = 0.14;
    let load = LoadDisplacement::toward(at(max_load, 0.0, 0.0)).unwrap();
    let straight = PlayEnvelope::new("shaft", bearing).unwrap().and(load);
    let free = fixture
        .check_clearance_with_play(mm(0.1), &[], &[straight])
        .unwrap();
    let PlayEvidence::Proven {
        max_displacement_margin,
        ..
    } = free
    else {
        panic!("{free}")
    };
    near(max_displacement_margin, 0.28);

    let tilted = bearing.with_tilt(degrees(1.0)).unwrap();
    let loose = PlayEnvelope::new("shaft", tilted).unwrap();
    fixture
        .check_clearance_with_play(mm(0.0), &[], std::slice::from_ref(&loose))
        .unwrap();
    let found = fixture
        .play_evidence(mm(0.0), &[], &[loose.and(load)])
        .unwrap();
    assert_eq!(found.verdict(), Verdict::Fails(Basis::Sampled));
    let PlayEvidence::Collides {
        first,
        second,
        off_center_pose,
        penetration_or_gap,
        shared,
        place,
        ..
    } = &found
    else {
        panic!("{found}");
    };
    assert_eq!((first.as_str(), second.as_str()), ("housing", "shaft"));
    near(*penetration_or_gap, 0.0);
    assert!(shared.unwrap().in_mm3() > 0.0, "{found}");
    let [off] = &off_center_pose.parts[..] else {
        panic!("{found}")
    };
    assert_eq!(off.part, "shaft");
    // Subtract the nearest allowed load shift. The bearing must allow the rest.
    let x = off.shift.x.in_mm();
    assert!(x > 0.0, "{off}");
    let radial = feruscad_trig::hypot(x - x.clamp(0.0, max_load), off.shift.y.in_mm());
    assert!(radial <= bearing.radial().in_mm() + 1e-9, "{off}");
    near(off.shift.z, 0.0);
    let tilt = off.turn.in_degrees();
    assert!(
        tilt > 0.0 && tilt <= tilted.tilt().in_degrees() + 1e-9,
        "{off}"
    );
    assert!(off.turn_axis.unwrap().z().abs() < 1e-9, "{off}");
    let radius = feruscad_trig::hypot(place.x.in_mm(), place.y.in_mm());
    assert!(
        (radius - 3.475).abs() < 0.02 && (11.0..=12.001).contains(&place.z.in_mm()),
        "{found:?}"
    );
}

#[test]
fn a_loaded_carrier_cannot_leave_its_pin_behind_at_the_lip() {
    let body = block([8.0, 8.0, 4.0], at(0.0, 0.0, 2.0))
        .cut(&cylinder(0.98, 6.0, -1.0))
        .unwrap();
    let carrier = Part::new("carrier", &body).unwrap();
    let pin = Part::reference("pin", &cylinder(1.0, 8.0, 0.0)).unwrap();
    let slide = RigidGroup::new("slide")
        .unwrap()
        .with_parts([&carrier, &pin])
        .unwrap();
    let load = LoadDisplacement::toward(at(0.0, 0.0, 0.4)).unwrap();
    // Center the lip over the pin, then move it out to y = 2..4 where only the carrier runs.
    for (member, y, top, contact) in [("pin", 0.0, 8.0, 9.0), ("carrier", 3.0, 4.0, 6.0)] {
        let travel = |gap| {
            let lip =
                Part::new("lip", &block([4.0, 2.0, 2.0], at(12.0, y, top + gap + 1.0))).unwrap();
            Motion::new(mm(0.0), mm(20.0))
                .unwrap()
                .with_group(&slide, &[Pushed::along(Direction::X)])
                .unwrap()
                .with_part(&lip, &[])
                .unwrap()
        };
        let tight = travel(0.3);
        tight.check(mm(0.2)).unwrap();
        assert_eq!(
            tight.clone().with_play("carrier", load).unwrap_err().code,
            FaultCode::Torn
        );
        let members = ["carrier", "pin"];
        let hit = tight
            .with_play(members, load)
            .unwrap()
            .evidence(mm(0.0))
            .unwrap();
        let PlayEvidence::Collides {
            first,
            second,
            at_drive,
            off_center_pose,
            penetration_or_gap,
            ..
        } = &hit
        else {
            panic!("{hit}");
        };
        assert_eq!((first.as_str(), second.as_str()), (member, "lip"));
        let drive: Length = at_drive.unwrap().typed().unwrap();
        assert!((drive.in_mm() - contact).abs() < 0.02, "{hit}");
        near(*penetration_or_gap, 0.0);
        let [off] = &off_center_pose.parts[..] else {
            panic!("{hit}")
        };
        assert_eq!(off.part, member);
        near(off.shift.z, 0.4);

        let wide = travel(0.7)
            .with_play(members, load)
            .unwrap()
            .check(mm(0.2))
            .unwrap();
        let PlayEvidence::Proven {
            first,
            second,
            proven_min_gap,
            max_displacement_margin,
            ..
        } = wide
        else {
            panic!("{wide}");
        };
        assert_eq!((first.as_str(), second.as_str()), (member, "lip"));
        near(max_displacement_margin, 0.4);
        assert!((0.28..=0.31).contains(&proven_min_gap.in_mm()));
    }
}

#[test]
fn a_reference_shim_can_hit_the_printed_wall_but_has_no_nozzle_limit() {
    let wall = Part::new("wall", &block([4.0, 14.0, 10.0], at(2.0, 0.0, 5.0))).unwrap();
    let foil = |gap: f64| block([0.2, 8.0, 8.0], at(-gap - 0.1, 0.0, 4.0));
    let printer = Printer::unmeasured();
    let verify = |shim: Part| {
        let stack = GeometricStack::clearance("shim-gap", &wall, &shim, minimum(0.1))
            .unwrap()
            .tolerance(
                "wall-size",
                &wall,
                ManufacturingTolerance::of(PrintEffect::Outline, &printer),
            )
            .unwrap()
            .tolerance(
                "shim-seat",
                &shim,
                PartTolerance::shift(Direction::X, mm(0.36), mm(0.0)).unwrap(),
            )
            .unwrap();
        let play =
            PlayEnvelope::new(&shim, LoadDisplacement::toward(at(0.5, 0.0, 0.0)).unwrap()).unwrap();
        let clearance =
            Requirement::clearance_with_play(&[&wall, &shim], mm(0.1), &[], &[play]).unwrap();
        let design = Design::new(
            &printer,
            vec![wall.clone(), shim],
            vec![],
            vec![stack.into(), clearance],
        )
        .unwrap();
        design.verify(&Exceptions::none())
    };

    let shim_answer = |a: &feruscad::Answer| a.parts.iter().any(|p| p.as_str() == "shim");
    let check_reference = |report: &feruscad::Report| {
        for answer in report.answers.iter().filter(|a| shim_answer(a)) {
            assert!(
                matches!(
                    answer.subject,
                    Subject::Closed
                        | Subject::Crossing
                        | Subject::Overlap
                        | Subject::Clearance
                        | Subject::ToleranceStack
                        | Subject::PlayClearance
                ),
                "{answer}"
            );
        }
    };
    let wide = verify(Part::reference("shim", &foil(1.0)).unwrap()).unwrap();
    check_reference(wide.report());
    for subject in [Subject::ToleranceStack, Subject::PlayClearance] {
        let answer = wide
            .report()
            .answers
            .iter()
            .find(|a| a.subject == subject)
            .unwrap();
        assert!(answer.verdict.is_proven(), "{answer}");
    }

    let thin = foil(0.4);
    let tight = verify(Part::reference("shim", &thin).unwrap())
        .unwrap_err()
        .report;
    check_reference(&tight);
    let printed = verify(Part::new("shim", &thin).unwrap())
        .unwrap_err()
        .report;
    for report in [&tight, &printed] {
        let stack = report
            .answers
            .iter()
            .find(|a| a.subject == Subject::ToleranceStack)
            .unwrap()
            .stack
            .as_ref()
            .unwrap();
        assert_eq!(stack.verdict(), Verdict::Fails(Basis::Sampled));
        near(stack.nominal().unwrap(), 0.4);
        near(stack.witness().unwrap().length, 0.0);
        let clash = report
            .answers
            .iter()
            .find(|a| a.subject == Subject::PlayClearance)
            .unwrap();
        assert_eq!(clash.verdict, Verdict::Fails(Basis::Sampled));
        let Some(PlayEvidence::Collides {
            first,
            second,
            shared,
            penetration_or_gap,
            ..
        }) = &clash.evidence
        else {
            panic!("{clash}");
        };
        assert_eq!((first.as_str(), second.as_str()), ("wall", "shim"));
        near(*penetration_or_gap, 0.0);
        assert!((shared.unwrap().in_mm3() - 6.4).abs() < 1e-6);
    }
    let warning = printed
        .answers
        .iter()
        .find(|a| shim_answer(a) && a.subject == Subject::BodyWidth)
        .unwrap();
    assert!(warning.is_warning, "{warning}");
    assert_eq!(warning.measured, Some(mm(0.2).into()));
}
