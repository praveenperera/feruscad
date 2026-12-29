//! Formula-driven sweeps, face edits and topology queries.
use super::*;
use crate::parametric::PlannedDirection;

/// Predicates intersect in order, evaluated on the current solid at each rebuild.
#[derive(Clone, Debug, PartialEq)]
pub enum PlannedEdgeFilter {
    /// Inside corner.
    Concave,
    /// Outside corner.
    Convex,
    /// Line segment.
    Straight,
    /// Nonlinear, noncircular edge, as in the kernel finder.
    Curved,
    /// Parallel or antiparallel at the midpoint.
    Along(PlannedDirection),
    /// Passes through a point in part coordinates.
    At([Formula; 3]),
}

/// A free solid constructed from editable sections or a thread tooth.
#[derive(Clone, Debug, PartialEq)]
#[expect(missing_docs, reason = "fields follow kernel geometry names")]
pub enum PlannedAdvancedShape {
    /// Sweep with path and up expressed in the local frame of the datum.
    Sweep {
        on: PlannedPlane,
        sketch: PlannedSketch,
        path: PlannedPath3D,
        up: Option<PlannedDirection>,
    },
    /// Interpolate profiles at increasing shares from zero to one. False selects smooth interpolation.
    SweepBetween {
        stops: Vec<(Formula, PlannedSketch)>,
        path: PlannedPath3D,
        straight: bool,
        up: Option<PlannedDirection>,
    },
    /// Extrusion with a bevel at each end.
    BeveledExtrude {
        on: PlannedPlane,
        sketch: PlannedSketch,
        height: Formula,
        bevel: Formula,
    },
    /// Right-handed external tooth. Crest and half_width are half widths in length units.
    ThreadRidge {
        radius: Formula,
        pitch: Formula,
        height: Formula,
        depth: Formula,
        half_width: Formula,
        crest: Formula,
    },
}

/// A modification of the current solid.
#[derive(Clone, Debug, PartialEq)]
#[expect(missing_docs, reason = "fields follow kernel geometry names")]
pub enum PlannedAdvancedOp {
    /// Smooth union using a sampling cell of at most one quarter radius.
    Blend {
        other: Box<Operand>,
        radius: Formula,
        cell: Formula,
    },
    /// Outward shell opening the named faces and optionally all planar faces.
    ShellAround {
        wall: Formula,
        open_flat: bool,
        open_faces: Vec<FaceName>,
    },
    /// Form a plate from selected faces.
    Thicken {
        faces: Vec<FaceName>,
        thickness: Formula,
    },
    /// Tilt faces about the neutral plane, whose normal sets the pull direction.
    Draft {
        faces: Vec<FaceName>,
        angle: Formula,
        neutral: PlannedPlane,
    },
    /// Stretch at a cross section a signed distance along the axis from the origin.
    Stretch {
        axis: PlannedDirection,
        at: Formula,
        delta: Formula,
    },
    /// Signed normal offsets for the selected faces and the remaining faces.
    MoveFaces {
        faces: Vec<FaceName>,
        distance: Formula,
        others: Formula,
    },
    /// Push a region along its normal.
    PushFaces {
        faces: Vec<FaceName>,
        distance: Formula,
    },
    /// Round the matching edges.
    RoundFiltered {
        filter: Vec<PlannedEdgeFilter>,
        radius: Formula,
    },
    /// Chamfer the matching edges equally on both sides.
    ChamferFiltered {
        filter: Vec<PlannedEdgeFilter>,
        size: Formula,
    },
}

