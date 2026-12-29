//! Map the solved points back to their authored constraints without inferring symmetry

use std::collections::BTreeMap;
use std::f64::consts::FRAC_PI_2;
use std::ops::Range;

use feruscad_kernel::{Drawing, V2};

use super::{Bindings, bind};
use crate::history::Origin;
use crate::history::sketch::{Element, Rule, Ruled, Sketched, Spot, Subject, independent};
use crate::parametric::{Formula, PlannedLoop, PlannedRule, PlannedSketch, SketchState};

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

pub(super) fn translate(
    sketch: &PlannedSketch,
    state: &SketchState,
    drawing: &Drawing,
    origin: Origin,
) -> Option<(Sketched, Bindings)> {
    let mut drawn = Sketched::geometry(drawing).ok()?;
    let mut points = BTreeMap::new();
    let mut centers = BTreeMap::new();
    let mut lines = BTreeMap::new();
    let mut rules = Vec::new();
    let mut outlines = std::iter::once(sketch.outline()).chain(sketch.holes());
    let positions: BTreeMap<_, _> = state.places.iter().map(|(name, p)| (name, *p)).collect();
    for range in &drawn.loops {
        match outlines.next()? {
            PlannedLoop::Profile2d(_) => return None,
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
            PlannedRule::Angle { .. } | PlannedRule::OnLine { .. } => return None,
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
    Some((drawn, expressions))
}
