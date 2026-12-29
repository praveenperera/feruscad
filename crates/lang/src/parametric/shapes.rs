//! Solids in part coordinates, including solids used as independent tools.
use super::{Node, key, sketch::is_zero, solid::FeatureNames};
use feruscad_files::parametric::{
    Boolean, CardinalAxis, Formula, Key, Operand, PlannedDirection, PlannedFeature, PlannedPath3D,
    PlannedPlane, PlannedSection, PlannedShape, PlannedShapeOp, StepOrigin, Work,
};

impl Node {
    pub(super) fn operand(&self, name: Key, names: &mut FeatureNames) -> Option<Operand> {
        if let Some((on, sketch, height)) = self.pad() {
            return Some(Operand::Prism {
                on,
                sketch,
                height: self.pad_height(height),
            });
        }
        if let Some(m) = self.mechanical() {
            return Some(Operand::Mechanical(m));
        }
        if let Some(shape) = self.advanced_shape() {
            return Some(Operand::Advanced(shape));
        }
        // A hollow pipe needs the bore step as well as the outside.
        if matches!(
            self.call(),
            "sphere" | "cone" | "torus" | "loft" | "revolve" | "hull"
        ) {
            return self.shape(names).map(Operand::Shape);
        }
        Some(Operand::Construction(Box::new(self.chain(name, names)?)))
    }

    pub(super) fn shape(&self, names: &mut FeatureNames) -> Option<PlannedShape> {
        let upright = |at: &Node| {
            Some(PlannedPlane::facing(
                at.coords()?,
                PlannedDirection::Cardinal(CardinalAxis::PosZ),
            ))
        };
        Some(match self.call() {
            "cone" => PlannedShape::Cone {
                on: upright(self.arg(3)?)?,
                bottom_radius: self.arg(0)?.length()?,
                top_radius: self.arg(1)?.length()?,
                height: self.arg(2)?.length()?,
            },
            "sphere" => PlannedShape::Sphere {
                radius: self.arg(0)?.length()?,
                center: self.arg(1)?.coords()?,
            },
            "torus" => PlannedShape::Torus {
                on: upright(self.arg(2)?)?,
                major_radius: self.arg(0)?.length()?,
                minor_radius: self.arg(1)?.length()?,
            },
            "sweep" => self.upright_sweep()?,
            "inward_ridge" => self.arg(0)?.ridge_loft(self.arg(1)?.index()?)?,
            "revolve" => self.revolve()?,
            // A filled free-surface loft through wires uses different geometry.
            // Only the solid section overload replays as a ruled loft.
            "loft" if !self.extra(2) && self.arg(1).is_none_or(|c| c.call() == "Ruled") => {
                let sections = self
                    .arg(0)?
                    .items()?
                    .iter()
                    .map(|s| {
                        if s.call() != "section" {
                            return None;
                        }
                        Some(PlannedSection {
                            on: s.arg(1)?.plane()?,
                            sketch: s.arg(0)?.profile_sketch()?,
                        })
                    })
                    .collect::<Option<_>>()?;
                PlannedShape::Loft { sections }
            }
            "pipe" => {
                let (path, bore) = self.passage()?;
                PlannedShape::Pipe {
                    path,
                    radius: bore + self.arg(1)?.length()?.positive_length(),
                }
            }
            "hull" => PlannedShape::Hull(
                self.arg(0)?
                    .items()?
                    .iter()
                    .enumerate()
                    .map(|(i, tool)| tool.operand(key(&format!("tool_{i}")), names))
                    .collect::<Option<_>>()?,
            ),
            _ => return None,
        })
    }

    pub(super) fn wire(&self) -> Option<PlannedPath3D> {
        Some(match self.call() {
            "wire" => PlannedPath3D::Polyline(
                self.arg(0)?
                    .items()?
                    .iter()
                    .map(|p| p.coords())
                    .collect::<Option<_>>()?,
            ),
            "wire_arc" => PlannedPath3D::Arc(Box::new([
                self.arg(0)?.coords()?,
                self.arg(1)?.coords()?,
                self.arg(2)?.coords()?,
            ])),
            _ => return None,
        })
    }

