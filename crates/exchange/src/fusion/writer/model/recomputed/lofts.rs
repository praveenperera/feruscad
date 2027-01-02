//! Lofts between parallel sections, exported once and then edited

use super::super::super::verify::likeness;
use super::*;
use crate::brep::same_surface;
use feruscad_files::parametric::{
    PlannedProfile2d, PlannedSection, PlannedSegment2d, PlannedShape,
};
use feruscad_kernel::V3;
use feruscad_kernel::trig::sin_cos;

/// A square with a driven side, turned by degrees around a place
fn turned(side: &str, now: f64, turn: f64, [x, y]: [f64; 2]) -> PlannedSketch {
    let names = ["a", "b", "c", "d"].map(key);
    let (mut points, mut rules) = (Vec::new(), Vec::new());
    for (name, angle) in names.iter().zip([45., 135., 225., 315.]) {
        let (sin, cos) = sin_cos(f64::to_radians(angle + turn));
        let way = [cos, sin].map(|own| own * 0.5_f64.sqrt());
        points.push(PlannedPoint {
            name: name.clone(),
            near: v2(x + way[0] * now, y + way[1] * now),
        });
        rules.push(PlannedRule::At {
            point: name.clone(),
            x: mm(x) + of(side) * way[0],
            y: mm(y) + of(side) * way[1],
        });
    }
    PlannedSketch::new(points, rules, PlannedLoop::Polygon(names.into()), vec![]).unwrap()
}

fn lofted(sizes: &[(&str, f64)], sections: Vec<(PlannedPlane, PlannedSketch)>) -> ParametricModel {
    let sizes = sizes.iter().map(|&(name, value)| (key(name), mm(value)));
    let sections = sections.into_iter();
    let sections = sections.map(|(on, sketch)| PlannedSection { on, sketch });
    let first = FirstFeature {
        name: key("stock"),
        work: FirstWork::Shape(PlannedShape::Loft {
            sections: sections.collect(),
        }),
    };
    ParametricModel::new(
        key("design"),
        ModelParts {
            parameters: Parameters::new(sizes.collect()).unwrap(),
            parts: vec![PlannedPart::single(key("part"), first, vec![])],
            ..Default::default()
        },
    )
    .unwrap()
}

/// The corners of each piece of each straight wall between two sections, in their order around it.
/// They say all about it
fn cells(solid: &Solid) -> Vec<[V3; 4]> {
    let topology = solid.topology().unwrap();
    let mut cells = Vec::new();
    for (own, _) in topology.faces().iter().filter_map(|face| face.spline()) {
        assert_eq!([own.u_degree(), own.v_degree()], [1, 1]);
        assert!(!own.is_rational());
        for rows in own.control_rows().windows(2) {
            for (low, high) in rows[0].windows(2).zip(rows[1].windows(2)) {
                cells.push([low[0], low[1], high[1], high[0]]);
            }
        }
    }
    cells
}

fn is_same_cell(a: &[V3; 4], b: &[V3; 4]) -> bool {
    let is_near = |n: usize, m: usize| a[n].distance_to(b[m % 4]) < 1e-6;
    (0..4).any(|from| {
        (0..4).all(|n| is_near(n, from + n)) || (0..4).all(|n| is_near(n, from + 4 - n))
    })
}

