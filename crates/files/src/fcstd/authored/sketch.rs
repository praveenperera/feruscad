//! Map the solved points back to their authored constraints without inferring symmetry

use std::collections::BTreeMap;
use std::f64::consts::FRAC_PI_2;
use std::ops::Range;

use feruscad_kernel::{Drawing, Loop, Path, V2, v2};

use super::{Bindings, bind};
use crate::fcstd::object::Ellipse;
use crate::history::Origin;
use crate::history::sketch::{Element, Rule, Ruled, Sketched, Spot, Subject, independent};
use crate::parametric::{
    Formula, FormulaExpr, FormulaOp, Parameters, PlannedLoop, PlannedProfile2d as Outline,
    PlannedRule, PlannedSegment2d, PlannedSketch, SketchState,
};

type Dimension = (Rule, Option<Formula>, bool);

// Endpoint tangency includes coincidence. Adding both would overconstrain Sketcher.
// Arcs are stored counterclockwise even when the profile traverses a hole clockwise.
fn rounded(
    drawn: &Sketched,
    range: Range<usize>,
    center: V2,
    width: &Formula,
    height: &Formula,
    radius: &Formula,
    rules: &mut Vec<Dimension>,
) -> Option<[(Subject, f64, Formula); 2]> {
    let sharp = range.len() == 4 && radius.is_fixed();
    if !sharp && range.len() != 8 {
        return None;
    }
    let mut sides = [None; 4];
    let mut arc = None;
    for (i, j) in range.clone().zip(range.clone().cycle().skip(1)) {
        let a = &drawn.elements[i].element;
        let b = &drawn.elements[j].element;
        let start = Subject::On(i, Spot::Start);
        let (rule, formula) = match *a {
            Element::Line { from, to } if from.y == to.y => {
                sides[usize::from(from.y > center.y) + 2] = Some((start, from.y));
                (Rule::Horizontal(i), None)
            }
            Element::Line { from, to } if from.x == to.x => {
                sides[usize::from(from.x > center.x)] = Some((start, from.x));
                (Rule::Vertical(i), None)
            }
            Element::Arc { radius: r, .. } if !sharp => match arc {
                Some(first) => (Rule::Equal(first, i), None),
                None => {
                    arc = Some(i);
                    (Rule::Radius(i, r), Some(radius.clone()))
                }
            },
            _ => return None,
        };
        rules.push((rule, formula, false));
        let join = if sharp {
            Rule::Coincident(Subject::On(i, Spot::End), Subject::On(j, Spot::Start))
        } else {
            let hole = range.start != 0;
            let first = if hole && matches!(a, Element::Arc { .. }) {
                Spot::Start
            } else {
                Spot::End
            };
            let second = if hole && matches!(b, Element::Arc { .. }) {
                Spot::End
            } else {
                Spot::Start
            };
            if a.place(first).distance_to(b.place(second)) > 1e-8 {
                return None;
            }
            Rule::Tangent {
                first: (i, first),
                second: (j, second),
                angle: if hole { FRAC_PI_2 } else { -FRAC_PI_2 },
            }
        };
        rules.push((join, None, false));
    }
    let [
        Some((left, x)),
        Some((right, x2)),
        Some((bottom, y)),
        Some((top, y2)),
    ] = sides
    else {
        return None;
    };
    rules.push((
        Rule::DistanceX(left, right, x2 - x),
        Some(width.clone()),
        false,
    ));
    rules.push((
        Rule::DistanceY(bottom, top, y2 - y),
        Some(height.clone()),
        false,
    ));
    Some([
        (left, x, width.clone() / 2.),
        (bottom, y, height.clone() / 2.),
    ])
}

