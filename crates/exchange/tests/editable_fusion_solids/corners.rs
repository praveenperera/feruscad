//! Rounded and beveled edges between sides that do not meet at a right angle

use super::*;

/// The corners of a base
struct Base {
    label: &'static str,
    corners: Vec<[f64; 2]>,
}

impl Base {
    fn new(label: &'static str, corners: &[[f64; 2]]) -> Self {
        Self {
            label,
            corners: corners.to_vec(),
        }
    }

    fn sketch(&self) -> PlannedSketch {
        let names: Vec<_> = (0..self.corners.len())
            .map(|i| key(&format!("p{i}")))
            .collect();
        let points = names.iter().zip(&self.corners);
        let points = points.map(|(name, &[x, y])| PlannedPoint {
            name: name.clone(),
            near: v2(x, y),
        });
        let rules = names.iter().zip(&self.corners);
        let rules = rules.map(|(name, &[x, y])| PlannedRule::At {
            point: name.clone(),
            x: mm(x),
            y: mm(y),
        });
        let (points, rules) = (points.collect(), rules.collect());
        PlannedSketch::new(points, rules, PlannedLoop::Polygon(names), vec![]).unwrap()
    }

    fn area(&self) -> f64 {
        let next = self.corners.iter().cycle().skip(1);
        let twice = self.corners.iter().zip(next);
        twice
            .map(|([x, y], [u, v])| x * v - u * y)
            .sum::<f64>()
            .abs()
            / 2.
    }

    /// The angle inside of a corner
    fn angle(&self, corner: usize) -> f64 {
        let count = self.corners.len();
        let [x, y] = self.corners[corner];
        let to = |other: usize| {
            let [u, v] = self.corners[other % count];
            feruscad_trig::atan2(v - y, u - x)
        };
        let turn = (to(corner + 1) - to(corner + count - 1)).abs();
        turn.min(2. * PI - turn)
    }

    /// The edge at a corner, between the side before it and the one after it
    fn edge(&self, corner: usize) -> EdgeName {
        let count = self.corners.len();
        let side = |own: usize| face("stock").side(own % count, count);
        EdgeName([side(corner + count - 1), side(corner)])
    }
}

/// A triangle with sharp corners, a kite with sharp and blunt ones, and a hexagon with blunt ones
fn bases() -> Vec<Base> {
    let kite = [[0., 0.], [30., -11.], [44., 0.], [30., 11.]];
    let hexagon = [
        [0., 0.],
        [24., -4.],
        [40., 9.],
        [37., 27.],
        [13., 33.],
        [-5., 17.],
    ];
    vec![
        Base::new("triangle", &[[0., 0.], [40., 0.], [17., 34.]]),
        Base::new("kite", &kite),
        Base::new("hexagon", &hexagon),
    ]
}

#[test]
fn sharp_and_blunt_corners_are_finished_where_they_are() {
    for base in bases() {
        for corner in 0..base.corners.len() {
            let half = base.angle(corner) / 2.;
            let label = format!("{}, corner {corner}", base.label);
            let sizes = [("thick", mm(6.)), ("small", mm(2.))];
            let edges = || vec![base.edge(corner)];
            let radius = of("small");
            let size = of("small");
            for (kind, work, lost) in [
                (
                    "rounded",
                    Work::Round {
                        edges: edges(),
                        radius,
                    },
                    // a kite between the corner, the two ends and the middle, without its sector
                    1. / feruscad_trig::tan(half) - (PI / 2. - half),
                ),
                (
                    "beveled",
                    Work::Chamfer {
                        edges: edges(),
                        size,
                    },
                    feruscad_trig::sin(half) * feruscad_trig::cos(half),
                ),
            ] {
                let stock = first("stock", PlannedPlane::xy(), base.sketch(), of("thick"));
                let model = model(&sizes, stock, vec![later("finish", work)]);
                let part = reopen(&format!("{label}, {kind}"), &model);
                let wanted = (base.area() - 4. * lost) * 6.;
                close(part.built.volume(), wanted, 0.2, &label);
                close(part.saved.volume(), wanted, 0.2, &label);
                assert_eq!(part.timeline().len(), 3, "{label}");
            }
        }
    }
}