/// Fails unless both solids have the same surfaces and edges. The source has one wall over all
/// sections where the file has one for each two, so their pieces are compared
fn assert_same(label: &str, source: &Solid, file: &Solid) {
    let (a, b) = (source.topology().unwrap(), file.topology().unwrap());
    assert_eq!(a.faces().len(), b.faces().len(), "{label}: faces");
    assert_eq!(a.edges().len(), b.edges().len(), "{label}: edges");
    assert_eq!(a.vertices().len(), b.vertices().len(), "{label}: corners");
    for face in a.faces().iter().filter(|own| own.spline().is_none()) {
        let is_there = b.faces().iter().any(|own| same_surface(face, own));
        assert!(is_there, "{label}: the file lacks {:?}", face.surface());
    }
    for edge in a.edges().iter() {
        let ends = [edge.start(), edge.end()];
        let is_there = b.edges().iter().any(|own| {
            let is_at =
                |a: V3, b: V3| ends[0].distance_to(a) < 1e-6 && ends[1].distance_to(b) < 1e-6;
            is_at(own.start(), own.end()) || is_at(own.end(), own.start())
        });
        assert!(is_there, "{label}: the file lacks the edge {ends:?}");
    }
    // each face of the source has the whole wall, so it states a piece more than once
    let (a, b) = (cells(source), cells(file));
    for (own, other) in [(&a, &b), (&b, &a)] {
        for cell in own {
            let is_there = other.iter().any(|own| is_same_cell(cell, own));
            assert!(is_there, "{label}: only one has the wall {cell:?}");
        }
    }
    likeness(source, file).unwrap_or_else(|why| panic!("{label}: {why:?}"));
}

/// Replays one export with each other value
fn assert_replays(model: &ParametricModel, edits: &[(&str, f64)]) {
    for &(name, value) in edits {
        let [source, file] = after(model, name, value);
        assert_same(&format!("{name} = {value}"), &source, &file);
    }
}

fn regular(center: [Formula; 2], radius: Formula, rotation: Formula) -> PlannedSketch {
    let own = PlannedLoop::Profile2d(Box::new(PlannedProfile2d::RegularPolygon {
        center,
        radius,
        sides: Formula::number(5.),
        rotation,
    }));
    PlannedSketch::new(vec![], vec![], own, vec![]).unwrap()
}

fn high(offset: Formula) -> PlannedPlane {
    PlannedPlane::xy_offset(offset)
}

#[test]
fn a_turned_tower_follows_its_levels_and_sides() {
    let sizes = [
        ("base", 40.),
        ("middle", 30.),
        ("top", 20.),
        ("lift", 15.),
        ("rise", 25.),
    ];
    let sections = vec![
        (PlannedPlane::xy(), turned("base", 40., 0., [0., 0.])),
        (high(of("lift")), turned("middle", 30., 15., [2., 1.])),
        (
            high(of("lift") + of("rise")),
            turned("top", 20., 30., [5., 3.]),
        ),
    ];
    let edits = [
        ("lift", 22.),
        ("lift", 4.),
        ("rise", 60.),
        ("top", 14.),
        ("top", 70.),
        ("middle", 55.),
        ("base", 12.),
    ];
    assert_replays(&lofted(&sizes, sections), &edits);
}

#[test]
fn a_loft_keeps_the_relations_of_all_sections() {
    let sizes = [("a", 30.), ("b", 20.)];
    let sections = vec![
        (PlannedPlane::xy(), turned("a", 30., 0., [0., 0.])),
        (high(mm(12.)), turned("b", 20., 10., [0., 2.])),
    ];
    let rebuilt = lofted(&sizes, sections).rebuild().unwrap();
    let file = crate::write_fusion(&rebuilt, &key("part"), HistoryMode::Strict).unwrap();
    let relations = file.transfers.iter();
    let relations = relations.filter(|own| own.property == "constraint");
    let reasons: Vec<_> = relations.map(|own| own.reason).collect();
    assert_eq!(reasons, ["sketch_relation"; 8]);
}

#[test]
fn a_loft_goes_down_or_sideways() {
    let sizes = [("a", 30.), ("b", 20.), ("deep", 12.), ("on", 18.)];
    let edits = [("a", 18.), ("b", 33.), ("deep", 5.), ("on", 40.)];
    let around = |plane: &dyn Fn(Formula) -> PlannedPlane| {
        vec![
            (plane(mm(2.)), turned("a", 30., 0., [1., 0.])),
            (plane(mm(2.) - of("deep")), turned("b", 20., 10., [0., 2.])),
            (
                plane(mm(2.) - of("deep") - of("on")),
                turned("a", 30., 20., [3., 0.]),
            ),
        ]
    };
    assert_replays(&lofted(&sizes, around(&high)), &edits);
    let side = |far: Formula| {
        let way = PlannedDirection::Vector([mm(1.), mm(0.), mm(0.)]);
        PlannedPlane::facing([far, mm(4.), mm(-3.)], way)
    };
    assert_replays(&lofted(&sizes, around(&side)), &edits);
}

