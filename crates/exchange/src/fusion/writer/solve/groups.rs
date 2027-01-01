//! Splits a sketch into parts that no rule links, as the solver takes far longer for one large part
//! than for many small ones

use super::super::recipe::{Curve, Part, PointId, Rule, Sketch};

/// Points that rules and arcs link to each other, with all of those
#[derive(Clone, Debug, Default)]
pub(super) struct Group {
    pub(super) points: Vec<PointId>,
    /// The center, the start and the end of each arc
    pub(super) arcs: Vec<[PointId; 3]>,
    pub(super) rules: Vec<Rule>,
}

/// The parts of a sketch, whose rules say nothing about each other. The origin stays where it is, so
/// it links nothing
pub(super) fn groups(sketch: &Sketch) -> Vec<Group> {
    let mut linked = Linked((0..sketch.points().count()).collect());
    let arcs = sketch.curves().filter_map(|(_, curve)| match curve {
        Curve::Arc { center, start, end } => Some([center, start, end]),
        _ => None,
    });
    let arcs: Vec<_> = arcs.inspect(|arc| linked.join(arc)).collect();
    let rules = sketch.all_rules().iter().map(|&rule| {
        let points = points_under(sketch, rule);
        linked.join(&points);
        (rule, points.first().copied())
    });
    let rules: Vec<_> = rules.collect();
    let mut groups = vec![Group::default(); linked.0.len()];
    for (point, _) in sketch.points() {
        groups[linked.root(point.index())].points.push(point);
    }
    for arc in arcs {
        groups[linked.root(arc[0].index())].arcs.push(arc);
    }
    for (rule, point) in rules {
        let root = point.map_or(0, |point| linked.root(point.index()));
        if let Some(group) = groups.get_mut(root) {
            group.rules.push(rule);
        }
    }
    groups.retain(|group| !group.points.is_empty());
    groups
}

/// For each point another one of its group, or itself for a single one of them
struct Linked(Vec<usize>);

impl Linked {
    fn root(&mut self, mut point: usize) -> usize {
        while self.0[point] != point {
            self.0[point] = self.0[self.0[point]];
            point = self.0[point];
        }
        point
    }

    fn join(&mut self, points: &[PointId]) {
        for pair in points.windows(2) {
            let [a, b] = [0, 1].map(|end| self.root(pair[end].index()));
            self.0[a.max(b)] = a.min(b);
        }
    }
}

fn points_of(curve: Curve) -> Vec<PointId> {
    match curve {
        Curve::Line { start, end } => vec![start, end],
        Curve::Arc { center, start, end } => vec![center, start, end],
        Curve::Circle { center, .. } => vec![center],
    }
}

/// The points that a rule is about
fn points_under(sketch: &Sketch, rule: Rule) -> Vec<PointId> {
    let parts = match rule {
        Rule::Coincident(a, b)
        | Rule::Level(a, b)
        | Rule::Plumb(a, b)
        | Rule::Distance(a, b, ..) => vec![a, b],
        Rule::Parallel(a, b)
        | Rule::Perpendicular(a, b)
        | Rule::SameLength(a, b)
        | Rule::Angle(a, b, _) => vec![Part::Curve(a), Part::Curve(b)],
        Rule::Horizontal(own) | Rule::Vertical(own) | Rule::Radius(own, _) => {
            vec![Part::Curve(own)]
        }
    };
    let points = parts.into_iter().flat_map(|part| match part {
        Part::Origin => Vec::new(),
        Part::Point(point) => vec![point],
        Part::Curve(curve) => points_of(sketch.curve_of(curve)),
    });
    points.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_rules_link_points() {
        let mut sketch = Sketch::default();
        let [a, b, c, d] =
            [[0., 0.], [4., 0.], [4., 4.], [0., 4.]].map(|[x, y]| sketch.point(x, y));
        let [ab, ..] = sketch.polygon([a, b, c, d]);
        let origin = |point| Rule::Coincident(Part::Origin, Part::Point(point));
        sketch.rules([origin(a), Rule::Horizontal(ab), origin(c), origin(d)]);
        let found = groups(&sketch);
        let points: Vec<_> = found.iter().map(|own| own.points.clone()).collect();
        assert_eq!(points, [vec![a, b], vec![c], vec![d]]);
        let rules: Vec<_> = found.iter().map(|own| own.rules.len()).collect();
        assert_eq!(rules, [2, 1, 1]);
        sketch.rules([Rule::Level(Part::Point(b), Part::Point(d))]);
        assert_eq!(groups(&sketch).len(), 2);
    }
}