// Only accept an ordering that survives edits over the valid positive
// domain. Sketcher cannot swap the two internal alignment constraints.
fn ordered(major: &Formula, minor: &Formula) -> bool {
    use FormulaExpr::{Both, Value};
    use FormulaOp::{Minus, Over, Plus, Times};
    if major.is_fixed() && minor.is_fixed() {
        return true;
    }
    // Compare positive multiples of the same expression, including the
    // common case where one of the radii is the driver itself.
    fn factor(expr: &FormulaExpr) -> (&FormulaExpr, f64) {
        match expr {
            Both(a, op, b) => match (a.as_ref(), op, b.as_ref()) {
                (f, Times, Value(q)) | (Value(q), Times, f) => (f, q.value),
                (f, Over, Value(q)) => (f, 1. / q.value),
                _ => (expr, 1.),
            },
            _ => (expr, 1.),
        }
    }
    let (a, b) = (major.view(), minor.view());
    let ((x, u), (y, v)) = (factor(a), factor(b));
    if x == y && u > v && v > 0. {
        return true;
    }
    fn offset(expr: &FormulaExpr, base: &FormulaExpr) -> Option<f64> {
        let Both(x, op, y) = expr else { return None };
        match (x.as_ref(), op, y.as_ref()) {
            (f, Plus, Value(q)) | (Value(q), Plus, f) if f == base => Some(q.value),
            (f, Minus, Value(q)) if f == base => Some(-q.value),
            _ => None,
        }
    }
    offset(a, b).is_some_and(|d| d > 0.) || offset(b, a).is_some_and(|d| d < 0.)
}

