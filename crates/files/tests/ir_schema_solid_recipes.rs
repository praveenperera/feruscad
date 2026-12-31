//! Independent kernel comparisons shared with project archive tests.
use feruscad_files::parametric::freeform_topo::{Curve, FrameBar, PathFrame, PathTwist};
use feruscad_files::parametric::solid_op::{EdgeRounds, GearHand, RadiusStop, ToothPlane};
use feruscad_files::parametric::surface_detail::{
    DetailSide, Skin, SkinReach, SkinSource, SurfaceDetail,
};
use feruscad_files::parametric::terms::{
    Area, Count, Distance, Edges, Face, Number, On, Outline, Planned, Point, Positive, Turn, Way,
};
use feruscad_files::parametric::*;
use feruscad_kernel::{self as k, FaceName, Solid, Tolerance, v2, v3};
const T: Tolerance = Tolerance::STANDARD;
const FONT: &[u8] = include_bytes!("../../../fonts/inter/Inter-Bold-subset.ttf");
fn key(s: &str) -> Key {
    s.parse().unwrap()
}
fn mm(v: f64) -> Formula {
    Formula::mm(v)
}
fn n(v: f64) -> Formula {
    Formula::number(v)
}
fn size() -> Formula {
    Formula::of(&key("size"))
}
fn rect(width: Formula, h: f64) -> PlannedSketch {
    let path = PlannedProfile2d::Path {
        start: [mm(0.), mm(0.)],
        segments: vec![
            PlannedSegment2d::LineTo {
                x: width.clone(),
                y: mm(0.),
            },
            PlannedSegment2d::LineTo { x: width, y: mm(h) },
            PlannedSegment2d::LineTo {
                x: mm(0.),
                y: mm(h),
            },
        ],
        closed: true,
    };
    PlannedSketch::new(
        vec![],
        vec![],
        PlannedLoop::Profile2d(Box::new(path)),
        vec![],
    )
    .unwrap()
}
fn rectangle(x: f64, y: f64) -> k::Profile {
    k::Profile::new(k::Loop::rectangle(x, y, k::RectanglePosition::Corner(v2(0., 0.))).unwrap())
        .unwrap()
}
fn prism(z: f64, height: Formula) -> PlannedSolid {
    PlannedSolid::stock(Operand::Prism {
        on: PlannedPlane::xy_offset(mm(z)),
        sketch: rect(mm(20.), 18.),
        height,
    })
}
fn stock() -> Solid {
    k::extrude(&rectangle(20., 18.), 8., T)
        .unwrap()
        .named("stock")
        .unwrap()
}
fn edges(s: &Solid) -> k::ChosenEdges {
    let t = s.topology().unwrap();
    let found = t
        .find_edges(&k::EdgeFinder::new().at_distance(0., v3(10., 0., 8.)))
        .unwrap();
    t.pick_edges(found.as_slice().iter().copied()).unwrap()
}
fn letter(size: Formula) -> Outline<Planned> {
    Outline(PlannedDrawing::Text {
        font: Reference::new(&key("font")),
        words: Words::Fixed("H".into()),
        size,
        align: Default::default(),
    })
}
fn stops(all: [(f64, Formula); 2]) -> Vec<RadiusStop<Planned>> {
    all.map(|(share, radius)| RadiusStop {
        share: Number(n(share)),
        radius: Positive(radius),
    })
    .into()
}
fn with_font(sizes: Vec<(Key, Formula)>) -> Parameters {
    let font = ContentInput::Font(FontInput::new(FONT).unwrap());
    let sizes = Parameters::new(sizes).unwrap();
    sizes.with_content(key("font"), font).unwrap()
}
fn train(a: k::Assembly) -> Solid {
    let parts = a.placed_parts().unwrap();
    Solid::grouped(&parts.into_iter().map(|p| p.solid).collect::<Vec<_>>()).unwrap()
}
fn model(part: PlannedPart, parameters: Parameters) -> ParametricModel {
    ParametricModel::new(
        key("design"),
        ModelParts {
            parameters,
            parts: vec![part],
            ..Default::default()
        },
    )
    .unwrap()
}
fn verify(m: &ParametricModel, expected: Solid) {
    let built = m.rebuild().unwrap();
    same(&built.parts()[0].single_body().unwrap().solid, &expected);
}
fn same(actual: &Solid, expected: &Solid) {
    assert!((actual.volume() - expected.volume()).abs() < 1e-7);
    let (a, b) = (actual.bounds(), expected.bounds());
    assert!(a.low.distance_to(b.low) < 1e-8 && a.high.distance_to(b.high) < 1e-8);
}
pub(crate) fn cases(reopen: impl Fn(ParametricModel) -> ParametricModel) {
    let check = |label: &str, shape, edits, direct: fn(f64) -> Solid| {
        eprintln!("{label}");
        let part = PlannedPart::from_steps(key("part"), key("stock"), shape, edits);
        assert!(part.parameters().contains(&key("size")));
        let m = reopen(model(part, with_font(vec![(key("size"), mm(1.))])));
        verify(&m, direct(1.));
        let m = m
            .with_parameter_renamed(&key("size"), &key("changed"))
            .unwrap();
        let edited = m.with_parameter(&key("changed"), mm(1.25)).unwrap();
        verify(&edited, direct(1.25));
    };
    let pt = |x, y, z| Point([x, y, z].map(mm));
    let origin = pt(0., 0., 0.);
    check(
        "pipe",
        SolidOp::Sweep {
            outline: Outline(rect(mm(0.8), 0.6).into()),
            path: vec![Curve::Bent {
                corners: vec![origin.clone(), pt(0., 0., 10.), pt(10., 0., 10.)],
                radius: Positive(size() * 3.),
            }]
            .into(),
            frame: PathFrame::Steady {},
            twist: PathTwist::None {},
        },
        vec![],
        |s| {
            let r = s * 3.;
            let a = v3(0., 0., 10. - r);
            let b = v3(r, 0., 10.);
            let wire = k::Wire::joined(&[
                k::Wire::line(k::ORIGIN, a).unwrap(),
                k::Wire::tangent_arc(a, k::Direction::Z, b).unwrap(),
                k::Wire::line(b, v3(10., 0., 10.)).unwrap(),
            ])
            .unwrap();
            k::sweep(&rectangle(0.8, 0.6), &wire, &Default::default()).unwrap()
        },
    );
    check(
        "extrude",
        SolidOp::ExtrudeTo {
            area: Area(
                PlannedSection {
                    on: PlannedPlane::xy(),
                    sketch: rect(mm(4.), 4.),
                }
                .into(),
            ),
            target: prism(10., mm(6.)).into(),
            into: Distance(size()),
        },
        vec![],
        |s| {
            let target = k::extrude(&rectangle(20., 18.), 6., T)
                .unwrap()
                .moved(k::Affine::shift(v3(0., 0., 10.)))
                .unwrap();
            k::Drawing::from(rectangle(4., 4.))
                .on(k::Plane::named(k::PlaneName::Xy, 0.).unwrap())
                .extrude_to(&target, s, T)
                .unwrap()
        },
    );
    check(
        "sum",
        SolidOp::Minkowski {
            base: prism(0., size()).into(),
            tool: prism(0., mm(8.)).into(),
        },
        vec![],
        |s| {
            k::extrude(&rectangle(20., 18.), s, T)
                .unwrap()
                .minkowski(&stock())
                .unwrap()
        },
    );
    check(
        "bar",
        SolidOp::Bar {
            from: origin.clone(),
            to: pt(4., 0., 12.),
            radius: Positive(size()),
        },
        vec![],
        |s| k::rod(k::ORIGIN, v3(4., 0., 12.), s, T).unwrap(),
    );
    check(
        "frame",
        SolidOp::Frame {
            bars: [
                [origin, pt(10., 0., 0.)],
                [pt(10., 0., 0.), pt(10., 12., 0.)],
            ]
            .map(|[from, to]| FrameBar {
                from,
                to,
                radius: Positive(size()),
            })
            .into(),
            ball: None,
            several: false,
            trim: None,
        },
        vec![],
        |s| {
            k::frame(
                &[k::ORIGIN, v3(10., 0., 0.), v3(10., 12., 0.)],
                &[(0, 1), (1, 2)],
                k::BarRadius::Even(s),
                &Default::default(),
            )
            .unwrap()
        },
    );
    check(
        "roof",
        SolidOp::Roof {
            outline: Outline(rect(size() * 12., 10.).into()),
            angle: Turn(Formula::degrees(40.)),
        },
        vec![],
        |s| {
            k::Drawing::from(rectangle(s * 12., 10.))
                .roof(40., T)
                .unwrap()
        },
    );
    check(
        "gear",
        SolidOp::RackDrive {
            teeth: Count(n(20.)),
            rack: Count(n(12.)),
            module: Positive(mm(2.)),
            thickness: Positive(size() * 3.),
            backlash: Positive(mm(0.2)),
        },
        vec![],
        |s| {
            let g = k::external_gear(
                k::GearSpec {
                    flank_thinning: 0.1,
                    ..k::GearSpec::new(20, 2.)
                },
                s * 3.,
                Default::default(),
            )
            .unwrap();
            let rack = k::gear_rack(
                k::RackSpec {
                    flank_thinning: 0.1,
                    ..k::RackSpec::new(12, 2.)
                },
                s * 3.,
            )
            .unwrap();
            train(k::mesh_rack(&g, &rack).unwrap().assembly("gear").unwrap())
        },
    );
    check(
        "step",
        SolidOp::StepDrive {
            steps: Count(n(6.)),
            distance: Positive(size() * 50.),
            pin: Positive(mm(6.)),
        },
        vec![],
        |s| {
            train(
                k::geneva_drive(k::GenevaSpec::new(6, 50. * s, 6.))
                    .unwrap()
                    .assembly("step")
                    .unwrap(),
            )
        },
    );
    check(
        "planets",
        SolidOp::PlanetaryDrive {
            sun: Count(n(15.)),
            planet: Count(n(12.)),
            planets: Count(n(3.)),
            module: Positive(mm(3.)),
            thickness: Positive(size() * 5.),
            backlash: Positive(mm(0.2)),
        },
        vec![],
        |s| {
            train(
                k::planetary_gear(k::PlanetaryGearOptions {
                    backlash: 0.2,
                    ..k::PlanetaryGearOptions::new(k::PlanetarySpec::new(3., 15, 12, 3), 5. * s)
                })
                .unwrap()
                .assembly("train")
                .unwrap(),
            )
        },
    );
    let base = || prism(0., mm(8.));
    let one = |op| vec![(key("edit"), op)];
    let filter = || Edges(vec![PlannedEdgeFilter::At([10., 0., 8.].map(mm))]);
    check(
        "split",
        base(),
        one(SolidEdit::Split {
            plane: On(PlannedPlane::xy_offset(size())),
            positive: true,
        }),
        |s| {
            stock()
                .halved(k::Plane::named(k::PlaneName::Xy, s).unwrap())
                .unwrap()
                .front
                .unwrap()
        },
    );
    check(
        "round",
        base(),
        one(SolidEdit::FilletEach {
            rounds: vec![EdgeRounds {
                edges: filter(),
                radius: Positive(size()),
            }],
        }),
        |s| {
            let b = stock();
            b.fillet_each(
                &[k::EdgeRound {
                    edges: edges(&b),
                    radius: s,
                }],
                T,
            )
            .unwrap()
        },
    );
    check(
        "vary",
        base(),
        one(SolidEdit::VaryingFillet {
            edges: filter(),
            stops: stops([(0., size()), (1., mm(2.))]),
        }),
        |s| {
            let b = stock();
            b.fillet_varying(
                &edges(&b),
                &[
                    k::FilletStop {
                        share: 0.,
                        radius: s,
                    },
                    k::FilletStop {
                        share: 1.,
                        radius: 2.,
                    },
                ],
                T,
            )
            .unwrap()
        },
    );
    check(
        "uneven",
        base(),
        one(SolidEdit::UnevenChamfer {
            edges: filter(),
            reference: Face(FaceName::feature("stock").end()),
            on: Positive(size()),
            across: Positive(mm(2.)),
        }),
        |s| {
            let b = stock();
            b.chamfer(
                &edges(&b),
                k::ChamferSize::Uneven { on: s, across: 2. },
                Some(&b.choose_named(&FaceName::feature("stock").end()).unwrap()),
            )
            .unwrap()
        },
    );
    check(
        "remove",
        prism(0., size() * 8.),
        vec![
            (
                key("round"),
                SolidEdit::FilletEach {
                    rounds: vec![EdgeRounds {
                        edges: Edges(vec![PlannedEdgeFilter::At([mm(10.), mm(0.), size() * 8.])]),
                        radius: Positive(mm(1.)),
                    }],
                },
            ),
            (
                key("remove"),
                SolidEdit::RemoveFaces {
                    faces: vec![Face(FaceName::feature("round"))],
                },
            ),
        ],
        |s| {
            let b = k::extrude(&rectangle(20., 18.), 8. * s, T).unwrap();
            let round = b
                .fillet_each(
                    &[k::EdgeRound {
                        edges: b.edges_at(&[v3(10., 0., 8. * s)]).unwrap(),
                        radius: 1.,
                    }],
                    T,
                )
                .unwrap()
                .with_new_faces_named("round", &b)
                .unwrap();
            round
                .without_faces(&round.choose_named(&FaceName::feature("round")).unwrap())
                .unwrap()
        },
    );
    let on = || Skin {
        of: SkinSource::Current {},
        at: pt(4., 4., 8.),
        up: Way(PlannedDirection::Cardinal(CardinalAxis::PosY)),
        reach: SkinReach::Face,
    };
    let drawn = |side| {
        let detail = SurfaceDetail::Drawn {
            drawing: letter(size() * 6.),
            on: on(),
            side,
            depth: Positive(mm(1.)),
        };
        one(SolidEdit::Detail { detail })
    };
    check("raised", base(), drawn(DetailSide::Raised), |s| {
        letters(s, 0)
    });
    check("engraved", base(), drawn(DetailSide::Engraved), |s| {
        letters(s, 1)
    });
    check(
        "pierced",
        base(),
        one(SolidEdit::Detail {
            detail: SurfaceDetail::Pierced {
                drawing: letter(size() * 6.),
                on: on(),
            },
        }),
        |s| letters(s, 2),
    );
}
fn letters(s: f64, kind: u8) -> Solid {
    let b = stock();
    let skin = b.skin_at(v3(4., 4., 8.), k::Direction::Y).unwrap();
    let drawing = k::Font::parse(FONT)
        .unwrap()
        .draw(
            "H",
            &k::TextOptions {
                size: 6. * s,
                ..Default::default()
            },
        )
        .unwrap();
    match kind {
        0 => b.raised(drawing.profiles(), &skin, 1., T),
        1 => b.engraved(drawing.profiles(), &skin, 1., T),
        _ => b.pierced(drawing.profiles(), &skin, T),
    }
    .unwrap()
}
/// The three solids of a worm drive, which share their sizes
fn worms() -> ParametricModel {
    let of = |name| Formula::of(&key(name));
    let spec = PlannedWorm {
        starts: Count(of("starts")),
        measured: ToothPlane::Transverse,
        pressure_angle: Turn(Formula::degrees(25.)),
        hand: GearHand::Left,
        clearance: Number(n(0.2)),
        worm_bore: Some(Positive(of("bore"))),
        wheel_bore: Some(Positive(of("bore") + mm(1.))),
        ..PlannedWorm::new(n(30.), of("module"), mm(0.1), [mm(14.), mm(20.), mm(8.)])
    };
    let part = |(name, member)| {
        let spec = Box::new(spec.clone());
        let first = SolidOp::Worm { spec, member };
        PlannedPart::from_steps(key(name), key("teeth"), first, vec![])
    };
    let parts = [
        ("wheel", WormMember::Wheel),
        ("worm", WormMember::Worm),
        ("meshed", WormMember::MeshedWorm),
    ];
    let sizes = vec![
        (key("module"), mm(1.)),
        (key("bore"), mm(4.)),
        (key("starts"), n(3.)),
    ];
    let own = ModelParts {
        parameters: Parameters::new(sizes).unwrap(),
        parts: parts.map(part).into(),
        ..Default::default()
    };
    ParametricModel::new(key("drive"), own).unwrap()
}
/// Compares the worms with the kernel after each edit
pub(crate) fn worm_edits(reopen: impl Fn(ParametricModel) -> ParametricModel) {
    let direct = |[module, bore]: [f64; 2], starts| {
        let sizes = k::WormSizes {
            worm_diameter: 14.,
            worm_length: 20.,
            wheel_thickness: 8.,
        };
        let made = k::worm_drive(k::WormSpec {
            starts,
            plane: k::ToothPlane::Transverse,
            pressure_angle: 25.,
            hand: k::GearHand::Left,
            clearance: 0.2,
            flank_thinning: 0.05,
            worm_bore: Some(bore),
            wheel_bore: Some(bore + 1.),
            ..k::WormSpec::new(30, module, sizes)
        });
        let drive = made.unwrap().drive;
        let meshed = drive.second.clone().moved(drive.place.map()).unwrap();
        [drive.first, drive.second, meshed]
    };
    let mut m = reopen(worms());
    let mut before = [0.; 3];
    for (name, value, sizes, starts) in [
        ("module", mm(1.), [1., 4.], 3),
        ("module", mm(1.25), [1.25, 4.], 3),
        ("bore", mm(5.), [1.25, 5.], 3),
        ("starts", n(2.), [1.25, 5.], 2),
    ] {
        m = reopen(m.with_parameter(&key(name), value).unwrap());
        let built = m.rebuild().unwrap();
        for ((part, wanted), before) in built
            .parts()
            .iter()
            .zip(direct(sizes, starts))
            .zip(&mut before)
        {
            let own = &part.single_body().unwrap().solid;
            same(own, &wanted);
            assert_eq!(
                own.face_count(),
                wanted.face_count(),
                "{} {name}",
                part.name
            );
            assert!(
                (own.volume() - *before).abs() > 1e-3,
                "{} {name}",
                part.name
            );
            *before = own.volume();
        }
    }
}
pub(crate) fn printer(reopen: impl Fn(ParametricModel) -> ParametricModel) {
    let profile = Parameters::calibration(0.4, 0.2, 0.2, [-0.1, 0.1, 0.2, 0.4]).unwrap();
    let params = Parameters::for_printer(
        vec![
            (key("size"), mm(4.)),
            (
                key("diameter"),
                Formula::of(&key("hole")) + Formula::of(&key("gap")) * 2.,
            ),
        ],
        profile,
        vec![
            (key("hole"), Parameters::hole(size())),
            (key("gap"), Parameters::gap("sliding").unwrap()),
        ],
    )
    .unwrap();
    let part = PlannedPart::from_steps(
        key("part"),
        key("bar"),
        SolidOp::Bar {
            from: Point([0.; 3].map(mm)),
            to: Point([0., 0., 10.].map(mm)),
            radius: Positive(Formula::of(&key("diameter")) / 2.),
        },
        vec![],
    );
    let m = reopen(model(part, params));
    let rod = |d| k::rod(k::ORIGIN, v3(0., 0., 10.), d / 2., T).unwrap();
    verify(&m, rod(4.6));
    let m = m.with_parameter(&key("size"), mm(5.)).unwrap();
    verify(&m, rod(5.6));
    let other = Parameters::calibration(0.6, 0.3, 0.4, [0., 0.1, 0.3, 0.5]).unwrap();
    let m = reopen(m.with_printer(other).unwrap());
    verify(&m, rod(6.));
    assert_eq!(m.printer(), Some(other));
    assert!(m.with_parameter(&key("hole"), mm(2.)).is_err());
    assert!(Parameters::calibration(0.4, 0.2, 0., [0., 0.5, 0.2, 0.3]).is_err());
}
#[test]
fn direct() {
    cases(|m| m);
}
#[test]
fn worms_follow_their_sizes() {
    worm_edits(|m| m);
}
#[test]
fn calibration() {
    printer(|m| m);
}

