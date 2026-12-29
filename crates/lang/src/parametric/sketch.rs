use super::{Kind, Node, axis_step, key};
use feruscad_files::parametric::{
    CardinalAxis, FacingPlane, Formula, Key, Measurement, Parameters, PlannedDirection,
    PlannedLoop, PlannedPlane, PlannedPoint, PlannedProfile2d, PlannedRule, PlannedSketch,
};
use feruscad_kernel::{PlaneName, v2};

#[derive(Default)]
pub(super) struct Sketch {
    points: Vec<PlannedPoint>,
    rules: Vec<PlannedRule>,
}

fn origin() -> [Formula; 2] {
    [Formula::mm(0.), Formula::mm(0.)]
}

pub(super) fn is_zero(formula: &Formula) -> bool {
    formula.cancels()
        || Parameters::default()
            .value_of(formula)
            .is_ok_and(|q| q.value == 0.)
}

// only canonicalize the three orientations where kernel::Plane::named matches
// feruscad::Plane::facing's Z-up sketch axes (+Z -> Xy, -Y -> Xz, +X -> Yz)
fn canonicalize_plane(
    origin: [Formula; 3],
    normal: PlannedDirection,
    x: Option<PlannedDirection>,
) -> PlannedPlane {
    if x.is_none()
        && let PlannedDirection::Cardinal(axis) = normal
    {
        match axis {
            CardinalAxis::PosZ if is_zero(&origin[0]) && is_zero(&origin[1]) => {
                let offset = (!is_zero(&origin[2])).then(|| Box::new(origin[2].clone()));
                return PlannedPlane::Canonical {
                    plane: PlaneName::Xy,
                    offset,
                };
            }
            CardinalAxis::NegY if is_zero(&origin[0]) && is_zero(&origin[2]) => {
                // PlaneName::Xz faces -Y, so positive normal offset moves to -y
                let off = -origin[1].clone();
                let offset = (!is_zero(&off)).then(|| Box::new(off));
                return PlannedPlane::Canonical {
                    plane: PlaneName::Xz,
                    offset,
                };
            }
            CardinalAxis::PosX if is_zero(&origin[1]) && is_zero(&origin[2]) => {
                let offset = (!is_zero(&origin[0])).then(|| Box::new(origin[0].clone()));
                return PlannedPlane::Canonical {
                    plane: PlaneName::Yz,
                    offset,
                };
            }
            _ => {}
        }
    }
    PlannedPlane::Facing(Box::new(FacingPlane { origin, normal, x }))
}

pub(super) fn plane_parts(
    plane: PlannedPlane,
) -> ([Formula; 3], PlannedDirection, Option<PlannedDirection>) {
    match plane {
        PlannedPlane::Axial { origin, normal } => (*origin, *normal, None),
        PlannedPlane::Facing(facing) => (facing.origin, facing.normal, facing.x),
        PlannedPlane::Canonical { plane, offset } => {
            let axis = match plane {
                PlaneName::Xy => CardinalAxis::PosZ,
                PlaneName::Yz => CardinalAxis::PosX,
                PlaneName::Zx => CardinalAxis::PosY,
                PlaneName::Xz => CardinalAxis::NegY,
                PlaneName::Yx => CardinalAxis::NegZ,
                PlaneName::Zy => CardinalAxis::NegX,
            };
            let dist = offset.map(|b| *b).unwrap_or_else(|| Formula::mm(0.));
            (
                axis_step(axis, dist),
                PlannedDirection::Cardinal(axis),
                None,
            )
        }
    }
}

impl Sketch {
    pub(super) fn finish(self, outline: PlannedLoop) -> Option<PlannedSketch> {
        self.with_voids(outline, vec![])
    }

    pub(super) fn with_voids(
        self,
        outline: PlannedLoop,
        holes: Vec<PlannedLoop>,
    ) -> Option<PlannedSketch> {
        PlannedSketch::new(self.points, self.rules, outline, holes).ok()
    }

