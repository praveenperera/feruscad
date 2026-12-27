use std::f64::consts::PI;

use super::ExactSheet;
use crate::affine::Affine;
use crate::curve::CurveKind;
use crate::drawing::Drawing;
use crate::path::{Loop, RectanglePosition};
use crate::plane::{Axis, Direction, Plane, PlaneName};
use crate::primitive::{
    BoxPosition, RingOptions, RoundOptions, block, cone, cylinder, sphere, torus,
};
use crate::profile::Profile;
use crate::solid::Solid;
use crate::tolerance::Tolerance;
use crate::trig::{acos, sin_cos_degrees};
use crate::vector::{ORIGIN, V3, v2, v3};

fn level(z: f64) -> Plane {
    Plane::named(PlaneName::Xy, z).unwrap()
}

fn near(found: f64, wanted: f64, within: f64) {
    assert!((found - wanted).abs() <= within, "{found} and not {wanted}");
}

fn rod(radius: f64, height: f64, at: V3) -> Solid {
    let options = RoundOptions {
        at,
        ..RoundOptions::default()
    };
    cylinder(radius, height, options).unwrap()
}

/// How many lines, arcs of circles, arcs of ellipses and Beziers there are
fn kinds(d: &Drawing) -> [usize; 4] {
    let mut out = [0; 4];
    for c in d.loops().flat_map(Loop::curves) {
        out[match c.kind() {
            CurveKind::Line => 0,
            CurveKind::Circle => 1,
            CurveKind::Ellipse => 2,
            CurveKind::Bezier => 3,
        }] += 1;
    }
    out
}

/// The ends of the curves lie on them, and each curve starts where the last one ends
fn hangs_together(d: &Drawing) {
    for l in d.loops() {
        let next = l.curves().iter().cycle().skip(1);
        for (c, next) in l.curves().iter().zip(next) {
            assert_eq!(c.to_point(), next.from_point());
            near((c.raw(0.0) - c.from_point()).len(), 0.0, 1e-9);
            near((c.raw(1.0) - c.to_point()).len(), 0.0, 1e-9);
        }
    }
}

/// A plate with round corners, four screw holes and a slot
fn plate() -> Drawing {
    let outline =
        Loop::rounded_rectangle(80.0, 50.0, 6.0, RectanglePosition::Center(v2(0.0, 0.0))).unwrap();
    let hole = |x: f64, y: f64| {
        let by = crate::affine::Affine2::shift(x, y);
        Loop::circle(2.25).unwrap().moved(by).unwrap()
    };
    let slot =
        Loop::rounded_rectangle(20.0, 6.0, 3.0, RectanglePosition::Center(v2(0.0, 0.0))).unwrap();
    let holes = vec![
        hole(-32.0, -17.0),
        hole(32.0, -17.0),
        hole(32.0, 17.0),
        hole(-32.0, 17.0),
        slot,
    ];
    Profile::with_holes(outline, holes).unwrap().into()
}

fn is_plate(found: &ExactSheet) {
    let d = found.sheet.drawing();
    assert_eq!(found.faceted, 0);
    // four corners, two halves for each hole and two ends of the slot
    assert_eq!(kinds(d), [6, 14, 0, 0]);
    near(d.area(), plate().area(), 1e-8);
    near(d.edge_length(), plate().edge_length(), 1e-8);
    hangs_together(d);
}

#[test]
fn a_plate_gives_back_the_drawing_that_it_was_made_of() {
    let ground = level(0.0);
    let solid = plate()
        .on(ground)
        .extrude(4.0, Tolerance::STANDARD)
        .unwrap();
    is_plate(&solid.exact_section(level(1.7)).unwrap().unwrap());
    // the underside lies on this plane, so the solid is cut
    let foot = block(v3(60.0, 5.0, 3.0), BoxPosition::Center(v3(0.0, 12.0, -1.5))).unwrap();
    let footed = solid.union(&foot).unwrap();
    assert!(footed.plain_section(ground).is_none());
    is_plate(&footed.exact_section(ground).unwrap().unwrap());
    is_plate(&solid.exact_shadow(ground).unwrap());
    // the facets alone have less than the holes take away
    let facets = solid.section(level(1.7)).unwrap().unwrap();
    assert!((facets.drawing().area() - plate().area()).abs() > 1e-3);

    let tilt = Affine::turn_x(33.0).then(Affine::turn_z(17.0));
    let tilt = tilt.then(Affine {
        origin: v3(7.0, -3.0, 11.0),
        ..Affine::turn_z(0.0)
    });
    let leaning = solid.moved(tilt).unwrap();
    is_plate(
        &leaning
            .exact_section(level(1.7).moved(tilt).unwrap())
            .unwrap()
            .unwrap(),
    );
    is_plate(&leaning.exact_shadow(ground.moved(tilt).unwrap()).unwrap());
}