#[test]
fn printer_equations_feed_existing_fcstd_features() {
    let profile = Parameters::calibration(0.4, 0.2, 0.2, [-0.1, 0.1, 0.2, 0.4]).unwrap();
    let rules = vec![
        (key("hole"), Parameters::hole(size())),
        (key("gap"), Parameters::gap("press").unwrap()),
    ];
    assert!(
        Parameters::for_printer(
            vec![(key("size"), Formula::of(&key("hole")))],
            profile,
            rules.clone()
        )
        .is_err()
    );
    let params = Parameters::for_printer(vec![(key("size"), mm(4.))], profile, rules).unwrap();
    let part = PlannedPart::single(
        key("block"),
        FirstFeature {
            name: key("base"),
            work: FirstWork::Pad {
                on: PlannedPlane::xy(),
                sketch: rect(mm(10.), 8.),
                height: Formula::of(&key("hole")) + Formula::of(&key("gap")),
                origin: StepOrigin::Authored,
            },
        },
        vec![],
    );
    let m = model(part, params)
        .with_output(PlannedOutput {
            name: key("native"),
            format: OutputFormat::FreeCad,
        })
        .unwrap();
    let renamed = m
        .with_parameter_renamed(&key("size"), &key("nominal"))
        .unwrap();
    let m = renamed
        .with_parameter(&key("nominal"), mm(6.))
        .unwrap()
        .with_printer(Parameters::calibration(0.6, 0.25, 0.4, [-0.2, 0.1, 0.3, 0.5]).unwrap())
        .unwrap();
    verify(&m, k::extrude(&rectangle(10., 8.), 6.2, T).unwrap());
    assert!(
        !m.rebuild()
            .unwrap()
            .write(&key("native"))
            .unwrap()
            .bytes
            .is_empty()
    );
}

