//! Exact signs for bounded binary64 geometry, including subnormal coordinates

use num_bigint::BigInt;
use std::cmp::Ordering::{self, Equal, Greater, Less};

type Point = [f64; 2];
type Triangle = [Point; 3];

/// Express a finite coordinate in units of the least positive binary64 number
pub(super) fn units(x: f64) -> BigInt {
    let bits = x.abs().to_bits();
    let exponent = bits >> 52;
    let fraction = bits & ((1 << 52) - 1);
    let mantissa = if exponent == 0 {
        fraction
    } else {
        fraction | (1 << 52)
    };
    let n = BigInt::from(mantissa) << exponent.saturating_sub(1);
    if x < 0. { -n } else { n }
}

fn orientation(a: Point, b: Point, c: Point) -> Ordering {
    let [x, y] = a.map(units);
    let [u, v] = b.map(units);
    let [s, t] = c.map(units);
    ((u - &x) * (t - &y)).cmp(&((v - y) * (s - x)))
}

fn project(p: [f64; 3], axis: usize) -> Point {
    [p[(axis + 1) % 3], p[(axis + 2) % 3]]
}

pub(super) fn projected(facet: [[f64; 3]; 3], axis: usize) -> Triangle {
    facet.map(|p| project(p, axis))
}

pub(super) fn contains_projection(facet: [[f64; 3]; 3], vertex: [f64; 3], axis: usize) -> bool {
    let t = projected(facet, axis);
    has_area(t) && contains(t, project(vertex, axis))
}

pub(super) fn has_area([a, b, c]: Triangle) -> bool {
    orientation(a, b, c) != Equal
}

fn edges([a, b, c]: Triangle) -> [[Point; 2]; 3] {
    [[a, b], [b, c], [c, a]]
}

fn contains(t: Triangle, p: Point) -> bool {
    let signs = edges(t).map(|[a, b]| orientation(a, b, p));
    !(signs.contains(&Less) && signs.contains(&Greater))
}

fn straddles([a, b]: [Point; 2], [c, d]: [Point; 2]) -> bool {
    matches!(
        (orientation(a, b, c), orientation(a, b, d)),
        (Less, Greater) | (Greater, Less)
    )
}

pub(super) fn overlap(a: Triangle, b: Triangle) -> bool {
    // containment includes boundary points, leaving only strict crossings
    has_area(a)
        && has_area(b)
        && (a.iter().any(|&p| contains(b, p))
            || b.iter().any(|&p| contains(a, p))
            || edges(a).into_iter().any(|u| {
                edges(b)
                    .into_iter()
                    .any(|v| straddles(u, v) && straddles(v, u))
            }))
}
