//! Synthetic tools, recessed seats and paths. All dimensions are invented.

use feruscad::{
    DimensionalSource, Direction, EngagedArm, Length, Move, PathChain, PathCheck, PathLeg,
    PathTravel, PhillipsSize, Point3, RecessKind, Result, Solid, ToolEnvelope, ToolSegment,
    TorxSize, degrees, mm,
    motion_certificate::{self, Options, Outcome, Track},
};

fn at(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(mm(x), mm(y), mm(z))
}

fn slide(direction: Direction, distance: f64) -> PathLeg {
    PathLeg::Slide {
        direction,
        distance: mm(distance),
    }
}

fn turn(axis_point: Point3, angle: f64) -> PathLeg {
    PathLeg::Turn {
        axis_point,
        axis: Direction::Z,
        angle: degrees(angle),
    }
}

#[test]
fn recessed_seat_admits_shaft_but_can_still_block_handle() -> Result<()> {
    let lip = Solid::block(mm(24.0), mm(24.0), mm(4.0), at(0.0, 0.0, 11.0))?
        .cut(&Solid::cylinder(mm(3.0), mm(6.0), at(0.0, 0.0, 8.0))?)?;
    let upper = Solid::block(mm(3.0), mm(4.0), mm(2.0), at(8.5, 0.0, 51.0))?;
    let start = at(0.0, 0.0, 20.0);
    let approach = PathChain::new(vec![slide(-Direction::Z, 20.0)])?;
    let uniform = Solid::cylinder(mm(6.0), mm(40.0), start)?;
    let driver = ToolEnvelope::precision_hex_driver(mm(3.0))?;
    assert_eq!(driver.shaft().diameter(), mm(4.0));
    assert_eq!(driver.handle().diameter(), mm(18.0));
    assert_eq!(
        driver.segments().collect::<Vec<_>>(),
        [
            driver.tip(),
            driver.shaft(),
            driver.collar().unwrap(),
            driver.handle()
        ]
    );
    let stepped = driver.solid()?.moved(start)?;
    let gap = mm(0.5);
    let lip_only = [("lip", &lip)];
    assert!(matches!(approach.verify(&uniform, &lip_only, gap)?,
        PathCheck::Blocked { at: PathTravel::Slide(d), obstacle, .. }
        if obstacle == "lip" && (d.in_mm() - 7.0).abs() < 0.001));
    assert_eq!(approach.verify(&stepped, &lip_only, gap)?, PathCheck::Clear);
    assert!(
        matches!(approach.verify(&stepped, &[("lip", &lip), ("upper", &upper)], gap)?,
        PathCheck::Blocked { at: PathTravel::Slide(d), obstacle, .. }
        if obstacle == "upper" && (d.in_mm() - 12.0).abs() < 0.001)
    );
    Ok(())
}

#[test]
fn preset_profiles_and_provenance() -> Result<()> {
    let short = ToolEnvelope::hex_l_key(mm(3.0), EngagedArm::Short)?;
    let long = ToolEnvelope::hex_l_key(mm(3.0), EngagedArm::Long)?;
    assert_eq!(long.engaged_arm(), Some(EngagedArm::Long));
    assert!(short.shaft().length() < long.shaft().length());
    assert!(short.sweep_radius().unwrap() > long.sweep_radius().unwrap());
    assert_eq!(short.sweep_radius(), Some(short.handle().diameter() * 0.5));
    let socket = ToolEnvelope::socket_with_extension(mm(9.0), mm(50.0))?;
    assert_eq!(socket.recess(), RecessKind::HexBolt);
    assert_eq!(socket.shaft().length(), mm(50.0));
    assert!(socket.tip().diameter() > socket.shaft().diameter());
    assert!(socket.handle().diameter() > socket.tip().diameter());
    let cross = ToolEnvelope::phillips_driver(PhillipsSize::Ph1)?;
    let star = ToolEnvelope::torx_driver(TorxSize::T15)?;
    assert_eq!(cross.recess(), RecessKind::Phillips);
    assert_eq!(star.recess(), RecessKind::Torx);
    for tool in [
        short,
        long,
        socket,
        cross,
        star,
        ToolEnvelope::precision_hex_driver(mm(2.0))?,
    ] {
        assert!(matches!(
            tool.source(),
            DimensionalSource::ConservativeEstimate(_)
        ));
        let bounds = tool.solid()?.bounds();
        let total = tool.tip().length()
            + tool.shaft().length()
            + tool.collar().map_or(Length::ZERO, ToolSegment::length)
            + tool.handle().length();
        assert_eq!(bounds.low().z, Length::ZERO);
        assert!((bounds.high().z - total).abs() < mm(1e-8));
        assert!(tool.engagement_depth() <= tool.tip().length());
    }
    Ok(())
}