pub(super) fn translate(
    sketch: &PlannedSketch,
    state: &SketchState,
    drawing: &Drawing,
    origin: Origin,
    parameters: &Parameters,
) -> Option<(Sketched, Option<Ellipse>, Bindings)> {
    let mut drawn = Sketched::geometry(drawing).ok()?;
    if let PlannedLoop::Profile2d(profile) = sketch.outline()
        && let Outline::Ellipse {
            center: [x, y],
            radius_x,
            radius_y,
        } = profile.as_ref()
        && sketch.holes().is_empty()
        && sketch.rules().is_empty()
        && state.places.is_empty()
    {
        let value = |f| parameters.value_of(f).ok().map(|q| q.value);
        let vertical = value(radius_y)? > value(radius_x)?;
        let (a, b) = if vertical {
            (radius_y, radius_x)
        } else {
            (radius_x, radius_y)
        };
        // At equality the focus coincides with the center. FreeCAD 1.0
        // cannot solve the two aligned diameters reliably on reopen.
        if value(a)? == value(b)? || !ordered(a, b) {
            return None;
        }
        let e = Ellipse {
            center: v2(value(x)?, value(y)?),
            major: value(a)?,
            minor: value(b)?,
            vertical,
        };
        let mut bindings = vec![];
        // Internal alignments occupy slots 0 and 1, then orientation.
        let center = Subject::On(0, Spot::Middle);
        for (rule, f) in [
            (
                if vertical {
                    Rule::Vertical(1)
                } else {
                    Rule::Horizontal(1)
                },
                None,
            ),
            (Rule::Length(1, 2. * e.major), Some(a.clone() * 2.)),
            (Rule::Length(2, 2. * e.minor), Some(b.clone() * 2.)),
            (
                Rule::DistanceX(Subject::Origin, center, e.center.x),
                Some(x.clone()),
            ),
            (
                Rule::DistanceY(Subject::Origin, center, e.center.y),
                Some(y.clone()),
            ),
        ] {
            if let Some(f) = f {
                bind(
                    &mut bindings,
                    format!("Constraints[{}]", drawn.rules.len() + 2),
                    &f,
                )
                .ok()?;
            }
            drawn.rules.push(Ruled { rule, origin });
        }
        drawn.freedom = 0;
        return Some((drawn, Some(e), bindings));
    }
    let mut points = BTreeMap::new();
    let mut centers = BTreeMap::new();
    let mut lines = BTreeMap::new();
    let mut rules = Vec::new();
    // An untrimmed difference can be drawn as an outer wire and a hole.
    // Both complete boundaries must still match the rebuilt geometry.
    let mut outlines = std::iter::once(sketch.outline()).chain(sketch.holes());
    let mut ranges = drawn.loops.iter();
    if let PlannedLoop::Profile2d(profile) = sketch.outline()
        && let Outline::Boolean {
            op: crate::parametric::ProfileBoolOp::Difference,
            left,
            right,
        } = profile.as_ref()
        && sketch.holes().is_empty()
        && drawn.loops.len() == 2
    {
        for (profile, range) in [left, right].into_iter().zip(&mut ranges) {
            profile_rules(profile, parameters, &drawn, range.clone(), &mut rules)?;
        }
        outlines.next();
    }
    let positions: BTreeMap<_, _> = state.places.iter().map(|(name, p)| (name, *p)).collect();
    for range in ranges {
        let outline = outlines.next()?;
        let outline = if let PlannedLoop::Profile2d(p) = outline
            && let Outline::Loop(l) = p.as_ref()
        {
            l.as_ref()
        } else {
            outline
        };
        match outline {
            PlannedLoop::Profile2d(profile) => {
                profile_rules(profile, parameters, &drawn, range.clone(), &mut rules)?
            }
            PlannedLoop::RoundedRectangle {
                center,
                width,
                height,
                radius,
            } => {
                let anchor = rounded(
                    &drawn,
                    range.clone(),
                    positions[center],
                    width,
                    height,
                    radius,
                    &mut rules,
                )?;
                if centers.insert(center, anchor).is_some() {
                    return None;
                }
            }
            PlannedLoop::Circle { center, radius } => {
                let i = range.start;
                let Element::Circle {
                    center: p,
                    radius: r,
                } = drawn.elements.get(i)?.element
                else {
                    return None;
                };
                if range.len() != 1 || p.distance_to(positions[center]) > 1e-8 {
                    return None;
                }
                points.insert(center, Subject::On(i, Spot::Middle));
                rules.push((Rule::Radius(i, r), Some(radius.clone()), false));
            }
            PlannedLoop::Polygon(keys) | PlannedLoop::UnorientedPolygon(keys) => {
                if range.len() != keys.len() {
                    return None;
                }
                // the kernel may reverse winding, including for holes
                let key = |p: V2| {
                    let mut candidates =
                        keys.iter().filter(|k| positions[*k].distance_to(p) <= 1e-8);
                    let found = candidates.next()?;
                    candidates.next().is_none().then_some(found)
                };
                for (i, j) in range.clone().zip(range.clone().cycle().skip(1)) {
                    let Element::Line { from, to } = drawn.elements[i].element else {
                        return None;
                    };
                    let (a, b) = (key(from)?, key(to)?);
                    if points.insert(a, Subject::On(i, Spot::Start)).is_some() {
                        return None;
                    }
                    lines.insert((a, b), i);
                    lines.insert((b, a), i);
                    rules.push((
                        Rule::Coincident(Subject::On(i, Spot::End), Subject::On(j, Spot::Start)),
                        None,
                        false,
                    ));
                }
            }
        }
    }
    if outlines.next().is_some() || points.len() + centers.len() != state.places.len() {
        return None;
    }
    // prefer actual dimensions to redundant corner coordinates of rectangles
    let mut coordinates: Vec<Dimension> = Vec::new();
    for rule in sketch.rules() {
        let item = match rule {
            PlannedRule::At { point, x, y } | PlannedRule::Coordinates { point, x, y } => {
                // Locate the two outside edges from the authored center, without construction geometry.
                if let Some([(left, px, dx), (bottom, py, dy)]) = centers.get(point) {
                    coordinates.push((
                        Rule::DistanceX(Subject::Origin, *left, *px),
                        Some(x.clone() - dx.clone()),
                        false,
                    ));
                    coordinates.push((
                        Rule::DistanceY(Subject::Origin, *bottom, *py),
                        Some(y.clone() - dy.clone()),
                        false,
                    ));
                    continue;
                }
                let subject = *points.get(point)?;
                let p = positions[point];
                let redundant = matches!(rule, PlannedRule::Coordinates { .. });
                coordinates.push((
                    Rule::DistanceX(Subject::Origin, subject, p.x),
                    Some(x.clone()),
                    redundant,
                ));
                coordinates.push((
                    Rule::DistanceY(Subject::Origin, subject, p.y),
                    Some(y.clone()),
                    redundant,
                ));
                continue;
            }
            PlannedRule::Horizontal { a, b } => {
                (Rule::Horizontal(*lines.get(&(a, b))?), None, false)
            }
            PlannedRule::Vertical { a, b } => (Rule::Vertical(*lines.get(&(a, b))?), None, false),
            PlannedRule::Distance { a, b, length } => {
                let i = *lines.get(&(a, b))?;
                (
                    Rule::Length(i, drawn.elements[i].element.length()?),
                    Some(length.clone()),
                    false,
                )
            }
            PlannedRule::EqualLength { a, b, c, d } => (
                Rule::Equal(*lines.get(&(a, b))?, *lines.get(&(c, d))?),
                None,
                false,
            ),
            PlannedRule::DistanceX { .. }
            | PlannedRule::DistanceY { .. }
            | PlannedRule::Parallel { .. }
            | PlannedRule::Perpendicular { .. }
            | PlannedRule::Midpoint { .. }
            | PlannedRule::Symmetric { .. }
            | PlannedRule::PointOnCircle { .. }
            | PlannedRule::TangentLineCircle { .. }
            | PlannedRule::Angle { .. }
            | PlannedRule::OnLine { .. } => return None,
        };
        rules.push(item);
    }
    rules.extend(coordinates);
    let (accepted, freedom) = independent(&drawn.elements, rules.iter().map(|r| r.0));
    if freedom != state.freedom {
        return None;
    }
    drawn.freedom = freedom;
    let mut expressions = Vec::new();
    for ((rule, formula, redundant), keep) in rules.into_iter().zip(accepted) {
        if !keep {
            if !redundant {
                return None;
            }
            continue;
        }
        if let Some(formula) = formula {
            bind(
                &mut expressions,
                format!("Constraints[{}]", drawn.rules.len()),
                &formula,
            )
            .ok()?;
        }
        drawn.rules.push(Ruled { rule, origin });
    }
    Some((drawn, None, expressions))
}

