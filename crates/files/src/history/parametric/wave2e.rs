//! Single-body recipes for kernel features outside the extrusion adapters.
use super::advanced::PlannedEdgeFilter;
use super::*;
use crate::parametric::{PlannedPart, Support};
use k::Id;

#[path = "freeform_topo.rs"]
pub mod freeform_topo;
#[path = "joinery.rs"]
pub mod joinery;
#[path = "surface_detail.rs"]
pub mod surface_detail;
#[path = "wave2h.rs"]
mod wave2h;
use freeform_topo::{FreeformBody, FreeformEdit, Planned};
use joinery::Joinery;
use surface_detail::{Past, SurfaceDetail};
use wave2h::{check_relief, relief_formulas};

pub type PlannedLattice = k::LatticeSurface;

// Keep the frozen FirstWork and Work vocabulary out of the new recipe.
// Constructors and borrowed views let clients use the types through PlannedPart.
macro_rules! features {
    ($ty:ident { $( $variant:ident $make:ident $view:ident { $( $field:ident : $kind:ty ),* } )+ })=>{
        #[derive(Clone,Debug,PartialEq)]
        pub enum $ty { $( $variant { $( $field:$kind ),* } ),* }
        impl PlannedPart {
            $(
            #[doc=concat!("Plan a ",stringify!($variant)," feature.")]
            pub fn $make($( $field:$kind ),*)->$ty { $ty::$variant { $( $field ),* } }
            )+
        }
        impl $ty {
            /// The name of the constructor.
            pub fn kind(&self)->&'static str {
                match self { $( Self::$variant { .. }=>stringify!($make) ),+ }
            }
            $(
            #[doc=concat!("Borrow the inputs of ",stringify!($variant),".")]
            #[allow(clippy::type_complexity)]
            pub fn $view(&self)->Option<($( &$kind, )*)> {
                if let Self::$variant { $( $field ),* }=self { Some(($( $field, )*)) } else { None }
            }
            )+
        }
    }
}

features! { PlannedSampling {
    Cell sampling_cell as_cell { size:Formula, padding:Option<Formula> }
    Across sampling_across as_across { cells:Formula, padding:Option<Formula> }
}}

features! { Wave2EShape {
    Surface surface_solid as_surface_solid { solid:Box<super::surfaces::SurfaceSolid> }
    JoineryBody joinery as_joinery { body:Box<Joinery> }
    Freeform freeform as_freeform { body:Box<FreeformBody<Planned>> }
Polyhedron polyhedron as_polyhedron { points:Vec<[Formula;3]>, faces:Vec<Vec<usize>> }
PointHull point_hull as_point_hull { points:Vec<[Formula;3]> }
Relief relief as_relief { heights:Vec<Vec<Formula>>, width:Option<Formula>, depth:Option<Formula>, scale_z:Formula, base:Formula }
VoxelJoin voxel_join as_voxel_join { left:Operand, right:Operand, sampling:PlannedSampling }
VoxelCut voxel_cut as_voxel_cut { base:Operand, tool:Operand, sampling:PlannedSampling }
VoxelCommon voxel_common as_voxel_common { left:Operand, right:Operand, sampling:PlannedSampling }
Lattice lattice as_lattice { base:Operand, kind:PlannedLattice, period:Formula, wall:Formula, sampling:PlannedSampling }
Infill infill as_infill { base:Operand, kind:PlannedLattice, period:Formula, lattice_wall:Formula, shell_wall:Formula, sampling:PlannedSampling }
    Stock stock as_stock { operand: Operand }
    RoundedPipe rounded_pipe as_rounded_pipe { points:Vec<[Formula;3]>, bend:Formula, profile:PlannedSketch }
    ExtrudeTo extrude_to as_extrude_to { on:PlannedPlane, sketch:PlannedSketch, target:Operand, into:Formula }
    Minkowski minkowski as_minkowski { left:Operand, right:Operand }
    Bar bar as_bar { from:[Formula;3], to:[Formula;3], radius:Formula }
    Frame frame as_frame { points:Vec<[Formula;3]>, bars:Vec<(usize,usize)>, radius:Formula }
    Roof roof as_roof { sketch:PlannedSketch, angle:Formula }
    GearDrive gear_drive as_gear_drive { teeth:Formula, rack:Formula, module:Formula, thickness:Formula, backlash:Formula }
    StepDrive step_drive as_step_drive { steps:Formula, distance:Formula, pin:Formula }
    PlanetaryGears planetary_gears as_planetary_gears { sun:Formula, planet:Formula, planets:Formula, module:Formula, thickness:Formula, backlash:Formula }
}}
features! { Wave2EOp {
    FreeformStep freeform_step as_freeform_step { edit:Box<FreeformEdit<Planned>> }
AnyShell any_shell as_any_shell { open:Vec<FaceName>, thickness:Formula, cell:Option<Formula> }
AnyHollow any_hollow as_any_hollow { thickness:Formula, cell:Option<Formula> }
AnyShellAround any_shell_around as_any_shell_around { open:Vec<FaceName>, thickness:Formula, cell:Option<Formula> }
AnyOffset any_offset as_any_offset { distance:Formula, cell:Option<Formula> }
VoxelOffset voxel_offset as_voxel_offset { distance:Formula, sampling:PlannedSampling }
VoxelShell voxel_shell as_voxel_shell { wall:Formula, sampling:PlannedSampling }
Simplify simplify as_simplify {  }
FewerTriangles fewer_triangles as_fewer_triangles { within:Formula, sharp:Formula }
ReliefCut relief_cut as_relief_cut { on:Support, heights:Vec<Vec<Formula>>, width:Option<Formula>, depth:Option<Formula>, scale_z:Formula, base:Formula }
    Split split as_split { plane:PlannedPlane, positive:bool }
    FilletEach fillet_each as_fillet_each { rounds:Vec<(Vec<PlannedEdgeFilter>,Formula)> }
    VaryingFillet varying_fillet as_varying_fillet { filter:Vec<PlannedEdgeFilter>, stops:Vec<(Formula,Formula)> }
    UnevenChamfer uneven_chamfer as_uneven_chamfer { filter:Vec<PlannedEdgeFilter>, reference:FaceName, on:Formula, across:Formula }
    RemoveFaces remove_faces as_remove_faces { faces:Vec<FaceName> }
    Raised raised as_raised { text:String, font:Vec<u8>, height:Formula, depth:Formula, plane:PlannedPlane }
    Engraved engraved as_engraved { text:String, font:Vec<u8>, height:Formula, depth:Formula, plane:PlannedPlane }
    Pierced pierced as_pierced { text:String, font:Vec<u8>, height:Formula, plane:PlannedPlane }
    Detail detail as_detail { detail:Box<SurfaceDetail> }
}}