    fn passage(&self) -> Option<(PlannedPath3D, Formula)> {
        let [arm] = self.arg(0)?.items()? else {
            return None;
        };
        if arm.call() != "pipe_arm" {
            return None;
        }
        Some((
            arm.arg(0)?.wire()?,
            arm.arg(1)?.length()?.positive_length() / 2.,
        ))
    }

    pub(super) fn pipe_bore(&self, name: Key) -> Option<PlannedFeature> {
        let (path, radius) = self.passage()?;
        Some(PlannedFeature {
            name,
            origin: StepOrigin::Authored,
            work: Work::Boolean {
                op: Boolean::Cut,
                tool: Operand::Shape(PlannedShape::Pipe { path, radius }),
            },
        })
    }

    fn revolve(&self) -> Option<PlannedShape> {
        let on = match self.arg(3) {
            Some(p) => p.plane()?,
            None => PlannedPlane::xy(),
        };
        // The language axis is in world coordinates. The IR axis is local to the sketch.
        let (origin, normal, x) = super::sketch::plane_parts(on.clone());
        if x.is_some() {
            return None;
        }
        let [i, j, k] = match normal {
            PlannedDirection::Cardinal(CardinalAxis::PosZ) => [0, 1, 2],
            PlannedDirection::Cardinal(CardinalAxis::NegY) => [0, 2, 1],
            PlannedDirection::Cardinal(CardinalAxis::PosX) => [1, 2, 0],
            _ => return None,
        };
        let axis = self.arg(1)?;
        let (point, dir) = if axis.call() == "axis" {
            (axis.arg(0)?.coords::<3>()?, axis.arg(1)?.direction()?)
        } else {
            (std::array::from_fn(|_| Formula::mm(0.)), axis.direction()?)
        };
        if point[k] != origin[k] && !is_zero(&(point[k].clone() - origin[k].clone())) {
            return None;
        }
        let dir = match dir {
            PlannedDirection::Cardinal(axis) => {
                super::axis_step(axis, Formula::mm(1.)).map(|x| x / Formula::mm(1.))
            }
            PlannedDirection::Vector(v) => v.map(|x| x / Formula::mm(1.)),
        };
        if !is_zero(&dir[k]) {
            return None;
        }
        Some(PlannedShape::Revolve {
            on,
            sketch: self.arg(0)?.profile_sketch()?,
            axis_origin: [
                point[i].clone() - origin[i].clone(),
                point[j].clone() - origin[j].clone(),
            ],
            axis_dir: [dir[i].clone(), dir[j].clone()],
            angle: match self.arg(2) {
                Some(a) => a.scalar()?,
                None => Formula::degrees(360.),
            },
        })
    }

    pub(super) fn move_work(&self) -> Option<Work> {
        Some(Work::ShapeOp(match self.call() {
            "mirror" => PlannedShapeOp::Mirror(self.arg(0)?.plane()?),
            "stretch" => {
                let center = self.arg(3)?.coords()?;
                PlannedShapeOp::Resize {
                    scale: [
                        self.arg(0)?.scalar()?,
                        self.arg(1)?.scalar()?,
                        self.arg(2)?.scalar()?,
                    ],
                    about: (!center.iter().all(is_zero)).then_some(center),
                }
            }
            _ => return Some(Work::Move(self.motion()?)),
        }))
    }