pub(super) fn loss(sketch: &PlannedSketch, parameters: &Parameters) -> super::Reason {
    for outline in std::iter::once(sketch.outline()).chain(sketch.holes()) {
        if let PlannedLoop::Profile2d(profile) = outline {
            return match profile.as_ref() {
                Outline::Offset { .. } => {
                    "2D offset fixed because boundary joins cannot be bound in Sketcher"
                }
                Outline::Boolean { .. } => {
                    "2D Boolean fixed because trimming and intersections cannot be bound in Sketcher"
                }
                Outline::RegularPolygon { .. } => {
                    "regular polygon fixed because side count or vertex constraints cannot be bound"
                }
                Outline::Path { .. } => {
                    "path fixed because its strokes cannot be mapped independently to Sketcher"
                }
                Outline::Slot { .. } => "slot fixed because its end constraints cannot be bound",
                Outline::Ellipse { .. } if !sketch.holes().is_empty() => {
                    "ellipse fixed because internal diameters require a standalone outline in this exporter"
                }
                Outline::Ellipse {
                    radius_x, radius_y, ..
                } if parameters.value_of(radius_x).ok() == parameters.value_of(radius_y).ok() => {
                    "ellipse fixed because equal radii leave no unique major axis for Sketcher"
                }
                Outline::Ellipse { .. } => {
                    "ellipse fixed because parameter edits may swap major and minor axes"
                }
                Outline::Loop(_) => "nested outline fixed because its constraints cannot be bound",
            };
        }
    }
    "sketch constraints could not be mapped independently to unique geometry"
}

type Point = [Formula; 2];