impl FirstWork {
    /// Keep the outer enum compatible with exhaustive extrusion adapters.
    #[allow(non_snake_case)]
    pub fn Advanced(value: PlannedAdvancedShape) -> Self {
        Self::Shape(PlannedShape::Advanced(Box::new(value)))
    }
    /// Borrow an advanced feature.
    pub fn advanced(&self) -> Option<&PlannedAdvancedShape> {
        match self {
            Self::Shape(PlannedShape::Advanced(value)) => Some(value),
            _ => None,
        }
    }
}
impl Operand {
    /// Keep the outer enum compatible with exhaustive extrusion adapters.
    #[allow(non_snake_case)]
    pub fn Advanced(value: PlannedAdvancedShape) -> Self {
        Self::Shape(PlannedShape::Advanced(Box::new(value)))
    }
    /// Borrow an advanced feature.
    pub fn advanced(&self) -> Option<&PlannedAdvancedShape> {
        match self {
            Self::Shape(PlannedShape::Advanced(value)) => Some(value),
            _ => None,
        }
    }
}
impl Work {
    /// Keep the outer enum compatible with exhaustive extrusion adapters.
    #[allow(non_snake_case)]
    pub fn Advanced(value: PlannedAdvancedOp) -> Self {
        Self::ShapeOp(PlannedShapeOp::Advanced(Box::new(value)))
    }
    /// Borrow an advanced feature.
    pub fn advanced(&self) -> Option<&PlannedAdvancedOp> {
        match self.shape_op()? {
            PlannedShapeOp::Advanced(value) => Some(value),
            _ => None,
        }
    }
}

impl PlannedAdvancedShape {
    pub(super) fn kind(&self) -> FeatureKind {
        match self {
            Self::Sweep { .. } => FeatureKind::Pipe,
            Self::SweepBetween { .. } => FeatureKind::Loft,
            Self::BeveledExtrude { .. } => FeatureKind::Prism,
            Self::ThreadRidge { .. } => FeatureKind::Mechanical,
        }
    }
    pub(super) fn sketches(&self) -> Vec<&PlannedSketch> {
        match self {
            Self::Sweep { sketch, .. } | Self::BeveledExtrude { sketch, .. } => vec![sketch],
            Self::SweepBetween { stops, .. } => stops.iter().map(|(_, s)| s).collect(),
            Self::ThreadRidge { .. } => vec![],
        }
    }
    pub(super) fn sketch(&self) -> Option<&PlannedSketch> {
        self.sketches().into_iter().next()
    }
    pub(super) fn sizes(&self) -> Vec<Sized<'_>> {
        let mut all = Vec::new();
        match self {
            Self::Sweep { on, .. } => all.extend(on.sizes()),
            Self::SweepBetween { stops, .. } => {
                for (i, (at, s)) in stops.iter().enumerate() {
                    all.extend(numbers("share", std::slice::from_ref(at)));
                    if i > 0 {
                        all.extend(s.sizes());
                    }
                }
            }
            Self::BeveledExtrude {
                on, height, bevel, ..
            } => {
                all.extend(on.sizes());
                all.extend([
                    Sized::positive("height", height),
                    Sized::length("bevel", bevel),
                ]);
            }
            Self::ThreadRidge {
                radius,
                pitch,
                height,
                depth,
                half_width,
                crest,
            } => all.extend([
                Sized::positive("radius", radius),
                Sized::positive("pitch", pitch),
                Sized::positive("height", height),
                Sized::positive("depth", depth),
                Sized::positive("half_width", half_width),
                Sized::length("crest", crest),
            ]),
        }
        if let Self::Sweep { path, up, .. } | Self::SweepBetween { path, up, .. } = self {
            let points: &[_] = match path {
                PlannedPath3D::Polyline(p) => p,
                PlannedPath3D::Arc(p) => &p[..],
            };
            all.extend(lengths("path", points.as_flattened()));
            all.extend(up.iter().flat_map(PlannedDirection::sizes));
        }
        all
    }
    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = Vec::new();
        match self {
            Self::Sweep {
                on,
                sketch,
                path,
                up,
            } => {
                all.extend(on.formulas_mut());
                all.extend(sketch.formulas_mut());
                path_formulas(path, up, &mut all);
            }
            Self::SweepBetween {
                stops, path, up, ..
            } => {
                for (at, s) in stops {
                    all.push(at);
                    all.extend(s.formulas_mut());
                }
                path_formulas(path, up, &mut all);
            }
            Self::BeveledExtrude {
                on,
                sketch,
                height,
                bevel,
            } => {
                all.extend(on.formulas_mut());
                all.extend(sketch.formulas_mut());
                all.extend([height, bevel]);
            }
            Self::ThreadRidge {
                radius,
                pitch,
                height,
                depth,
                half_width,
                crest,
            } => all.extend([radius, pitch, height, depth, half_width, crest]),
        }
        all
    }
    pub(super) fn check(&self, name: &Key, p: &Parameters) -> Result<(), ModelError> {
        let bad = |why| ModelError::InvalidShape {
            feature: name.clone(),
            why,
        };
        let value = |f| {
            p.value_of(f)
                .map(|v| v.value)
                .map_err(|why| formula_error(name.as_str(), why))
        };
        match self {
            Self::Sweep {
                path: PlannedPath3D::Polyline(points),
                ..
            }
            | Self::SweepBetween {
                path: PlannedPath3D::Polyline(points),
                ..
            } if points.len() < 2 => return Err(bad("a sweep needs at least two path points")),
            Self::SweepBetween { stops, .. } => {
                let mut last = None;
                for (at, _) in stops {
                    let share = value(at)?;
                    if last.map_or(share != 0., |prev| share <= prev) {
                        return Err(bad("sweep shares must increase from zero"));
                    }
                    last = Some(share);
                }
                if last != Some(1.) {
                    return Err(bad("sweep shares must end at one"));
                }
            }
            Self::BeveledExtrude { height, bevel, .. }
                if value(bevel)? < 0. || 2. * value(bevel)? >= value(height)? =>
            {
                return Err(bad(
                    "bevel must be nonnegative and less than half the height",
                ));
            }
            Self::ThreadRidge {
                crest, half_width, ..
            } if value(crest)? < 0. || value(crest)? >= value(half_width)? => {
                return Err(bad("crest must be nonnegative and narrower than the tooth"));
            }
            _ => {}
        }
        Ok(())
    }
}

