//! Outlines with arcs, holes and computed corners

use super::*;
use feruscad_files::parametric::{PlannedProfile2d, PlannedSegment2d};

fn profile(own: PlannedProfile2d) -> PlannedLoop {
    PlannedLoop::Profile2d(Box::new(own))
}

fn rounded(center: &str, sizes: [Formula; 3]) -> PlannedLoop {
    let [width, height, radius] = sizes;
    PlannedLoop::RoundedRectangle {
        center: key(center),
        width,
        height,
        radius,
    }
}

/// A sketch with a point at each place
fn around(
    centers: &[(&str, [Formula; 2])],
    outline: PlannedLoop,
    holes: Vec<PlannedLoop>,
) -> PlannedSketch {
    let points = centers.iter().map(|(name, _)| PlannedPoint {
        name: key(name),
        near: v2(0., 0.),
    });
    let rules = centers.iter().map(|(name, [x, y])| PlannedRule::At {
        point: key(name),
        x: x.clone(),
        y: y.clone(),
    });
    PlannedSketch::new(points.collect(), rules.collect(), outline, holes).unwrap()
}

fn pad(on: PlannedPlane, sketch: PlannedSketch, height: Formula) -> FirstFeature {
    FirstFeature {
        name: key("stock"),
        work: FirstWork::Pad {
            on,
            sketch,
            height,
            origin: StepOrigin::Authored,
        },
    }
}