    pub(super) fn pin(&mut self, [x, y]: [Formula; 2]) -> Key {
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

    pub(super) fn primitive(
        &mut self,
        shape: &Node,
        shift: Option<[Formula; 2]>,
    ) -> Option<PlannedLoop> {
        let at = |i| {
            let [x, y] = match shape.arg(i) {
                Some(p) => p.coords()?,
                None => origin(),
            };
            Some(match &shift {
                Some([dx, dy]) => [x + dx.clone(), y + dy.clone()],
                None => [x, y],
            })
        };
        match shape.call() {
            "rounded_rectangle" => Some(PlannedLoop::RoundedRectangle {
                center: self.pin(at(3)?),
                width: shape.arg(0)?.length()?,
                height: shape.arg(1)?.length()?,
                radius: shape.arg(2)?.length()?,
            }),
            "ellipse" => Some(PlannedLoop::Profile2d(Box::new(
                PlannedProfile2d::Ellipse {
                    center: at(2)?,
                    radius_x: shape.arg(0)?.length()?,
                    radius_y: shape.arg(1)?.length()?,
                },
            ))),
            "cylinder_along" => Some(PlannedLoop::Circle {
                center: self.pin(origin()),
                radius: shape.arg(0)?.length()?,
            }),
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
            "regular" => {
                let sides = shape.arg(0)?.scalar()?;
                let half = Formula::degrees(180.) / sides.clone();
                // regular starts just to the right of the bottom flat. The IR starts at +Y.
                Some(PlannedLoop::Profile2d(Box::new(
                    PlannedProfile2d::RegularPolygon {
                        center: at(2)?,
                        radius: shape.arg(1)?.length()?.positive_length() / 2. / half.clone().cos(),
                        sides,
                        rotation: half - Formula::degrees(180.),
                    },
                )))
            }
            "sketch_polygon" => self.constrained(shape),
            "polygon" => {
                if let Kind::Lists(rows) = &shape.arg(0)?.kind {
                    if shift.is_some() {
                        return None;
                    }
                    return rows.polygon(self);
                }
                let points = shape.arg(0)?.items()?;
                let corners = points
                    .iter()
                    .map(|p| {
                        let [x, y] = p.coords()?;
                        Some(self.pin(match &shift {
                            Some([dx, dy]) => [x + dx.clone(), y + dy.clone()],
                            None => [x, y],
                        }))
                    })
                    .collect::<Option<_>>()?;
                Some(PlannedLoop::UnorientedPolygon(corners))
            }
            _ => None,
        }
    }
}

impl super::Lower<'_> {
    pub(super) fn rounded_dimensions(&self, shape: &Node) -> Option<[f64; 3]> {
        let parameters = Parameters::new(
            self.formulas
                .iter()
                .map(|(_, k, f)| (k.clone(), f.clone()))
                .collect(),
        )
        .ok()?;
        PlannedLoop::rounded_dimensions(
            &parameters,
            &shape.arg(0)?.length()?,
            &shape.arg(1)?.length()?,
            &shape.arg(2)?.length()?,
        )
        .ok()
    }
}

impl Node {
    pub(super) fn plane(&self) -> Option<PlannedPlane> {
        match self.call() {
            "GROUND" => Some(PlannedPlane::canonical(PlaneName::Xy)),
            "FRONT" => Some(PlannedPlane::canonical(PlaneName::Xz)),
            "SIDE" => Some(PlannedPlane::canonical(PlaneName::Yz)),
            "plane" => {
                let origin = self.arg(0)?.coords::<3>()?;
                let normal = self.arg(1)?.direction()?;
                Some(canonicalize_plane(origin, normal, None))
            }
            "with_x" => {
                let base = self.arg(0)?.plane()?;
                let x = self.arg(1)?.direction()?;
                Some(base.with_x(x))
            }
            "moved" => {
                let base = self.arg(0)?.plane()?;
                let shift = self.arg(1)?.coords::<3>()?;
                let (origin, normal, x) = plane_parts(base);
                let shifted = std::array::from_fn(|i| {
                    if is_zero(&origin[i]) {
                        shift[i].clone()
                    } else {
                        origin[i].clone() + shift[i].clone()
                    }
                });
                Some(canonicalize_plane(shifted, normal, x))
            }
            _ => None,
        }
    }

    pub(super) fn drill(&self, end_z: Option<&Formula>) -> Option<(PlannedPlane, PlannedSketch)> {
        if self.extra(6) {
            return None;
        }
        let [x, y, z] = self.arg(1)?.coords()?;
        let way = self.arg(2)?;
        let (plane, center) = if way.is_down() && Some(&z) == end_z {
            let plane = if is_zero(&z) {
                PlannedPlane::xy()
            } else {
                PlannedPlane::xy_offset(z)
            };
            (plane, [x, y])
        } else {
            // Depth::Drill uses the whole axis for a plain through hole.
            // Retain the authored mouth and direction even off the top face.
            (
                PlannedPlane::facing([x, y, z], way.direction()?.reversed()),
                origin(),
            )
        };
        let mut plan = Sketch::default();
        let outline = PlannedLoop::Circle {
            center: plan.pin(center),
            radius: self.arg(3)?.length()?,
        };
        let sketch = PlannedSketch::new(plan.points, plan.rules, outline, vec![]).ok()?;
        Some((plane, sketch))
    }