#[test]
fn segment_and_engagement_validation() -> Result<()> {
    let segment = ToolSegment::new(mm(4.0), mm(6.0))?;
    let measured = |depth| {
        ToolEnvelope::new(
            RecessKind::HexSocket,
            depth,
            DimensionalSource::Measured("synthetic measurement record A".into()),
            segment,
            segment,
            None,
            segment,
        )
    };
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY].map(mm) {
        assert!(ToolSegment::new(bad, mm(1.0)).is_err());
        assert!(ToolSegment::new(mm(1.0), bad).is_err());
        assert!(ToolEnvelope::socket_with_extension(mm(7.0), bad).is_err());
        assert!(ToolEnvelope::precision_hex_driver(bad).is_err());
        assert!(measured(bad).is_err());
    }
    assert!(measured(mm(6.1)).is_err());
    let tool = measured(mm(3.0))?;
    assert!(matches!(tool.source(), DimensionalSource::Measured(_)));
    assert_eq!(tool.solid()?.bounds().high().z, mm(18.0));
    Ok(())
}

#[test]
fn elbow_clears_sill_and_binds_replay_to_both_legs_and_obstacles() -> Result<()> {
    let part = Solid::block(mm(2.0), mm(2.0), mm(2.0), at(0.0, 0.0, 12.0))?;
    let sill = Solid::block(mm(4.0), mm(8.0), mm(10.0), at(8.0, 0.0, 3.0))?;
    let wall = Solid::block(mm(2.0), mm(8.0), mm(10.0), at(20.0, 0.0, 3.0))?;
    let obstacles = [("sill", &sill), ("wall", &wall)];
    let gap = mm(1.0);
    let chord = PathChain::new(vec![slide(Direction::toward(at(16.0, 0.0, -12.0))?, 20.0)])?;
    assert!(matches!(chord.verify(&part, &obstacles, gap)?,
        PathCheck::Blocked {leg_index: 0, obstacle, at: PathTravel::Slide(d), ..}
        if obstacle == "sill" && (d.in_mm() - 6.25).abs() < 0.001));

    let elbow = |drop| PathChain::new(vec![slide(Direction::X, 16.0), slide(-Direction::Z, drop)]);
    let chain = elbow(12.0)?;
    assert_eq!(chain.verify(&part, &obstacles, gap)?, PathCheck::Clear);
    assert_eq!(chain.pose_after(0), Some(Move::NONE));
    assert_eq!(
        part.moved(chain.pose_after(1).unwrap())?.bounds().center(),
        at(16.0, 0.0, 12.0)
    );
    assert_eq!(
        part.moved(chain.pose_after(2).unwrap())?.bounds().center(),
        at(16.0, 0.0, 0.0)
    );
    assert_eq!(chain.pose_after(3), None);

    let Outcome::Holds(cert) = chain.certify_clearance(&part, &obstacles, gap, Options::default())
    else {
        panic!("expected a continuous clearance proof")
    };
    assert_eq!(cert.claim.segments.len(), 2);
    assert!(motion_certificate::verify(&cert));
    assert!(chain.replay(&part, &obstacles, gap, &cert));
    // Even easier claims require their own proof.
    assert!(!elbow(11.0)?.replay(&part, &obstacles, gap, &cert));
    let farther = wall.moved(at(1.0, 0.0, 0.0))?;
    assert!(!chain.replay(&part, &[("sill", &sill), ("wall", &farther)], gap, &cert));
    assert!(!chain.replay(&part, &obstacles, mm(0.5), &cert));
    let mut altered = cert.clone();
    altered.claim.segments[1].tracks[0] = Track::Still {};
    assert!(!chain.replay(&part, &obstacles, gap, &altered));
    let mut altered = cert.clone();
    altered.claim.parts[1].vertices[0][0] += 0.25;
    assert!(!chain.replay(&part, &obstacles, gap, &altered));
    let mut incomplete = cert;
    incomplete.pairs.pop();
    assert!(!chain.replay(&part, &obstacles, gap, &incomplete));
    assert!(matches!(
        chain.certify_clearance(
            &part,
            &obstacles,
            gap,
            Options {
                max_intervals: 1,
                ..Options::default()
            }
        ),
        Outcome::NotClear(_)
    ));
    Ok(())
}