#[test]
fn a_hole_through_an_edge_ends_where_its_circle_meets_the_edge() {
    let holed = block(v3(20.0, 10.0, 5.0), BoxPosition::Center(ORIGIN))
        .unwrap()
        .cut(&rod(3.0, 20.0, v3(1.0, 4.0, -10.0)))
        .unwrap()
        .cut(&rod(3.0, 20.0, v3(4.0, 4.5, -10.0)))
        .unwrap();
    for found in [
        holed.exact_section(level(0.3)).unwrap().unwrap(),
        holed.exact_shadow(level(0.0)).unwrap(),
    ] {
        let d = found.sheet.drawing();
        assert_eq!((found.faceted, kinds(d)), (0, [5, 2, 0, 0]));
        hangs_together(d);
        let corners: Vec<_> = d.loops().flat_map(Loop::curves).collect();
        let has = |x: f64, y: f64| {
            let at = v2(x, y);
            corners.iter().any(|c| (c.from_point() - at).len() < 1e-9)
        };
        assert!(has(1.0 - 8f64.sqrt(), 5.0), "{corners:?}");
        assert!(has(4.0 + 8.75f64.sqrt(), 5.0), "{corners:?}");
    }
}

#[test]
fn round_solids_show_circles_and_ellipses() {
    let slanted = Plane::new(
        v3(0.0, 0.0, 10.0),
        Direction::X,
        Direction::new(v3(0.0, -1.0, 1.0)).unwrap(),
    )
    .unwrap();
    let found = rod(4.0, 20.0, ORIGIN)
        .exact_section(slanted)
        .unwrap()
        .unwrap();
    assert_eq!(
        (found.faceted, kinds(found.sheet.drawing())),
        (0, [0, 0, 2, 0])
    );
    near(found.sheet.drawing().area(), 16.0 * PI * 2f64.sqrt(), 1e-8);
    // two flats and the slant of the ellipse through one end of the rod
    let through = slanted.at(v3(0.0, 2.0, 0.0)).unwrap();
    let found = rod(4.0, 20.0, ORIGIN)
        .exact_section(through)
        .unwrap()
        .unwrap();
    assert_eq!(
        (found.faceted, kinds(found.sheet.drawing())),
        (0, [1, 0, 1, 0])
    );
    hangs_together(found.sheet.drawing());

    let ball = sphere(5.0, RingOptions::default()).unwrap();
    let ring = torus(6.0, 1.5, RingOptions::default()).unwrap();
    let tip = cone(5.0, 2.0, 6.0, RoundOptions::default()).unwrap();
    let bowl = Loop::ellipse(5.0, 3.0)
        .unwrap()
        .moved(crate::affine::Affine2::shift(9.0, 0.0));
    let bowl = Drawing::from(Profile::new(bowl.unwrap()).unwrap())
        .on(Plane::named(PlaneName::Xz, 0.0).unwrap())
        .revolve(Axis::default(), 360.0, Tolerance::STANDARD)
        .unwrap();
    let wide = 5.0 * (1.0 - 1.0 / 9.0f64).sqrt();
    for (solid, z, area) in [
        (&ball, 3.0, 16.0 * PI),
        (&ring, 0.9, PI * (7.2 * 7.2 - 4.8 * 4.8)),
        (&tip, 2.0, 16.0 * PI),
        (&bowl, 1.0, PI * 36.0 * wide),
    ] {
        let found = solid.exact_section(level(z)).unwrap().unwrap();
        assert_eq!(found.faceted, 0, "{area}");
        near(found.sheet.drawing().area(), area, 1e-8);
    }
    for (solid, area) in [
        (&ball, 25.0 * PI),
        (&ring, PI * (7.5 * 7.5 - 4.5 * 4.5)),
        (&tip, 25.0 * PI),
    ] {
        let found = solid.exact_shadow(level(0.0)).unwrap();
        assert_eq!(found.faceted, 0, "{area}");
        near(found.sheet.drawing().area(), area, 1e-8);
    }
}

