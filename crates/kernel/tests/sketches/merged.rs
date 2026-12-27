use std::f64::consts::{FRAC_PI_2, PI};
use std::slice::from_ref;

use feruscad_kernel::{
    Affine2, Curve, CurveKind, Drawing, FillRule, Loop, Path, RectanglePosition, trig, v2,
};

use super::super::assert_near;

fn kinds(curves: &[Curve]) -> Vec<CurveKind> {
    curves.iter().map(|c| c.kind()).collect()
}

fn sweep(c: Curve) -> f64 {
    match c {
        Curve::Arc { sweep, .. } => sweep,
        other => panic!("{other:?} is no arc"),
    }
}

/// What lies in one of both, with the arcs in as many pieces as the Boolean leaves
fn joined(a: &Loop, b: &Loop) -> Loop {
    let [a, b] = [a, b].map(|l| Drawing::from_loops(from_ref(l), FillRule::NonZero).unwrap());
    let both = a.join(&b).unwrap();
    let loops: Vec<&Loop> = both.loops().collect();
    assert_eq!(loops.len(), 1);
    loops[0].clone()
}

#[test]
fn quarters_of_a_circle_are_one_circle_again() {
    let at = Affine2::shift(12.5, -3.0);
    let round = Loop::circle(4.25).unwrap().moved(at).unwrap();
    assert_eq!(round.curves().len(), 4);
    let whole = round.whole_turn().unwrap();
    assert_eq!(whole.kind(), CurveKind::Circle);
    let Curve::Arc { center, u, .. } = whole else {
        panic!("{whole:?} is no arc");
    };
    assert_near((center - v2(12.5, -3.0)).len(), 0.0, 1e-12);
    assert_near(u.len(), 4.25, 1e-12);
    assert_near(sweep(whole), 2.0 * PI, 1e-12);
    let halves = round.merged();
    assert_eq!(halves.curves().len(), 2);
    assert_near(halves.area(), PI * 4.25 * 4.25, 1e-9);
}

#[test]
fn a_slot_has_two_lines_and_two_half_circles() {
    let middle = Loop::rectangle(20.0, 6.0, RectanglePosition::default()).unwrap();
    let end = |x: f64| {
        let round = Loop::circle(3.0).unwrap();
        round.moved(Affine2::shift(x, 0.0)).unwrap()
    };
    let slot = joined(&joined(&middle, &end(-10.0)), &end(10.0)).merged();
    let mut found = kinds(slot.curves());
    found.sort_by_key(|k| *k == CurveKind::Circle);
    let wanted = [
        CurveKind::Line,
        CurveKind::Line,
        CurveKind::Circle,
        CurveKind::Circle,
    ];
    assert_eq!(found, wanted);
    for c in slot
        .curves()
        .iter()
        .filter(|c| c.kind() == CurveKind::Circle)
    {
        assert_near(sweep(*c), PI, 1e-9);
    }
    assert_near(slot.area(), 120.0 + 9.0 * PI, 1e-9);
    assert_eq!(slot.whole_turn(), None);
}

#[test]
fn arcs_of_two_circles_stay_apart() {
    let mut lens = Path::start(v2(0.0, -1.0)).unwrap();
    lens.arc_through(v2(0.5, 0.0), v2(0.0, 1.0)).unwrap();
    lens.arc_through(v2(-0.5, 0.0), v2(0.0, -1.0)).unwrap();
    assert_eq!(lens.merged(), lens);
    let lens = lens.close().unwrap();
    assert_eq!(lens.merged(), lens);
    assert_eq!(lens.whole_turn(), None);
}

#[test]
fn a_leaning_ellipse_tells_its_long_axis() {
    let place = Affine2::turn(90.0).then(Affine2::scale(2.0, 1.0));
    let oval = Loop::ellipse(5.0, 3.0).unwrap().moved(place).unwrap();
    let arc = oval.whole_turn().unwrap();
    assert_eq!(arc.kind(), CurveKind::Ellipse);
    let Curve::Arc { u, v, start, .. } = arc.on_main_axes() else {
        panic!("{arc:?} is no arc");
    };
    // 3 across and twice that, and 5 up
    assert_near(u.len(), 6.0, 1e-12);
    assert_near(v.len(), 5.0, 1e-12);
    assert_near(u.cross(v), 30.0, 1e-12);
    // the arc starts at the top or bottom, a quarter turn from the long axis
    assert_near(trig::sin(start).abs(), 1.0, 1e-12);
    // the sweep on the main axes tells the way that the arc runs
    let quarter = Loop::ellipse(5.0, 3.0).unwrap().curves()[0];
    assert_near(sweep(quarter.on_main_axes()), FRAC_PI_2, 1e-12);
    let mut path = Path::start(v2(0.0, 5.0)).unwrap();
    path.arc_through(v2(3.0, 4.0), v2(5.0, 0.0)).unwrap();
    assert_near(sweep(path.curves()[0].on_main_axes()), -FRAC_PI_2, 1e-12);
    let flipped = quarter.on_main_axes().reversed();
    assert_near(sweep(flipped), -FRAC_PI_2, 1e-12);
}
