//! Formula-driven kernel recipes for surfaces and their solid tools.
use super::*;
use crate::parametric::{Boolean, DrawnSolid, PlannedDirection, PlannedMotionTrain, TrainMember};
use serde::{Deserialize, Serialize};

#[path = "curves_split.rs"]
mod curves_split;
pub use curves_split::*;

/// Boundary condition at a loft section.
#[derive(Clone, Debug, PartialEq)]
pub enum SurfaceEnd {
    /// Unconstrained end.
    Free,
    /// Angle from the section normal.
    Leaning(Formula),
    /// Straight transition to a tip.
    Point([Formula; 3]),
    /// Smooth tip at a point.
    Round([Formula; 3]),
}

/// The side of an oriented surface carrying the wall.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceSide {
    /// In front of the surface.
    Front,
    /// Behind the surface.
    Back,
    /// Centered on the surface.
    Middle,
}

/// Surface definition before filling or thickening.
#[derive(Clone, Debug, PartialEq)]
pub enum PlannedSurface {
    /// Interpolate closed sections in their own planes.
    Loft {
        /// Ordered profiles.
        sections: Vec<PlannedSection>,
        /// First and last boundary conditions.
        ends: Box<[SurfaceEnd; 2]>,
    },
    /// Interpolate periodic rows of 3D points.
    Rings(Vec<Vec<[Formula; 3]>>),
}

/// Selection evaluated on the rebuilt solid before finishing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceEdges<D, P> {
    /// Edges of planar faces.
    Flat,
    /// Edges of faces with this normal.
    Facing(D),
    /// Edges passing through a point.
    At(P),
}

/// Finish on the selected edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceFinish {
    /// Round the edge.
    Fillet,
    /// Equal setbacks.
    Chamfer,
}

/// Component of a transverse worm drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WormMember {
    /// Wheel around the origin.
    Wheel,
    /// Worm in the mating position.
    MeshedWorm,
}

/// Maximum depth of a nested solid recipe.
pub const MAX_SURFACE_DEPTH: usize = 32;

/// A wire segment in a composite sweep path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireSection<P> {
    /// Straight segments connecting consecutive points.
    Lines(Vec<P>),
    /// A smooth curve interpolating the points.
    Through(Vec<P>),
}
impl<P> WireSection<P> {
    fn points(&self) -> &[P] {
        match self {
            Self::Lines(p) | Self::Through(p) => p,
        }
    }
    fn points_mut(&mut self) -> &mut [P] {
        match self {
            Self::Lines(p) | Self::Through(p) => p,
        }
    }
    /// Convert every point without changing the kind or order of the path.
    pub fn try_map<R, E>(&self, f: impl Fn(&P) -> Result<R, E>) -> Result<WireSection<R>, E> {
        let points = self.points().iter().map(f).collect::<Result<_, _>>()?;
        Ok(match self {
            Self::Lines(_) => WireSection::Lines(points),
            Self::Through(_) => WireSection::Through(points),
        })
    }
}