/// The ground, the same plane from below, and an upright plane with x along z
fn planes() -> [(&'static str, PlannedPlane); 3] {
    let zero = || [0., 0., 0.].map(mm);
    let facing =
        |way: [f64; 3]| PlannedPlane::facing(zero(), PlannedDirection::Vector(way.map(mm)));
    [
        ("up", PlannedPlane::xy()),
        ("down", facing([0., 0., -1.])),
        ("side", facing([0., 1., 0.])),
    ]
}

#[test]
fn rounded_rectangles_follow_their_sizes() {
    for (label, on) in planes() {
        let sketch = around(
            &[
                ("m", [of("away"), mm(3.)]),
                ("n", [of("away") + mm(5.), mm(4.)]),
            ],
            rounded("m", [of("wide"), of("deep"), of("round")]),
            vec![
                rounded("n", [mm(6.), mm(5.), of("round") / 2.]),
                PlannedLoop::Circle {
                    center: key("m"),
                    radius: mm(1.5),
                },
            ],
        );
        let model = part(
            pad(on, sketch, mm(4.)),
            vec![],
            vec![
                ("away", mm(0.)),
                ("wide", mm(24.)),
                ("deep", mm(16.)),
                ("round", mm(3.)),
            ],
        );
        assert_same(label, &model, "away", &[0., 6., -6.]);
        assert_same(label, &model, "wide", &[40.]);
        assert_same(label, &model, "deep", &[30.]);
        assert_same(label, &model, "round", &[1., 4.5]);
    }
}

#[test]
fn rounded_rectangles_turn_with_their_body() {
    let sketch = around(
        &[("m", [mm(8.), of("away")])],
        rounded("m", [of("wide"), mm(10.), mm(2.)]),
        vec![],
    );
    let model = part(
        pad(PlannedPlane::xy(), sketch, mm(4.)),
        vec![spun(CardinalAxis::PosZ, of("angle"))],
        vec![
            ("away", mm(0.)),
            ("wide", mm(20.)),
            ("angle", Formula::degrees(0.)),
        ],
    );
    assert_same("turned", &model, "angle", &[0., 30., 90., 200., -75.]);
    assert_same("turned", &model, "away", &[5., -5.]);
    assert_same("turned", &model, "wide", &[31.]);
}

#[test]
fn sharp_rounded_rectangles_have_four_lines() {
    let sketch = around(
        &[("m", [mm(0.), mm(0.)])],
        rounded("m", [of("wide"), mm(10.), mm(0.)]),
        vec![],
    );
    let model = part(
        pad(PlannedPlane::xy(), sketch, mm(4.)),
        vec![],
        vec![("wide", mm(20.))],
    );
    assert_same("sharp", &model, "wide", &[20., 9.]);
}

fn line(x: Formula, y: Formula) -> PlannedSegment2d {
    PlannedSegment2d::LineTo { x, y }
}

fn arc(through: [Formula; 2], x: Formula, y: Formula) -> PlannedSegment2d {
    PlannedSegment2d::ArcTo { through, x, y }
}

/// Lines with an arc that bulges out and one that goes in, in both directions around
fn wavy(is_clockwise: bool) -> PlannedLoop {
    let far = || of("far");
    let high = || of("high");
    let start = [of("away"), mm(0.)];
    let places = [
        (None, [of("away") + far(), mm(0.)]),
        (
            Some([of("away") + far() + high() / 2., high() / 2.]),
            [of("away") + far(), high()],
        ),
        (None, [of("away"), high()]),
        (
            Some([of("away") + of("dent"), high() / 2.]),
            [of("away"), mm(0.)],
        ),
    ];
    let segment = |through: Option<[Formula; 2]>, [x, y]: [Formula; 2]| match through {
        Some(through) => arc(through, x, y),
        None => line(x, y),
    };
    let segments = if is_clockwise {
        // from the end of each piece to its start
        let starts = [start.clone()]
            .into_iter()
            .chain(places.iter().map(|(_, at)| at.clone()));
        let pieces = starts.zip(places.clone());
        let mut pieces: Vec<_> = pieces.collect();
        pieces.reverse();
        pieces
            .into_iter()
            .map(|(from, (through, _))| segment(through, from))
            .collect()
    } else {
        places
            .into_iter()
            .map(|(through, at)| segment(through, at))
            .collect()
    };
    profile(PlannedProfile2d::Path {
        start,
        segments,
        closed: true,
    })
}

/// A slot along y whose last place says the start in other words, or another place that is there now
fn slot_back_to(last: [Formula; 2]) -> ParametricModel {
    let high = || of("long") / 2.;
    let segments = vec![
        arc([mm(0.), mm(0.) - high() - mm(3.)], mm(3.), mm(0.) - high()),
        line(mm(3.), high()),
        arc([mm(0.), high() + mm(3.)], mm(-3.), high()),
        line(last[0].clone(), last[1].clone()),
    ];
    let slot = profile(PlannedProfile2d::Path {
        start: [mm(-3.), mm(0.) - high()],
        segments,
        closed: true,
    });
    part(
        pad(PlannedPlane::xy(), around(&[], slot, vec![]), of("thick")),
        vec![],
        vec![("long", mm(20.)), ("other", mm(20.)), ("thick", mm(4.))],
    )
}

#[test]
fn a_path_ends_at_its_start_for_all_sizes_or_is_refused() {
    let turned = |of: fn(Formula) -> Formula| mm(3.) * of(Formula::degrees(180.));
    let same = [
        turned(Formula::cos),
        of("long") / 2. * Formula::number(-1.) + turned(Formula::sin),
    ];
    assert_same("slot", &slot_back_to(same), "long", &[12., 31.]);

    let apart = slot_back_to([mm(-3.), mm(0.) - of("other") / 2.]);
    let rebuilt = apart.rebuild().unwrap();
    let file = crate::write_fusion(&rebuilt, &key("part"), HistoryMode::Strict);
    let refused = format!("{:?}", file.unwrap_err());
    assert!(
        refused.contains("other sizes can take the two apart"),
        "{refused}"
    );
}

/// A slot along y with a parameter for its radius, and ends of two arcs each. It starts at one of the
/// joints of such an arc or at the end of a side
fn slot_of_quarters(is_split_at_start: bool) -> ParametricModel {
    let at = |is_upper: bool, degrees: f64| {
        let round =
            |turn: fn(Formula) -> Formula| of("wide") / 2. * turn(Formula::degrees(degrees));
        let middle = of("long") / 2. * Formula::number(if is_upper { 1. } else { -1. });
        [round(Formula::cos), middle + round(Formula::sin)]
    };
    let quarter = |is_upper, from: f64| {
        let [x, y] = at(is_upper, from + 90.);
        arc(at(is_upper, from + 45.), x, y)
    };
    let straight = |is_upper, degrees| {
        let [x, y] = at(is_upper, degrees);
        line(x, y)
    };
    let mut segments = vec![
        quarter(false, 180.),
        quarter(false, 270.),
        straight(true, 0.),
        quarter(true, 0.),
        quarter(true, 90.),
        straight(false, 180.),
    ];
    let mut start = at(false, 180.);
    if is_split_at_start {
        segments.rotate_left(1);
        start = at(false, 270.);
    }
    let slot = profile(PlannedProfile2d::Path {
        start,
        segments,
        closed: true,
    });
    part(
        pad(PlannedPlane::xy(), around(&[], slot, vec![]), of("thick")),
        vec![],
        vec![("long", mm(20.)), ("wide", mm(8.)), ("thick", mm(4.))],
    )
}

#[test]
fn arcs_along_one_circle_make_one_wall() {
    for is_split_at_start in [false, true] {
        let model = slot_of_quarters(is_split_at_start);
        assert_near("quarters", &model, ("long", &[12., 31.]), 1e-3);
        assert_near("quarters", &model, ("wide", &[5., 11.]), 1e-3);
    }
}

#[test]
fn paths_follow_their_places() {
    for (label, on) in planes() {
        for is_clockwise in [false, true] {
            let wave = pad(
                on.clone(),
                around(&[], wavy(is_clockwise), vec![]),
                of("thick"),
            );
            let limits = vec![
                (of("dent"), Limit::Greater, mm(0.)),
                (of("high"), Limit::Greater, mm(0.)),
            ];
            let model = limited(
                (wave, vec![]),
                vec![
                    ("away", mm(0.)),
                    ("far", mm(20.)),
                    ("high", mm(12.)),
                    ("dent", mm(3.)),
                    ("thick", mm(4.)),
                ],
                limits,
            );
            let label = format!("{label}, clockwise: {is_clockwise}");
            assert_same(&label, &model, "away", &[0., 7., -7.]);
            assert_same(&label, &model, "far", &[26.]);
            assert_same(&label, &model, "high", &[9., 15.]);
            assert_same(&label, &model, "dent", &[1., 5.]);
            assert_same(&label, &model, "thick", &[6.]);
        }
    }
}

#[test]
fn a_path_closes_itself_with_a_line() {
    let half_disc = profile(PlannedProfile2d::Path {
        start: [mm(-8.), mm(0.)],
        segments: vec![arc([mm(0.), of("high")], mm(8.), mm(0.))],
        closed: true,
    });
    let model = limited(
        (
            pad(PlannedPlane::xy(), around(&[], half_disc, vec![]), mm(4.)),
            vec![spun(CardinalAxis::PosZ, of("angle"))],
        ),
        vec![("high", mm(5.)), ("angle", Formula::degrees(0.))],
        vec![(of("high"), Limit::Greater, mm(0.))],
    );
    assert_same("segment", &model, "high", &[5., 8., 12.]);
    assert_same("segment", &model, "angle", &[25., -140.]);
}

#[test]
fn slots_follow_their_ends() {
    for (label, on) in planes() {
        let slot = profile(PlannedProfile2d::Slot {
            from: [of("left"), mm(0.)],
            to: [mm(14.), of("lift")],
            width: of("wide"),
        });
        let model = limited(
            (pad(on, around(&[], slot, vec![]), mm(4.)), vec![]),
            vec![("left", mm(0.)), ("lift", mm(0.)), ("wide", mm(6.))],
            vec![(of("left"), Limit::Less, mm(14.))],
        );
        assert_same(label, &model, "left", &[0., -5., 5.]);
        assert_same(label, &model, "lift", &[8., -8.]);
        assert_same(label, &model, "wide", &[9.]);
    }
}

#[test]
fn regular_polygons_follow_radius_and_rotation() {
    for (label, on) in planes() {
        for sides in [3., 6., 7.] {
            let polygon = |rotation| {
                profile(PlannedProfile2d::RegularPolygon {
                    center: [of("away"), mm(2.)],
                    radius: of("far"),
                    sides: Formula::number(sides),
                    rotation,
                })
            };
            let sizes = || {
                vec![
                    ("away", mm(0.)),
                    ("far", mm(9.)),
                    ("angle", Formula::degrees(0.)),
                ]
            };
            let build = |rotation| {
                let sketch = around(&[], polygon(rotation), vec![]);
                part(pad(on.clone(), sketch, mm(4.)), vec![], sizes())
            };
            let label = format!("{label}, {sides} sides");
            let fixed = build(Formula::degrees(0.));
            assert_same(&label, &fixed, "far", &[9., 13.]);
            assert_same(&label, &fixed, "away", &[4., -4.]);
            let driven = build(of("angle"));
            assert_same(&label, &driven, "angle", &[0., 20., -100.]);
            assert_same(&label, &driven, "far", &[13.]);
        }
    }
}

#[test]
fn pockets_follow_outlines_with_arcs_and_islands() {
    let slab = || square(60.);
    let island = || PlannedLoop::Circle {
        center: key("m"),
        radius: of("post"),
    };
    let ring = || {
        around(
            &[("m", [of("away"), mm(0.)])],
            rounded("m", [mm(24.), of("deep"), mm(3.)]),
            vec![island()],
        )
    };
    let whole = || {
        around(
            &[("m", [of("away"), mm(0.)])],
            rounded("m", [mm(24.), of("deep"), mm(3.)]),
            vec![],
        )
    };
    let sizes = || {
        vec![
            ("away", mm(0.)),
            ("deep", mm(16.)),
            ("post", mm(4.)),
            ("thick", mm(6.)),
        ]
    };
    let top = || PlannedPlane::xy_offset(of("thick"));
    for (label, sketch, depth) in [
        ("blind ring", ring(), Depth::Blind(mm(2.))),
        ("blind pocket", whole(), Depth::Blind(mm(2.))),
        ("opening", whole(), Depth::Through),
    ] {
        let model = part(
            pad(PlannedPlane::xy(), slab(), of("thick")),
            vec![pocket(top(), sketch, depth)],
            sizes(),
        );
        assert_same(label, &model, "away", &[0., 6., -6.]);
        assert_same(label, &model, "deep", &[22.]);
        assert_same(label, &model, "thick", &[9.]);
        if label == "blind ring" {
            assert_same(label, &model, "post", &[2.]);
        }
    }
}
