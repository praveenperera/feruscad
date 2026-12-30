//! Single-body kernel sources and ordered surface edits.
use super::freeform_topo::{Freeform, Recorded};
use super::*;
use crate::field::{Resolution, Sampling};
use crate::implicit::ConstantLattice;
use crate::machining::ReliefGrid;
use crate::parametric::{DrawingRecipe, EdgeFilter, Outline, ScopeTag};
use crate::{Angle, DimPlane, Direction as Way, Solid};
use feruscad_files::parametric::freeform_topo::{FreeformBody, FreeformEdit};
use feruscad_files::parametric::{PlannedEdgeFilter, PlannedPart as P, PlannedSketch};

#[derive(Debug)]
pub(crate) enum Wave {
    Joinery(crate::parametric::JoineryRecipe),
    Freeform(Box<Freeform<FreeformBody<Recorded>>>),
    Polyhedron(Vec<V3>, Vec<Vec<usize>>),
    PointHull(Vec<V3>),
    Relief(ReliefGrid),
    Voxel(Boolean, Sampling),
    Lattice {
        spec: Option<ConstantLattice>,
        shell: Option<Length>,
        sampling: Sampling,
    },
    RoundedPipe(Vec<DimPoint3>, Dim<Length>, Arc<DrawingRecipe>),
    ExtrudeTo(Plane, Arc<DrawingRecipe>, Dim<Length>),
    Minkowski,
    Bar(DimPoint3, DimPoint3, Dim<Length>),
    Frame(Vec<DimPoint3>, Vec<(usize, usize)>, Dim<Length>),
    Roof(Arc<DrawingRecipe>, Dim<Angle>),
    GearDrive(Dim<f64>, Dim<f64>, Dim<Length>, Dim<Length>, Dim<Length>),
    StepDrive(Dim<f64>, Dim<Length>, Dim<Length>),
    Planetary(
        Dim<f64>,
        Dim<f64>,
        Dim<f64>,
        Dim<Length>,
        Dim<Length>,
        Dim<Length>,
    ),
}

#[derive(Debug)]
pub(crate) enum Edit {
    Freeform(Box<Freeform<FreeformEdit<Recorded>>>),
    AnyShell(FaceOrigin, Length, Option<Length>),
    AnyShellAround(FaceOrigin, Length, Option<Length>),
    AnyHollow(Length, Option<Length>),
    AnyOffset(Length, Option<Length>),
    VoxelOffset(Length, Sampling),
    VoxelShell(Length, Sampling),
    Simplify,
    FewerTriangles(Length, Angle),
    ReliefCut(DimPlane, ReliefGrid),
    Split(DimPlane, bool),
    FilletEach(Vec<(EdgeOrigin, Length)>),
    Varying(EdgeOrigin, Vec<crate::RadiusAt>),
    Uneven(EdgeOrigin, FaceOrigin, Length, Length),
    Remove(FaceOrigin),
    Letters(
        Arc<DrawingRecipe>,
        Point3,
        Way,
        OperationKind,
        Option<Length>,
    ),
    Detail(Box<surface_detail::DetailRecipe>),
}

impl Solid {
    pub(crate) fn wave(self, source: Wave, tools: &[&Solid]) -> Self {
        self.with_recipe(Recipe::Wave {
            source: Box::new(source),
            tools: tools.iter().map(|t| t.recipe().clone()).collect(),
        })
    }

    pub(crate) fn wave_edit(self, base: &Solid, edit: Edit) -> Self {
        self.with_recipe(Recipe::Edit {
            base: base.recipe().clone(),
            edit: Box::new(edit),
        })
    }
}

impl Wave {
    pub(crate) fn tag(&self) -> ScopeTag {
        match self {
            Self::RoundedPipe(points, bend, d) => ScopeTag::all(points.iter().map(DimPoint3::tag))
                .with(bend.tag())
                .with(d.tag()),
            Self::ExtrudeTo(_, d, into) => d.tag().with(into.tag()),
            Self::Roof(d, slope) => d.tag().with(slope.tag()),
            Self::GearDrive(g, r, m, t, b) => {
                ScopeTag::all([g.tag(), r.tag(), m.tag(), t.tag(), b.tag()])
            }
            Self::Planetary(s, p, n, m, t, b) => {
                ScopeTag::all([s.tag(), p.tag(), n.tag(), m.tag(), t.tag(), b.tag()])
            }
            Self::StepDrive(s, d, p) => ScopeTag::all([s.tag(), d.tag(), p.tag()]),
            Self::Bar(a, b, r) => ScopeTag::all([a.tag(), b.tag(), r.tag()]),
            Self::Frame(points, _, r) => {
                ScopeTag::all(points.iter().map(DimPoint3::tag)).with(r.tag())
            }
            Self::Freeform(own) => own.tag(),
            Self::Joinery(_)
            | Self::Polyhedron(..)
            | Self::PointHull(_)
            | Self::Relief(_)
            | Self::Voxel(..)
            | Self::Lattice { .. }
            | Self::Minkowski => ScopeTag::Literal,
        }
    }
}