/// A solid expression with independently editable surface and tool inputs.
#[derive(Clone, Debug, PartialEq)]
#[expect(missing_docs, reason = "fields follow the kernel operations")]
pub enum SurfaceSolid {
    Curved(Box<CurvedSolid>),
    Stock(Box<Operand>),
    Split {
        base: Box<Self>,
        plane: PlannedPlane,
        positive: bool,
    },
    ExtrudeTo {
        section: Box<PlannedSection>,
        target: Box<Self>,
        into: Formula,
    },
    Sweep {
        section: Box<PlannedSection>,
        path: Vec<WireSection<[Formula; 3]>>,
        upright: PlannedDirection,
        stops: Vec<[Formula; 2]>,
    },
    OpenShell {
        base: Box<Self>,
        normal: PlannedDirection,
        wall: Formula,
    },
    Drawn(Box<DrawnSolid>),
    Blend {
        base: Box<Self>,
        tool: Box<Self>,
        normal: PlannedDirection,
        radius: Formula,
        cell: Formula,
    },
    Moved {
        base: Box<Self>,
        by: PlannedTransform,
    },
    Worm {
        member: WormMember,
        teeth: Formula,
        module: Formula,
        backlash: Formula,
        diameter: Formula,
        length: Formula,
        thickness: Formula,
    },
    Gear {
        train: PlannedMotionTrain,
        member: TrainMember,
    },
    Bar {
        from: [Formula; 3],
        to: [Formula; 3],
        radius: Formula,
    },
    ShapedExtrude {
        section: PlannedSection,
        height: Formula,
        twist: Formula,
        taper: Formula,
    },
    Surface {
        surface: PlannedSurface,
        wall: Option<(Formula, SurfaceSide)>,
    },
    Boolean {
        base: Box<Self>,
        op: Boolean,
        tool: Box<Self>,
    },
    Pattern {
        base: Box<Self>,
        seed: Box<Self>,
        layout: Box<super::super::PatternLayout>,
    },
    Finish {
        base: Box<Self>,
        finish: SurfaceFinish,
        edges: SurfaceEdges<PlannedDirection, [Formula; 3]>,
        size: Formula,
    },
    Drill {
        base: Box<Self>,
        at: [Formula; 3],
        way: PlannedDirection,
        radius: Formula,
        depth: Option<Formula>,
    },
    Body(Box<super::wave2e::Wave2EBody>),
}