#[test]
fn invalid_edits_fail_before_rebuild() {
    let initial = Parameters::new(vec![(key("size"), mm(1.))]).unwrap();
    let part = PlannedPart::from_steps(
        key("part"),
        key("base"),
        prism(0., mm(8.)),
        vec![(
            key("vary"),
            SolidEdit::VaryingFillet {
                edges: Edges(vec![]),
                stops: stops([(0., size()), (1., mm(1.))]),
            },
        )],
    );
    let m = model(part, initial);
    assert!(m.with_parameter(&key("size"), mm(-1.)).is_err());
    assert!(m.with_parameter(&key("size"), n(1.)).is_err());
    let is_model = |source, edits| {
        let part = PlannedPart::from_steps(key("part"), key("base"), source, edits);
        ParametricModel::new(
            key("design"),
            ModelParts {
                parts: vec![part],
                ..Default::default()
            },
        )
        .is_ok()
    };
    let invalid = |source, edits| assert!(!is_model(source, edits));
    let no_bars = SolidOp::Frame {
        bars: vec![],
        ball: None,
        several: false,
        trim: None,
    };
    invalid(no_bars, vec![]);
    let uneven_steps = SolidOp::StepDrive {
        steps: Count(n(4.5)),
        distance: Positive(mm(50.)),
        pin: Positive(mm(6.)),
    };
    invalid(uneven_steps, vec![]);
    let bad = |edit| invalid(prism(0., mm(8.)), vec![(key("bad"), edit)]);
    bad(SolidEdit::RemoveFaces {
        faces: vec![Face(FaceName::feature("missing"))],
    });
    // the letters need a font input, and no input takes a file without a font
    bad(SolidEdit::Detail {
        detail: SurfaceDetail::Pierced {
            drawing: letter(mm(4.)),
            on: Skin {
                of: SkinSource::Current {},
                at: Point([4., 4., 8.].map(mm)),
                up: Way(PlannedDirection::Cardinal(CardinalAxis::PosY)),
                reach: SkinReach::Face,
            },
        },
    });
    assert!(FontInput::new(&[][..]).is_err());

    let worms = worms();
    for (name, value) in [
        ("starts", n(0.)),
        ("starts", n(1.5)),
        ("bore", mm(0.)),
        ("module", n(1.)),
    ] {
        assert!(worms.with_parameter(&key(name), value).is_err(), "{name}");
    }
    let worm = |change: fn(&mut PlannedWorm)| {
        let sizes = [mm(14.), mm(20.), mm(8.)];
        let mut spec = Box::new(PlannedWorm::new(n(30.), mm(1.), mm(0.), sizes));
        change(&mut spec);
        let member = WormMember::Worm;
        SolidOp::Worm { spec, member }
    };
    assert!(is_model(worm(|_| ()), vec![]));
    invalid(worm(|own| own.wheel_teeth = Count(n(3.))), vec![]);
    invalid(
        worm(|own| own.pressure_angle = Turn(Formula::degrees(90.))),
        vec![],
    );
    invalid(worm(|own| own.clearance = Number(n(-0.1))), vec![]);
    invalid(worm(|own| own.backlash = Distance(mm(-0.1))), vec![]);
}