#[test]
fn a_curve_that_the_solid_does_not_know_stays_a_row_of_lines_and_is_counted() {
    let mut hole = crate::path::Path::start(v2(-6.0, 0.0)).unwrap();
    hole.cubic_to(v2(-6.0, 6.0), v2(6.0, 6.0), v2(6.0, 0.0))
        .unwrap();
    let outline = Loop::rectangle(30.0, 20.0, RectanglePosition::default()).unwrap();
    let d: Drawing = Profile::with_holes(outline, vec![hole.close().unwrap()])
        .unwrap()
        .into();
    let solid = d
        .clone()
        .on(level(0.0))
        .extrude(3.0, Tolerance::STANDARD)
        .unwrap();
    let found = solid.exact_section(level(1.0)).unwrap().unwrap();
    assert_eq!(found.faceted, 1);
    let [lines, arcs, ellipses, beziers] = kinds(found.sheet.drawing());
    assert!(lines > 15, "{lines}");
    assert_eq!((arcs, ellipses, beziers), (0, 0, 0));
    near(
        found.sheet.drawing().area(),
        d.area(),
        0.01 * d.edge_length(),
    );
    // a prism with many sides is no circle
    let nut = Loop::regular(20.0, 24).unwrap();
    let nut = Drawing::from(Profile::new(nut).unwrap()).on(level(0.0));
    let nut = nut.extrude(3.0, Tolerance::STANDARD).unwrap();
    for found in [
        nut.exact_section(level(1.0)).unwrap().unwrap(),
        nut.exact_shadow(level(0.0)).unwrap(),
    ] {
        assert_eq!(
            (found.faceted, kinds(found.sheet.drawing())),
            (0, [24, 0, 0, 0])
        );
    }
    assert!(nut.exact_section(level(9.0)).unwrap().is_none());
}

/// The section of a solid on a plane that looks along y, with z up
fn front(y: f64) -> Plane {
    Plane::new(
        v3(0.0, y, 0.0),
        Direction::X,
        Direction::new(v3(0.0, -1.0, 0.0)).unwrap(),
    )
    .unwrap()
}

/// The places of the upright lines of a drawing along its x axis, from left to right
fn uprights(d: &Drawing) -> Vec<f64> {
    let mut out: Vec<f64> = d
        .loops()
        .flat_map(Loop::curves)
        .filter(|c| (c.to_point() - c.from_point()).x.abs() < 1e-9)
        .map(|c| c.from_point().x)
        .collect();
    out.sort_by(f64::total_cmp);
    out
}

fn are_near(found: &[f64], wanted: &[f64]) {
    assert_eq!(found.len(), wanted.len(), "{found:?} and not {wanted:?}");
    for (&found, &wanted) in found.iter().zip(wanted) {
        near(found, wanted, 1e-9);
    }
}

#[test]
fn a_cut_along_a_cylinder_has_the_width_of_the_true_cylinder() {
    let holed = block(v3(60.0, 60.0, 5.0), BoxPosition::Center(ORIGIN))
        .unwrap()
        .cut(&rod(20.0, 20.0, v3(0.0, 0.0, -10.0)))
        .unwrap();
    for y in [19.9f64, 15.0, 0.0, -19.9] {
        let half = (400.0 - y * y).sqrt();
        let found = holed.exact_section(front(y)).unwrap().unwrap();
        assert_eq!(
            (found.faceted, kinds(found.sheet.drawing())),
            (0, [8, 0, 0, 0])
        );
        are_near(
            &uprights(found.sheet.drawing()),
            &[-30.0, -half, half, 30.0],
        );
    }
    for y in [2.99, 1.0, 0.0, -2.99] {
        let half = (9.0f64 - y * y).sqrt();
        let found = rod(3.0, 20.0, ORIGIN)
            .exact_section(front(y))
            .unwrap()
            .unwrap();
        assert_eq!(
            (found.faceted, kinds(found.sheet.drawing())),
            (0, [4, 0, 0, 0]),
            "{y}"
        );
        are_near(&uprights(found.sheet.drawing()), &[-half, half]);
        near(found.sheet.drawing().area(), 40.0 * half, 1e-8);
    }
    // the facets alone are far narrower where the cut is shallow
    let facets = rod(3.0, 20.0, ORIGIN)
        .section(front(2.99))
        .unwrap()
        .unwrap();
    assert!(uprights(facets.drawing())[1] < 0.2);
}

