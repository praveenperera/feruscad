//! Synthetic tools, recessed seats and paths. Fixtures use catalog sizes and synthetic geometry.

use feruscad::{
    DimensionalSource, Direction, EngagedArm, Fastener, FastenerKind, Length, MetricSize, Move,
    PathCertificate, PathChain, PathCheck, PathLeg, PathOutcome, PathTravel, PhillipsSize, Point3,
    RecessKind, Result, Solid, ToolEnvelope, ToolOuter, ToolSegment, TorxSize, degrees, mm,
    motion_certificate::{self, Options, Track},
};

fn screw() -> Result<Fastener> {
    Fastener::new(FastenerKind::SocketHeadCap, MetricSize::M4, mm(16.0))
}

fn bolt() -> Result<Fastener> {
    Fastener::new(FastenerKind::HexBolt, MetricSize::M5, mm(16.0))
}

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
    let driver = ToolEnvelope::precision_hex_driver(screw()?)?;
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
    let stepped = driver.solid().moved(start)?;
    let gap = mm(0.5);
    let lip_only = [("lip", &lip)];
    assert!(matches!(approach.verify(&uniform, &lip_only, gap)?,
        PathCheck::Collides { first_contact: PathTravel::Slide(d), obstacle, .. }
        if obstacle == "lip" && (d.in_mm() - 7.0).abs() < 0.001));
    assert_eq!(approach.verify(&stepped, &lip_only, gap)?, PathCheck::Clear);
    assert!(
        matches!(approach.verify(&stepped, &[("lip", &lip), ("upper", &upper)], gap)?,
        PathCheck::Collides { first_contact: PathTravel::Slide(d), obstacle, .. }
        if obstacle == "upper" && (d.in_mm() - 12.0).abs() < 0.001)
    );
    Ok(())
}