#[derive(Clone, Debug, PartialEq)]
/// A kernel operation and ordered edits for one named body.
pub struct Wave2EBody {
    /// Identifier of the initial feature.
    pub name: Key,
    /// Construction of the stock.
    pub first: Wave2EShape,
    /// Later steps in authored order.
    pub then: Vec<(Key, Wave2EOp)>,
}

impl Wave2EBody {
    pub(in crate::history::parametric) fn constraints<'a>(&'a self) -> Vec<Constraint<'a>> {
        let mut out = vec![];
        let rules = |sketch: &'a PlannedSketch| {
            sketch
                .rules()
                .iter()
                .map(|rule| (&self.name, Origin::Authored, rule))
        };
        use Wave2EShape::*;
        let mut inputs = match &self.first {
            Surface { solid } => {
                let mut inputs = vec![];
                solid.inputs(&self.name, &mut out, &mut inputs);
                inputs
            }
            Freeform { body } => {
                let mut inputs = vec![];
                body.inputs(&self.name, &mut out, &mut inputs);
                inputs
            }
            RoundedPipe { profile, .. }
            | Roof {
                sketch: profile, ..
            } => {
                out.extend(rules(profile));
                vec![]
            }
            JoineryBody { body } => body.operands(),
            Stock { operand } => vec![operand],
            ExtrudeTo { target, sketch, .. } => {
                out.extend(rules(sketch));
                vec![target]
            }
            Lattice { base, .. } | Infill { base, .. } => vec![base],
            VoxelJoin { left, right, .. }
            | VoxelCut {
                base: left,
                tool: right,
                ..
            }
            | VoxelCommon { left, right, .. }
            | Minkowski { left, right } => vec![left, right],
            _ => vec![],
        };
        for (name, op) in &self.then {
            if let Wave2EOp::Detail { detail } = op {
                detail.inputs(name, &mut out, &mut inputs);
            }
        }
        for input in inputs {
            match input {
                Operand::Prism { sketch, .. } => out.extend(rules(sketch)),
                Operand::Construction(body) => body.collect_constraints(&mut out),
                Operand::Shape(shape) => shape.constraints(&self.name, Origin::Authored, &mut out),
                Operand::Mechanical(_) => {}
            }
        }
        out
    }
    pub(in crate::history::parametric) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        use Wave2EShape::*;
        let mut all = Vec::new();
        match &mut self.first {
            Surface { solid } => all.extend(solid.formulas_mut()),
            Freeform { body } => all.extend(body.formulas_mut()),
            Polyhedron { points, .. } | PointHull { points } => {
                all.extend(points.iter_mut().flatten())
            }
            Relief {
                heights,
                width,
                depth,
                scale_z,
                base,
            } => all.extend(relief_formulas(heights, width, depth, scale_z, base)),
            VoxelJoin {
                left,
                right,
                sampling,
            }
            | VoxelCut {
                base: left,
                tool: right,
                sampling,
            }
            | VoxelCommon {
                left,
                right,
                sampling,
            } => {
                all.extend(left.formulas_mut());
                all.extend(right.formulas_mut());
                all.extend(sampling.formulas_mut());
            }
            Lattice {
                base,
                period,
                wall,
                sampling,
                ..
            } => {
                all.extend(base.formulas_mut());
                all.extend([period, wall]);
                all.extend(sampling.formulas_mut());
            }
            Infill {
                base,
                period,
                lattice_wall,
                shell_wall,
                sampling,
                ..
            } => {
                all.extend(base.formulas_mut());
                all.extend([period, lattice_wall, shell_wall]);
                all.extend(sampling.formulas_mut());
            }
            JoineryBody { body } => all.extend(body.formulas_mut()),
            Stock { operand } => all.extend(operand.formulas_mut()),
            RoundedPipe {
                points,
                bend,
                profile,
            } => {
                all.extend(points.iter_mut().flatten());
                all.push(bend);
                all.extend(profile.formulas_mut());
            }
            ExtrudeTo {
                on,
                sketch,
                target,
                into,
            } => {
                all.extend(on.formulas_mut());
                all.extend(sketch.formulas_mut());
                all.extend(target.formulas_mut());
                all.push(into);
            }
            Minkowski { left, right } => {
                all.extend(left.formulas_mut());
                all.extend(right.formulas_mut());
            }
            Bar { from, to, radius } => {
                all.extend(from);
                all.extend(to);
                all.push(radius);
            }
            Frame { points, radius, .. } => {
                all.extend(points.iter_mut().flatten());
                all.push(radius);
            }
            Roof { sketch, angle } => {
                all.extend(sketch.formulas_mut());
                all.push(angle);
            }
            GearDrive {
                teeth,
                rack,
                module,
                thickness,
                backlash,
            } => all.extend([teeth, rack, module, thickness, backlash]),
            StepDrive {
                steps,
                distance,
                pin,
            } => all.extend([steps, distance, pin]),
            PlanetaryGears {
                sun,
                planet,
                planets,
                module,
                thickness,
                backlash,
            } => all.extend([sun, planet, planets, module, thickness, backlash]),
        }
        use Wave2EOp::*;
        for (_, op) in &mut self.then {
            match op {
                FreeformStep { edit } => all.extend(edit.formulas_mut()),
                AnyShell {
                    thickness, cell, ..
                }
                | AnyHollow { thickness, cell }
                | AnyShellAround {
                    thickness, cell, ..
                }
                | AnyOffset {
                    distance: thickness,
                    cell,
                } => {
                    all.push(thickness);
                    all.extend(cell);
                }
                VoxelOffset { distance, sampling }
                | VoxelShell {
                    wall: distance,
                    sampling,
                } => {
                    all.push(distance);
                    all.extend(sampling.formulas_mut());
                }
                Simplify {} => {}
                FewerTriangles { within, sharp } => all.extend([within, sharp]),
                ReliefCut {
                    on,
                    heights,
                    width,
                    depth,
                    scale_z,
                    base,
                } => {
                    match on {
                        Support::Plane(plane) => all.extend(plane.formulas_mut()),
                        Support::FaceOffset { offset, .. } => all.push(offset.as_mut()),
                        Support::Face(_) => {}
                    }
                    all.extend(relief_formulas(heights, width, depth, scale_z, base));
                }
                Split { plane, .. } => all.extend(plane.formulas_mut()),
                FilletEach { rounds } => {
                    for (filters, r) in rounds {
                        all.extend(filters.iter_mut().flat_map(filter_formulas));
                        all.push(r);
                    }
                }
                VaryingFillet { filter, stops } => {
                    all.extend(filter.iter_mut().flat_map(filter_formulas));
                    for (s, r) in stops {
                        all.extend([s, r]);
                    }
                }
                UnevenChamfer {
                    filter, on, across, ..
                } => {
                    all.extend(filter.iter_mut().flat_map(filter_formulas));
                    all.extend([on, across]);
                }
                RemoveFaces { .. } => {}
                Raised {
                    height,
                    depth,
                    plane,
                    ..
                }
                | Engraved {
                    height,
                    depth,
                    plane,
                    ..
                } => {
                    all.extend([height, depth]);
                    all.extend(plane.formulas_mut());
                }
                Pierced { height, plane, .. } => {
                    all.push(height);
                    all.extend(plane.formulas_mut());
                }
                Detail { detail } => all.extend(detail.formulas_mut()),
            }
        }
        all
    }
}
fn filter_formulas(filter: &mut PlannedEdgeFilter) -> Vec<&mut Formula> {
    match filter {
        PlannedEdgeFilter::At(p) => p.iter_mut().collect(),
        PlannedEdgeFilter::Along(d) => d.formulas_mut(),
        _ => vec![],
    }
}