// Endpoints supply four dimensions of an arc. Constrain the remaining degree
// of freedom along the perpendicular bisector using its circumcenter.
fn center(a: &Point, b: &Point, c: &Point) -> Point {
    let [u, v] = [b[0].clone() - a[0].clone(), b[1].clone() - a[1].clone()];
    let [x, y] = [c[0].clone() - a[0].clone(), c[1].clone() - a[1].clone()];
    let d = (u.clone() * y.clone() - v.clone() * x.clone()) * 2.;
    let r = u.clone().squared() + v.clone().squared();
    let s = x.clone().squared() + y.clone().squared();
    [
        a[0].clone() + (r.clone() * y - s.clone() * v) / d.clone(),
        a[1].clone() + (s * u - r * x) / d,
    ]
}

// Each vertex carries the center of the arc leaving it, if any.
fn vertices(profile: &Outline, count: usize) -> Option<Vec<(Point, Option<Point>)>> {
    match profile {
        Outline::Offset { base, distance, .. } => {
            let Outline::Slot { from, to, width } = base.as_ref() else {
                return None;
            };
            vertices(
                &Outline::Slot {
                    from: from.clone(),
                    to: to.clone(),
                    width: width.clone() + distance.clone() * 2.,
                },
                count,
            )
        }

        Outline::RegularPolygon {
            center: [x, y],
            radius,
            sides,
            rotation,
        } if sides.is_fixed() => Some(
            (0..count)
                .map(|i| {
                    let angle =
                        rotation.clone() + Formula::degrees(90. + 360. * i as f64 / count as f64);
                    (
                        [
                            x.clone() + radius.clone() * angle.clone().cos(),
                            y.clone() + radius.clone() * angle.sin(),
                        ],
                        None,
                    )
                })
                .collect(),
        ),
        Outline::Slot {
            from: a,
            to: b,
            width,
        } => {
            let dx = b[0].clone() - a[0].clone();
            let dy = b[1].clone() - a[1].clone();
            let scale = width.clone() / 2. / (dx.clone().squared() + dy.clone().squared()).sqrt();
            let side = |point: &Point, sign: f64| {
                [
                    point[0].clone() - dy.clone() * scale.clone() * sign,
                    point[1].clone() + dx.clone() * scale.clone() * sign,
                ]
            };
            Some(vec![
                (side(a, -1.), None),
                (side(b, -1.), Some(b.clone())),
                (side(b, 1.), None),
                (side(a, 1.), Some(a.clone())),
            ])
        }
        Outline::Path {
            start, segments, ..
        } => {
            let mut result = vec![];
            let mut previous = start.clone();
            for segment in segments {
                let (end, through) = match segment {
                    PlannedSegment2d::LineTo { x, y } => ([x.clone(), y.clone()], None),
                    PlannedSegment2d::ArcTo { through, x, y } => {
                        ([x.clone(), y.clone()], Some(through))
                    }
                };
                let arc = through.map(|b| center(&previous, b, &end));
                result.push((previous, arc));
                previous = end;
            }
            if previous != *start {
                result.push((previous, None));
            }
            Some(result)
        }
        _ => None,
    }
}