fn path_formulas<'a>(
    path: &'a mut PlannedPath3D,
    up: &'a mut Option<PlannedDirection>,
    all: &mut Vec<&'a mut Formula>,
) {
    let points: &mut [_] = match path {
        PlannedPath3D::Polyline(p) => p,
        PlannedPath3D::Arc(p) => &mut p[..],
    };
    all.extend(points.as_flattened_mut());
    all.extend(up.iter_mut().flat_map(PlannedDirection::formulas_mut));
}

impl PlannedAdvancedOp {
    pub(in crate::history::parametric) fn tool(&self) -> Option<&Operand> {
        if let Self::Blend { other, .. } = self {
            Some(other)
        } else {
            None
        }
    }
    pub(super) fn kind(&self) -> FeatureKind {
        match self {
            Self::Blend { .. } => FeatureKind::Join,
            Self::ShellAround { .. } => FeatureKind::Shell,
            Self::Thicken { .. } | Self::MoveFaces { .. } | Self::PushFaces { .. } => {
                FeatureKind::Offset
            }
            Self::Draft { .. } | Self::Stretch { .. } => FeatureKind::Resize,
            Self::RoundFiltered { .. } => FeatureKind::Fillet,
            Self::ChamferFiltered { .. } => FeatureKind::Chamfer,
        }
    }
    pub(super) fn faces(&self) -> Vec<&FaceName> {
        match self {
            Self::ShellAround {
                open_faces: faces, ..
            }
            | Self::Thicken { faces, .. }
            | Self::Draft { faces, .. }
            | Self::MoveFaces { faces, .. }
            | Self::PushFaces { faces, .. } => faces.iter().collect(),
            _ => Vec::new(),
        }
    }
    pub(super) fn sizes(&self) -> Vec<Sized<'_>> {
        match self {
            Self::Blend {
                other,
                radius,
                cell,
            } => {
                let mut all = other.sizes();
                all.extend([
                    Sized::positive("radius", radius),
                    Sized::positive("cell", cell),
                ]);
                all
            }
            Self::ShellAround { wall, .. } => vec![Sized::positive("wall", wall)],
            Self::Thicken { thickness, .. } => vec![Sized::length("thickness", thickness)],
            Self::Draft { angle, neutral, .. } => {
                let mut all = neutral.sizes();
                all.push(Sized::angle("angle", angle));
                all
            }
            Self::Stretch { axis, at, delta } => {
                let mut all = axis.sizes();
                all.extend([Sized::length("at", at), Sized::length("delta", delta)]);
                all
            }
            Self::MoveFaces {
                distance, others, ..
            } => vec![
                Sized::length("distance", distance),
                Sized::length("others", others),
            ],
            Self::PushFaces { distance, .. } => vec![Sized::length("distance", distance)],
            Self::RoundFiltered { filter, radius }
            | Self::ChamferFiltered {
                filter,
                size: radius,
            } => {
                let label = if matches!(self, Self::RoundFiltered { .. }) {
                    "radius"
                } else {
                    "size"
                };
                let mut all = vec![Sized::positive(label, radius)];
                for f in filter {
                    match f {
                        PlannedEdgeFilter::Along(d) => all.extend(d.sizes()),
                        PlannedEdgeFilter::At(p) => all.extend(lengths("at", p)),
                        _ => {}
                    }
                }
                all
            }
        }
    }
    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Blend {
                other,
                radius,
                cell,
            } => {
                let mut all = other.formulas_mut();
                all.extend([radius, cell]);
                all
            }
            Self::ShellAround { wall, .. } => vec![wall],
            Self::Thicken { thickness, .. } => vec![thickness],
            Self::Draft { angle, neutral, .. } => {
                let mut all = neutral.formulas_mut();
                all.push(angle);
                all
            }
            Self::Stretch { axis, at, delta } => {
                let mut all = axis.formulas_mut();
                all.extend([at, delta]);
                all
            }
            Self::MoveFaces {
                distance, others, ..
            } => vec![distance, others],
            Self::PushFaces { distance, .. } => vec![distance],
            Self::RoundFiltered { filter, radius }
            | Self::ChamferFiltered {
                filter,
                size: radius,
            } => {
                let mut all = vec![radius];
                for f in filter {
                    match f {
                        PlannedEdgeFilter::Along(d) => all.extend(d.formulas_mut()),
                        PlannedEdgeFilter::At(p) => all.extend(p),
                        _ => {}
                    }
                }
                all
            }
        }
    }
    pub(super) fn check(&self, name: &Key, p: &Parameters) -> Result<(), ModelError> {
        let bad = |why| ModelError::InvalidShape {
            feature: name.clone(),
            why,
        };
        let value = |f| {
            p.value_of(f)
                .map(|v| v.value)
                .map_err(|why| formula_error(name.as_str(), why))
        };
        match self {
            Self::Blend { cell, radius, .. } if value(cell)? > value(radius)? / 4. => {
                return Err(bad("blend cell exceeds a quarter radius"));
            }
            Self::Blend { other, .. } => {
                if let Operand::Mechanical(m) = other.as_ref() {
                    m.check(name.as_str(), p)?;
                }
            }
            Self::Draft { angle, .. } if value(angle)? == 0. || value(angle)?.abs() >= 90. => {
                return Err(bad(
                    "draft angle must be nonzero and less than 90 degrees in magnitude",
                ));
            }
            Self::ShellAround {
                open_flat: false,
                open_faces: faces,
                ..
            }
            | Self::Thicken { faces, .. }
            | Self::Draft { faces, .. }
            | Self::MoveFaces { faces, .. }
            | Self::PushFaces { faces, .. }
                if faces.is_empty() =>
            {
                return Err(bad("select at least one face"));
            }
            _ => {}
        }
        Ok(())
    }
}