#[test]
fn preset_profiles_and_provenance() -> Result<()> {
    let short = ToolEnvelope::hex_l_key(screw()?, EngagedArm::Short)?;
    let long = ToolEnvelope::hex_l_key(screw()?, EngagedArm::Long)?;
    assert_eq!(long.engaged_arm(), Some(EngagedArm::Long));
    assert!(short.shaft().length() < long.shaft().length());
    assert!(short.sweep_radius().unwrap() > long.sweep_radius().unwrap());
    assert_eq!(short.sweep_radius(), Some(mm(66.0)));
    assert_eq!(long.sweep_radius(), Some(mm(23.0)));
    let socket = ToolEnvelope::socket_with_extension(bolt()?, mm(50.0))?;
    assert_eq!(socket.recess(), RecessKind::HexBolt);
    assert_eq!(socket.shaft().length(), mm(50.0));
    assert!(socket.shaft().diameter() >= mm(9.0));
    assert!(socket.handle().diameter() > socket.tip().diameter());
    let cross = ToolEnvelope::phillips_driver(PhillipsSize::Ph1, mm(2.3))?;
    let star = ToolEnvelope::torx_driver(TorxSize::T15, mm(1.7))?;
    assert_eq!(cross.recess(), RecessKind::Phillips);
    assert_eq!(star.recess(), RecessKind::Torx);
    for tool in [
        short,
        long,
        socket,
        cross,
        star,
        ToolEnvelope::precision_hex_driver(screw()?)?,
    ] {
        assert!(matches!(tool.source(), DimensionalSource::Synthetic(_)));
        let bounds = tool.solid().bounds();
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
fn key_height_includes_the_outside_of_the_bend() -> Result<()> {
    for (size, flats, short, long) in [
        (MetricSize::M2, 1.5, 15.5, 46.5),
        (MetricSize::M3, 2.5, 20.5, 58.5),
        (MetricSize::M10, 8.0, 44.0, 108.0),
    ] {
        let screw = Fastener::new(FastenerKind::SocketHeadCap, size, mm(20.0))?;
        assert_eq!(screw.head().across_flats, mm(flats));
        for (engaged, height, radius) in [
            (EngagedArm::Short, short, long),
            (EngagedArm::Long, long, short),
        ] {
            let key = ToolEnvelope::hex_l_key(screw, engaged)?;
            let bounds = key.solid().bounds();
            assert_eq!(bounds.low().z, Length::ZERO);
            assert!((bounds.high().z - mm(height)).abs() < mm(1e-8));
            assert_eq!(key.sweep_radius(), Some(mm(radius)));
        }
    }
    Ok(())
}

#[test]
fn socket_extension_clears_a_lip_that_blocks_the_socket_body() -> Result<()> {
    // Slide sideways until the lip is 6.25 mm from the extension axis.
    let lip = Solid::block(mm(8.0), mm(8.0), mm(4.0), at(16.25, 0.0, 30.0))?;
    let obstacles = [("lip", &lip)];
    let approach = PathChain::new(vec![slide(Direction::X, 6.0)])?;
    let gap = mm(0.5);
    for size in [MetricSize::M6, MetricSize::M8, MetricSize::M10] {
        let bolt = Fastener::new(FastenerKind::HexBolt, size, mm(20.0))?;
        let socket = ToolEnvelope::socket_with_extension(bolt, mm(50.0))?;
        let extension_diameter = socket.shaft().diameter();
        let socket_diameter = socket.tip().diameter();
        assert!(extension_diameter >= mm(9.0));
        assert!(extension_diameter < socket_diameter);
        let uniform = Solid::cylinder(socket_diameter * 0.5, mm(66.0), Point3::ORIGIN)?;
        assert!(matches!(
            approach.verify(&uniform, &obstacles, gap)?,
            PathCheck::Collides { .. }
        ));
        assert_eq!(
            approach.verify(socket.solid(), &obstacles, gap)?,
            PathCheck::Clear
        );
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
            ToolOuter::Cylinder(segment),
        )
    };
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY].map(mm) {
        assert!(ToolSegment::new(bad, mm(1.0)).is_err());
        assert!(ToolSegment::new(mm(1.0), bad).is_err());
        assert!(ToolEnvelope::socket_with_extension(bolt()?, bad).is_err());
        assert!(ToolEnvelope::phillips_driver(PhillipsSize::Ph0, bad).is_err());
        assert!(measured(bad).is_err());
    }
    assert!(measured(mm(6.1)).is_err());
    let tool = measured(mm(3.0))?;
    assert!(matches!(tool.source(), DimensionalSource::Measured(_)));
    assert_eq!(tool.solid().bounds().high().z, mm(18.0));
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
        PathCheck::Collides {step: 0, obstacle, first_contact: PathTravel::Slide(d), ..}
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

    let PathOutcome::Holds(cert) =
        chain.certify_clearance(&part, &obstacles, gap, Options::default())
    else {
        panic!("expected a continuous clearance proof")
    };
    assert_eq!(cert.proofs[0].claim.segments.len(), 2);
    assert_eq!(cert.proofs.len(), 2);
    assert!(cert.proofs.iter().all(motion_certificate::verify));
    assert!(chain.replay(&part, &obstacles, gap, &cert));
    // Even easier claims require their own proof.
    assert!(!elbow(11.0)?.replay(&part, &obstacles, gap, &cert));
    let farther = wall.moved(at(1.0, 0.0, 0.0))?;
    assert!(!chain.replay(&part, &[("sill", &sill), ("wall", &farther)], gap, &cert));
    assert!(!chain.replay(&part, &obstacles, mm(0.5), &cert));
    let mut altered = cert.clone();
    altered.proofs[0].claim.segments[1].tracks[0] = Track::Still {};
    assert!(!chain.replay(&part, &obstacles, gap, &altered));
    let mut altered = cert.clone();
    altered.proofs[0].claim.parts[1].vertices[0][0] += 0.25;
    assert!(!chain.replay(&part, &obstacles, gap, &altered));
    let mut incomplete = cert;
    incomplete.proofs[1].pairs.pop();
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
        PathOutcome::NotClear { obstacle, .. } if obstacle == "sill"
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
    let PathCheck::Collides {
        step: 1,
        obstacle,
        first_contact: PathTravel::Turn(angle),
        ..
    } = result
    else {
        panic!("expected a turn collision, got {result:?}")
    };
    assert_eq!(obstacle, "keyway");
    assert!((angle.in_degrees() - 31.13).abs() < 0.005, "{angle:?}");
    let wider = stop.moved(at(0.0, 5.0, 0.0))?;
    let obstacles = [("keyway", &wider)];
    assert_eq!(chain.verify(&key, &obstacles, mm(0.5))?, PathCheck::Clear);
    let PathOutcome::Holds(cert) =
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
        PathCheck::Collides {step: 2, first_contact: PathTravel::Slide(d), ..} if (d.in_mm() - 5.0).abs() < 0.001));
    Ok(())
}

