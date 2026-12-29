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
        // A hollow pipe needs the bore step as well as the outside.
        if matches!(
            self.call(),
            "sphere" | "cone" | "torus" | "loft" | "sweep" | "revolve" | "hull"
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
            "sweep" if !self.extra(2) => {
                let disk = self.arg(0)?.outline()?;
                if disk.call() != "circle" {
                    return None;
                }
                if let Some(at) = disk.arg(1)
                    && !at.coords::<2>()?.iter().all(is_zero)
                {
                    return None;
                }
                PlannedShape::Pipe {
                    path: self.arg(1)?.wire()?,
                    radius: disk.arg(0)?.length()?,
                }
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

    fn wire(&self) -> Option<PlannedPath3D> {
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

    pub(super) fn shape_op(&self) -> Option<PlannedShapeOp> {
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
                if !matches!(choice.call(), "named_face" | "named_faces")
                    || choice.arg(0)?.site() != stock.site()
                {
                    return None;
                }
                PlannedShapeOp::Shell {
                    thickness: self.arg(2)?.length()?,
                    open_faces: vec![choice.arg(1)?.face(stock)?],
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