impl Edit {
    pub(crate) fn tag(&self) -> ScopeTag {
        let tag = |origin: &EdgeOrigin| match origin {
            EdgeOrigin::Filter(rules) => ScopeTag::all(rules.iter().map(|r| match r {
                EdgeFilter::At(p) => p.tag(),
                _ => ScopeTag::Literal,
            })),
            _ => ScopeTag::Literal,
        };
        match self {
            Self::Freeform(own) => own.tag(),
            Self::FilletEach(rounds) => ScopeTag::all(rounds.iter().map(|(e, _)| tag(e))),
            Self::Varying(e, _) | Self::Uneven(e, ..) => tag(e),
            Self::Letters(d, ..) => d.tag(),
            Self::Detail(detail) => detail.tag(),
            Self::Split(p, _) | Self::ReliefCut(p, _) => {
                p.height.as_ref().map_or(ScopeTag::Literal, Dim::tag)
            }
            _ => ScopeTag::Literal,
        }
    }
}

fn filter(origin: &EdgeOrigin) -> Result<Vec<PlannedEdgeFilter>> {
    let EdgeOrigin::Filter(rules) = origin else {
        return Err(Error::unsupported(
            "this edge operation requires replayable finder filters",
        ));
    };
    Ok(rules.iter().map(EdgeFilter::lower).collect())
}

fn profile(d: &DrawingRecipe, sizes: &mut Dimensions) -> Result<PlannedSketch> {
    let (shift, d) = d.anchored()?;
    if shift != Point2::ORIGIN.into() {
        return Err(Error::unsupported(
            "this profile needs a translated sketch plane",
        ));
    }
    d.sketch(sizes)
}

pub(super) fn applies(mut r: &Recipe) -> bool {
    while let Recipe::Named { base, .. } = r {
        r = base
    }
    matches!(r, Recipe::Wave { .. } | Recipe::Edit { .. }) || r.has_joinery()
}