    pub(super) fn shape_op(&self, first: &Key) -> Option<PlannedShapeOp> {
        Some(match self.call() {
            "resized" => {
                // Only convert target dimensions when the original extents are formulas.
                let stock = self.arg(0)?;
                if stock.call() != "box"
                    && !(stock.call() == "extrude" && stock.arg(0)?.call() == "rectangle")
                {
                    return None;
                }
                let mut scale = [None, None, None];
                for (i, factor) in scale.iter_mut().enumerate() {
                    if let Some(size) = self.arg(i + 1) {
                        *factor = Some(size.length()?.positive_length() / stock.extent(i)?);
                    }
                }
                let follow = match self.arg(4) {
                    Some(flag) => flag.truth()?,
                    None => false,
                };
                let first = scale.iter().flatten().next()?;
                let default = if follow {
                    first.clone()
                } else {
                    Formula::number(1.)
                };
                PlannedShapeOp::Resize {
                    scale: scale.map(|f| f.unwrap_or_else(|| default.clone())),
                    about: None,
                }
            }
            "shell" => {
                let stock = self.arg(0)?;
                let choice = self.arg(1)?;
                let open_faces = if matches!(choice.call(), "named_face" | "named_faces")
                    && choice.arg(0)?.site() == stock.site()
                {
                    vec![choice.arg(1)?.face(stock)?]
                } else {
                    if stock.call() != "extrude"
                        || stock.arg(0)?.call() != "rounded_rectangle"
                        || stock.arg(2).is_some()
                        || self.extra(3)
                    {
                        return None;
                    }
                    let cap = feruscad_kernel::FaceName::feature(first.as_str());
                    vec![if choice.cap_direction()? {
                        cap.end()
                    } else {
                        cap.start()
                    }]
                };
                PlannedShapeOp::Shell {
                    thickness: self.arg(2)?.length()?,
                    open_faces,
                }
            }
            "hollow" => PlannedShapeOp::Hollow {
                wall: self.arg(1)?.length()?,
            },
            "offset" => PlannedShapeOp::Offset {
                distance: self.arg(1)?.length()?,
            },
            _ => return None,
        })
    }
}

impl super::Lower<'_> {
    pub(super) fn inward(&mut self, node: &super::Value) -> Option<super::Value> {
        use std::f64::consts::TAU;
        if node.extra(8) || node.arg(6).is_some_and(|h| h.call() != "Right") {
            return None;
        }
        let fixed = self.constants();
        let length = |i| Some(fixed.value_of(&node.arg(i)?.length()?).ok()?.value);
        let (base, pitch, height) = (length(0)?, length(1)?, length(2)?);
        let (depth, wall, crest) = (length(3)?, length(4)?, length(5)?);
        let root = 0.3;
        let half = wall + (wall - crest) / depth * root;
        if !(depth > 0.
            && base > depth
            && pitch > 0.
            && height > 0.
            && crest > 0.
            && wall > crest
            && half <= pitch / 2.)
        {
            return None;
        }
        let radius = base + root;
        let turns = height / pitch;
        let angle = (2. * feruscad_trig::acos(1. - 0.01 / radius)).min(8_f64.to_radians());
        let steps = (turns * TAU / angle - 1e-9).ceil();
        if !(1.0..=512.).contains(&steps) {
            return None;
        }
        let count = self.node(node.span, super::Kind::Whole(steps as i64));
        Some(self.node(
            node.span,
            super::pattern::call("inward_ridge", [node.clone(), count]),
        ))
    }
}

impl Node {
    fn ridge_loft(&self, steps: usize) -> Option<PlannedShape> {
        let radius = self.arg(0)?.length()?;
        let pitch = self.arg(1)?.length()?;
        let height = self.arg(2)?.length()?;
        let depth = self.arg(3)?.length()?.positive_length();
        let wall = self.arg(4)?.length()?.positive_length();
        let crest = self.arg(5)?.length()?.positive_length();
        let half = wall.clone() + (wall - crest.clone()) / depth.clone() * Formula::mm(0.3);
        let foot = radius.clone() + Formula::mm(0.3);
        let tip = radius - depth;
        let mut plan = super::sketch::Sketch::default();
        let corners = vec![
            plan.pin([foot.clone(), -half.clone()]),
            plan.pin([tip.clone(), -crest.clone()]),
            plan.pin([tip, crest]),
            plan.pin([foot, half]),
        ];
        let sketch = plan.finish(feruscad_files::parametric::PlannedLoop::UnorientedPolygon(
            corners,
        ))?;
        let sections = (0..=steps)
            .map(|i| {
                let z = height.clone() * (i as f64 / steps as f64);
                let angle = Formula::degrees(360.) * (z.clone() / pitch.clone());
                let normal = PlannedDirection::Vector([
                    Formula::mm(1.) * angle.clone().sin(),
                    Formula::mm(-1.) * angle.cos(),
                    Formula::mm(0.),
                ]);
                PlannedSection {
                    on: PlannedPlane::facing([Formula::mm(0.), Formula::mm(0.), z], normal),
                    sketch: sketch.clone(),
                }
            })
            .collect();
        Some(PlannedShape::Loft { sections })
    }
}