impl Build<'_> {
    pub(super) fn input(
        &self,
        tool: &Operand,
        states: &mut Vec<SketchState>,
    ) -> Result<Arc<Solid>, RebuildError> {
        Ok(match tool {
            Operand::Prism { on, sketch, height } => {
                let sheet = self.sheet(on, sketch, states)?;
                Arc::new(
                    sheet
                        .extrude(self.value(height)?, Tolerance::STANDARD)
                        .map_err(self.step.shape())?,
                )
            }
            Operand::Shape(s) => Arc::new(self.solid(s, states)?),
            Operand::Mechanical(m) => Arc::new(m.solid(self.step, self.parameters)?),
            Operand::Construction(body) => {
                let built = body.built(body.name.as_str(), self.parameters)?;
                states.extend(built.sketches);
                built.solid
            }
        })
    }

    fn rounded(&self, points: &[V3], radius: f64) -> Result<Wire, RebuildError> {
        let mut pieces = vec![];
        let mut start = points[0];
        for triple in points.windows(3) {
            let corner = triple[1];
            let a = Direction::new(corner - triple[0]).map_err(self.step.shape())?;
            let b = Direction::new(triple[2] - corner).map_err(self.step.shape())?;
            // The ratio of difference and sum lengths is tan(turn / 2).
            let trim = radius * ((a.vector() - b.vector()).len() / (a.vector() + b.vector()).len());
            if !(trim > 0. && trim < (corner - start).len() && trim < (triple[2] - corner).len()) {
                return Err(self.failure("bend does not fit the polyline"));
            }
            let before = corner - a.vector() * trim;
            let after = corner + b.vector() * trim;
            pieces.push(Wire::line(start, before).map_err(self.step.shape())?);
            pieces.push(Wire::tangent_arc(before, a, after).map_err(self.step.shape())?);
            start = after;
        }
        pieces.push(Wire::line(start, points[points.len() - 1]).map_err(self.step.shape())?);
        Wire::joined(&pieces).map_err(self.step.shape())
    }

    fn train(
        &self,
        assembly: Result<k::Assembly, k::AssemblyError>,
    ) -> Result<Solid, RebuildError> {
        let parts = assembly
            .map_err(|e| self.failure(e))?
            .placed_parts()
            .map_err(self.step.shape())?;
        Solid::grouped(&parts.into_iter().map(|p| p.solid).collect::<Vec<_>>())
            .map_err(self.step.shape())
    }

    fn source(
        &self,
        shape: &Wave2EShape,
        states: &mut Vec<SketchState>,
    ) -> Result<Solid, RebuildError> {
        use Wave2EShape::*;
        let v = |f| self.value(f);
        let count = |f| v(f).map(|n| n as usize);
        let points_of = |points: &[[Formula; 3]]| {
            points
                .iter()
                .map(|p| self.point(p))
                .collect::<Result<Vec<_>, _>>()
        };
        let t = Tolerance::STANDARD;
        match shape {
            Surface { solid } => self.surface_solid(solid, states),
            Freeform { body } => self.freeform(body, states),
            Polyhedron { points, faces } => {
                const FLAT_ENOUGH_MM: f64 = 0.001;
                let points = points_of(points)?.into_iter().collect();
                let faces = faces
                    .iter()
                    .map(|face| face.iter().copied().map(k::PointId::new).collect())
                    .collect::<Vec<_>>();
                Solid::polyhedron(&points, &faces, FLAT_ENOUGH_MM).map_err(self.step.shape())
            }
            PointHull { points } => {
                Solid::hull_of_points(&points_of(points)?).map_err(|e| self.failure(e))
            }
            Relief {
                heights,
                width,
                depth,
                scale_z,
                base,
            } => self.relief(heights, width, depth, scale_z, base),
            VoxelJoin {
                left,
                right,
                sampling,
            }
            | VoxelCut {
                base: left,
                tool: right,
                sampling,
            }
            | VoxelCommon {
                left,
                right,
                sampling,
            } => {
                let combine = match shape {
                    VoxelJoin { .. } => k::voxel_union,
                    VoxelCut { .. } => k::voxel_cut,
                    _ => k::voxel_intersect,
                };
                combine(
                    self.input(left, states)?.as_ref(),
                    self.input(right, states)?.as_ref(),
                    self.sampling(sampling)?,
                )
                .map_err(|e| self.failure(e))
            }
            Lattice {
                base,
                kind,
                period,
                wall,
                sampling,
            } => self
                .input(base, states)?
                .latticed(
                    &self.lattice(*kind, period, wall)?,
                    self.sampling(sampling)?,
                )
                .map_err(|e| self.failure(e)),
            Infill {
                base,
                kind,
                period,
                lattice_wall,
                shell_wall,
                sampling,
            } => self
                .input(base, states)?
                .infilled(
                    &self.lattice(*kind, period, lattice_wall)?,
                    v(shell_wall)?,
                    self.sampling(sampling)?,
                )
                .map_err(|e| self.failure(e)),
            JoineryBody { body } => self.joinery(body, states),
            Stock { operand } => Ok((*self.input(operand, states)?).clone()),
            RoundedPipe {
                points,
                bend,
                profile,
            } => {
                let wire = self.rounded(&points_of(points)?, v(bend)?)?;
                let sheet = self.sheet(&PlannedPlane::xy(), profile, states)?;
                k::sweep(&self.profile(&sheet)?, &wire, &Default::default())
                    .map_err(|e| self.failure(e))
            }
            ExtrudeTo {
                on,
                sketch,
                target,
                into,
            } => {
                let solid = self.input(target, states)?;
                self.sheet(on, sketch, states)?
                    .extrude_to(&solid, v(into)?, t)
                    .map_err(|e| self.failure(e))
            }
            Minkowski { left, right } => self
                .input(left, states)?
                .minkowski(self.input(right, states)?.as_ref())
                .map_err(|e| self.failure(e)),
            Bar { from, to, radius } => {
                k::rod(self.point(from)?, self.point(to)?, v(radius)?, t).map_err(self.step.shape())
            }
            Frame {
                points,
                bars,
                radius,
            } => k::frame(
                &points_of(points)?,
                bars,
                k::BarRadius::Even(v(radius)?),
                &Default::default(),
            )
            .map_err(|e| self.failure(e)),
            Roof { sketch, angle } => self
                .sheet(&PlannedPlane::xy(), sketch, states)?
                .drawing()
                .roof(v(angle)?, t)
                .map_err(self.step.shape()),
            GearDrive {
                teeth,
                rack,
                module,
                thickness,
                backlash,
            } => {
                let gear = k::external_gear(
                    k::GearSpec {
                        flank_thinning: v(backlash)? / 2.,
                        ..k::GearSpec::new(count(teeth)?, v(module)?)
                    },
                    v(thickness)?,
                    Default::default(),
                )
                .map_err(|e| self.failure(e))?;
                let rack = k::gear_rack(
                    k::RackSpec {
                        flank_thinning: v(backlash)? / 2.,
                        ..k::RackSpec::new(count(rack)?, v(module)?)
                    },
                    v(thickness)?,
                )
                .map_err(|e| self.failure(e))?;
                self.train(
                    k::mesh_rack(&gear, &rack)
                        .map_err(|e| self.failure(e))?
                        .assembly("drive"),
                )
            }
            StepDrive {
                steps,
                distance,
                pin,
            } => self.train(
                k::geneva_drive(k::GenevaSpec::new(count(steps)?, v(distance)?, v(pin)?))
                    .map_err(|e| self.failure(e))?
                    .assembly("drive"),
            ),
            PlanetaryGears {
                sun,
                planet,
                planets,
                module,
                thickness,
                backlash,
            } => {
                let spec =
                    k::PlanetarySpec::new(v(module)?, count(sun)?, count(planet)?, count(planets)?);
                self.train(
                    k::planetary_gear(k::PlanetaryGearOptions {
                        backlash: v(backlash)?,
                        ..k::PlanetaryGearOptions::new(spec, v(thickness)?)
                    })
                    .map_err(|e| self.failure(e))?
                    .assembly("drive"),
                )
            }
        }
    }
    fn edit(
        &self,
        op: &Wave2EOp,
        solid: &Solid,
        past: &Past<'_>,
        states: &mut Vec<SketchState>,
    ) -> Result<Solid, RebuildError> {
        use Wave2EOp::*;
        let v = |f| self.value(f);
        let t = Tolerance::STANDARD;
        let cell_size = |cell: &Option<Formula>| cell.as_ref().map(|f| self.value(f)).transpose();
        match op {
            Detail { detail } => self.detail(detail, solid, past, states),
            FreeformStep { edit } => self.freeform_edit(edit, solid),
            AnyShell {
                open,
                thickness,
                cell,
            } => solid
                .any_shell(
                    &self.faces(solid, open, false)?,
                    v(thickness)?,
                    t,
                    cell_size(cell)?,
                )
                .map(|w| w.solid)
                .map_err(|e| self.failure(e)),
            AnyHollow { thickness, cell } => solid
                .any_hollow(v(thickness)?, t, cell_size(cell)?)
                .map(|w| w.solid)
                .map_err(|e| self.failure(e)),
            AnyShellAround {
                open,
                thickness,
                cell,
            } => solid
                .any_shell_around(
                    &self.faces(solid, open, false)?,
                    v(thickness)?,
                    t,
                    cell_size(cell)?,
                )
                .map(|w| w.solid)
                .map_err(|e| self.failure(e)),
            AnyOffset { distance, cell } => solid
                .any_offset(v(distance)?, t, cell_size(cell)?)
                .map(|w| w.solid)
                .map_err(|e| self.failure(e)),
            VoxelOffset { distance, sampling } => solid
                .voxel_offset(v(distance)?, self.sampling(sampling)?)
                .map_err(|e| self.failure(e)),
            VoxelShell { wall, sampling } => solid
                .voxel_shell(v(wall)?, self.sampling(sampling)?)
                .map_err(|e| self.failure(e)),
            Simplify {} => solid.simplified().map_err(self.step.shape()),
            FewerTriangles { within, sharp } => solid
                .with_fewer_triangles(v(within)?, &k::FewerOptions { sharp: v(sharp)? })
                .map(|made| made.solid)
                .map_err(|e| self.failure(e)),
            ReliefCut {
                on,
                heights,
                width,
                depth,
                scale_z,
                base,
            } => {
                let plane = self.step.plane_on(solid, on, self.parameters)?;
                let tool = self
                    .relief(heights, width, depth, scale_z, base)?
                    .moved(Affine::onto(plane))
                    .map_err(self.step.shape())?;
                solid.cut(&tool).map_err(self.step.shape())
            }
            Split { plane, positive } => {
                let halves = solid
                    .halved(self.plane(plane)?)
                    .map_err(self.step.shape())?;
                if *positive { halves.front } else { halves.back }
                    .ok_or_else(|| self.failure("empty split half"))
            }
            FilletEach { rounds } => {
                let rounds = rounds
                    .iter()
                    .map(|(filter, r)| {
                        Ok(k::EdgeRound {
                            edges: self.edges(solid, filter)?,
                            radius: v(r)?,
                        })
                    })
                    .collect::<Result<Vec<_>, RebuildError>>()?;
                solid.fillet_each(&rounds, t).map_err(|e| self.failure(e))
            }
            VaryingFillet { filter, stops } => {
                let stops = stops
                    .iter()
                    .map(|(s, r)| {
                        Ok(k::FilletStop {
                            share: v(s)?,
                            radius: v(r)?,
                        })
                    })
                    .collect::<Result<Vec<_>, RebuildError>>()?;
                solid
                    .fillet_varying(&self.edges(solid, filter)?, &stops, t)
                    .map_err(|e| self.failure(e))
            }
            UnevenChamfer {
                filter,
                reference,
                on,
                across,
            } => solid
                .chamfer(
                    &self.edges(solid, filter)?,
                    k::ChamferSize::Uneven {
                        on: v(on)?,
                        across: v(across)?,
                    },
                    Some(&solid.choose_named(reference).map_err(self.step.lost())?),
                )
                .map_err(|e| self.failure(e)),
            RemoveFaces { faces } => solid
                .without_faces(&self.faces(solid, faces, false)?)
                .map_err(|e| self.failure(e)),
            Raised {
                text,
                font,
                height,
                plane,
                ..
            }
            | Engraved {
                text,
                font,
                height,
                plane,
                ..
            }
            | Pierced {
                text,
                font,
                height,
                plane,
            } => {
                let font = k::Font::parse(font.as_slice()).map_err(|e| self.failure(e))?;
                let drawing = font
                    .draw(
                        text,
                        &k::TextOptions {
                            size: v(height)?,
                            ..Default::default()
                        },
                    )
                    .map_err(|e| self.failure(e))?;
                let plane = self.plane(plane)?;
                let skin = solid
                    .skin_at(plane.origin(), plane.y())
                    .map_err(|e| self.failure(e))?;
                let profiles = drawing.profiles();
                match op {
                    Raised { depth, .. } => solid.raised(profiles, &skin, v(depth)?, t),
                    Engraved { depth, .. } => solid.engraved(profiles, &skin, v(depth)?, t),
                    _ => solid.pierced(profiles, &skin, t),
                }
                .map_err(|e| self.failure(e))
            }
        }
    }
}

