use super::{Kind, Node, key};
use feruscad_files::parametric::{
    Formula, Key, Measurement, Parameters, PlannedLoop, PlannedPoint, PlannedRule, PlannedSketch,
};
use feruscad_kernel::v2;

#[derive(Default)]
struct Sketch {
    points: Vec<PlannedPoint>,
    rules: Vec<PlannedRule>,
}

fn origin() -> [Formula; 2] {
    [Formula::mm(0.), Formula::mm(0.)]
}

impl Sketch {
    fn pin(&mut self, [x, y]: [Formula; 2]) -> Key {
        let point = key(&format!("p{}", self.points.len()));
        self.points.push(PlannedPoint {
            name: point.clone(),
            near: v2(0., 0.),
        });
        self.rules.push(PlannedRule::Coordinates {
            point: point.clone(),
            x,
            y,
        });
        point
    }

    fn constrained(&mut self, shape: &Node) -> Option<PlannedLoop> {
        let mut keys = vec![];
        let constants = Parameters::default();
        for near in shape.arg(0)?.items()? {
            let [x, y] = near.coords()?;
            let name = key(&format!("p{}", self.points.len()));
            keys.push(name.clone());
            self.points.push(PlannedPoint {
                name,
                near: v2(
                    constants.value_of(&x).ok()?.value,
                    constants.value_of(&y).ok()?.value,
                ),
            });
        }
        let pin = |node: &Node| keys.get(node.index()?).cloned();
        for rule in shape.arg(1)?.items()? {
            let p = |i| pin(rule.arg(i)?);
            let a = p(0)?;
            let constraint = match rule.call() {
                "pin_at" => {
                    let [x, y] = rule.arg(1)?.coords()?;
                    PlannedRule::At { point: a, x, y }
                }
                "horizontal" => PlannedRule::Horizontal { a, b: p(1)? },
                "vertical" => PlannedRule::Vertical { a, b: p(1)? },
                "coincident" => PlannedRule::Distance {
                    a,
                    b: p(1)?,
                    length: Formula::mm(0.),
                },
                "sketch_distance" => PlannedRule::Distance {
                    a,
                    b: p(1)?,
                    length: rule.arg(2)?.length()?,
                },
                "equal_length" => PlannedRule::EqualLength {
                    a,
                    b: p(1)?,
                    c: p(2)?,
                    d: p(3)?,
                },
                "sketch_angle" | "parallel" | "perpendicular" => {
                    let angle = match rule.call() {
                        "parallel" => Formula::degrees(0.),
                        "perpendicular" => Formula::degrees(90.),
                        _ => rule.arg(4)?.scalar()?,
                    };
                    PlannedRule::Angle {
                        a,
                        b: p(1)?,
                        c: p(2)?,
                        d: p(3)?,
                        angle,
                    }
                }
                "tangent" => PlannedRule::Angle {
                    a,
                    b: p(1)?,
                    c: p(1)?,
                    d: p(2)?,
                    angle: Formula::degrees(90.),
                },
                "symmetric" => {
                    self.rules.push(PlannedRule::EqualLength {
                        a: p(2)?,
                        b: a.clone(),
                        c: p(2)?,
                        d: p(1)?,
                    });
                    PlannedRule::Angle {
                        a: p(2)?,
                        b: a,
                        c: p(2)?,
                        d: p(1)?,
                        angle: Formula::degrees(180.),
                    }
                }
                _ => return None,
            };
            self.rules.push(constraint);
        }
        let outline = shape
            .arg(2)?
            .items()?
            .iter()
            .map(|n| pin(n))
            .collect::<Option<_>>()?;
        Some(PlannedLoop::UnorientedPolygon(outline))
    }

    fn profile(&mut self, shape: &Node) -> Option<PlannedLoop> {
        let at = |i| match shape.arg(i) {
            Some(p) => p.coords(),
            None => Some(origin()),
        };
        match shape.call() {
            "circle" | "cylinder" => {
                let xy = if shape.call() == "circle" {
                    at(1)?
                } else {
                    let [x, y, _] = shape.arg(2)?.coords()?;
                    [x, y]
                };
                Some(PlannedLoop::Circle {
                    center: self.pin(xy),
                    radius: shape.arg(0)?.length()?,
                })
            }
            "rectangle" | "box" => {
                let [x, y] = if shape.call() == "rectangle" {
                    at(2)?
                } else {
                    let [x, y, _] = shape.arg(3)?.coords()?;
                    [x, y]
                };
                let w = shape.arg(0)?.length()?;
                let h = shape.arg(1)?.length()?;
                let (l, r) = (x.clone() - w.clone() / 2., x + w.clone() / 2.);
                let (b, t) = (y.clone() - h.clone() / 2., y + h.clone() / 2.);
                let corners = [
                    [l.clone(), b.clone()],
                    [r.clone(), b],
                    [r, t.clone()],
                    [l, t],
                ]
                .map(|p| self.pin(p));
                let [a, b, c, d] = corners.clone();
                self.rules.extend([
                    PlannedRule::Horizontal {
                        a: a.clone(),
                        b: b.clone(),
                    },
                    PlannedRule::Vertical {
                        a: b.clone(),
                        b: c.clone(),
                    },
                    PlannedRule::Horizontal { a: c, b: d.clone() },
                    PlannedRule::Vertical {
                        a: a.clone(),
                        b: d.clone(),
                    },
                    PlannedRule::Distance {
                        a: a.clone(),
                        b,
                        length: w,
                    },
                    PlannedRule::Distance { a, b: d, length: h },
                ]);
                Some(PlannedLoop::Polygon(corners.into()))
            }
            "sketch_polygon" => self.constrained(shape),
            "polygon" => {
                let points = shape.arg(0)?.items()?;
                let corners = points
                    .iter()
                    .map(|p| Some(self.pin(p.coords()?)))
                    .collect::<Option<_>>()?;
                Some(PlannedLoop::UnorientedPolygon(corners))
            }
            _ => None,
        }
    }
}