impl SurfaceSolid {
    fn sections(&self) -> &[PlannedSection] {
        match self {
            Self::Sweep { section, .. } | Self::ExtrudeTo { section, .. } => {
                std::slice::from_ref(section.as_ref())
            }
            Self::ShapedExtrude { section, .. } => std::slice::from_ref(section),
            Self::Surface {
                surface: PlannedSurface::Loft { sections, .. },
                ..
            } => sections,
            Self::Drawn(own) => own.section().map_or(&[], std::slice::from_ref),
            _ => &[],
        }
    }
    fn children(&self) -> impl Iterator<Item = &Self> {
        let pair = match self {
            Self::Blend { base, tool, .. }
            | Self::Boolean { base, tool, .. }
            | Self::Pattern {
                base, seed: tool, ..
            } => [Some(base.as_ref()), Some(tool.as_ref())],
            Self::Split { base, .. }
            | Self::OpenShell { base, .. }
            | Self::ExtrudeTo { target: base, .. }
            | Self::Moved { base, .. }
            | Self::Finish { base, .. }
            | Self::Drill { base, .. } => [Some(base.as_ref()), None],
            Self::Drawn(own) => [own.base(), None],
            _ => [None, None],
        };
        let listed = match self {
            Self::Curved(curved) => curved.children(),
            _ => vec![],
        };
        pair.into_iter().flatten().chain(listed)
    }
    pub(super) fn inputs<'a>(
        &'a self,
        name: &'a Key,
        rules: &mut Vec<Constraint<'a>>,
        inputs: &mut Vec<&'a Operand>,
    ) {
        for section in self.sections() {
            rules.extend(
                section
                    .sketch
                    .rules()
                    .iter()
                    .map(|r| (name, Origin::Authored, r)),
            );
        }
        match self {
            Self::Stock(stock) => inputs.push(stock),
            Self::Body(body) => rules.extend(body.constraints()),
            _ => (),
        }
        if let Self::Curved(curved) = self {
            let rows = curved.sketches().into_iter().flat_map(|s| s.rules());
            rules.extend(rows.map(|r| (name, Origin::Authored, r)));
        }
        for child in self.children() {
            child.inputs(name, rules, inputs);
        }
    }
    pub(in crate::history::parametric) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = vec![];
        let sections: &mut [PlannedSection] = match self {
            Self::Stock(o) => return o.formulas_mut(),
            Self::Body(body) => return body.formulas_mut(),
            Self::Curved(curved) => return curved.formulas_mut(),
            Self::Split { base, plane, .. } => {
                all.extend(base.formulas_mut());
                all.extend(plane.formulas_mut());
                return all;
            }
            Self::OpenShell { base, normal, wall } => {
                all.extend(base.formulas_mut());
                all.extend(normal.formulas_mut());
                all.push(wall);
                return all;
            }
            Self::Drawn(own) => return own.formulas_mut(),
            Self::Blend {
                base,
                tool,
                normal,
                radius,
                cell,
            } => {
                all.extend(base.formulas_mut());
                all.extend(tool.formulas_mut());
                all.extend(normal.formulas_mut());
                all.extend([radius, cell]);
                return all;
            }
            Self::ExtrudeTo {
                section,
                target,
                into,
            } => {
                all.extend(target.formulas_mut());
                all.push(into);
                std::slice::from_mut(section.as_mut())
            }
            Self::Sweep {
                section,
                path,
                upright,
                stops,
            } => {
                all.extend(path.iter_mut().flat_map(WireSection::points_mut).flatten());
                all.extend(upright.formulas_mut());
                all.extend(stops.iter_mut().flatten());
                std::slice::from_mut(section.as_mut())
            }
            Self::Moved { base, by } => {
                all.extend(base.formulas_mut());
                all.extend(by.formulas_mut());
                return all;
            }
            Self::Worm {
                teeth,
                module,
                backlash,
                diameter,
                length,
                thickness,
                ..
            } => return vec![teeth, module, backlash, diameter, length, thickness],
            Self::Gear { train, .. } => return train.formulas_mut(),
            Self::Bar { from, to, radius } => {
                all.extend(from);
                all.extend(to);
                all.push(radius);
                return all;
            }
            Self::ShapedExtrude {
                section,
                height,
                twist,
                taper,
            } => {
                all.extend([height, twist, taper]);
                std::slice::from_mut(section)
            }
            Self::Surface { surface, wall } => {
                if let Some((width, _)) = wall {
                    all.push(width);
                }
                match surface {
                    PlannedSurface::Rings(rows) => {
                        all.extend(rows.iter_mut().flatten().flatten());
                        return all;
                    }
                    PlannedSurface::Loft { sections, ends } => {
                        for end in ends.iter_mut() {
                            match end {
                                SurfaceEnd::Free => (),
                                SurfaceEnd::Leaning(f) => all.push(f),
                                SurfaceEnd::Point(p) | SurfaceEnd::Round(p) => all.extend(p),
                            }
                        }
                        sections
                    }
                }
            }
            Self::Boolean { base, tool, .. } => {
                all.extend(base.formulas_mut());
                all.extend(tool.formulas_mut());
                return all;
            }
            Self::Pattern { base, seed, layout } => {
                all.extend(base.formulas_mut());
                all.extend(seed.formulas_mut());
                all.extend(layout.formulas_mut());
                return all;
            }
            Self::Finish {
                base, edges, size, ..
            } => {
                all.extend(base.formulas_mut());
                match edges {
                    SurfaceEdges::Flat => (),
                    SurfaceEdges::Facing(d) => all.extend(d.formulas_mut()),
                    SurfaceEdges::At(at) => all.extend(at),
                }
                all.push(size);
                return all;
            }
            Self::Drill {
                base,
                at,
                way,
                radius,
                depth,
            } => {
                all.extend(base.formulas_mut());
                all.extend(at);
                all.extend(way.formulas_mut());
                all.push(radius);
                all.extend(depth);
                return all;
            }
        };
        for section in sections {
            all.extend(section.on.formulas_mut());
            all.extend(section.sketch.formulas_mut());
        }
        all
    }

    pub(super) fn check(
        &self,
        model: &ModelParts,
        name: &Key,
        input: &impl Fn(&Operand) -> Result<(), ModelError>,
    ) -> Result<(), ModelError> {
        let mut sizes = vec![];
        for section in self.sections() {
            sizes.extend(section.on.sizes());
            sizes.extend(section.sketch.sizes());
        }
        match self {
            Self::Stock(o) => input(o)?,
            Self::Body(body) => body.check(&model.parameters)?,
            Self::Curved(curved) => curved.check(model, name)?,
            Self::Split { plane, .. } => sizes.extend(plane.sizes()),
            Self::OpenShell { normal, wall, .. } => {
                sizes.extend(normal.sizes());
                sizes.push(Sized::positive("wall", wall));
            }
            Self::Drawn(own) => sizes.extend(own.sizes(name, &model.parameters)?),
            Self::Blend {
                normal,
                radius,
                cell,
                ..
            } => {
                sizes.extend(normal.sizes());
                sizes.extend([
                    Sized::positive("radius", radius),
                    Sized::positive("cell", cell),
                ]);
            }
            Self::ExtrudeTo { into, .. } => sizes.push(Sized::length("into", into)),
            Self::Sweep {
                path,
                upright,
                stops,
                ..
            } => {
                sizes.extend(upright.sizes());
                for segment in path {
                    sizes.extend(lengths("path", segment.points().as_flattened()));
                }
                for [at, angle] in stops {
                    sizes.extend([
                        Sized {
                            dimension: Dimension::NONE,
                            formula: at,
                            label: "part",
                            positive: false,
                        },
                        Sized::angle("angle", angle),
                    ]);
                }
            }
            Self::Moved { by, .. } => {
                by.check_rigid(name)?;
                sizes.extend(by.sizes());
            }
            Self::Worm {
                teeth,
                module,
                backlash,
                diameter,
                length,
                thickness,
                ..
            } => {
                model
                    .parameters
                    .integer(teeth, 2..=256)
                    .map_err(|why| formula_error(name.as_str(), why))?;
                sizes.extend([
                    Sized::positive("module", module),
                    Sized::length("backlash", backlash),
                    Sized::positive("diameter", diameter),
                    Sized::positive("length", length),
                    Sized::positive("thickness", thickness),
                ]);
            }
            Self::Gear { train, .. } => sizes.extend(train.sizes()),
            Self::Bar { from, to, radius } => {
                sizes.extend(lengths("from", from));
                sizes.extend(lengths("to", to));
                sizes.push(Sized::positive("radius", radius));
            }
            Self::ShapedExtrude {
                height,
                twist,
                taper,
                ..
            } => sizes.extend([
                Sized::positive("height", height),
                Sized::angle("twist", twist),
                Sized::angle("taper", taper),
            ]),
            Self::Surface { surface, wall } => {
                if let Some((width, _)) = wall {
                    sizes.push(Sized::positive("wall", width));
                }
                match surface {
                    PlannedSurface::Loft { sections, ends } => {
                        if sections.is_empty()
                            || (sections.len() == 1
                                && !ends.iter().any(|e| matches!(e, SurfaceEnd::Point(_))))
                        {
                            return Err(ModelError::InvalidShape {
                                feature: name.clone(),
                                why: "loft needs two sections or a section and a tip",
                            });
                        }
                        for end in ends.iter() {
                            match end {
                                SurfaceEnd::Free => (),
                                SurfaceEnd::Leaning(f) => sizes.push(Sized::angle("lean", f)),
                                SurfaceEnd::Point(p) | SurfaceEnd::Round(p) => {
                                    sizes.extend(lengths("tip", p))
                                }
                            }
                        }
                    }
                    PlannedSurface::Rings(rows) => {
                        if rows.len() < 2
                            || rows[0].len() < 3
                            || rows.iter().any(|r| r.len() != rows[0].len())
                        {
                            return Err(ModelError::InvalidShape {
                                feature: name.clone(),
                                why: "expected rectangular ring grid",
                            });
                        }
                        for row in rows {
                            sizes.extend(lengths("point", row.as_flattened()));
                        }
                    }
                }
            }
            Self::Boolean { .. } => (),
            Self::Pattern { layout, .. } => {
                sizes.extend(layout.sizes());
                layout
                    .counts(&model.parameters)
                    .map_err(|why| formula_error(name.as_str(), why))?;
            }
            Self::Finish { edges, size, .. } => {
                match edges {
                    SurfaceEdges::Flat => (),
                    SurfaceEdges::Facing(d) => sizes.extend(d.sizes()),
                    SurfaceEdges::At(at) => sizes.extend(lengths("at", at)),
                }
                sizes.push(Sized::length("size", size));
            }
            Self::Drill {
                at,
                way,
                radius,
                depth,
                ..
            } => {
                sizes.extend(lengths("mouth", at));
                sizes.extend(way.sizes());
                sizes.push(Sized::positive("radius", radius));
                sizes.extend(depth.iter().map(|d| Sized::positive("depth", d)));
            }
        }
        model.check_sizes(name.as_str(), sizes)?;
        for child in self.children() {
            child.check(model, name, input)?;
        }
        Ok(())
    }
}