fn bezier_steps(curve: feruscad_kernel::SpaceCurve, reach: f64) -> Option<usize> {
    let feruscad_kernel::SpaceCurve::Bezier { from, a, b, to } = curve else {
        return None;
    };
    let mut most = 1f64;
    for i in 0..=128 {
        let t = f64::from(i) / 128.;
        let u = 1. - t;
        let v = (a - from) * (3. * u * u) + (b - a) * (6. * u * t) + (to - b) * (3. * t * t);
        let bend = (b - a * 2. + from) * (6. * u) + (to - b * 2. + a) * (6. * t);
        let speed = v.len();
        if speed <= 1e-9 {
            return None;
        }
        let turn = v.cross(bend).len() / (speed * speed);
        most = most
            .max(((speed + reach * turn) * turn / 0.08).sqrt())
            .max(turn / 8_f64.to_radians());
    }
    Some((most - 1e-9).ceil() as usize)
}

impl Node {
    fn upright_sweep(&self) -> Option<PlannedShape> {
        use feruscad_kernel as k;
        let profile = self.arg(0)?;
        let path = self.arg(1)?;
        let frame = self.arg(2)?;
        if profile.call() != "rectangle"
            || profile.extra(2)
            || path.call() != "wire_through"
            || path.extra(1)
            || frame.call() != "Upright"
            || self.extra(3)
        {
            return None;
        }
        let PlannedDirection::Cardinal(dir) = frame.arg(0)?.direction()? else {
            return None;
        };
        let up = dir.direction();
        let fixed = super::Parameters::default();
        let mm = |q: Formula| Some(fixed.value_of(&q).ok()?.value);
        let w = mm(profile.arg(0)?.length()?)?;
        let h = mm(profile.arg(1)?.length()?)?;
        let reach = (w * w + h * h).sqrt() / 2.;
        let points = path
            .arg(0)?
            .items()?
            .iter()
            .map(|p| {
                let [x, y, z] = p.coords()?;
                Some(k::v3(mm(x)?, mm(y)?, mm(z)?))
            })
            .collect::<Option<Vec<_>>>()?;
        let wire = k::Wire::through(&points).ok()?;
        if wire.is_closed() {
            return None;
        }
        let sketch = profile.profile_sketch()?;
        let coords = |p: k::V3| [p.x, p.y, p.z].map(Formula::mm);
        let mut sections = vec![];
        for &curve in wire.curves() {
            let n = bezier_steps(curve, reach)?;
            if sections.len().checked_add(n)? > 1024 {
                return None;
            }
            for i in usize::from(!sections.is_empty())..=n {
                let t = i as f64 / n as f64;
                let normal = curve.tangent(t).vector();
                let x = up.vector().cross(normal);
                if x.len() < 1e-6 {
                    return None;
                }
                let on = PlannedPlane::facing(
                    coords(curve.at(t)),
                    PlannedDirection::Vector(coords(normal)),
                )
                .with_x(PlannedDirection::Vector(coords(x.unit())));
                sections.push(PlannedSection {
                    on,
                    sketch: sketch.clone(),
                });
            }
        }
        let rect = k::Loop::rectangle(w, h, Default::default()).ok()?;
        let options = k::SweepOptions {
            frame: k::SweepFrame::Upright(up),
            ..Default::default()
        };
        let swept = k::sweep(&k::Profile::new(rect).ok()?, &wire, &options).ok()?;
        (swept.points().len() == 4 * sections.len()).then_some(PlannedShape::Loft { sections })
    }
}