fn profile_rules(
    profile: &Outline,
    p: &Parameters,
    drawn: &Sketched,
    range: Range<usize>,
    rules: &mut Vec<Dimension>,
) -> Option<()> {
    let vertices = vertices(profile, range.len())?;
    if vertices.len() != range.len()
        || matches!(profile,Outline::RegularPolygon{sides,..} if p.value_of(sides).ok()?.value != range.len() as f64)
    {
        return None;
    }
    let value = |f: &Formula| p.value_of(f).ok().map(|q| q.value);
    let mut used = vec![false; range.len()];
    let mut ends = vec![];
    for (([x, y], arc), (next, _)) in vertices.iter().zip(vertices.iter().cycle().skip(1)) {
        let a = v2(value(x)?, value(y)?);
        let b = v2(value(&next[0])?, value(&next[1])?);
        let mut matches = range.clone().filter_map(|i| {
            let e = &drawn.elements[i].element;
            if !matches!(
                (e, arc),
                (Element::Line { .. }, None) | (Element::Arc { .. }, Some(_))
            ) {
                return None;
            }
            [(Spot::Start, Spot::End), (Spot::End, Spot::Start)]
                .into_iter()
                .find(|&(s, t)| {
                    e.place(s).distance_to(a) < 1e-8 && e.place(t).distance_to(b) < 1e-8
                })
                .map(|(s, t)| (i, s, t))
        });
        let (i, s, t) = matches.next()?;
        if matches.next().is_some() || used[i - range.start] {
            return None;
        }
        used[i - range.start] = true;
        let start = Subject::On(i, s);
        ends.push((start, Subject::On(i, t)));
        rules.push((
            Rule::DistanceX(Subject::Origin, start, a.x),
            Some(x.clone()),
            false,
        ));
        rules.push((
            Rule::DistanceY(Subject::Origin, start, a.y),
            Some(y.clone()),
            false,
        ));
        if let Some([cx, cy]) = arc {
            let c = drawn.elements[i].element.place(Spot::Middle);
            if c.distance_to(v2(value(cx)?, value(cy)?)) > 1e-8 {
                return None;
            }
            let middle = Subject::On(i, Spot::Middle);
            rules.push(if (b.y - a.y).abs() > (b.x - a.x).abs() {
                (
                    Rule::DistanceX(Subject::Origin, middle, c.x),
                    Some(cx.clone()),
                    false,
                )
            } else {
                (
                    Rule::DistanceY(Subject::Origin, middle, c.y),
                    Some(cy.clone()),
                    false,
                )
            });
        }
    }
    for ((_, end), (start, _)) in ends.iter().zip(ends.iter().cycle().skip(1)) {
        rules.push((Rule::Coincident(*end, *start), None, false));
    }
    Some(())
}

// Free shapes have solved sketch points but no cached prism drawing. Use
// the same authored vertices as the constraints, preserving arc travel.
pub(super) fn wire(profile: &Outline, p: &Parameters) -> Option<Loop> {
    let value = |f: &Formula| p.value_of(f).ok().map(|q| q.value);
    let point = |[x, y]: &Point| Some(v2(value(x)?, value(y)?));
    let path = match profile {
        Outline::Ellipse {
            center,
            radius_x,
            radius_y,
        } => {
            let c = point(center)?;
            return Loop::ellipse(value(radius_x)?, value(radius_y)?)
                .ok()?
                .moved(feruscad_kernel::Affine2::shift(c.x, c.y))
                .ok();
        }
        Outline::Path {
            start, segments, ..
        } => {
            let mut path = Path::start(point(start)?).ok()?;
            for stroke in segments {
                match stroke {
                    PlannedSegment2d::LineTo { x, y } => path.line_to(v2(value(x)?, value(y)?)),
                    PlannedSegment2d::ArcTo { through, x, y } => {
                        path.arc_through(point(through)?, v2(value(x)?, value(y)?))
                    }
                }
                .ok()?;
            }
            path
        }
        Outline::Slot { .. } => {
            let corners = vertices(profile, 4)?;
            let [(a, _), (b, _), (c, _), (d, _)] = corners.as_slice() else {
                return None;
            };
            let mut path = Path::start(point(a)?).ok()?;
            path.line_to(point(b)?)
                .ok()?
                .tangent_arc_to(point(c)?)
                .ok()?
                .line_to(point(d)?)
                .ok()?
                .tangent_arc_to(point(a)?)
                .ok()?;
            path
        }
        Outline::RegularPolygon {
            center,
            radius,
            sides,
            rotation,
        } if sides.is_fixed() => {
            let at = point(center)?;
            let map = feruscad_kernel::Affine2::turn(value(rotation)?)
                .then(feruscad_kernel::Affine2::shift(at.x, at.y));
            return Loop::polysides(value(radius)?, value(sides)? as usize, 0.)
                .ok()?
                .moved(map)
                .ok();
        }
        _ => return None,
    };
    path.close().ok()
}