impl Build<'_> {
    fn options(&self, up: &Option<PlannedDirection>) -> Result<k::SweepOptions, RebuildError> {
        let mut options = k::SweepOptions::default();
        if let Some(up) = up {
            options.up = up
                .resolve(self.parameters)
                .map_err(|e| self.step.frame(e))?;
        }
        Ok(options)
    }

    pub(super) fn profile(&self, sheet: &k::Sheet) -> Result<k::Profile, RebuildError> {
        let [profile] = sheet.drawing().profiles() else {
            return Err(self.failure("sweep needs a single connected profile at each stop"));
        };
        Ok(profile.clone())
    }
    pub(super) fn advanced_shape(
        &self,
        shape: &PlannedAdvancedShape,
        states: &mut Vec<SketchState>,
    ) -> Result<Solid, RebuildError> {
        use PlannedAdvancedShape::*;
        match shape {
            Sweep {
                on,
                sketch,
                path,
                up,
            } => {
                let sheet = self.sheet(on, sketch, states)?;
                let solid = k::sweep(
                    &self.profile(&sheet)?,
                    &self.wire(path)?,
                    &self.options(up)?,
                )
                .map_err(|e| self.failure(e))?;
                return solid
                    .moved(Affine::onto(sheet.plane()))
                    .map_err(self.step.shape());
            }
            SweepBetween {
                stops,
                path,
                straight,
                up,
            } => {
                let mut sections = Vec::with_capacity(stops.len());
                for (at, s) in stops {
                    let sheet = self.sheet(&PlannedPlane::xy(), s, states)?;
                    sections.push(k::SweepStop {
                        at: self.value(at)?,
                        profile: self.profile(&sheet)?,
                    });
                }
                let change = if *straight {
                    k::SweepChange::Straight
                } else {
                    k::SweepChange::SMOOTH
                };
                k::sweep_between(&sections, &self.wire(path)?, change, &self.options(up)?)
            }
            BeveledExtrude {
                on,
                sketch,
                height,
                bevel,
            } => self.sheet(on, sketch, states)?.extrude_beveled(
                self.value(height)?,
                self.value(bevel)?,
                Tolerance::STANDARD,
            ),
            ThreadRidge {
                radius,
                pitch,
                height,
                depth,
                half_width,
                crest,
            } => k::thread_ridge(
                self.value(radius)?,
                self.value(pitch)?,
                self.value(height)?,
                &k::RidgeOptions {
                    depth: Some(self.value(depth)?),
                    half_width: Some(self.value(half_width)?),
                    crest: self.value(crest)?,
                    ..Default::default()
                },
            ),
        }
        .map_err(|e| self.failure(e))
    }
    pub(super) fn faces(
        &self,
        solid: &Solid,
        names: &[FaceName],
        flat: bool,
    ) -> Result<k::ChosenFaces, RebuildError> {
        let mut triangles = Vec::new();
        let mut add = |faces: k::ChosenFaces| -> Result<(), RebuildError> {
            triangles.extend_from_slice(faces.triangles_on(solid).map_err(self.step.shape())?);
            Ok(())
        };
        for name in names {
            add(solid.choose_named(name).map_err(self.step.lost())?)?;
        }
        if flat {
            let t = solid.topology().map_err(|e| self.failure(e))?;
            let found = t
                .find_faces(&k::FaceFinder::new().flat())
                .map_err(|e| self.failure(e))?;
            add(t
                .pick_faces(found.as_slice().iter().copied())
                .map_err(|e| self.failure(e))?)?;
        }
        solid.choose_faces(&triangles).map_err(self.step.shape())
    }

    pub(super) fn edges(
        &self,
        solid: &Solid,
        filter: &[PlannedEdgeFilter],
    ) -> Result<k::ChosenEdges, RebuildError> {
        use PlannedEdgeFilter::*;
        let mut finder = k::EdgeFinder::new();
        for rule in filter {
            finder = match rule {
                Concave => finder.concave(),
                Convex => finder.convex(),
                Straight => finder.straight(),
                Curved => finder.curved(),
                Along(d) => finder.in_direction(
                    d.resolve(self.parameters).map_err(|e| self.step.frame(e))?,
                    0.,
                ),
                At(p) => finder.at_distance(0., self.point(p)?),
            };
        }
        let t = solid.topology().map_err(|e| self.failure(e))?;
        let found = t.find_edges(&finder).map_err(|e| self.failure(e))?;
        if found.count() == 0 {
            return Err(self.failure("no edges match the filter"));
        }
        t.pick_edges(found.as_slice().iter().copied())
            .map_err(|e| self.failure(e))
    }
    pub(super) fn advanced_op(
        &self,
        op: &PlannedAdvancedOp,
        stock: &mut Growing,
    ) -> Result<Solid, RebuildError> {
        use PlannedAdvancedOp::*;
        let before = &stock.solid;
        let tolerance = Tolerance::STANDARD;
        let made = match op {
            Blend {
                other,
                radius,
                cell,
            } => {
                let (tool, _) = stock.operand(self.step, other, self.parameters)?;
                return stock
                    .solid
                    .blend(
                        &tool,
                        k::Blend {
                            radius: self.value(radius)?,
                            cell: Some(self.value(cell)?),
                            flat: None,
                        },
                    )
                    .map_err(|e| self.failure(e));
            }
            ShellAround {
                open_faces,
                open_flat,
                wall,
            } => before.shell_around(
                &self.faces(before, open_faces, *open_flat)?,
                self.value(wall)?,
                tolerance,
            ),
            Thicken { faces, thickness } => before.thicken(
                &self.faces(before, faces, false)?,
                self.value(thickness)?,
                tolerance,
            ),
            Draft {
                faces,
                angle,
                neutral,
            } => before.draft(
                &self.faces(before, faces, false)?,
                self.plane(neutral)?,
                self.value(angle)?,
            ),
            MoveFaces {
                faces,
                distance,
                others,
            } => before.move_faces(
                &self.faces(before, faces, false)?,
                self.value(distance)?,
                self.value(others)?,
            ),
            PushFaces { faces, distance } => {
                let solid = before
                    .push_faces(&self.faces(before, faces, false)?, self.value(distance)?)
                    .map_err(|e| self.failure(e))?;
                return solid
                    .named(self.step.name.as_str())
                    .map_err(self.step.lost());
            }
            Stretch { axis, at, delta } => {
                let normal = axis
                    .resolve(self.parameters)
                    .map_err(|e| self.step.frame(e))?;
                let plane = Plane::facing(normal.vector() * self.value(at)?, normal)
                    .map_err(self.step.shape())?;
                let solid = before
                    .stretched(plane, self.value(delta)?)
                    .map_err(|e| self.failure(e))?;
                return solid
                    .named(self.step.name.as_str())
                    .map_err(self.step.lost());
            }
            RoundFiltered { filter, radius } => {
                let made = before
                    .fillet(&self.edges(before, filter)?, self.value(radius)?, tolerance)
                    .map_err(self.step.edge())?;
                return made
                    .with_new_faces_named(self.step.name.as_str(), before)
                    .map_err(self.step.lost());
            }
            ChamferFiltered { filter, size } => {
                let made = before
                    .chamfer(
                        &self.edges(before, filter)?,
                        k::ChamferSize::Even(self.value(size)?),
                        None,
                    )
                    .map_err(self.step.edge())?;
                return made
                    .with_new_faces_named(self.step.name.as_str(), before)
                    .map_err(self.step.lost());
            }
        }
        .map_err(|e| self.failure(e))?;
        made.named(self.step.name.as_str())
            .map_err(self.step.lost())
    }
}
