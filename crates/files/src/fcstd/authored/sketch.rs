//! Map the solved points back to their authored constraints without inferring symmetry

use std::collections::BTreeMap;

use feruscad_kernel::{Drawing, V2};

use super::{Bindings, bind};
use crate::history::Origin;
use crate::history::sketch::{Element, Rule, Ruled, Sketched, Spot, Subject, independent};
use crate::parametric::{Formula, PlannedLoop, PlannedRule, PlannedSketch, SketchState};

pub(super) fn translate(
    sketch: &PlannedSketch,
    state: &SketchState,
    drawing: &Drawing,
    origin: Origin,
) -> Option<(Sketched, Bindings)> {
    let mut drawn = Sketched::geometry(drawing).ok()?;
    let mut points = BTreeMap::new();
    let mut lines = BTreeMap::new();
    let mut rules = Vec::new();
    let mut outlines = std::iter::once(sketch.outline()).chain(sketch.holes());
    let positions: BTreeMap<_, _> = state.places.iter().map(|(name, p)| (name, *p)).collect();
    for range in &drawn.loops {
        match outlines.next()? {
            PlannedLoop::RoundedRectangle { .. } => return None,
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
                rules.push((Rule::Radius(i, r), Some(radius), false));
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
    if outlines.next().is_some() || points.len() != state.places.len() {
        return None;
    }
    // prefer actual dimensions to redundant corner coordinates of rectangles
    let mut coordinates: Vec<(Rule, Option<&Formula>, bool)> = Vec::new();
    for rule in sketch.rules() {
        let item = match rule {
            PlannedRule::At { point, x, y } | PlannedRule::Coordinates { point, x, y } => {
                let subject = *points.get(point)?;
                let p = positions[point];
                let redundant = matches!(rule, PlannedRule::Coordinates { .. });
                coordinates.push((
                    Rule::DistanceX(Subject::Origin, subject, p.x),
                    Some(x),
                    redundant,
                ));
                coordinates.push((
                    Rule::DistanceY(Subject::Origin, subject, p.y),
                    Some(y),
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
                    Some(length),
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
                formula,
            )
            .ok()?;
        }
        drawn.rules.push(Ruled { rule, origin });
    }
    Some((drawn, expressions))
}