impl Plan<'_> {
    pub(super) fn operand(&mut self, r: &Recipe, name: &Key) -> Result<Operand> {
        self.named_operand(r, name, &mut Names::default())
    }

    pub(super) fn named_operand(
        &mut self,
        r: &Recipe,
        name: &Key,
        names: &mut Names,
    ) -> Result<Operand> {
        let body = self.body(r, name.clone(), names)?;
        if matches!(body.first.work, FirstWork::Imported(_)) {
            return Err(Error::unsupported(
                "imported stock cannot be a kernel operand",
            ));
        }
        Ok(Operand::Construction(Box::new(body)))
    }

    pub(super) fn wave(&mut self, mut root: &Recipe, name: Key, names: &mut Names) -> Result<P> {
        let mut edits = Vec::new();
        let mut label = None;
        loop {
            match root {
                own if freeform_topo::is_import(own) => break,
                Recipe::Named { base, name, scope } if label.is_none() => {
                    match (scope, &**base) {
                        (NameScope::New(before), Recipe::Edit { base, .. })
                            if Arc::ptr_eq(before, base) => {}
                        (NameScope::Whole, _) if !matches!(**base, Recipe::Edit { .. }) => {}
                        _ if !applies(base) => break,
                        _ => {
                            return Err(Error::unsupported(
                                "cannot bind this alias to a kernel feature",
                            ));
                        }
                    }
                    label = Some(name.as_str());
                    root = base;
                }
                Recipe::Edit { base, edit } => {
                    edits.push((label.take(), base, edit.as_ref()));
                    root = base;
                }
                _ => break,
            }
        }
        let first_name = self.step(label, names)?;

        let coordinates = |p: &DimPoint3| [&p.x, &p.y, &p.z].map(exact);
        let point = |p: V3| [p.x, p.y, p.z].map(Formula::mm);
        let mm = |l: Length| Formula::mm(l.in_mm());
        let count = |n: usize| Formula::number(n as f64);
        let sampling = |s: &Sampling| {
            let padding = s.2.map(count);
            match s.1 {
                Resolution::Cell(size) => P::sampling_cell(mm(size), padding),
                Resolution::Across(cells) => P::sampling_across(count(cells), padding),
            }
        };
        let heights = |grid: &ReliefGrid| {
            grid.rows
                .iter()
                .map(|row| row.iter().copied().map(Formula::mm).collect())
                .collect()
        };
        let first = if root.has_joinery() {
            P::joinery(Box::new(self.joinery(root, &name)?))
        } else if let Recipe::Wave { source, tools } = root {
            let sizes = &mut *self.sizes;
            match &**source {
                Wave::Joinery(_) => unreachable!(),
                Wave::Freeform(own) => P::freeform(self.freeform(own, tools, &name)?),
                Wave::Polyhedron(points, faces) => {
                    P::polyhedron(points.iter().copied().map(point).collect(), faces.clone())
                }
                Wave::PointHull(points) => {
                    P::point_hull(points.iter().copied().map(point).collect())
                }
                Wave::Relief(grid) => {
                    let o = grid.options;
                    P::relief(
                        heights(grid),
                        o.width.map(Formula::mm),
                        o.depth.map(Formula::mm),
                        Formula::number(o.scale_z),
                        Formula::mm(o.base),
                    )
                }
                Wave::Voxel(op, s) => {
                    let left = self.operand(&tools[0], &name)?;
                    let right = self.operand(&tools[1], &name)?;
                    match op {
                        Boolean::Join => P::voxel_join(left, right, sampling(s)),
                        Boolean::Cut => P::voxel_cut(left, right, sampling(s)),
                        Boolean::Common => P::voxel_common(left, right, sampling(s)),
                    }
                }
                Wave::Lattice {
                    spec,
                    shell,
                    sampling: s,
                } => {
                    let lattice = spec.ok_or_else(|| {
                        Error::unsupported(
                            "lattice and infill require a lattice with constant period and wall",
                        )
                    })?;
                    let period = sizes.size(root, "period", &Dim::fixed(lattice.period));
                    let wall = sizes.size(root, "lattice_wall", &Dim::fixed(lattice.wall));
                    let base = self.operand(&tools[0], &name)?;
                    if let Some(shell) = shell {
                        let shell = self.sizes.size(root, "shell_wall", &Dim::fixed(*shell));
                        P::infill(base, lattice.surface, period, wall, shell, sampling(s))
                    } else {
                        P::lattice(base, lattice.surface, period, wall, sampling(s))
                    }
                }
                Wave::RoundedPipe(points, bend, d) => P::rounded_pipe(
                    points.iter().map(coordinates).collect(),
                    sizes.size(root, "bend", bend),
                    profile(d, sizes)?,
                ),
                Wave::ExtrudeTo(plane, d, into) => {
                    let (section, _) = shapes::section(d, plane, sizes)?;
                    let into = sizes.size(root, "into", into);
                    P::extrude_to(
                        section.on,
                        section.sketch,
                        self.operand(&tools[0], &name)?,
                        into,
                    )
                }
                Wave::Minkowski => P::minkowski(
                    self.operand(&tools[0], &name)?,
                    self.operand(&tools[1], &name)?,
                ),
                Wave::Bar(a, b, r) => P::bar(
                    coordinates(a),
                    coordinates(b),
                    sizes.size(root, "radius", r),
                ),
                Wave::Frame(points, bars, r) => P::frame(
                    points.iter().map(coordinates).collect(),
                    bars.clone(),
                    sizes.size(root, "radius", r),
                ),
                Wave::Roof(d, a) => P::roof(profile(d, sizes)?, sizes.size(root, "slope", a)),
                Wave::GearDrive(g, r, m, t, b) => P::gear_drive(
                    sizes.size(root, "teeth", g),
                    sizes.size(root, "rack", r),
                    sizes.size(root, "module", m),
                    sizes.size(root, "thickness", t),
                    sizes.size(root, "backlash", b),
                ),
                Wave::StepDrive(s, d, p) => P::step_drive(
                    sizes.size(root, "steps", s),
                    sizes.size(root, "distance", d),
                    sizes.size(root, "pin", p),
                ),
                Wave::Planetary(s, p, n, m, t, b) => P::planetary_gears(
                    sizes.size(root, "sun", s),
                    sizes.size(root, "planet", p),
                    sizes.size(root, "planets", n),
                    sizes.size(root, "module", m),
                    sizes.size(root, "thickness", t),
                    sizes.size(root, "backlash", b),
                ),
            }
        } else if let Some(stock) = freeform_topo::seed(root)? {
            P::freeform(Box::new(stock))
        } else {
            P::stock(self.operand(root, &name)?)
        };
        let mut then = Vec::new();
        let mut earlier = vec![first_name.clone()];
        for (label, base, edit) in edits.into_iter().rev() {
            let key = self.step(label, names)?;
            let sizes = &mut *self.sizes;
            let face = |origin: &FaceOrigin| match origin {
                FaceOrigin::Named(f) => names.face(f),
                _ => Err(Error::unsupported(
                    "kernel surface edits require a named face",
                )),
            };
            let op = match edit {
                Edit::Detail(detail) => {
                    let detail = self.surface_detail(detail, base, &earlier, &name)?;
                    P::detail(Box::new(detail))
                }
                Edit::Freeform(own) => P::freeform_step(self.freeform(own, &[], &name)?),
                Edit::AnyShell(f, t, c) => P::any_shell(vec![face(f)?], mm(*t), c.map(mm)),
                Edit::AnyShellAround(f, t, c) => {
                    P::any_shell_around(vec![face(f)?], mm(*t), c.map(mm))
                }
                Edit::AnyHollow(t, c) => P::any_hollow(mm(*t), c.map(mm)),
                Edit::AnyOffset(d, c) => P::any_offset(mm(*d), c.map(mm)),
                Edit::VoxelOffset(d, s) => P::voxel_offset(mm(*d), sampling(s)),
                Edit::VoxelShell(w, s) => P::voxel_shell(mm(*w), sampling(s)),
                Edit::Simplify => P::simplify(),
                Edit::FewerTriangles(within, sharp) => {
                    P::fewer_triangles(mm(*within), Formula::degrees(sharp.in_degrees()))
                }
                Edit::ReliefCut(p, grid) => {
                    let on = shapes::section_plane(
                        &p.plane.0,
                        p.height.as_ref(),
                        [Formula::mm(0.), Formula::mm(0.)],
                        sizes,
                    );
                    let o = grid.options;
                    P::relief_cut(
                        Support::Plane(on),
                        heights(grid),
                        o.width.map(Formula::mm),
                        o.depth.map(Formula::mm),
                        Formula::number(o.scale_z),
                        Formula::mm(o.base),
                    )
                }
                Edit::Split(p, positive) => {
                    let on = shapes::section_plane(
                        &p.plane.0,
                        p.height.as_ref(),
                        [Formula::mm(0.), Formula::mm(0.)],
                        sizes,
                    );
                    P::split(on, *positive)
                }
                Edit::FilletEach(rounds) => P::fillet_each(
                    rounds
                        .iter()
                        .map(|(e, r)| Ok((filter(e)?, sizes.size(r, "radius", &Dim::fixed(*r)))))
                        .collect::<Result<_>>()?,
                ),
                Edit::Varying(e, stops) => P::varying_fillet(
                    filter(e)?,
                    stops
                        .iter()
                        .map(|s| {
                            (
                                Formula::number(s.part),
                                sizes.size(s, "radius", &Dim::fixed(s.radius)),
                            )
                        })
                        .collect(),
                ),
                Edit::Uneven(e, f, on, across) => P::uneven_chamfer(
                    filter(e)?,
                    face(f)?,
                    sizes.size(edit, "on", &Dim::fixed(*on)),
                    sizes.size(edit, "across", &Dim::fixed(*across)),
                ),
                Edit::Remove(f) => P::remove_faces(vec![face(f)?]),
                Edit::Letters(d, at, up, kind, depth) => {
                    let Outline::Text(text, font, height) = &*d.outer.outline else {
                        return Err(Error::unsupported(
                            "surface details require default font text",
                        ));
                    };
                    if !d.holes.is_empty() || d.outer.shift != Point2::ORIGIN.into() {
                        return Err(Error::unsupported("modified text drawing"));
                    }
                    // skin_at consumes only the origin and local Y.
                    let axes = Plane::facing((*at).into(), up.0)
                        .map_err(|_| Error::unsupported("invalid skin origin"))?;
                    let plane = PlannedPlane::facing(point((*at).into()), direction(Way(axes.x())))
                        .with_x(direction(Way(axes.y())));
                    let height = sizes.size(&*d.outer.outline, "height", height);
                    let text = text.clone();
                    let bytes = font.bytes().to_vec();
                    let depth = depth.map(|v| sizes.size(edit, "depth", &Dim::fixed(v)));
                    match (kind, depth) {
                        (OperationKind::Raised, Some(d)) => {
                            P::raised(text, bytes, height, d, plane)
                        }
                        (OperationKind::Engraved, Some(d)) => {
                            P::engraved(text, bytes, height, d, plane)
                        }
                        (OperationKind::Pierced, None) => P::pierced(text, bytes, height, plane),
                        _ => return Err(Error::unsupported("invalid text operation")),
                    }
                }
            };
            earlier.push(key.clone());
            then.push((key, op));
        }
        Ok(P::wave2e(name, first_name, first, then))
    }
}