impl Build<'_> {
    fn end(&self, end: &SurfaceEnd) -> Result<k::LoftEnd, RebuildError> {
        Ok(match end {
            SurfaceEnd::Free => k::LoftEnd::Free,
            SurfaceEnd::Leaning(f) => k::LoftEnd::Leaning(self.value(f)?),
            SurfaceEnd::Point(p) => k::LoftEnd::Point(self.point(p)?),
            SurfaceEnd::Round(p) => k::LoftEnd::Round(self.point(p)?),
        })
    }
    fn surface(
        &self,
        surface: &PlannedSurface,
        states: &mut Vec<SketchState>,
    ) -> Result<k::FreeSurface, RebuildError> {
        match surface {
            PlannedSurface::Loft { sections, ends } => {
                let mut wires = Vec::with_capacity(sections.len());
                for s in sections {
                    let sheet = self.sheet(&s.on, &s.sketch, states)?;
                    let profile = self.profile(&sheet)?;
                    let [outline] = profile.loops() else {
                        return Err(self.failure("expected one closed loft outline"));
                    };
                    wires.push(outline.on(sheet.plane()));
                }
                k::FreeSurface::loft(
                    &wires,
                    &k::GuidedLoftOptions {
                        start: self.end(&ends[0])?,
                        end: self.end(&ends[1])?,
                        ..Default::default()
                    },
                )
            }
            PlannedSurface::Rings(rows) => {
                let pts = rows
                    .iter()
                    .map(|row| {
                        row.iter()
                            .map(|p| self.point(p))
                            .collect::<Result<Vec<_>, _>>()
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                k::FreeSurface::through(
                    &pts,
                    k::SurfaceOptions {
                        rows: k::LineEnds::Ring,
                        columns: k::LineEnds::Open,
                    },
                )
            }
        }
        .map_err(|e| self.failure(e))
    }

    pub(super) fn surface_solid(
        &self,
        body: &SurfaceSolid,
        states: &mut Vec<SketchState>,
    ) -> Result<Solid, RebuildError> {
        use SurfaceSolid::*;
        let dir = |d: &PlannedDirection| d.resolve(self.parameters).map_err(|e| self.step.frame(e));
        let t = Tolerance::STANDARD;
        let flats = |solid: &Solid, d: &PlannedDirection| {
            let topo = solid.topology().map_err(|e| self.failure(e))?;
            let faces = topo
                .find_faces(&k::FaceFinder::new().flat().facing(dir(d)?, 0.))
                .map_err(|e| self.failure(e))?;
            topo.pick_faces(faces.as_slice().iter().copied())
                .map_err(|e| self.failure(e))
        };
        match body {
            Split {
                base,
                plane,
                positive,
            } => {
                let halves = self
                    .surface_solid(base, states)?
                    .halved(self.plane(plane)?)
                    .map_err(self.step.shape())?;
                if *positive { halves.front } else { halves.back }
                    .ok_or_else(|| self.failure("empty split half"))
            }
            OpenShell { base, normal, wall } => {
                let solid = self.surface_solid(base, states)?;
                solid
                    .shell(&flats(&solid, normal)?, self.value(wall)?, t)
                    .map_err(|e| self.failure(e))
            }
            Drawn(own) => {
                let base = own.base().map(|base| self.surface_solid(base, states));
                let base = base.transpose()?;
                let section = own.section();
                let sheet = section.map(|s| self.sheet(&s.on, &s.sketch, states));
                own.build(self.step, self.parameters, base, sheet.transpose()?)
            }
            Blend {
                base,
                tool,
                normal,
                radius,
                cell,
            } => {
                let a = self.surface_solid(base, states)?;
                let b = self.surface_solid(tool, states)?;
                a.blend(
                    &b,
                    k::Blend {
                        radius: self.value(radius)?,
                        cell: Some(self.value(cell)?),
                        flat: Some(&flats(&b, normal)?),
                    },
                )
                .map_err(|e| self.failure(e))
            }
            ExtrudeTo {
                section,
                target,
                into,
            } => {
                let target = self.surface_solid(target, states)?;
                self.sheet(&section.on, &section.sketch, states)?
                    .extrude_to(&target, self.value(into)?, t)
                    .map_err(|e| self.failure(e))
            }
            Sweep {
                section,
                path,
                upright,
                stops,
            } => {
                let wires = path
                    .iter()
                    .map(|s| match s.try_map(|p| self.point(p))? {
                        WireSection::Lines(points) => {
                            Wire::lines(&points).map_err(self.step.shape())
                        }
                        WireSection::Through(points) => {
                            Wire::through(&points).map_err(self.step.shape())
                        }
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let wire = Wire::joined(&wires).map_err(self.step.shape())?;
                let sheet = self.sheet(&section.on, &section.sketch, states)?;
                let stops = stops
                    .iter()
                    .map(|[at, a]| {
                        Ok(k::TwistStop {
                            at: self.value(at)?,
                            degrees: self.value(a)?,
                        })
                    })
                    .collect::<Result<_, RebuildError>>()?;
                k::sweep(
                    &self.profile(&sheet)?,
                    &wire,
                    &k::SweepOptions {
                        frame: k::SweepFrame::Upright(dir(upright)?),
                        twist: k::SweepTwist::EvenStops(stops),
                        ..Default::default()
                    },
                )
                .map_err(|e| self.failure(e))
            }
            Stock(o) => Ok(Arc::unwrap_or_clone(self.input(o, states)?)),
            Body(body) => self.grown_solid(body, states),
            Curved(curved) => self.curved_solid(curved, states),
            Moved { base, by } => self
                .surface_solid(base, states)?
                .moved(
                    by.resolve(self.parameters)
                        .map_err(|e| self.step.frame(e))?
                        .map(),
                )
                .map_err(self.step.shape()),
            Worm {
                member,
                teeth,
                module,
                backlash,
                diameter,
                length,
                thickness,
            } => {
                let sizes = k::WormSizes {
                    worm_diameter: self.value(diameter)?,
                    worm_length: self.value(length)?,
                    wheel_thickness: self.value(thickness)?,
                };
                let mut spec = k::WormSpec::new(
                    self.parameters
                        .integer(teeth, 2..=256)
                        .map_err(|e| self.failure(e))? as usize,
                    self.value(module)?,
                    sizes,
                );
                spec.plane = k::ToothPlane::Transverse;
                spec.flank_thinning = self.value(backlash)? / 2.;
                let drive = k::worm_drive(spec).map_err(|e| self.failure(e))?.drive;
                match member {
                    WormMember::Wheel => Ok(drive.first),
                    WormMember::MeshedWorm => drive
                        .second
                        .moved(drive.place.map())
                        .map_err(self.step.shape()),
                }
            }
            Gear { train, member } => {
                let train = train.make(self.parameters).map_err(|e| self.failure(e))?;
                Ok(match member {
                    TrainMember::Sun => train.sun,
                    TrainMember::Planet => train.planet,
                    TrainMember::Ring => train.ring,
                }
                .solid)
            }
            Bar { from, to, radius } => {
                k::rod(self.point(from)?, self.point(to)?, self.value(radius)?, t)
                    .map_err(self.step.shape())
            }
            ShapedExtrude {
                section,
                height,
                twist,
                taper,
            } => self
                .sheet(&section.on, &section.sketch, states)?
                .extrude_shaped(
                    self.value(height)?,
                    &k::ExtrudeOptions {
                        twist: self.value(twist)?,
                        taper: self.value(taper)?,
                        ..Default::default()
                    },
                )
                .map_err(|e| self.failure(e)),
            Surface { surface, wall } => {
                let surface = self.surface(surface, states)?;
                match wall {
                    None => surface.filled(t),
                    Some((f, side)) => surface.with_thickness(
                        self.value(f)?,
                        match side {
                            SurfaceSide::Front => k::WallSide::Front,
                            SurfaceSide::Back => k::WallSide::Back,
                            SurfaceSide::Middle => k::WallSide::Middle,
                        },
                        t,
                    ),
                }
                .map_err(|e| self.failure(e))
            }
            Boolean { base, op, tool } => {
                let a = self.surface_solid(base, states)?;
                let b = self.surface_solid(tool, states)?;
                match op {
                    super::super::Boolean::Join => a.union(&b),
                    super::super::Boolean::Cut => a.cut(&b),
                    super::super::Boolean::Common => a.intersect(&b),
                }
                .map_err(self.step.shape())
            }
            Pattern { base, seed, layout } => {
                let mut copies = vec![self.surface_solid(base, states)?];
                let seed = self.surface_solid(seed, states)?;
                for map in layout
                    .maps(self.parameters)
                    .map_err(|e| self.step.frame(e))?
                {
                    copies.push(seed.moved(map).map_err(self.step.shape())?);
                }
                Solid::join_all(&copies.iter().collect::<Vec<_>>()).map_err(self.step.shape())
            }
            Finish {
                base,
                finish,
                edges,
                size,
            } => {
                let solid = self.surface_solid(base, states)?;
                let finder = k::EdgeFinder::new();
                let finder = match edges {
                    SurfaceEdges::Flat => finder.beside(k::FaceFinder::new().flat()),
                    SurfaceEdges::Facing(d) => {
                        finder.beside(k::FaceFinder::new().facing(dir(d)?, 0.))
                    }
                    SurfaceEdges::At(at) => finder.at_distance(0., self.point(at)?),
                };
                let topology = solid.topology().map_err(|e| self.failure(e))?;
                let found = topology.find_edges(&finder).map_err(|e| self.failure(e))?;
                let edges = topology
                    .pick_edges(found.as_slice().iter().copied())
                    .map_err(|e| self.failure(e))?;
                let size = self.value(size)?;
                match finish {
                    SurfaceFinish::Fillet => solid.fillet(&edges, size, t),
                    SurfaceFinish::Chamfer => {
                        solid.chamfer(&edges, k::ChamferSize::Even(size), None)
                    }
                }
                .map_err(|e| self.failure(e))
            }
            Drill {
                base,
                at,
                way,
                radius,
                depth,
            } => self
                .surface_solid(base, states)?
                .drill(&k::DrillOptions {
                    depth: depth.as_ref().map(|d| self.value(d)).transpose()?,
                    ..k::DrillOptions::through(self.point(at)?, dir(way)?, self.value(radius)?)
                })
                .map_err(|e| self.failure(e)),
        }
    }
}