    pub(super) fn pad(&self) -> Option<(PlannedPlane, PlannedSketch, Formula)> {
        let (plane, profile, height) = match self.call() {
            "extrude" => {
                let plane = match self.arg(2) {
                    Some(p) => p.plane()?,
                    None => PlannedPlane::xy(),
                };
                (plane, self.arg(0)?, self.arg(1)?.length()?)
            }
            "box" => {
                let height = self.arg(2)?.length()?;
                let [_, _, z] = self.arg(3)?.coords()?;
                let offset = z - height.clone() / 2.;
                let plane = if is_zero(&offset) {
                    PlannedPlane::xy()
                } else {
                    PlannedPlane::xy_offset(offset)
                };
                (plane, self, height)
            }
            "cylinder_along" => {
                let from = self.arg(1)?.coords::<3>()?;
                let to = self.arg(2)?.coords::<3>()?;
                let delta = std::array::from_fn(|i| to[i].clone() - from[i].clone());
                let [x, y, z] = delta.clone();
                let length = (x.squared() + y.squared() + z.squared()).sqrt();
                (
                    PlannedPlane::Axial {
                        origin: Box::new(from),
                        normal: Box::new(PlannedDirection::Vector(delta)),
                    },
                    self,
                    length,
                )
            }
            "cylinder" => {
                let [_, _, z] = self.arg(2)?.coords()?;
                let plane = if is_zero(&z) {
                    PlannedPlane::xy()
                } else {
                    PlannedPlane::xy_offset(z)
                };
                (plane, self, self.arg(1)?.length()?)
            }
            _ => return None,
        };
        Some((plane, profile.profile_sketch()?, height))
    }

    pub(super) fn profile_sketch(&self) -> Option<PlannedSketch> {
        let mut plan = Sketch::default();
        let (outer, holes) = match self.call() {
            "with_holes" => (self.arg(0)?, self.arg(1)?.items()?),
            _ => (self, &[][..]),
        };
        let outline = plan.profile(outer)?;
        let holes = holes
            .iter()
            .map(|hole| plan.profile(hole))
            .collect::<Option<_>>()?;
        PlannedSketch::new(plan.points, plan.rules, outline, holes).ok()
    }

    pub(super) fn component(&self, axis: usize) -> Option<Kind> {
        let mut target = self.arg(0)?;
        if self.call() == "size" {
            if target.call() == "bounds" {
                target = target.arg(0)?;
            }
            let axis = [Measurement::SizeX, Measurement::SizeY, Measurement::SizeZ][axis];
            return Some(Kind::Extent(target.site(), axis));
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
        let (plane, sketch, height) = body.pad()?;
        let (canonical, offset) = plane.canonical_plane()?;
        let offset = offset.cloned().unwrap_or_else(|| Formula::mm(0.));
        let sketch_axis = |sketch_dim: usize| -> Option<(Formula, Formula)> {
            let PlannedRule::Coordinates { x, y, .. } = sketch.rules().first()? else {
                return None;
            };
            let pos = if sketch_dim == 0 { x } else { y };
            match sketch.outline() {
                PlannedLoop::Circle { radius, .. } => {
                    Some((pos.clone() - radius.clone(), radius.clone() * 2.))
                }
                PlannedLoop::RoundedRectangle { width, height, .. } => {
                    let size = if sketch_dim == 0 { width } else { height };
                    Some((pos.clone() - size.clone() / 2., size.clone()))
                }
                PlannedLoop::Profile2d(_) | PlannedLoop::UnorientedPolygon(_) => None,
                PlannedLoop::Polygon(_) => {
                    if !matches!(body.call(), "box") && body.arg(0)?.call() != "rectangle" {
                        return None;
                    }
                    let PlannedRule::Distance { length, .. } = sketch
                        .rules()
                        .iter()
                        .filter(|r| matches!(r, PlannedRule::Distance { .. }))
                        .nth(sketch_dim)?
                    else {
                        return None;
                    };
                    Some((pos.clone(), length.clone()))
                }
            }
        };
        let travel = |start: Formula, h: Formula| (start + h.clone().min(Formula::mm(0.)), h.abs());
        let (low, size) = match (canonical, axis) {
            // Xy (GROUND): x->+X, y->+Y, normal->+Z
            (PlaneName::Xy, 0) => sketch_axis(0)?,
            (PlaneName::Xy, 1) => sketch_axis(1)?,
            (PlaneName::Xy, 2) => travel(offset, height),
            // Xz (FRONT): x->+X, y->+Z, normal->-Y
            (PlaneName::Xz, 0) => sketch_axis(0)?,
            (PlaneName::Xz, 1) => travel(-offset, -height),
            (PlaneName::Xz, 2) => sketch_axis(1)?,
            // Yz (SIDE): x->+Y, y->+Z, normal->+X
            (PlaneName::Yz, 0) => travel(offset, height),
            (PlaneName::Yz, 1) => sketch_axis(0)?,
            (PlaneName::Yz, 2) => sketch_axis(1)?,
            _ => return None,
        };
        match kind {
            "size" => Some(size),
            "low" => Some(low),
            "high" => Some(low + size),
            _ => None,
        }
    }
}