#[test]
fn a_turned_and_moved_cut_along_a_cylinder_stays_exact() {
    let turn = Affine::turn_x(33.0).then(Affine::turn_z(17.0));
    let turn = turn.then(Affine {
        origin: v3(70.0, -30.0, 11.0),
        ..Affine::turn_z(0.0)
    });
    let found = rod(3.0, 20.0, ORIGIN)
        .moved(turn)
        .unwrap()
        .exact_section(front(2.99).moved(turn).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(found.faceted, 0);
    let half = (9.0f64 - 2.99 * 2.99).sqrt();
    near(found.sheet.drawing().area(), 40.0 * half, 1e-7);
}

/// A rod of radius 3 without what lies beyond a flat at y
fn flatted(y: f64) -> Solid {
    let past = block(
        v3(20.0, 10.0, 40.0),
        BoxPosition::Center(v3(0.0, y + 5.0, 10.0)),
    );
    rod(3.0, 20.0, ORIGIN).cut(&past.unwrap()).unwrap()
}

#[test]
fn a_flatted_shaft_shows_where_its_flat_truly_ends() {
    for y in [2.9, 1.5, -2.0] {
        let shaft = flatted(y);
        let half = (9.0f64 - y * y).sqrt();
        // seen square to the flat, the flat is as wide as the rod or ends at its own edges
        let widest = if y > 0.0 { 3.0 } else { half };
        let found = shaft.exact_shadow(front(0.0)).unwrap();
        assert_eq!(found.faceted, 0, "{y}");
        are_near(&uprights(found.sheet.drawing()), &[-widest, widest]);
        // a cut right at the flat has the width of the flat
        let found = shaft
            .exact_section(front(y).at(v3(0.0, y - 0.05, 0.0)).unwrap())
            .unwrap()
            .unwrap();
        let below = (9.0 - (y - 0.05) * (y - 0.05)).sqrt();
        assert_eq!(found.faceted, 0, "{y}");
        are_near(&uprights(found.sheet.drawing()), &[-below, below]);
        // seen along the rod, a flat closes the circle
        let found = shaft.exact_shadow(level(0.0)).unwrap();
        assert_eq!(
            (found.faceted, kinds(found.sheet.drawing())),
            (0, [1, 1, 0, 0])
        );
        let angle = acos(y / 3.0);
        near(
            found.sheet.drawing().area(),
            9.0 * (PI - angle) + y * half,
            1e-8,
        );
    }
}

#[test]
fn a_flat_that_leans_to_the_view_ends_on_the_true_cylinder() {
    // only the piece of the rod beyond the flat is left, so both sides of the outline are edges of
    // the flat when somebody looks from there
    let beyond = |y: f64| {
        let past = block(
            v3(20.0, 10.0, 40.0),
            BoxPosition::Center(v3(0.0, y + 5.0, 10.0)),
        );
        rod(3.0, 20.0, ORIGIN).intersect(&past.unwrap()).unwrap()
    };
    for (y, turn) in [(2.0, 0.0), (2.0, 20.0), (2.5, -15.0)] {
        let half = (9.0f64 - y * y).sqrt();
        let turned = Affine::turn_z(turn);
        let found = beyond(y)
            .moved(turned)
            .unwrap()
            .exact_shadow(front(0.0))
            .unwrap();
        assert_eq!(found.faceted, 0, "{y} {turn}");
        let (sin, cos) = sin_cos_degrees(turn);
        are_near(
            &uprights(found.sheet.drawing()),
            &[-half * cos - y * sin, half * cos - y * sin],
        );
    }
}

#[test]
fn a_rod_that_lies_in_a_plate_meets_it_on_true_lines() {
    // half sunk into the top, so the edges between both are concave
    let bar = rod(3.0, 20.0, ORIGIN).moved(Affine::turn_x(90.0)).unwrap();
    let plate = block(v3(20.0, 40.0, 5.0), BoxPosition::Center(v3(0.0, 0.0, -1.0))).unwrap();
    let joined = plate.union(&bar).unwrap();
    // the top of the plate is at 1.5
    let found = joined.exact_section(front(-5.0)).unwrap().unwrap();
    assert_eq!(found.faceted, 0);
    let slot = plate
        .cut(
            &bar.moved(Affine {
                origin: v3(0.0, 0.0, 1.0),
                ..Affine::turn_z(0.0)
            })
            .unwrap(),
        )
        .unwrap();
    let found = slot.exact_section(level(1.2)).unwrap().unwrap();
    assert_eq!(found.faceted, 0);
    let half = (9.0f64 - 0.04).sqrt();
    near(
        found.sheet.drawing().area(),
        20.0 * 40.0 - 2.0 * half * 20.0,
        1e-8,
    );
}

#[test]
fn a_leaning_rod_is_as_wide_as_it_is() {
    let lean = Affine::turn_y(7.0).then(Affine::turn_x(25.0));
    let found = rod(3.0, 40.0, ORIGIN)
        .moved(lean)
        .unwrap()
        .exact_shadow(level(0.0))
        .unwrap();
    // its ends are ellipses, which stay rows of short lines
    assert_eq!(found.faceted, 2);
    let way = lean.vector(v3(0.0, 0.0, 1.0));
    let across = v2(-way.y, way.x) * (1.0 / v2(way.x, way.y).len());
    let sides: Vec<f64> = found
        .sheet
        .drawing()
        .loops()
        .flat_map(Loop::curves)
        .filter(|c| c.length() > 10.0)
        .flat_map(|c| [c.from_point(), c.to_point()])
        .map(|p| p.dot(across).abs())
        .collect();
    assert_eq!(sides.len(), 4);
    for off in sides {
        near(off, 3.0, 1e-9);
    }
}

#[test]
fn cuts_through_a_cone_are_exact_or_counted() {
    let tip = cone(5.0, 0.0, 10.0, RoundOptions::default()).unwrap();
    // through the tip there are two straight sides
    let found = tip.exact_section(front(0.0)).unwrap().unwrap();
    assert_eq!(
        (found.faceted, kinds(found.sheet.drawing())),
        (0, [3, 0, 0, 0])
    );
    near(found.sheet.drawing().area(), 50.0, 1e-8);
    // so there are in a cut that leans, and it meets the foot in a chord
    let normal = Direction::new(v3(0.0, -10.0, 3.0)).unwrap();
    let leaning = Plane::facing(v3(0.0, 0.0, 10.0), normal).unwrap();
    let found = tip.exact_section(leaning).unwrap().unwrap();
    assert_eq!(
        (found.faceted, kinds(found.sheet.drawing())),
        (0, [3, 0, 0, 0])
    );
    near(
        found.sheet.drawing().area(),
        0.5 * 8.0 * 109.0f64.sqrt(),
        1e-8,
    );
    // beside the tip it is a hyperbola, and nothing says that this is exact
    let found = tip.exact_section(front(1.0)).unwrap().unwrap();
    assert_eq!(found.faceted, 1);
    // a slanted cut through all of a rod is an ellipse, and that is exact
    let slant = Plane::facing(
        v3(0.0, 0.0, 10.0),
        Direction::new(v3(0.0, -1.0, 2.0)).unwrap(),
    );
    let found = rod(3.0, 20.0, ORIGIN)
        .exact_section(slant.unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(found.faceted, 0);
    near(
        found.sheet.drawing().area(),
        9.0 * PI * 5.0f64.sqrt() / 2.0,
        1e-8,
    );
}

#[test]
fn a_ball_with_a_flat_seen_from_the_side_ends_at_the_flat() {
    let past = block(v3(20.0, 20.0, 10.0), BoxPosition::Center(v3(0.0, 0.0, 8.0))).unwrap();
    let ball = sphere(5.0, RingOptions::default())
        .unwrap()
        .cut(&past)
        .unwrap();
    // the flat is at 3, so it is a line of 8 mm with a circle around the rest
    let found = ball.exact_shadow(front(0.0)).unwrap();
    assert_eq!(
        (found.faceted, kinds(found.sheet.drawing())),
        (0, [1, 1, 0, 0])
    );
    let cap = 25.0 * acos(0.6) - 12.0;
    near(found.sheet.drawing().area(), 25.0 * PI - cap, 1e-8);
}

#[test]
fn a_shallow_cut_along_a_cylinder_is_exact_or_counted() {
    let mut exact = 0;
    let mut all = 0;
    for radius in [0.6, 3.0, 20.0, 90.0] {
        for turn in [0.0, 1.3, 2.9] {
            let round = rod(radius, 4.0, ORIGIN)
                .moved(Affine::turn_z(turn))
                .unwrap();
            for share in [0.3, 0.9, 0.98, 0.995, 0.999, 0.9995] {
                let y = share * radius;
                let Some(found) = round.exact_section(front(y)).unwrap() else {
                    continue;
                };
                all += 1;
                if found.faceted == 0 {
                    exact += 1;
                    let half = (radius * radius - y * y).sqrt();
                    are_near(&uprights(found.sheet.drawing()), &[-half, half]);
                }
            }
        }
    }
    // the facets of the smaller rods end before the shallowest cuts
    assert!(all >= 60 && exact == all, "{exact} of {all}");
}
