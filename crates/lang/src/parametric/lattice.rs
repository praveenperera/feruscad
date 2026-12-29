use super::{
    CardinalAxis, Formula, Kind, Lower, Node, Parameters, PlannedDirection, Span, Value,
    pattern::call,
};
use feruscad_files::parametric::PatternLayout;
use feruscad_kernel::{Direction, Plane, V3, v3};
use feruscad_trig::{acos, atan2, cos, sin};

fn point(fixed: &Parameters, node: &Node) -> Option<V3> {
    let [x, y, z] = node.coords()?;
    let mm = |f| fixed.value_of(f).ok().map(|v| v.value);
    Some(v3(mm(&x)?, mm(&y)?, mm(&z)?))
}

fn coordinates(p: V3) -> [Formula; 3] {
    [p.x, p.y, p.z].map(Formula::mm)
}

impl Lower<'_> {
    fn frame_ball(&mut self, span: Span, center: V3, r: f64) -> Option<Value> {
        let size = 1.15 * r;
        let angle = (2. * acos(1. - 0.01 / size)).min(8_f64.to_radians());
        let count = (std::f64::consts::TAU / angle - 1e-9).ceil();
        let flat = cos(std::f64::consts::PI / count);
        let radius = self.node(span, Kind::Scalar(Formula::mm(size / (flat * flat))));
        let zero = self.point(span, coordinates(V3::default()).into());
        let mut ball = self.node(span, call("sphere", [radius, zero]));
        let axis = Direction::new(v3(0.36, 0.48, 0.8)).ok()?;
        let x = Plane::facing(center, axis).ok()?.x().vector();
        let yaw = atan2(axis.vector().y, axis.vector().x);
        let tilt = acos(axis.vector().z);
        let radial = v3(cos(yaw), sin(yaw), 0.);
        let spin = atan2(
            radial.cross(x).z,
            x.dot(radial * cos(tilt) - v3(0., 0., sin(tilt))),
        );
        use CardinalAxis::{PosY, PosZ};
        for (a, dir) in [(spin, PosZ), (tilt, PosY), (yaw, PosZ)] {
            let angle = self.node(span, Kind::Scalar(Formula::degrees(a.to_degrees())));
            let axis = self.node(span, Kind::Direction(PlannedDirection::Cardinal(dir)));
            let turn = self.node(span, call("turn", [angle, axis]));
            ball = self.node(span, call("moved", [ball, turn]));
        }
        let at = self.point(span, coordinates(center).into());
        Some(self.node(span, call("moved", [ball, at])))
    }

    pub(super) fn lattice(&mut self, frame: &Node) -> Option<Value> {
        let Kind::Lists(groups) = &frame.arg(0)?.kind else {
            return None;
        };
        if groups.low < 2 || groups.low + groups.cases.len() as i64 > 16 || frame.extra_except(1, 2)
        {
            return None;
        }
        let trim = frame.argument(2)?.value.clone();
        let fixed = self.constants();
        let first = groups.cases.first()?.first()?;
        let r = fixed.value_of(&first.arg(2)?.length()?).ok()?.value;
        if r <= 0. {
            return None;
        }
        let endpoints = |bar: &Node| {
            if bar.call() != "bar" || fixed.value_of(&bar.arg(2)?.length()?).ok()?.value != r {
                return None;
            }
            Some([point(&fixed, bar.arg(0)?)?, point(&fixed, bar.arg(1)?)?])
        };
        let [low, high] = endpoints(first)?;
        let dx = v3(high.x - low.x, 0., 0.);
        let dy = v3(0., high.y - low.y, 0.);
        let dz = v3(0., 0., high.z - low.z);
        if [dx, dy, dz].iter().any(|v| v.len() < 4. * r) {
            return None;
        }
        let diagonals =
            [V3::default(), dy, dx, dx + dy].map(|offset| [low + offset, high - offset]);
        for (i, bars) in groups.cases.iter().enumerate() {
            let n = groups.low as usize + i;
            if bars.len() != 4 * n * n {
                return None;
            }
            for (j, bar) in bars.iter().enumerate() {
                let shift = dx * ((j / 4 / n) as f64) + dy * ((j / 4 % n) as f64);
                if endpoints(bar)? != diagonals[j % 4].map(|p| p + shift) {
                    return None;
                }
            }
        }
        let span = frame.span;
        let grid = |count: Formula| PatternLayout::Grid {
            cols: count.clone(),
            rows: count,
            step_x: coordinates(dy),
            step_y: coordinates(dx),
            centered: false,
            row_stagger: None,
        };
        let mut sets = vec![];
        for i in 0..groups.cases.last()?.len() {
            let mut starts = vec![];
            let mut ends = vec![];
            for bars in &groups.cases {
                let [a, b] = endpoints(bars.get(i).unwrap_or(first))?;
                let inset = (b - a).unit() * (0.25 * r);
                starts.push(coordinates(a + inset));
                ends.push(coordinates(b - inset));
            }
            let from = self.point(span, groups.select(&starts)?.into());
            let to = self.point(span, groups.select(&ends)?.into());
            let radius = first.argument(2)?.value.clone();
            sets.push(self.node(span, call("cylinder_along", [radius, from, to])));
        }
        for at in [low, low + dz] {
            let ball = self.frame_ball(span, at, r)?;
            sets.push(self.array(
                span,
                "pattern",
                ball,
                grid(groups.driver.clone() + Formula::number(1.)),
            ));
        }
        while sets.len() > 1 {
            sets = sets
                .chunks(2)
                .map(|pair| match pair {
                    [a, b] => self.node(span, call("join", [a.clone(), b.clone()])),
                    _ => pair[0].clone(),
                })
                .collect();
        }
        Some(self.node(span, call("common", [sets.pop()?, trim])))
    }
}