#[test]
fn polygons_follow_their_radius_angle_and_center() {
    let sizes = [("wide", 20.), ("away", 6.), ("lift", 10.)];
    let sections = vec![
        (
            PlannedPlane::xy(),
            regular([mm(0.), mm(0.)], of("wide"), Formula::degrees(0.)),
        ),
        (
            high(of("lift")),
            regular([of("away"), mm(0.)], of("wide") / 2., Formula::degrees(12.)),
        ),
        (
            high(of("lift") * 2.),
            regular([of("away"), of("away")], mm(14.), Formula::degrees(20.)),
        ),
    ];
    let edits = [("wide", 31.), ("wide", 9.), ("away", 1.), ("lift", 25.)];
    assert_replays(&lofted(&sizes, sections), &edits);
}

#[test]
fn a_loft_between_circles_on_one_axis_is_a_cone() {
    let round = |radius: Formula| {
        let own = circle(1.);
        PlannedSketch::new(
            own.points().to_vec(),
            own.rules().to_vec(),
            PlannedLoop::Circle {
                center: key("m"),
                radius,
            },
            vec![],
        )
        .unwrap()
    };
    let sizes = [("wide", 20.), ("lift", 10.)];
    let sections = vec![
        (PlannedPlane::xy(), round(of("wide"))),
        (high(of("lift")), round(of("wide") / 4. + mm(3.))),
    ];
    let edits = [("wide", 30.), ("lift", 4.)];
    assert_replays(&lofted(&sizes, sections), &edits);
}

#[test]
fn a_drawn_path_and_a_rectangle_keep_their_edges() {
    let way = [[-6., -4.], [7., -4.], [7., 5.], [-6., 5.]];
    let place = |[x, y]: [f64; 2]| [of("wide") * (x / 10.), of("wide") * (y / 10.)];
    let [start, others @ ..] = way;
    let path = PlannedLoop::Profile2d(Box::new(PlannedProfile2d::Path {
        start: place(start),
        segments: others
            .map(|at| {
                let [x, y] = place(at);
                PlannedSegment2d::LineTo { x, y }
            })
            .to_vec(),
        closed: true,
    }));
    let own = circle(1.);
    let rectangle = PlannedLoop::RoundedRectangle {
        center: key("m"),
        width: of("wide"),
        height: mm(9.),
        radius: mm(0.),
    };
    let sections = vec![
        (
            PlannedPlane::xy(),
            PlannedSketch::new(vec![], vec![], path, vec![]).unwrap(),
        ),
        (
            high(mm(9.)),
            PlannedSketch::new(
                own.points().to_vec(),
                own.rules().to_vec(),
                rectangle,
                vec![],
            )
            .unwrap(),
        ),
    ];
    let edits = [("wide", 12.), ("wide", 35.)];
    assert_replays(&lofted(&[("wide", 20.)], sections), &edits);
}

#[test]
fn a_section_crosses_the_origin() {
    let sizes = [("away", 20.), ("lift", 10.)];
    let place = |far: f64| {
        regular(
            [of("away") - mm(far), of("away") - mm(30.)],
            mm(6.),
            Formula::degrees(far),
        )
    };
    let sections = vec![
        (PlannedPlane::xy(), place(0.)),
        (high(of("lift")), place(3.)),
    ];
    let edits = [("away", -25.), ("away", 6.), ("away", 45.)];
    assert_replays(&lofted(&sizes, sections), &edits);
}