#[test]
fn key_hits_during_turn_after_sliding_into_plane() -> Result<()> {
    let key = Solid::block(mm(10.0), mm(2.0), mm(2.0), at(5.0, 0.0, 8.0))?;
    // The leading corner reaches y = 10 sin(theta) + cos(theta) = 6.026.
    // Neither endpoint of the turn intersects the stop.
    let stop = Solid::block(mm(2.0), mm(2.0), mm(4.0), at(8.0, 7.026, 0.0))?;
    let chain = PathChain::new(vec![slide(-Direction::Z, 8.0), turn(Point3::ORIGIN, 90.0)])?;
    let result = chain.verify(&key, &[("keyway", &stop)], Length::ZERO)?;
    let PathCheck::Blocked {
        leg_index: 1,
        obstacle,
        at: PathTravel::Turn(angle),
        gap,
        ..
    } = result
    else {
        panic!("expected a turn collision, got {result:?}")
    };
    assert_eq!(obstacle, "keyway");
    assert_eq!(gap, Length::ZERO);
    assert!((angle.in_degrees() - 31.13).abs() < 0.005, "{angle:?}");
    let wider = stop.moved(at(0.0, 5.0, 0.0))?;
    let obstacles = [("keyway", &wider)];
    assert_eq!(chain.verify(&key, &obstacles, mm(0.5))?, PathCheck::Clear);
    let Outcome::Holds(cert) =
        chain.certify_clearance(&key, &obstacles, mm(0.5), Options::default())
    else {
        panic!("expected a slide and turn proof")
    };
    assert!(chain.replay(&key, &obstacles, mm(0.5), &cert));
    Ok(())
}

#[test]
fn slide_after_signed_turn_keeps_offset_and_orientation() -> Result<()> {
    let bar = Solid::block(mm(8.0), mm(2.0), mm(2.0), at(4.0, 0.0, 0.0))?;
    let stop = Solid::block(mm(2.0), mm(2.0), mm(2.0), at(12.0, -7.0, 0.0))?;
    let chain = PathChain::new(vec![
        slide(Direction::X, 5.0),
        turn(at(5.0, 0.0, 0.0), -90.0),
        slide(Direction::X, 10.0),
    ])?;
    let end = bar.moved(chain.pose_after(3).unwrap())?.bounds();
    assert_eq!(end.center(), at(15.0, -4.0, 0.0));
    assert!(matches!(chain.verify(&bar, &[("stop", &stop)], mm(0.1))?,
        PathCheck::Blocked {leg_index: 2, at: PathTravel::Slide(d), ..} if (d.in_mm() - 5.0).abs() < 0.001));
    Ok(())
}

#[test]
fn strict_separation_and_positive_gap() -> Result<()> {
    let part = Solid::block(mm(2.0), mm(2.0), mm(2.0), Point3::ORIGIN)?;
    let obstacle = part.moved(at(6.0, 0.0, 0.0))?;
    let obstacles = [("stop", &obstacle)];
    let straight = |d| PathChain::new(vec![slide(Direction::X, d)]);
    let chain = straight(3.0)?;
    let Outcome::Holds(cert) =
        chain.certify_clearance(&part, &obstacles, Length::ZERO, Options::default())
    else {
        panic!("expected a strict separation proof")
    };
    assert!(chain.replay(&part, &obstacles, Length::ZERO, &cert));
    assert_eq!(chain.verify(&part, &obstacles, mm(1.0))?, PathCheck::Clear);
    let result = chain.verify(&part, &obstacles, mm(1.1))?;
    let PathCheck::Blocked {
        gap,
        at: PathTravel::Slide(d),
        ..
    } = result
    else {
        panic!("expected a clearance shortfall, got {result:?}")
    };
    // A clearance witness may precede the endpoint. Its gap must agree
    // with the distance between the faces at the reported travel.
    assert!((mm(1.0)..mm(1.1)).contains(&gap), "{gap:?}");
    assert!((gap + d - mm(4.0)).abs() < mm(1e-8));
    assert!(
        matches!(straight(4.0)?.verify(&part, &obstacles, Length::ZERO)?,
        PathCheck::Blocked {gap, ..} if gap == Length::ZERO)
    );
    assert!(chain.verify(&part, &obstacles, mm(f64::NAN)).is_err());
    Ok(())
}

#[test]
fn unresolved_junction_is_not_clear() -> Result<()> {
    // The translation itself is in reach, but part of the translated mesh
    // lies beyond the kernel's coordinate limit at the second leg's start.
    let part = Solid::block(mm(2.0), mm(2.0), mm(2.0), Point3::ORIGIN)?;
    let stop = part.moved(at(-8.0, 0.0, 0.0))?;
    let path = PathChain::new(vec![
        slide(Direction::X, 1_000_000.0),
        slide(-Direction::X, 4.0),
    ])?;
    assert!(matches!(
        path.verify(&part, &[("stop", &stop)], Length::ZERO)?,
        PathCheck::NotClear { leg_index: 1, .. }
    ));
    Ok(())
}

#[test]
fn rejects_invalid_increments() {
    assert!(PathChain::new(vec![]).is_err());
    for bad in [0.0, f64::INFINITY, f64::NAN] {
        assert!(PathChain::new(vec![slide(Direction::X, bad)]).is_err());
        assert!(PathChain::new(vec![turn(Point3::ORIGIN, bad)]).is_err());
    }
    assert!(PathChain::new(vec![slide(Direction::X, -1.0)]).is_err());
    assert!(PathChain::new(vec![turn(at(f64::NAN, 0.0, 0.0), 90.0)]).is_err());
}