impl Wave2EShape {
    pub(in crate::history::parametric) fn build(
        &self,
        step: &Step<'_>,
        parameters: &Parameters,
    ) -> Result<Growing, RebuildError> {
        let mut sketches = vec![];
        let made = Build { step, parameters }.source(self, &mut sketches)?;
        let solid = Arc::new(made.named(step.name.as_str()).map_err(step.lost())?);
        let why = match self {
            Self::Freeform { body } if body.seed().is_some() => FixedReason::Imported,
            _ => FixedReason::Step("kernel shape"),
        };
        Ok(Growing {
            history: History::fixed(solid.clone(), why),
            solid,
            sketches,
            tools: Default::default(),
        })
    }
}
impl Wave2EOp {
    fn is_feature_edit(&self) -> bool {
        matches!(self, Self::FreeformStep { edit } if matches!(**edit, FreeformEdit::Feature { .. }))
    }

    pub(in crate::history::parametric) fn apply(
        &self,
        step: &Step<'_>,
        parameters: &Parameters,
        stock: &mut Growing,
        past: &Past<'_>,
    ) -> Result<(), RebuildError> {
        let build = Build { step, parameters };
        let made = build.edit(self, &stock.solid, past, &mut stock.sketches)?;
        stock.solid = Arc::new(
            match made.with_new_faces_named(step.name.as_str(), &stock.solid) {
                Ok(named) => named,
                Err(e)
                    if matches!(
                        self,
                        Self::RemoveFaces { .. } | Self::Simplify {} | Self::FewerTriangles { .. }
                    ) && e.kind == k::FaceNameErrorKind::NoNewFace =>
                {
                    made
                }
                // the kernel keeps the names of the faces that a feature edit moves
                Err(e)
                    if self.is_feature_edit()
                        && matches!(
                            e.kind,
                            k::FaceNameErrorKind::NotAnEdit | k::FaceNameErrorKind::NoNewFace
                        ) =>
                {
                    made
                }
                Err(e)
                    if matches!(
                        self,
                        Self::AnyShell { .. }
                            | Self::AnyHollow { .. }
                            | Self::AnyShellAround { .. }
                            | Self::AnyOffset { .. }
                            | Self::VoxelOffset { .. }
                            | Self::VoxelShell { .. }
                            | Self::FreeformStep { .. }
                            | Self::Simplify {}
                            | Self::FewerTriangles { .. }
                            | Self::Detail { .. }
                    ) && matches!(
                        e.kind,
                        k::FaceNameErrorKind::NotAnEdit | k::FaceNameErrorKind::NoNewFace
                    ) =>
                {
                    made.named(step.name.as_str()).map_err(step.lost())?
                }
                Err(e) => return Err(step.lost()(e)),
            },
        );
        stock.history = History::fixed(stock.solid.clone(), FixedReason::Step("kernel operation"));
        Ok(())
    }
}