#[test]
fn strict_separation_and_positive_gap() -> Result<()> {
    let part = Solid::block(mm(2.0), mm(2.0), mm(2.0), Point3::ORIGIN)?;
    let obstacle = part.moved(at(6.0, 0.0, 0.0))?;
    let obstacles = [("stop", &obstacle)];
    let straight = |d| PathChain::new(vec![slide(Direction::X, d)]);
    let chain = straight(3.0)?;
    let PathOutcome::Holds(cert) =
        chain.certify_clearance(&part, &obstacles, Length::ZERO, Options::default())
    else {
        panic!("expected a strict separation proof")
    };
    assert!(chain.replay(&part, &obstacles, Length::ZERO, &cert));
    assert_eq!(chain.verify(&part, &obstacles, mm(1.0))?, PathCheck::Clear);
    let result = chain.verify(&part, &obstacles, mm(1.1))?;
    let PathCheck::TooClose {
        gap,
        closest_at: PathTravel::Slide(d),
        ..
    } = result
    else {
        panic!("expected a clearance shortfall, got {result:?}")
    };
    // A clearance witness may precede the endpoint. Its gap must agree
    // with the distance between the faces at the reported travel.
    assert!((mm(1.0)..mm(1.1)).contains(&gap), "{gap:?}");
    assert!((gap + d - mm(4.0)).abs() < mm(1e-8));
    assert!(matches!(
        straight(4.0)?.verify(&part, &obstacles, Length::ZERO)?,
        PathCheck::Collides { .. }
    ));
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
        PathCheck::NotClear { step: 1, .. }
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

#[test]
fn catalog_presets_cover_every_supported_head() -> Result<()> {
    use FastenerKind::{ButtonHead, Countersunk, HexBolt, SocketHeadCap};
    use MetricSize::{M2, M2_5, M3, M4, M5, M6, M8, M10};
    for size in [M2, M2_5, M3, M4, M5, M6, M8, M10] {
        for kind in [SocketHeadCap, ButtonHead, Countersunk, HexBolt] {
            if kind == ButtonHead && size < M3 {
                continue;
            }
            let fastener = Fastener::new(kind, size, mm(20.0))?;
            let head = fastener.head();
            let minimum = fastener.tool_diameter(fastener.tool())?;
            let tools = if kind == HexBolt {
                assert!(ToolEnvelope::precision_hex_driver(fastener).is_err());
                assert!(ToolEnvelope::hex_l_key(fastener, EngagedArm::Short).is_err());
                let socket = ToolEnvelope::socket_with_extension(fastener, mm(50.0))?;
                assert!(socket.shaft().diameter() >= mm(9.0));
                if size <= M5 {
                    assert!(socket.tip().diameter() >= mm(12.5));
                }
                vec![socket]
            } else {
                assert!(ToolEnvelope::socket_with_extension(fastener, mm(50.0)).is_err());
                vec![
                    ToolEnvelope::precision_hex_driver(fastener)?,
                    ToolEnvelope::hex_l_key(fastener, EngagedArm::Short)?,
                    ToolEnvelope::hex_l_key(fastener, EngagedArm::Long)?,
                ]
            };
            for tool in tools {
                assert!(tool.tip().diameter() >= minimum, "{fastener}");
                if kind != HexBolt {
                    assert!(
                        tool.segments().all(|segment| segment.diameter() >= minimum),
                        "{fastener}"
                    );
                }
                assert_eq!(
                    tool.engagement_depth(),
                    head.socket_depth.unwrap_or(head.height)
                );
                assert!(tool.tip().length() >= tool.engagement_depth());
                assert!(matches!(tool.source(), DimensionalSource::Synthetic(_)));
            }
        }
    }
    Ok(())
}

#[test]
fn other_drivers_use_explicit_engagement() -> Result<()> {
    let depth = mm(3.25);
    for size in [PhillipsSize::Ph0, PhillipsSize::Ph1, PhillipsSize::Ph2] {
        assert_eq!(
            ToolEnvelope::phillips_driver(size, depth)?.engagement_depth(),
            depth
        );
    }
    for size in [TorxSize::T10, TorxSize::T15, TorxSize::T20, TorxSize::T25] {
        assert_eq!(
            ToolEnvelope::torx_driver(size, depth)?.engagement_depth(),
            depth
        );
    }
    Ok(())
}

#[test]
fn measured_key_merges_nearly_equal_radii() -> Result<()> {
    for tiny in [1e-12, 1e-9].map(mm) {
        assert!(ToolSegment::new(mm(3.0), tiny).is_err());
        assert!(ToolSegment::new(tiny, mm(3.0)).is_err());
    }
    let key = |record: &str| {
        ToolEnvelope::new(
            RecessKind::HexSocket,
            mm(2.0),
            DimensionalSource::Measured(record.into()),
            ToolSegment::new(mm(4.0), mm(2.0))?,
            ToolSegment::new(mm(4.000000002), mm(20.0))?,
            None,
            ToolOuter::LKey {
                engaged: EngagedArm::Short,
                sweep: ToolSegment::new(mm(157.0), mm(4.0))?,
            },
        )
    };
    assert!(key(" ").is_err());
    let tool = key("synthetic gauge record B")?;
    assert_eq!(tool.sweep_radius(), Some(mm(78.5)));
    assert_eq!(tool.solid().bounds().high().z, mm(26.0));
    Ok(())
}

#[test]
fn pocket_partition_is_bound_to_each_mesh() -> Result<()> {
    // Cut through the top and bottom and out of the +Y side of one block.
    let pocket = Solid::block(mm(20.), mm(20.), mm(8.), Point3::ORIGIN)?.cut(&Solid::block(
        mm(12.),
        mm(20.),
        mm(12.),
        at(0., 4., 0.),
    )?)?;
    let part = Solid::block(mm(2.), mm(2.), mm(2.), at(0., 14., 0.))?;
    let gap = mm(1.);
    for (moving, fixed, direction, split) in [
        (&part, &pocket, -Direction::Y, 1),
        (&pocket, &part, Direction::Y, 0),
    ] {
        let path = PathChain::new(vec![slide(direction, 8.), slide(direction, 6.)])?;
        let obstacles = [("fixed", fixed)];
        assert_eq!(path.verify(moving, &obstacles, gap)?, PathCheck::Clear);
        let PathOutcome::Holds(cert) =
            path.certify_clearance(moving, &obstacles, gap, Options::default())
        else {
            panic!("expected a partitioned proof");
        };
        let json = serde_json::to_string(&cert).unwrap();
        let cert: PathCertificate = serde_json::from_str(&json).unwrap();
        assert!(path.replay(moving, &obstacles, gap, &cert));
        let mut altered = cert.clone();
        altered.proofs[0].claim.parts.pop();
        assert!(!path.replay(moving, &obstacles, gap, &altered));
        let mut altered = cert.clone();
        // Reversing one facet preserves its hull but changes the indexed mesh.
        altered.proofs[0].claim.parts[split]
            .partition
            .as_mut()
            .unwrap()
            .triangles[0]
            .swap(0, 1);
        assert!(!path.replay(moving, &obstacles, gap, &altered));
        let mut altered = cert.clone();
        altered.proofs[0].claim.parts[split]
            .partition
            .as_mut()
            .unwrap()
            .hulls
            .pop();
        assert!(!path.replay(moving, &obstacles, gap, &altered));
        assert!(!path.replay(moving, &[("renamed", fixed)], gap, &cert));
    }
    Ok(())
}

#[test]
fn touching_obstacles_have_separate_ordered_proofs() -> Result<()> {
    let part = Solid::block(mm(2.), mm(2.), mm(2.), Point3::ORIGIN)?;
    let left = part.moved(at(2., 5., 0.))?;
    let right = part.moved(at(4., 5., 0.))?;
    let obstacles = [("left", &left), ("right", &right)];
    let path = PathChain::new(vec![slide(Direction::X, 8.)])?;
    let gap = mm(1.);
    assert!(path.verify(&part, &[], gap).is_err());
    assert!(path.verify(&part, &[obstacles[0]; 2], gap).is_err());
    assert!(matches!(
        path.certify_clearance(&part, &[], gap, Options::default()),
        PathOutcome::Unsupported { obstacle: None, .. }
    ));
    assert!(matches!(
        path.certify_clearance(&part, &[obstacles[1]; 2], gap, Options::default()),
        PathOutcome::Unsupported { obstacle: Some(obstacle), .. } if obstacle == "right"
    ));
    assert!(matches!(
        path.certify_clearance(&part, &obstacles, mm(-1.0), Options::default()),
        PathOutcome::Unsupported { obstacle: Some(obstacle), .. } if obstacle == "left"
    ));
    let stop = part.moved(at(6., 0., 0.))?;
    assert!(matches!(
        path.certify_clearance(&part, &[obstacles[0], ("stop", &stop)], gap, Options::default()),
        PathOutcome::NotClear { obstacle, .. } if obstacle == "stop"
    ));
    assert_eq!(path.verify(&part, &obstacles, gap)?, PathCheck::Clear);
    let PathOutcome::Holds(mut cert) =
        path.certify_clearance(&part, &obstacles, gap, Options::default())
    else {
        panic!("expected independent proofs");
    };
    assert!(path.replay(&part, &obstacles, gap, &cert));
    assert!(!path.replay(&part, &[obstacles[1], obstacles[0]], gap, &cert));
    cert.proofs.swap(0, 1);
    assert!(!path.replay(&part, &obstacles, gap, &cert));
    cert.proofs.clear();
    assert!(!path.replay(&part, &[], gap, &cert));
    Ok(())
}

#[test]
fn signed_turn_reports_first_hit_even_with_an_earlier_clearance_shortfall() -> Result<()> {
    let bar = Solid::block(mm(10.), mm(2.), mm(2.), at(5., 0., 0.))?;
    let early = Solid::block(mm(2.), mm(2.), mm(2.), at(8., -7.026, 0.))?;
    let late = early.moved(at(-5., -2., 0.))?;
    let near = early.moved(at(0., 7.026, 2.25))?;
    let path = PathChain::new(vec![turn(Point3::ORIGIN, -90.)])?;
    let gap = mm(0.5);
    assert!(matches!(
        path.verify(&bar, &[("near", &near)], gap)?,
        PathCheck::TooClose { .. }
    ));
    let obstacles = [("near", &near), ("late", &late), ("early", &early)];
    assert!(matches!(path.verify(&bar, &obstacles, gap)?,
        PathCheck::Collides { obstacle, first_contact: PathTravel::Turn(a), .. }
        if obstacle == "early" && (a.in_degrees() + 31.13).abs() < 0.005));
    Ok(())
}
