//! Independent kernel comparisons shared with project archive tests.
use PlannedPart as P;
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
fn prism(z: f64, height: Formula) -> Operand {
    Operand::Prism {
        on: PlannedPlane::xy_offset(mm(z)),
        sketch: rect(mm(20.), 18.),
        height,
    }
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
fn train(a: k::Assembly) -> Solid {
    let parts = a.placed_parts().unwrap();
    Solid::grouped(&parts.into_iter().map(|p| p.solid).collect::<Vec<_>>()).unwrap()
}
fn model(part: P, parameters: Parameters) -> ParametricModel {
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
    let actual = &built.parts()[0].single_body().unwrap().solid;
    assert!((actual.volume() - expected.volume()).abs() < 1e-7);
    let (a, b) = (actual.bounds(), expected.bounds());
    assert!(a.low.distance_to(b.low) < 1e-8 && a.high.distance_to(b.high) < 1e-8);
}
pub(crate) fn cases(reopen: impl Fn(ParametricModel) -> ParametricModel) {
    let check = |label: &str, shape, edits, direct: fn(f64) -> Solid| {
        eprintln!("{label}");
        let part = P::wave2e(key("part"), key("stock"), shape, edits);
        assert!(part.parameters().contains(&key("size")));
        let m = reopen(model(
            part,
            Parameters::new(vec![(key("size"), mm(1.))]).unwrap(),
        ));
        verify(&m, direct(1.));
        let m = m
            .with_parameter_renamed(&key("size"), &key("changed"))
            .unwrap();
        let edited = m.with_parameter(&key("changed"), mm(1.25)).unwrap();
        verify(&edited, direct(1.25));
    };
    let pt = |x, y, z| [x, y, z].map(mm);
    let origin = pt(0., 0., 0.);
    check(
        "pipe",
        P::rounded_pipe(
            vec![origin.clone(), pt(0., 0., 10.), pt(10., 0., 10.)],
            size() * 3.,
            rect(mm(0.8), 0.6),
        ),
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
        P::extrude_to(
            PlannedPlane::xy(),
            rect(mm(4.), 4.),
            prism(10., mm(6.)),
            size(),
        ),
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
        P::minkowski(prism(0., size()), prism(0., mm(8.))),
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
        P::bar(origin.clone(), pt(4., 0., 12.), size()),
        vec![],
        |s| k::rod(k::ORIGIN, v3(4., 0., 12.), s, T).unwrap(),
    );
    check(
        "frame",
        P::frame(
            vec![origin, pt(10., 0., 0.), pt(10., 12., 0.)],
            vec![(0, 1), (1, 2)],
            size(),
        ),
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
        P::roof(rect(size() * 12., 10.), Formula::degrees(40.)),
        vec![],
        |s| {
            k::Drawing::from(rectangle(s * 12., 10.))
                .roof(40., T)
                .unwrap()
        },
    );
    check(
        "gear",
        P::gear_drive(n(20.), n(12.), mm(2.), size() * 3., mm(0.2)),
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
        P::step_drive(n(6.), size() * 50., mm(6.)),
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
        P::planetary_gears(n(15.), n(12.), n(3.), mm(3.), size() * 5., mm(0.2)),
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
    let base = || P::stock(prism(0., mm(8.)));
    let one = |op| vec![(key("edit"), op)];
    let filter = || vec![PlannedEdgeFilter::At(pt(10., 0., 8.))];
    check(
        "split",
        base(),
        one(P::split(PlannedPlane::xy_offset(size()), true)),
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
        one(P::fillet_each(vec![(filter(), size())])),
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
        one(P::varying_fillet(
            filter(),
            vec![(n(0.), size()), (n(1.), mm(2.))],
        )),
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
        one(P::uneven_chamfer(
            filter(),
            FaceName::feature("stock").end(),
            size(),
            mm(2.),
        )),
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
        P::stock(prism(0., size() * 8.)),
        vec![
            (
                key("round"),
                P::fillet_each(vec![(
                    vec![PlannedEdgeFilter::At([mm(10.), mm(0.), size() * 8.])],
                    mm(1.),
                )]),
            ),
            (
                key("remove"),
                P::remove_faces(vec![FaceName::feature("round")]),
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
    let plane = || {
        PlannedPlane::facing(
            pt(4., 4., 8.),
            PlannedDirection::Cardinal(CardinalAxis::PosZ),
        )
    };
    check(
        "raised",
        base(),
        one(P::raised(
            "H".into(),
            FONT.to_vec(),
            size() * 6.,
            mm(1.),
            plane(),
        )),
        |s| letters(s, 0),
    );
    check(
        "engraved",
        base(),
        one(P::engraved(
            "H".into(),
            FONT.to_vec(),
            size() * 6.,
            mm(1.),
            plane(),
        )),
        |s| letters(s, 1),
    );
    check(
        "pierced",
        base(),
        one(P::pierced("H".into(), FONT.to_vec(), size() * 6., plane())),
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
    let part = P::wave2e(
        key("part"),
        key("bar"),
        P::bar(
            [0.; 3].map(mm),
            [0., 0., 10.].map(mm),
            Formula::of(&key("diameter")) / 2.,
        ),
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
    let part = P::single(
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
    let part = P::wave2e(
        key("part"),
        key("base"),
        P::stock(prism(0., mm(8.))),
        vec![(
            key("vary"),
            P::varying_fillet(vec![], vec![(n(0.), size()), (n(1.), mm(1.))]),
        )],
    );
    let m = model(part, initial);
    assert!(m.with_parameter(&key("size"), mm(-1.)).is_err());
    assert!(m.with_parameter(&key("size"), n(1.)).is_err());
    let invalid = |source, edits| {
        let part = P::wave2e(key("part"), key("base"), source, edits);
        assert!(
            ParametricModel::new(
                key("design"),
                ModelParts {
                    parts: vec![part],
                    ..Default::default()
                }
            )
            .is_err()
        );
    };
    invalid(
        P::frame(vec![[0.; 3].map(mm)], vec![(0, 1)], mm(1.)),
        vec![],
    );
    invalid(P::step_drive(n(4.5), mm(50.), mm(6.)), vec![]);
    invalid(
        P::stock(prism(0., mm(8.))),
        vec![(
            key("bad"),
            P::remove_faces(vec![FaceName::feature("missing")]),
        )],
    );
    invalid(
        P::stock(prism(0., mm(8.))),
        vec![(
            key("bad"),
            P::pierced("H".into(), vec![], mm(4.), PlannedPlane::xy()),
        )],
    );
}