impl Wave2EBody {
    /// The solid from a file that this body starts from.
    pub(in crate::history::parametric) fn imported(&self) -> Option<&Arc<Solid>> {
        match &self.first {
            Wave2EShape::Freeform { body } => body.imported(),
            _ => None,
        }
    }

    pub(in crate::history::parametric) fn imported_mut(&mut self) -> Option<&mut Arc<Solid>> {
        match &mut self.first {
            Wave2EShape::Freeform { body } => body.imported_mut(),
            _ => None,
        }
    }

    /// Whether some of it came as finished faces, which no parameter changes.
    pub(in crate::history::parametric) fn has_fixed_faces(&self) -> bool {
        matches!(&self.first, Wave2EShape::Freeform { body } if body.has_fixed_faces())
    }

    fn seed_names(&self) -> Vec<String> {
        let seed = match &self.first {
            Wave2EShape::Freeform { body } => body.seed(),
            _ => None,
        };
        let names = seed.into_iter().flat_map(|solid| solid.face_names());
        names.map(|name| name.to_string()).collect()
    }

    pub(in crate::history::parametric) fn check(&self, p: &Parameters) -> Result<(), ModelError> {
        use Wave2EShape::*;
        let model = ModelParts {
            parameters: p.clone(),
            ..Default::default()
        };
        let name = &self.name;
        let bad = |why| ModelError::InvalidShape {
            feature: name.clone(),
            why,
        };
        let size = |sizes: Vec<Sized<'_>>| model.check_sizes(name.as_str(), sizes);
        let count = |f, min, max| {
            p.integer(f, min..=max)
                .map_err(|why| formula_error(name.as_str(), why))
        };
        let positive = |f| size(vec![Sized::positive("length", f)]);
        let point = |pt: &[Formula; 3]| size(lengths("point", pt).collect());
        let input = |tool: &Operand| {
            size(tool.sizes())?;
            match tool {
                Operand::Construction(body) => {
                    if matches!(body.first.work, FirstWork::Imported(_)) {
                        return Err(ModelError::ImportedTool(name.clone()));
                    }
                    model.check_body(body.name.as_str(), body)
                }
                Operand::Shape(shape) => {
                    if let Some(sketch) = shape.sketch() {
                        size(sketch.sizes())?;
                    }
                    model.check_shape(name, shape)
                }
                Operand::Mechanical(m) => m.check(name.as_str(), p),
                Operand::Prism { sketch, .. } => size(sketch.sizes()),
            }
        };
        match &self.first {
            Surface { solid } => solid.check(&model, name, &input)?,
            Freeform { body } => body.check(&model, name, &input)?,
            Polyhedron { points, .. } | PointHull { points } => {
                if points.len() < 4 {
                    return Err(bad("a solid needs four points"));
                }
                if let Polyhedron { faces, .. } = &self.first
                    && (faces.len() < 4
                        || faces
                            .iter()
                            .any(|f| f.len() < 3 || f.iter().any(|&i| i >= points.len())))
                {
                    return Err(bad("invalid polyhedron faces"));
                }
                for pt in points {
                    point(pt)?;
                }
            }
            Relief {
                heights,
                width,
                depth,
                scale_z,
                base,
            } => check_relief(&model, name, heights, width, depth, scale_z, base)?,
            VoxelJoin {
                left,
                right,
                sampling,
            }
            | VoxelCut {
                base: left,
                tool: right,
                sampling,
            }
            | VoxelCommon {
                left,
                right,
                sampling,
            } => {
                input(left)?;
                input(right)?;
                sampling.resolve(p, name)?;
            }
            Lattice {
                base,
                period,
                wall,
                sampling,
                ..
            }
            | Infill {
                base,
                period,
                lattice_wall: wall,
                sampling,
                ..
            } => {
                input(base)?;
                positive(period)?;
                positive(wall)?;
                if let Infill { shell_wall, .. } = &self.first {
                    positive(shell_wall)?;
                }
                sampling.resolve(p, name)?;
            }
            JoineryBody { body } => {
                body.check(&model, name)?;
                for operand in body.operands() {
                    input(operand)?;
                }
            }
            Stock { operand } => input(operand)?,
            RoundedPipe {
                points,
                bend,
                profile,
            } => {
                if points.len() < 3 {
                    return Err(bad("a bend needs three points"));
                }
                for pt in points {
                    point(pt)?;
                }
                positive(bend)?;
                size(profile.sizes())?;
            }
            ExtrudeTo {
                on,
                sketch,
                target,
                into,
            } => {
                size(on.sizes())?;
                size(sketch.sizes())?;
                input(target)?;
                size(vec![Sized::length("into", into)])?;
            }
            Minkowski { left, right } => {
                input(left)?;
                input(right)?;
            }
            Bar { from, to, radius } => {
                point(from)?;
                point(to)?;
                positive(radius)?;
            }
            Frame {
                points,
                bars,
                radius,
            } => {
                if bars.is_empty()
                    || bars
                        .iter()
                        .any(|&(a, b)| a == b || a >= points.len() || b >= points.len())
                {
                    return Err(bad("invalid frame connections"));
                }
                for pt in points {
                    point(pt)?;
                }
                positive(radius)?;
            }
            Roof { sketch, angle } => {
                size(sketch.sizes())?;
                let a = p
                    .as_kind(angle, Dimension::ANGLE)
                    .map_err(|why| formula_error(name.as_str(), why))?;
                if !(1.0..=89.).contains(&a) {
                    return Err(bad("roof slope must be between 1 and 89 degrees"));
                }
            }
            GearDrive {
                teeth,
                rack,
                module,
                thickness,
                backlash,
            } => {
                count(teeth, 4, 10000)?;
                count(rack, 2, 10000)?;
                positive(module)?;
                positive(thickness)?;
                positive(backlash)?;
            }
            StepDrive {
                steps,
                distance,
                pin,
            } => {
                count(steps, 3, 24)?;
                positive(distance)?;
                positive(pin)?;
            }
            PlanetaryGears {
                sun,
                planet,
                planets,
                module,
                thickness,
                backlash,
            } => {
                k::validate_planetary(
                    count(sun, 4, 10000)? as usize,
                    count(planet, 4, 10000)? as usize,
                    count(planets, 1, 10000)? as usize,
                    0.,
                )
                .map_err(|_| bad("incompatible planetary tooth counts"))?;
                positive(module)?;
                positive(thickness)?;
                positive(backlash)?;
            }
        }
        use Wave2EOp::*;
        let filters = |filter: &[PlannedEdgeFilter]| {
            for rule in filter {
                match rule {
                    PlannedEdgeFilter::At(at) => point(at)?,
                    PlannedEdgeFilter::Along(d) => size(d.sizes())?,
                    _ => {}
                }
            }
            Ok::<_, ModelError>(())
        };
        let brought = self.seed_names();
        let mut known: std::collections::BTreeSet<&str> =
            brought.iter().map(String::as_str).collect();
        let own = std::iter::once(name).chain(self.then.iter().map(|(key, _)| key));
        if let Some(name) = own.into_iter().find(|key| known.contains(key.as_str())) {
            return Err(ModelError::Twice { name: name.clone() });
        }
        known.insert(name.as_str());
        for (key, op) in &self.then {
            let bad = |why| ModelError::InvalidShape {
                feature: key.clone(),
                why,
            };
            let check_cell = |cell: &Option<Formula>| {
                if let Some(f) = cell {
                    let mm = p
                        .as_kind(f, Dimension::LENGTH)
                        .map_err(|why| formula_error(key.as_str(), why))?;
                    k::Sampling::cell(mm).map_err(|_| bad("invalid shell cell size"))?;
                }
                Ok::<_, ModelError>(())
            };
            let face = |f: &FaceName| {
                if known.contains(f.feature_name()) {
                    Ok(())
                } else {
                    Err(ModelError::NotYet {
                        feature: key.clone(),
                        face: f.clone(),
                    })
                }
            };
            match op {
                Detail { detail } => {
                    detail.check(&model, key, |of| known.contains(of.as_str()), &input)?;
                }
                FreeformStep { edit } => edit.check(&model, key)?,
                AnyShell {
                    open,
                    thickness,
                    cell,
                }
                | AnyShellAround {
                    open,
                    thickness,
                    cell,
                } => {
                    if open.is_empty() {
                        return Err(bad("no faces to open"));
                    }
                    for f in open {
                        face(f)?;
                    }
                    positive(thickness)?;
                    check_cell(cell)?;
                }
                AnyHollow { thickness, cell } => {
                    positive(thickness)?;
                    check_cell(cell)?;
                }
                AnyOffset { distance, cell } => {
                    size(vec![Sized::length("distance", distance)])?;
                    check_cell(cell)?;
                }
                VoxelOffset { distance, sampling } => {
                    size(vec![Sized::length("distance", distance)])?;
                    sampling.resolve(p, key)?;
                }
                VoxelShell { wall, sampling } => {
                    positive(wall)?;
                    sampling.resolve(p, key)?;
                }
                Simplify {} => {}
                FewerTriangles { within, sharp } => {
                    let distance = p
                        .as_kind(within, Dimension::LENGTH)
                        .map_err(|why| formula_error(key.as_str(), why))?;
                    let angle = p
                        .as_kind(sharp, Dimension::ANGLE)
                        .map_err(|why| formula_error(key.as_str(), why))?;
                    if !(k::FewerOptions::LEAST_WITHIN..=k::FewerOptions::MOST_WITHIN)
                        .contains(&distance)
                        || !(1.0..=90.).contains(&angle)
                    {
                        return Err(bad("invalid triangle reduction tolerance or angle"));
                    }
                }
                ReliefCut {
                    on,
                    heights,
                    width,
                    depth,
                    scale_z,
                    base,
                } => {
                    match on {
                        Support::Plane(plane) => size(plane.sizes())?,
                        Support::Face(f) => face(f)?,
                        Support::FaceOffset { face: f, offset } => {
                            face(f)?;
                            size(vec![Sized::length("offset", offset)])?;
                        }
                    }
                    check_relief(&model, key, heights, width, depth, scale_z, base)?;
                }
                Split { plane, .. } => size(plane.sizes())?,
                FilletEach { rounds } => {
                    if rounds.is_empty() {
                        return Err(bad("no rounds"));
                    }
                    for (f, r) in rounds {
                        filters(f)?;
                        positive(r)?;
                    }
                }
                VaryingFillet { filter, stops } => {
                    filters(filter)?;
                    let mut last = None;
                    for (s, r) in stops {
                        let at = p
                            .as_kind(s, Dimension::NONE)
                            .map_err(|why| formula_error(key.as_str(), why))?;
                        if last.map_or(at != 0., |prev| at <= prev) {
                            return Err(bad("fillet shares must increase from zero"));
                        }
                        last = Some(at);
                        positive(r)?;
                    }
                    if last != Some(1.) {
                        return Err(bad("fillet shares must end at one"));
                    }
                }
                UnevenChamfer {
                    filter,
                    reference,
                    on,
                    across,
                } => {
                    filters(filter)?;
                    face(reference)?;
                    positive(on)?;
                    positive(across)?;
                }
                RemoveFaces { faces } => {
                    if faces.is_empty() {
                        return Err(bad("no faces to remove"));
                    }
                    for f in faces {
                        face(f)?;
                    }
                }
                Raised {
                    text,
                    font,
                    height,
                    plane,
                    ..
                }
                | Engraved {
                    text,
                    font,
                    height,
                    plane,
                    ..
                }
                | Pierced {
                    text,
                    font,
                    height,
                    plane,
                } => {
                    if text.trim().is_empty() || k::Font::parse(font.as_slice()).is_err() {
                        return Err(bad("empty text or invalid font"));
                    }
                    size(plane.sizes())?;
                    positive(height)?;
                    if let Raised { depth, .. } | Engraved { depth, .. } = op {
                        positive(depth)?;
                    }
                }
            }
            if !known.insert(key.as_str()) {
                return Err(ModelError::Twice { name: key.clone() });
            }
        }
        Ok(())
    }
}