impl Node {
    // the XY sketch keeps its coordinates only for a drill down from the top
    pub(super) fn drill(&self, top: &Formula) -> Option<PlannedSketch> {
        if self.extra(5) || !matches!(self.arg(2)?.kind, Kind::Down) {
            return None;
        }
        let [x, y, z] = self.arg(1)?.coords()?;
        if &z != top {
            return None;
        }
        let mut plan = Sketch::default();
        let outline = PlannedLoop::Circle {
            center: plan.pin([x, y]),
            radius: self.arg(3)?.length()?,
        };
        Some(
            PlannedSketch::new(plan.points, plan.rules, outline, vec![])
                .ok()?
                .with_offset(z),
        )
    }

    pub(super) fn pad(&self) -> Option<(PlannedSketch, Formula)> {
        let (profile, height, offset) = match self.call() {
            "extrude" if self.arg(2).is_none_or(|p| p.call() == "GROUND") => {
                (self.arg(0)?, self.arg(1)?.length()?, None)
            }
            "box" => {
                let height = self.arg(2)?.length()?;
                let [_, _, z] = self.arg(3)?.coords()?;
                (self, height.clone(), Some(z - height / 2.))
            }
            "cylinder" => {
                let [_, _, z] = self.arg(2)?.coords()?;
                (self, self.arg(1)?.length()?, Some(z))
            }
            _ => return None,
        };
        let mut plan = Sketch::default();
        let (outer, holes) = if profile.call() == "with_holes" {
            (profile.arg(0)?, profile.arg(1)?.items()?)
        } else {
            (profile, &[][..])
        };
        let outline = plan.profile(outer)?;
        let holes = holes
            .iter()
            .map(|hole| plan.profile(hole))
            .collect::<Option<_>>()?;
        let mut sketch = PlannedSketch::new(plan.points, plan.rules, outline, holes).ok()?;
        // an empty environment can only evaluate expressions without drivers
        if let Some(offset) = offset
            && !Parameters::default()
                .value_of(&offset)
                .is_ok_and(|q| q.value == 0.)
        {
            sketch = sketch.with_offset(offset);
        }
        Some((sketch, height))
    }

    pub(super) fn component(&self, axis: usize) -> Option<Kind> {
        let mut target = self.arg(0)?;
        if self.call() == "size" {
            if target.call() == "bounds" {
                target = target.arg(0)?;
            }
            let axis = [Measurement::SizeX, Measurement::SizeY, Measurement::SizeZ][axis];
            return Some(Kind::Extent(target.span, axis));
        }
        target.bound(self.call(), axis).map(Kind::Scalar)
    }

    pub(super) fn extent(&self, axis: usize) -> Option<Formula> {
        self.bound("size", axis)
    }

    // The envelope is also the material for a solid rectangular prism.
    // Curved facets and cuts need a measurement on the actual body.
    pub(super) fn volume(&self) -> Option<Formula> {
        let mut body = self;
        while matches!(body.call(), "part" | "named") {
            body = body.arg(usize::from(body.call() == "part"))?;
        }
        if body.call() != "box" && !(body.call() == "extrude" && body.arg(0)?.call() == "rectangle")
        {
            return None;
        }
        Some(self.extent(0)? * self.extent(1)? * self.extent(2)?)
    }

    pub(super) fn box_gap(&self) -> Option<Formula> {
        let a = self.arg(0)?;
        let b = self.arg(1)?;
        if a.extra(2) || b.extra(2) {
            return None;
        }
        let mut gap = Formula::mm(0.);
        for i in 0..3 {
            gap = gap
                .maximum(a.bound("low", i)? - b.bound("high", i)?)
                .maximum(b.bound("low", i)? - a.bound("high", i)?);
        }
        Some(gap)
    }

    fn bound(&self, kind: &str, axis: usize) -> Option<Formula> {
        let mut body = self;
        while matches!(body.call(), "part" | "bounds" | "named") {
            if body.call() == "part" && body.extra(2) {
                return None;
            }
            body = body.arg(usize::from(body.call() == "part"))?;
        }
        let (sketch, height) = body.pad()?;
        let zero = Formula::mm(0.);
        let (low, size) = if axis == 2 {
            (sketch.offset().cloned().unwrap_or(zero), height)
        } else {
            let PlannedRule::Coordinates { x, y, .. } = sketch.rules().first()? else {
                return None;
            };
            let pos = if axis == 0 { x } else { y };
            match sketch.outline() {
                PlannedLoop::Circle { radius, .. } => {
                    (pos.clone() - radius.clone(), radius.clone() * 2.)
                }
                PlannedLoop::UnorientedPolygon(_) => return None,
                PlannedLoop::Polygon(_) => {
                    if !matches!(body.call(), "box") && body.arg(0)?.call() != "rectangle" {
                        return None;
                    }
                    let PlannedRule::Distance { length, .. } = sketch
                        .rules()
                        .iter()
                        .filter(|r| matches!(r, PlannedRule::Distance { .. }))
                        .nth(axis)?
                    else {
                        return None;
                    };
                    (pos.clone(), length.clone())
                }
            }
        };
        match kind {
            "size" => Some(size),
            "low" => Some(low),
            "high" => Some(low + size),
            _ => None,
        }
    }
}
