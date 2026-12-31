//! The solid operations of a recipe outside the vocabulary of CAD features.
//!
//! [`SolidOp`] is the only recursive description of a solid. What works on the solid before it is a
//! [`SolidEdit`], either as an operation of its own on a nested solid or as a named step of a
//! [`SolidRecipe`]. Checks, archives and rebuilds all follow from the fields below.
use super::freeform_topo::{
    Closing, FeatureChange, FeaturePick, FeatureQuery, FixedTriangles, FrameBar, ImplicitGraph,
    LatticeKind, PathFrame, PathTwist, Refused, Spot, Surface, Wiring, at, frame, places, repaired,
};
use super::joinery::{JointSpec, Output, Side};
use super::seams::PlannedSplit;
use super::surface_detail::{Past, SurfaceDetail};
use super::terms::*;
use super::*;
use crate::parametric::{Boolean, PlannedPart, PlannedUndercut};
use k::Id;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Most solids inside of each other in one recipe.
pub const MAX_NESTED_SOLIDS: usize = 32;

/// What a rounded or chamfered edge becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeFinish {
    /// A round.
    Fillet,
    /// A flat with equal setbacks.
    Chamfer,
}

/// Which solid of a worm drive it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WormMember {
    /// The wheel around the origin.
    Wheel,
    /// The worm upright at the origin, as it is made.
    Worm,
    /// The worm where it turns the wheel.
    MeshedWorm,
}

mirror! {
    /// Where the module and the pressure angle of teeth are measured.
    ToothPlane { Normal, Transverse }
    /// The way that threads and teeth wind.
    GearHand { Left, Right }
}

plain! { EdgeFinish, WormMember, ToothPlane, GearHand, PlannedUndercut, Output, Side }

/// A solid operation whose sizes follow parameters.
pub type PlannedSolid = SolidOp<Planned>;
/// A change of a solid whose sizes follow parameters.
pub type PlannedSolidEdit = SolidEdit<Planned>;
/// A worm drive whose sizes follow parameters.
pub type PlannedWorm = WormSpec<Planned>;

records! {
    /// A worm and the wheel that it turns, with every size that the kernel takes.
    WormSpec {
        wheel_teeth: Count<T>,
        starts: Count<T>,
        module: Positive<T>,
        measured: ToothPlane,
        worm_diameter: Positive<T>,
        worm_length: Positive<T>,
        wheel_thickness: Positive<T>,
        pressure_angle: Turn<T>,
        hand: GearHand,
        clearance: Number<T>,
        backlash: Distance<T>,
        worm_bore: Option<Positive<T>>,
        wheel_bore: Option<Positive<T>>,
        undercut: PlannedUndercut,
        throated: bool,
    }

    /// What an extrusion does on its way.
    Shaping {
        twist: Turn<T>,
        end_scale: Number<T>,
        eased: bool,
        taper: Turn<T>,
        back: Distance<T>,
    }

    /// A direction in a drawing.
    Slope { x: Number<T>, y: Number<T> }

    /// An outline at a place along a sweep.
    ///
    /// The place is `share + run / length of the path`, so a collar can keep its length in
    /// millimetres although no formula gives the length of a bent path.
    Station { share: Number<T>, run: Distance<T>, outline: Outline<T> }

    /// A grid of heights with a flat bottom.
    ReliefMap {
        heights: Vec<Vec<Distance<T>>>,
        width: Option<Positive<T>>,
        depth: Option<Positive<T>>,
        scale_z: Number<T>,
        base: Positive<T>,
    }

    /// Edges with a radius of their own.
    EdgeRounds { edges: Edges<T>, radius: Positive<T> }

    /// The radius at a share of the way along an edge.
    RadiusStop { share: Number<T>, radius: Positive<T> }
}

choices! {
    /// How outlines change from station to station.
    StationChange {
        Smooth { bulge: Option<Distance<T>> },
        Straight {},
        Eased {},
    }

    /// What a sweep leaves of the inside.
    StationWall {
        Solid {},
        Inside { wall: Positive<T> },
        Outside { wall: Positive<T> },
    }

    /// One change of the selected half of a joint, before it bends.
    JointChange {
        Join { tool: Inner<T> },
        Cut { tool: Inner<T> },
        Latch { spec: JointSpec<T>, place: Motion<T> },
    }

    /// The wall that a lap runs through.
    LapWall {
        Named { face: Face<T> },
        Facing { way: Way<T>, off: Turn<T> },
    }

    /// Edges that a query finds on the rebuilt solid.
    EdgeChoice {
        BesideFlat {},
        BesideFacing { way: Way<T> },
        At { place: Point<T> },
        Within { a: Point<T>, b: Point<T> },
    }

    /// How a solid is made, from nothing or from the solids inside of it.
    SolidOp {
        Stock { solid: Stock<T> },
        Imported { solid: Seed<T> },
        Steps { recipe: Recipe<T> },
        Edited { base: Inner<T>, edit: Box<SolidEdit<T>> },
        Boolean { base: Inner<T>, op: Boolean, tools: Vec<Inner<T>> },
        Blend {
            base: Inner<T>,
            tool: Inner<T>,
            normal: Way<T>,
            radius: Positive<T>,
            cell: Positive<T>,
        },
        Voxel { base: Inner<T>, op: Boolean, tool: Inner<T>, sampling: Cells<T> },
        Minkowski { base: Inner<T>, tool: Inner<T> },
        Pattern { base: Inner<T>, seed: Inner<T>, layout: Layout<T> },
        Extrude { area: Area<T>, height: Distance<T>, shaping: Option<Shaping<T>> },
        ExtrudeTo { area: Area<T>, target: Inner<T>, into: Distance<T> },
        Revolve { area: Area<T>, through: Spot<T>, along: Slope<T>, angle: Turn<T> },
        Sweep {
            outline: Outline<T>,
            path: Wiring<T>,
            frame: PathFrame<T>,
            twist: PathTwist<T>,
        },
        SweepBetween {
            stations: Vec<Station<T>>,
            path: Wiring<T>,
            change: StationChange<T>,
            up: Option<Way<T>>,
            wall: StationWall<T>,
        },
        Surface { surface: Surface<T>, closing: Closing<T> },
        Ridge {
            radius: Positive<T>,
            pitch: Positive<T>,
            height: Positive<T>,
            depth: Option<Positive<T>>,
            half_width: Option<Positive<T>>,
            crest: Distance<T>,
            is_left: bool,
            is_inward: bool,
        },
        Bar { from: Point<T>, to: Point<T>, radius: Positive<T> },
        Frame {
            bars: Vec<FrameBar<T>>,
            ball: Option<Positive<T>>,
            several: bool,
            trim: Option<Inner<T>>,
        },
        Roof { outline: Outline<T>, angle: Turn<T> },
        Relief { map: ReliefMap<T> },
        Polyhedron { points: Vec<Point<T>>, faces: Vec<Vec<usize>> },
        PointHull { points: Vec<Point<T>> },
        Implicit { shape: ImplicitGraph<T>, sampling: Cells<T> },
        RepairedTriangles {
            triangles: FixedTriangles,
            sampling: Cells<T>,
            leave_out_thin: bool,
        },
        Joint { spec: JointSpec<T>, output: Output, changes: Vec<JointChange<T>> },
        Worm { spec: Box<WormSpec<T>>, member: WormMember },
        RackDrive {
            teeth: Count<T>,
            rack: Count<T>,
            module: Positive<T>,
            thickness: Positive<T>,
            backlash: Positive<T>,
        },
        StepDrive { steps: Count<T>, distance: Positive<T>, pin: Positive<T> },
        PlanetaryDrive {
            sun: Count<T>,
            planet: Count<T>,
            planets: Count<T>,
            module: Positive<T>,
            thickness: Positive<T>,
            backlash: Positive<T>,
        },
    }

    /// What happens to the solid before it.
    SolidEdit {
        Move { by: Motion<T> },
        Split { plane: On<T>, positive: bool },
        Drill {
            mouth: Point<T>,
            way: Way<T>,
            radius: Positive<T>,
            depth: Option<Positive<T>>,
            head: Head<T>,
        },
        Punch { area: Area<T>, depth: Option<Positive<T>> },
        Finish { finish: EdgeFinish, edges: EdgeChoice<T>, size: Distance<T> },
        OpenShell { normal: Way<T>, wall: Positive<T> },
        Pin { on: On<T>, center: Spot<T>, diameter: Positive<T>, depth: Positive<T> },
        Lap {
            side: Side,
            start: On<T>,
            end: On<T>,
            wall: LapWall<T>,
            thickness: Positive<T>,
            clearance: Distance<T>,
            cut: Distance<T>,
            tip: Distance<T>,
        },
        Detail { detail: SurfaceDetail<T> },
        Feature { query: FeatureQuery<T>, pick: FeaturePick<T>, change: FeatureChange<T> },
        VoxelRepair { sampling: Cells<T>, leave_out_thin: bool },
        VoxelOffset { distance: Distance<T>, sampling: Cells<T> },
        VoxelShell { wall: Positive<T>, sampling: Cells<T> },
        Lattice {
            kind: LatticeKind,
            period: Positive<T>,
            wall: Positive<T>,
            sampling: Cells<T>,
        },
        Infill {
            kind: LatticeKind,
            period: Positive<T>,
            lattice_wall: Positive<T>,
            shell_wall: Positive<T>,
            sampling: Cells<T>,
        },
        AnyShell { open: Vec<Face<T>>, thickness: Positive<T>, cell: Option<Positive<T>> },
        AnyShellAround { open: Vec<Face<T>>, thickness: Positive<T>, cell: Option<Positive<T>> },
        AnyHollow { thickness: Positive<T>, cell: Option<Positive<T>> },
        AnyOffset { distance: Distance<T>, cell: Option<Positive<T>> },
        Simplify {},
        FewerTriangles { within: Positive<T>, sharp: Turn<T> },
        ReliefCut { on: Rest<T>, map: ReliefMap<T> },
        FilletEach { rounds: Vec<EdgeRounds<T>> },
        VaryingFillet { edges: Edges<T>, stops: Vec<RadiusStop<T>> },
        UnevenChamfer {
            edges: Edges<T>,
            reference: Face<T>,
            on: Positive<T>,
            across: Positive<T>,
        },
        RemoveFaces { faces: Vec<Face<T>> },
    }
}

impl PlannedWorm {
    /// One right-handed thread at 20 degrees, measured square to the teeth, with a root clearance of
    /// 0.25 modules and no holes.
    pub fn new(
        wheel_teeth: Formula,
        module: Formula,
        backlash: Formula,
        [worm_diameter, worm_length, wheel_thickness]: [Formula; 3],
    ) -> Self {
        Self {
            wheel_teeth: Count(wheel_teeth),
            starts: Count(Formula::number(1.)),
            module: Positive(module),
            measured: ToothPlane::Normal,
            worm_diameter: Positive(worm_diameter),
            worm_length: Positive(worm_length),
            wheel_thickness: Positive(wheel_thickness),
            pressure_angle: Turn(Formula::degrees(20.)),
            hand: GearHand::Right,
            clearance: Number(Formula::number(0.25)),
            backlash: Distance(backlash),
            worm_bore: None,
            wheel_bore: None,
            undercut: PlannedUndercut::Refused,
            throated: false,
        }
    }
}

impl PlannedSolid {
    /// The solid of a classic feature.
    pub fn stock(solid: Operand) -> Self {
        Self::Stock {
            solid: Stock(solid),
        }
    }

    /// The same after one more change.
    pub fn edited(self, edit: PlannedSolidEdit) -> Self {
        Self::Edited {
            base: self.into(),
            edit: Box::new(edit),
        }
    }

    /// The same at another place.
    pub fn moved(self, by: PlannedTransform) -> Self {
        self.edited(SolidEdit::Move { by: Motion(by) })
    }

    /// The same after a set operation with another solid.
    pub fn with(self, op: Boolean, tool: Self) -> Self {
        Self::Boolean {
            base: self.into(),
            op,
            tools: vec![tool.into()],
        }
    }

    fn all_leaves(&self) -> Vec<Leaf<'_>> {
        let mut all = vec![];
        self.leaves(&mut all);
        all
    }

    /// Every classic solid in it, also those inside of nested recipes and details.
    pub fn stocks(&self) -> Vec<&Operand> {
        let own = self.all_leaves();
        own.into_iter().flat_map(Leaf::stocks).collect()
    }

    /// The solid from a file that it starts from.
    pub fn imported(&self) -> Option<&Arc<Solid>> {
        match self {
            Self::Imported { solid } => Some(&solid.0),
            Self::Edited { base, .. } => base.0.imported(),
            Self::Frame { trim, .. } => trim.as_ref()?.0.imported(),
            _ => None,
        }
    }

    fn imported_mut(&mut self) -> Option<&mut Arc<Solid>> {
        match self {
            Self::Imported { solid } => Some(&mut solid.0),
            Self::Edited { base, .. } => base.0.imported_mut(),
            Self::Frame { trim, .. } => trim.as_mut()?.0.imported_mut(),
            _ => None,
        }
    }

    pub(super) fn checked(self, leaves: &mut Checked<'_>) -> Result<Self, ModelError> {
        if let Some(why) = self.fault(&leaves.model.parameters, leaves.name)? {
            return Err(leaves.invalid(why));
        }
        self.translate("", leaves)
    }

    fn fault(&self, p: &Parameters, name: &Key) -> Result<Option<&'static str>, ModelError> {
        let failed = |why| formula_error(name.as_str(), why);
        let count = |f: &Count<Planned>, least: i32, most: i32| {
            p.integer(&f.0, least..=most).map_err(failed)
        };
        Ok(match self {
            Self::Boolean { tools, .. } if tools.is_empty() => {
                Some("a set operation needs at least one tool")
            }
            Self::Extrude {
                height,
                shaping: Some(_),
                ..
            } => {
                let height = p.as_kind(&height.0, Dimension::LENGTH).map_err(failed)?;
                (height <= 0.).then_some("a shaped extrusion needs a height above zero")
            }
            Self::Sweep { path, .. } | Self::SweepBetween { path, .. } if path.is_short() => {
                Some(Wiring::<Planned>::SHORT)
            }
            Self::SweepBetween { stations, .. } => {
                (stations.len() < 2).then_some("a sweep between outlines needs two of them")
            }
            Self::Surface { surface, .. } => surface.fault(),
            Self::Frame { bars, .. } => bars.is_empty().then_some("a frame needs at least one bar"),
            Self::Roof { angle, .. } => {
                let slope = p.as_kind(&angle.0, Dimension::ANGLE).map_err(failed)?;
                (!(1.0..=89.).contains(&slope))
                    .then_some("roof slope must be between 1 and 89 degrees")
            }
            Self::Relief { map } => map.fault(p, name)?,
            Self::PointHull { points } => (points.len() < 4).then_some("a solid needs four points"),
            Self::Polyhedron { points, .. } if points.len() < 4 => {
                Some("a solid needs four points")
            }
            Self::Polyhedron { points, faces } => {
                let is_face = |own: &Vec<usize>| {
                    own.len() >= 3 && own.iter().all(|&corner| corner < points.len())
                };
                (faces.len() < 4 || !faces.iter().all(is_face))
                    .then_some("invalid polyhedron faces")
            }
            Self::RepairedTriangles { triangles, .. } => triangles
                .places()
                .is_empty()
                .then_some("a repair needs triangles"),
            Self::Joint {
                spec,
                output,
                changes,
            } => {
                let is_latch =
                    |own: &JointChange<Planned>| matches!(own, JointChange::Latch { .. });
                let latches = |own: &JointChange<Planned>| match own {
                    JointChange::Latch { spec, .. } => spec.0.is_latch(),
                    _ => true,
                };
                if !output.fits(&spec.0) || !changes.is_empty() && output.half().is_none() {
                    Some("incompatible joint output")
                } else if !changes.iter().all(latches)
                    || changes.iter().any(is_latch) && output.half() != Some(k::JointHalf::First)
                {
                    Some("a snap latch attaches to the first half")
                } else {
                    None
                }
            }
            Self::Worm { spec, .. } => {
                count(&spec.wheel_teeth, 4, 10000)?;
                count(&spec.starts, 1, 100)?;
                let value = |f: &Formula, kind| p.as_kind(f, kind).map_err(failed);
                let angle = value(&spec.pressure_angle.0, Dimension::ANGLE)?;
                if !(angle > 0. && angle < 90.) {
                    Some("a pressure angle is above 0 and below 90 degrees")
                } else if value(&spec.clearance.0, Dimension::NONE)? < 0. {
                    Some("the root clearance is not below 0")
                } else if value(&spec.backlash.0, Dimension::LENGTH)? < 0. {
                    Some("the backlash is not below 0")
                } else {
                    None
                }
            }
            Self::RackDrive { teeth, rack, .. } => {
                count(teeth, 4, 10000)?;
                count(rack, 2, 10000)?;
                None
            }
            Self::StepDrive { steps, .. } => {
                count(steps, 3, 24)?;
                None
            }
            Self::PlanetaryDrive {
                sun,
                planet,
                planets,
                ..
            } => k::validate_planetary(
                count(sun, 4, 10000)? as usize,
                count(planet, 4, 10000)? as usize,
                count(planets, 1, 10000)? as usize,
                0.,
            )
            .is_err()
            .then_some("incompatible planetary tooth counts"),
            _ => None,
        })
    }
}

impl<'a> Leaf<'a> {
    fn stocks(self) -> Vec<&'a Operand> {
        match self {
            Self::Stock(stock) => vec![stock],
            Self::Recipe(recipe) => {
                let leaves = recipe.all_leaves().into_iter();
                leaves.flat_map(|(_, leaf)| leaf.stocks()).collect()
            }
            _ => vec![],
        }
    }

    fn rules(self, name: &'a Key, all: &mut Vec<Constraint<'a>>) {
        let own = |sketch: &'a PlannedSketch| {
            let rules = sketch.rules().iter();
            rules.map(move |rule| (name, Origin::Authored, rule))
        };
        match self {
            Self::Sketch(sketch) => all.extend(own(sketch)),
            Self::Stock(Operand::Prism { sketch, .. }) => all.extend(own(sketch)),
            Self::Stock(Operand::Construction(body)) => body.collect_constraints(all),
            Self::Stock(Operand::Shape(shape)) => shape.constraints(name, Origin::Authored, all),
            Self::Stock(Operand::Mechanical(_)) | Self::Seed | Self::Fixed => {}
            Self::Recipe(recipe) => all.extend(recipe.constraints()),
        }
    }

    fn is_fixed(&self) -> bool {
        match self {
            Self::Seed | Self::Fixed => true,
            Self::Recipe(recipe) => recipe.has_fixed_faces(),
            Self::Sketch(_) | Self::Stock(_) => false,
        }
    }

    fn seeds(&self) -> usize {
        match self {
            Self::Seed => 1,
            Self::Recipe(recipe) => recipe.seeds(),
            _ => 0,
        }
    }
}

impl ReliefMap<Planned> {
    fn fault(&self, p: &Parameters, name: &Key) -> Result<Option<&'static str>, ModelError> {
        let columns = self.heights.first().map_or(0, Vec::len);
        if self.heights.len() < 2
            || columns < 2
            || self.heights.iter().any(|row| row.len() != columns)
        {
            return Ok(Some(
                "relief needs a rectangular grid of at least two rows and columns",
            ));
        }
        let scale = p.as_kind(&self.scale_z.0, Dimension::NONE);
        let scale = scale.map_err(|why| formula_error(name.as_str(), why))?;
        Ok((scale == 0.).then_some("zero relief scale"))
    }
}

impl PlannedSolidEdit {
    fn check(self, leaves: &mut Checked<'_>) -> Result<(), ModelError> {
        if let Some(why) = self.fault(&leaves.model.parameters, leaves.name)? {
            return Err(leaves.invalid(why));
        }
        self.translate("", leaves).map(drop)
    }

    fn fault(&self, p: &Parameters, name: &Key) -> Result<Option<&'static str>, ModelError> {
        let value = |f: &Formula, kind| {
            let found = p.as_kind(f, kind);
            found.map_err(|why| formula_error(name.as_str(), why))
        };
        let cell_fault = |cell: &Option<Positive<Planned>>| {
            let Some(cell) = cell else { return Ok(None) };
            let mm = value(&cell.0, Dimension::LENGTH)?;
            let is_bad = k::Sampling::cell(mm).is_err();
            Ok::<_, ModelError>(is_bad.then_some("invalid shell cell size"))
        };
        Ok(match self {
            Self::Detail { detail } => detail.fault(p, name)?,
            Self::Feature { query, .. } if query.has_empty_choice() => {
                Some("a choice between feature queries needs at least one")
            }
            Self::Feature {
                pick: FeaturePick::Listed { index, count },
                ..
            } => (index >= count).then_some("the feature is past the end of its list"),
            Self::AnyShell { open, .. } | Self::AnyShellAround { open, .. } if open.is_empty() => {
                Some("no faces to open")
            }
            Self::AnyShell { cell, .. }
            | Self::AnyShellAround { cell, .. }
            | Self::AnyHollow { cell, .. }
            | Self::AnyOffset { cell, .. } => cell_fault(cell)?,
            Self::FewerTriangles { within, sharp } => {
                let distance = value(&within.0, Dimension::LENGTH)?;
                let angle = value(&sharp.0, Dimension::ANGLE)?;
                (!(k::FewerOptions::LEAST_WITHIN..=k::FewerOptions::MOST_WITHIN)
                    .contains(&distance)
                    || !(1.0..=90.).contains(&angle))
                .then_some("invalid triangle reduction tolerance or angle")
            }
            Self::ReliefCut { map, .. } => map.fault(p, name)?,
            Self::FilletEach { rounds } => rounds.is_empty().then_some("no rounds"),
            Self::VaryingFillet { stops, .. } => {
                let mut last = None;
                for stop in stops {
                    let at = value(&stop.share.0, Dimension::NONE)?;
                    if last.map_or(at != 0., |before| at <= before) {
                        return Ok(Some("fillet shares must increase from zero"));
                    }
                    last = Some(at);
                }
                (last != Some(1.)).then_some("fillet shares must end at one")
            }
            Self::RemoveFaces { faces } => faces.is_empty().then_some("no faces to remove"),
            _ => None,
        })
    }

    /// What the faces are called after a step whose solid the kernel cannot compare with the one
    /// before
    fn unnamed(&self, why: k::FaceNameErrorKind) -> Option<Unnamed> {
        use k::FaceNameErrorKind::{NoNewFace, NotAnEdit};
        match (self, why) {
            (
                Self::RemoveFaces { .. } | Self::Simplify {} | Self::FewerTriangles { .. },
                NoNewFace,
            )
            | (Self::Feature { .. } | Self::Move { .. }, NotAnEdit | NoNewFace) => {
                Some(Unnamed::Kept)
            }
            (
                Self::AnyShell { .. }
                | Self::AnyHollow { .. }
                | Self::AnyShellAround { .. }
                | Self::AnyOffset { .. }
                | Self::VoxelOffset { .. }
                | Self::VoxelShell { .. }
                | Self::VoxelRepair { .. }
                | Self::Lattice { .. }
                | Self::Infill { .. }
                | Self::Simplify {}
                | Self::FewerTriangles { .. }
                | Self::Detail { .. },
                NotAnEdit | NoNewFace,
            ) => Some(Unnamed::Renamed),
            _ => None,
        }
    }
}

/// Names of faces after a step that has no faces of its own
enum Unnamed {
    /// They stay as the kernel left them
    Kept,
    /// Each face without a name gets that of the step
    Renamed,
}

/// A solid and what happens to it in named steps.
#[derive(Clone, Debug, PartialEq)]
pub struct SolidRecipe {
    /// The name of the first step.
    pub name: Key,
    /// What it starts from.
    pub first: PlannedSolid,
    /// Later steps in authored order.
    pub then: Vec<(Key, PlannedSolidEdit)>,
}

type Grown<'a> = (Growing, Vec<(&'a Key, rebuild::Stage)>);

impl SolidRecipe {
    /// A solid without later steps.
    pub fn of(name: Key, first: PlannedSolid) -> Self {
        Self {
            name,
            first,
            then: vec![],
        }
    }

    fn all_leaves(&self) -> Vec<(&Key, Leaf<'_>)> {
        let first = self.first.all_leaves().into_iter();
        let first = first.map(|leaf| (&self.name, leaf));
        let then = self.then.iter().flat_map(|(name, edit)| {
            let mut all = vec![];
            edit.leaves(&mut all);
            all.into_iter().map(move |leaf| (name, leaf))
        });
        first.chain(then).collect()
    }

    pub(in crate::history::parametric) fn constraints(&self) -> Vec<Constraint<'_>> {
        let mut all = vec![];
        for (name, leaf) in self.all_leaves() {
            leaf.rules(name, &mut all);
        }
        all
    }

    pub(in crate::history::parametric) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = vec![];
        self.first.formulas(&mut all);
        for (_, edit) in &mut self.then {
            edit.formulas(&mut all);
        }
        all
    }

    /// The solid from a file that it starts from.
    pub fn imported(&self) -> Option<&Arc<Solid>> {
        self.first.imported()
    }

    pub(in crate::history::parametric) fn imported_mut(&mut self) -> Option<&mut Arc<Solid>> {
        self.first.imported_mut()
    }

    /// Whether a solid from a file is anything but the start of the body, which no model can hold.
    pub fn has_imported_tool(&self) -> bool {
        self.seeds() > usize::from(self.imported().is_some())
    }

    fn seeds(&self) -> usize {
        self.all_leaves().iter().map(|(_, leaf)| leaf.seeds()).sum()
    }

    /// Whether some of it came as finished faces, which no parameter changes.
    pub(in crate::history::parametric) fn has_fixed_faces(&self) -> bool {
        self.all_leaves().iter().any(|(_, leaf)| leaf.is_fixed())
    }

    fn seed_names(&self) -> Vec<String> {
        let seed = match &self.first {
            SolidOp::Imported { solid } => Some(&solid.0),
            _ => None,
        };
        let names = seed.into_iter().flat_map(|solid| solid.face_names());
        names.map(|name| name.to_string()).collect()
    }

    pub(in crate::history::parametric) fn check(&self, p: &Parameters) -> Result<(), ModelError> {
        let model = ModelParts {
            parameters: p.clone(),
            ..Default::default()
        };
        // an archive keeps one solid from a file for each body, where the first step has it
        if self.has_imported_tool() {
            return Err(ModelError::ImportedTool(self.name.clone()));
        }
        let brought = self.seed_names();
        let mut known: BTreeSet<&str> = brought.iter().map(String::as_str).collect();
        let own = std::iter::once(&self.name).chain(self.then.iter().map(|(name, _)| name));
        if let Some(name) = own.into_iter().find(|name| known.contains(name.as_str())) {
            return Err(ModelError::Twice { name: name.clone() });
        }
        let mut leaves = Checked {
            model: &model,
            name: &self.name,
            known: None,
        };
        self.first.clone().checked(&mut leaves)?;
        known.insert(self.name.as_str());
        for (name, edit) in &self.then {
            let mut leaves = Checked {
                model: &model,
                name,
                known: Some(&known),
            };
            edit.clone().check(&mut leaves)?;
            if !known.insert(name.as_str()) {
                return Err(ModelError::Twice { name: name.clone() });
            }
        }
        Ok(())
    }

    /// The solid after its last step, and after each one
    pub(in crate::history::parametric) fn grown(
        &self,
        part: &str,
        parameters: &Parameters,
    ) -> Result<Grown<'_>, RebuildError> {
        let step = Step {
            part,
            name: &self.name,
        };
        let build = Build {
            step: &step,
            parameters,
        };
        let mut sketches = vec![];
        let made = build.solid_op(self.first.clone(), &mut sketches)?;
        let solid = Arc::new(made.named(self.name.as_str()).map_err(step.lost())?);
        let why = match self.first {
            SolidOp::Imported { .. } => FixedReason::Imported,
            _ => FixedReason::Step("kernel shape"),
        };
        let mut growing = Growing {
            history: History::fixed(solid.clone(), why),
            solid,
            sketches,
            tools: Default::default(),
        };
        let mut past = vec![(&self.name, growing.stage())];
        for (name, edit) in &self.then {
            edit.grow(&Step { part, name }, parameters, &mut growing, &past)?;
            past.push((name, growing.stage()));
        }
        Ok((growing, past))
    }
}

impl PlannedSolidEdit {
    fn grow(
        &self,
        step: &Step<'_>,
        parameters: &Parameters,
        stock: &mut Growing,
        past: &Past<'_>,
    ) -> Result<(), RebuildError> {
        let build = Build { step, parameters };
        let edit = build.evaluated(self.clone(), &mut stock.sketches)?;
        let made = build.edited(edit, &stock.solid, past, &mut stock.sketches)?;
        let named = match made.with_new_faces_named(step.name.as_str(), &stock.solid) {
            Ok(named) => named,
            Err(e) => match self.unnamed(e.kind.clone()) {
                Some(Unnamed::Kept) => made,
                Some(Unnamed::Renamed) => made.named(step.name.as_str()).map_err(step.lost())?,
                None => return Err(step.lost()(e)),
            },
        };
        stock.solid = Arc::new(named);
        stock.history = History::fixed(stock.solid.clone(), FixedReason::Step("kernel operation"));
        Ok(())
    }
}

impl PlannedPart {
    /// Refuses seams that [`Rebuilt::split`](crate::parametric::Rebuilt::split) would not find.
    pub(in crate::history::parametric) fn check_split(
        &self,
        p: &Parameters,
    ) -> Result<(), ModelError> {
        let Some(split) = self.planned_split() else {
            return Ok(());
        };
        if self.body_count() != 1 {
            return Err(ModelError::InvalidShape {
                feature: self.name.clone(),
                why: "only the whole solid of a part with one body can have seams",
            });
        }
        let model = ModelParts {
            parameters: p.clone(),
            ..Default::default()
        };
        PlannedSplit::check(split, &model, &self.name)
    }
}

impl WormSpec<Evaluated> {
    fn kernel(&self) -> k::WormSpec {
        let sizes = k::WormSizes {
            worm_diameter: self.worm_diameter.0,
            worm_length: self.worm_length.0,
            wheel_thickness: self.wheel_thickness.0,
        };
        k::WormSpec {
            starts: self.starts.0 as usize,
            plane: self.measured.into(),
            pressure_angle: self.pressure_angle.0,
            hand: self.hand.into(),
            clearance: self.clearance.0,
            flank_thinning: self.backlash.0 / 2.,
            worm_bore: self.worm_bore.as_ref().map(|bore| bore.0),
            wheel_bore: self.wheel_bore.as_ref().map(|bore| bore.0),
            throated: self.throated,
            ..k::WormSpec::new(self.wheel_teeth.0 as usize, self.module.0, sizes)
        }
    }
}

impl Shaping<Evaluated> {
    fn kernel(&self) -> k::ExtrudeOptions {
        k::ExtrudeOptions {
            twist: self.twist.0,
            end_scale: self.end_scale.0,
            law: if self.eased {
                k::ScaleLaw::SCurve
            } else {
                k::ScaleLaw::Linear
            },
            taper: self.taper.0,
            back: self.back.0,
            tolerance: Tolerance::STANDARD,
        }
    }
}

impl Build<'_> {
    pub(super) fn evaluated<X: Term<Planned, Evaluated>>(
        &self,
        planned: X,
        states: &mut Vec<SketchState>,
    ) -> Result<X::Out, RebuildError> {
        let mut leaves = Evaluation {
            build: self,
            states,
        };
        planned.translate("", &mut leaves)
    }

    pub(super) fn solid_op(
        &self,
        op: PlannedSolid,
        states: &mut Vec<SketchState>,
    ) -> Result<Arc<Solid>, RebuildError> {
        match self.evaluated(op, states)? {
            SolidOp::Stock { solid } => Ok(solid.0),
            SolidOp::Imported { solid } => Ok(solid.0),
            SolidOp::Steps { recipe } => Ok(recipe.0),
            SolidOp::Edited { base, edit } => {
                self.edited(*edit, &base.0, &[], states).map(Arc::new)
            }
            op => self.made(op).map(Arc::new),
        }
    }

    fn single_profile(&self, drawing: &k::Drawing) -> Result<k::Profile, RebuildError> {
        let [profile] = drawing.profiles() else {
            return Err(self.failure("sweep needs a single connected profile at each stop"));
        };
        Ok(profile.clone())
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

    fn flats(&self, solid: &Solid, normal: Direction) -> Result<k::ChosenFaces, RebuildError> {
        self.facing(solid, &k::FaceFinder::new().flat().facing(normal, 0.))
    }

    fn facing(
        &self,
        solid: &Solid,
        finder: &k::FaceFinder,
    ) -> Result<k::ChosenFaces, RebuildError> {
        let topology = solid.topology().map_err(|e| self.failure(e))?;
        let found = topology.find_faces(finder).map_err(|e| self.failure(e))?;
        topology
            .pick_faces(found.as_slice().iter().copied())
            .map_err(|e| self.failure(e))
    }

    fn made(&self, op: SolidOp<Evaluated>) -> Result<Solid, RebuildError> {
        let t = Tolerance::STANDARD;
        let refused = |Refused(why): Refused| self.failure(why);
        match op {
            SolidOp::Stock { .. }
            | SolidOp::Imported { .. }
            | SolidOp::Steps { .. }
            | SolidOp::Edited { .. } => unreachable!("these solids are finished"),
            SolidOp::Boolean { base, op, tools } => match (op, tools.as_slice()) {
                (Boolean::Join, [tool]) => base.0.union(&tool.0),
                (Boolean::Join, tools) => {
                    let all = std::iter::once(&base).chain(tools);
                    Solid::join_all(&all.map(|own| own.0.as_ref()).collect::<Vec<_>>())
                }
                (Boolean::Cut, [tool]) => base.0.cut(&tool.0),
                (Boolean::Cut, tools) => {
                    let all = tools.iter().map(|own| own.0.as_ref());
                    base.0.cut_all(&all.collect::<Vec<_>>())
                }
                (Boolean::Common, tools) => {
                    let first = base.0.as_ref().clone();
                    tools
                        .iter()
                        .try_fold(first, |own, tool| own.intersect(&tool.0))
                }
            }
            .map_err(self.step.shape()),
            SolidOp::Blend {
                base,
                tool,
                normal,
                radius,
                cell,
            } => base
                .0
                .blend(
                    &tool.0,
                    k::Blend {
                        radius: radius.0,
                        cell: Some(cell.0),
                        flat: Some(&self.flats(&tool.0, normal.0)?),
                    },
                )
                .map_err(|e| self.failure(e)),
            SolidOp::Voxel {
                base,
                op,
                tool,
                sampling,
            } => {
                let combine = match op {
                    Boolean::Join => k::voxel_union,
                    Boolean::Cut => k::voxel_cut,
                    Boolean::Common => k::voxel_intersect,
                };
                combine(&base.0, &tool.0, sampling.0).map_err(|e| self.failure(e))
            }
            SolidOp::Minkowski { base, tool } => {
                base.0.minkowski(&tool.0).map_err(|e| self.failure(e))
            }
            SolidOp::Pattern { base, seed, layout } => {
                let mut copies = vec![base.0];
                for map in layout.0 {
                    let copy = seed.0.as_ref().clone().moved(map);
                    copies.push(Arc::new(copy.map_err(self.step.shape())?));
                }
                let all: Vec<_> = copies.iter().map(Arc::as_ref).collect();
                Solid::join_all(&all).map_err(self.step.shape())
            }
            SolidOp::Extrude {
                area,
                height,
                shaping: None,
            } => area.0.extrude(height.0, t).map_err(self.step.shape()),
            SolidOp::Extrude {
                area,
                height,
                shaping: Some(shaping),
            } => area
                .0
                .extrude_shaped(height.0, &shaping.kernel())
                .map_err(|e| self.failure(e)),
            SolidOp::ExtrudeTo { area, target, into } => area
                .0
                .extrude_to(&target.0, into.0, t)
                .map_err(|e| self.failure(e)),
            SolidOp::Revolve {
                area,
                through,
                along,
                angle,
            } => {
                let plane = area.0.plane();
                let along = plane.to_world(v2(along.x.0, along.y.0)) - plane.origin();
                let axis = Axis {
                    through: plane.to_world(v2(through.x.0, through.y.0)),
                    direction: Direction::new(along).map_err(self.step.shape())?,
                };
                area.0.revolve(axis, angle.0, t).map_err(self.step.shape())
            }
            SolidOp::Sweep {
                outline,
                path,
                frame,
                twist,
            } => {
                let options = k::SweepOptions {
                    frame: frame.kernel().map_err(refused)?,
                    twist: twist.kernel(),
                    ..Default::default()
                };
                let path = path.wire().map_err(refused)?;
                k::sweep(&self.single_profile(&outline.0)?, &path, &options)
                    .map_err(|e| self.failure(e))
            }
            SolidOp::SweepBetween {
                stations,
                path,
                change,
                up,
                wall,
            } => {
                let path = path.wire().map_err(refused)?;
                let length = path.length();
                if length <= 0. {
                    return Err(self.failure("a sweep path of no length has no shares"));
                }
                let mut stops = Vec::with_capacity(stations.len());
                for station in stations {
                    stops.push(k::SweepStop {
                        at: station.share.0 + station.run.0 / length,
                        profile: self.single_profile(&station.outline.0)?,
                    });
                }
                let change = match change {
                    StationChange::Smooth { bulge: None } => k::SweepChange::SMOOTH,
                    StationChange::Smooth { bulge: Some(bulge) } => {
                        k::SweepChange::Smooth { bulge: bulge.0 }
                    }
                    StationChange::Straight {} => k::SweepChange::Straight,
                    StationChange::Eased {} => k::SweepChange::Eased,
                };
                let mut options = k::SweepOptions {
                    wall: match wall {
                        StationWall::Solid {} => k::SweepWall::Solid,
                        StationWall::Inside { wall } => k::SweepWall::Inside(wall.0),
                        StationWall::Outside { wall } => k::SweepWall::Outside(wall.0),
                    },
                    ..Default::default()
                };
                if let Some(up) = up {
                    options.up = up.0;
                }
                k::sweep_between(&stops, &path, change, &options).map_err(|e| self.failure(e))
            }
            SolidOp::Surface { surface, closing } => surface.closed(&closing).map_err(refused),
            SolidOp::Ridge {
                radius,
                pitch,
                height,
                depth,
                half_width,
                crest,
                is_left,
                is_inward,
            } => {
                let options = k::RidgeOptions {
                    depth: depth.map(|own| own.0),
                    half_width: half_width.map(|own| own.0),
                    crest: crest.0,
                    hand: if is_left {
                        k::Hand::Left
                    } else {
                        k::Hand::Right
                    },
                    inward: is_inward,
                    tolerance: t,
                };
                k::thread_ridge(radius.0, pitch.0, height.0, &options).map_err(|e| self.failure(e))
            }
            SolidOp::Bar { from, to, radius } => {
                k::rod(at(&from), at(&to), radius.0, t).map_err(self.step.shape())
            }
            SolidOp::Frame {
                bars,
                ball,
                several,
                trim,
            } => {
                let trim = trim.as_ref().map(|own| own.0.as_ref());
                frame(&bars, ball.map(|own| own.0), several, trim).map_err(refused)
            }
            SolidOp::Roof { outline, angle } => {
                outline.0.roof(angle.0, t).map_err(self.step.shape())
            }
            SolidOp::Relief { map } => self.relief(&map),
            SolidOp::Polyhedron { points, faces } => {
                const FLAT_ENOUGH_MM: f64 = 0.001;
                let points = places(&points).into_iter().collect();
                let face = |own: Vec<usize>| own.into_iter().map(k::PointId::new).collect();
                let faces: Vec<_> = faces.into_iter().map(face).collect();
                Solid::polyhedron(&points, &faces, FLAT_ENOUGH_MM).map_err(self.step.shape())
            }
            SolidOp::PointHull { points } => {
                Solid::hull_of_points(&places(&points)).map_err(|e| self.failure(e))
            }
            SolidOp::Implicit { shape, sampling } => shape
                .kernel()
                .and_then(|shape| Ok(shape.to_solid(sampling.0)?))
                .map_err(refused),
            SolidOp::RepairedTriangles {
                triangles,
                sampling,
                leave_out_thin,
            } => k::Mesh::from_places(triangles.places())
                .map_err(Refused::from)
                .and_then(|mesh| repaired(&mesh, sampling.0, leave_out_thin))
                .map_err(refused),
            SolidOp::Joint {
                spec,
                output,
                changes,
            } => self.joint(spec, output, changes),
            SolidOp::Worm { spec, member } => {
                let made = k::worm_drive(spec.kernel()).map_err(|e| self.failure(e))?;
                let judged = spec.undercut.judge(&made.wheel);
                judged.map_err(|why| self.failure(why))?;
                let drive = made.drive;
                match member {
                    WormMember::Wheel => Ok(drive.first),
                    WormMember::Worm => Ok(drive.second),
                    WormMember::MeshedWorm => drive
                        .second
                        .moved(drive.place.map())
                        .map_err(self.step.shape()),
                }
            }
            SolidOp::RackDrive {
                teeth,
                rack,
                module,
                thickness,
                backlash,
            } => {
                let gear = k::external_gear(
                    k::GearSpec {
                        flank_thinning: backlash.0 / 2.,
                        ..k::GearSpec::new(teeth.0 as usize, module.0)
                    },
                    thickness.0,
                    Default::default(),
                )
                .map_err(|e| self.failure(e))?;
                let rack = k::gear_rack(
                    k::RackSpec {
                        flank_thinning: backlash.0 / 2.,
                        ..k::RackSpec::new(rack.0 as usize, module.0)
                    },
                    thickness.0,
                )
                .map_err(|e| self.failure(e))?;
                let drive = k::mesh_rack(&gear, &rack).map_err(|e| self.failure(e))?;
                self.train(drive.assembly("drive"))
            }
            SolidOp::StepDrive {
                steps,
                distance,
                pin,
            } => {
                let spec = k::GenevaSpec::new(steps.0 as usize, distance.0, pin.0);
                let drive = k::geneva_drive(spec).map_err(|e| self.failure(e))?;
                self.train(drive.assembly("drive"))
            }
            SolidOp::PlanetaryDrive {
                sun,
                planet,
                planets,
                module,
                thickness,
                backlash,
            } => {
                let [sun, planet, planets] = [sun, planet, planets].map(|own| own.0 as usize);
                let spec = k::PlanetarySpec::new(module.0, sun, planet, planets);
                let drive = k::planetary_gear(k::PlanetaryGearOptions {
                    backlash: backlash.0,
                    ..k::PlanetaryGearOptions::new(spec, thickness.0)
                })
                .map_err(|e| self.failure(e))?;
                self.train(drive.assembly("drive"))
            }
        }
    }

    fn relief(&self, map: &ReliefMap<Evaluated>) -> Result<Solid, RebuildError> {
        let row = |row: &Vec<Distance<Evaluated>>| row.iter().map(|z| z.0).collect();
        let rows: Vec<Vec<f64>> = map.heights.iter().map(row).collect();
        let options = k::ReliefOptions {
            width: map.width.as_ref().map(|own| own.0),
            depth: map.depth.as_ref().map(|own| own.0),
            scale_z: map.scale_z.0,
            base: map.base.0,
        };
        k::relief(&rows, options).map_err(|e| self.failure(e))
    }

    pub(super) fn found_edges(
        &self,
        solid: &Solid,
        finder: &k::EdgeFinder,
    ) -> Result<k::ChosenEdges, RebuildError> {
        let topology = solid.topology().map_err(|e| self.failure(e))?;
        let found = topology.find_edges(finder).map_err(|e| self.failure(e))?;
        if found.count() == 0 {
            return Err(self.failure("no edges match the filter"));
        }
        topology
            .pick_edges(found.as_slice().iter().copied())
            .map_err(|e| self.failure(e))
    }

    fn named_faces(
        &self,
        solid: &Solid,
        faces: Vec<Face<Evaluated>>,
    ) -> Result<k::ChosenFaces, RebuildError> {
        let names: Vec<_> = faces.into_iter().map(|own| own.0).collect();
        self.faces(solid, &names, false)
    }

    fn edited(
        &self,
        edit: SolidEdit<Evaluated>,
        solid: &Solid,
        past: &Past<'_>,
        states: &mut [SketchState],
    ) -> Result<Solid, RebuildError> {
        let t = Tolerance::STANDARD;
        let refused = |Refused(why): Refused| self.failure(why);
        let size = |own: Option<Positive<Evaluated>>| own.map(|own| own.0);
        match edit {
            SolidEdit::Move { by } => solid.clone().moved(by.0.map()).map_err(self.step.shape()),
            SolidEdit::Split { plane, positive } => {
                let halves = solid.halved(plane.0).map_err(self.step.shape())?;
                if positive { halves.front } else { halves.back }
                    .ok_or_else(|| self.failure("empty split half"))
            }
            SolidEdit::Drill {
                mouth,
                way,
                radius,
                depth,
                head,
            } => {
                let drill = k::DrillOptions {
                    depth: size(depth),
                    head: head.0,
                    ..k::DrillOptions::through(at(&mouth), way.0, radius.0)
                };
                let (made, _) = solid
                    .drill_traced(&drill)
                    .map_err(|why| RebuildError::Drill {
                        of: self.step.to_string(),
                        why,
                    })?;
                if drill.head != k::DrillHead::Plain {
                    let named = made.with_new_faces_named(self.step.name.as_str(), solid);
                    self.step
                        .check_head(&named.map_err(self.step.lost())?, &drill)?;
                }
                Ok(made)
            }
            SolidEdit::Punch { area, depth } => {
                let options = k::PunchOptions {
                    depth: size(depth),
                    ..k::PunchOptions::default()
                };
                solid.punch(&area.0, &options).map_err(self.step.shape())
            }
            SolidEdit::Finish {
                finish,
                edges,
                size,
            } => {
                let finder = k::EdgeFinder::new();
                let finder = match edges {
                    EdgeChoice::BesideFlat {} => finder.beside(k::FaceFinder::new().flat()),
                    EdgeChoice::BesideFacing { way } => {
                        finder.beside(k::FaceFinder::new().facing(way.0, 0.))
                    }
                    EdgeChoice::At { place } => finder.at_distance(0., at(&place)),
                    EdgeChoice::Within { a, b } => finder.within(at(&a), at(&b)),
                };
                let edges = self.found_edges(solid, &finder)?;
                match finish {
                    EdgeFinish::Fillet => solid.fillet(&edges, size.0, t),
                    EdgeFinish::Chamfer => {
                        solid.chamfer(&edges, k::ChamferSize::Even(size.0), None)
                    }
                }
                .map_err(|e| self.failure(e))
            }
            SolidEdit::OpenShell { normal, wall } => solid
                .shell(&self.flats(solid, normal.0)?, wall.0, t)
                .map_err(|e| self.failure(e)),
            SolidEdit::Pin {
                on,
                center,
                diameter,
                depth,
            } => self.pin(solid, on.0, v2(center.x.0, center.y.0), diameter.0, depth.0),
            SolidEdit::Lap {
                side,
                start,
                end,
                wall,
                thickness,
                clearance,
                cut,
                tip,
            } => {
                let faces = match wall {
                    LapWall::Named { face } => {
                        solid.choose_named(&face.0).map_err(self.step.lost())?
                    }
                    LapWall::Facing { way, off } => {
                        self.facing(solid, &k::FaceFinder::new().facing(way.0, off.0))?
                    }
                };
                let pieces = solid
                    .split_lap(&k::LapSpec {
                        at: start.0,
                        end: end.0,
                        faces: &faces,
                        thickness: thickness.0,
                        gaps: k::LapGaps {
                            clearance: clearance.0,
                            cut: cut.0,
                            tip: tip.0,
                        },
                        tolerance: t,
                    })
                    .map_err(|e| self.failure(e))?;
                Ok(match side {
                    Side::Back => pieces.back,
                    Side::Front => pieces.front,
                })
            }
            SolidEdit::Detail { detail } => self.detail(detail, solid, past, states),
            SolidEdit::Feature {
                query,
                pick,
                change,
            } => query.changed(solid, &pick, &change).map_err(refused),
            SolidEdit::VoxelRepair {
                sampling,
                leave_out_thin,
            } => repaired(&solid.to_mesh(), sampling.0, leave_out_thin).map_err(refused),
            SolidEdit::VoxelOffset { distance, sampling } => solid
                .voxel_offset(distance.0, sampling.0)
                .map_err(|e| self.failure(e)),
            SolidEdit::VoxelShell { wall, sampling } => solid
                .voxel_shell(wall.0, sampling.0)
                .map_err(|e| self.failure(e)),
            SolidEdit::Lattice {
                kind,
                period,
                wall,
                sampling,
            } => solid
                .latticed(&self.lattice(kind, period.0, wall.0)?, sampling.0)
                .map_err(|e| self.failure(e)),
            SolidEdit::Infill {
                kind,
                period,
                lattice_wall,
                shell_wall,
                sampling,
            } => solid
                .infilled(
                    &self.lattice(kind, period.0, lattice_wall.0)?,
                    shell_wall.0,
                    sampling.0,
                )
                .map_err(|e| self.failure(e)),
            SolidEdit::AnyShell {
                open,
                thickness,
                cell,
            } => solid
                .any_shell(&self.named_faces(solid, open)?, thickness.0, t, size(cell))
                .map(|made| made.solid)
                .map_err(|e| self.failure(e)),
            SolidEdit::AnyShellAround {
                open,
                thickness,
                cell,
            } => solid
                .any_shell_around(&self.named_faces(solid, open)?, thickness.0, t, size(cell))
                .map(|made| made.solid)
                .map_err(|e| self.failure(e)),
            SolidEdit::AnyHollow { thickness, cell } => solid
                .any_hollow(thickness.0, t, size(cell))
                .map(|made| made.solid)
                .map_err(|e| self.failure(e)),
            SolidEdit::AnyOffset { distance, cell } => solid
                .any_offset(distance.0, t, size(cell))
                .map(|made| made.solid)
                .map_err(|e| self.failure(e)),
            SolidEdit::Simplify {} => solid.simplified().map_err(self.step.shape()),
            SolidEdit::FewerTriangles { within, sharp } => solid
                .with_fewer_triangles(within.0, &k::FewerOptions { sharp: sharp.0 })
                .map(|made| made.solid)
                .map_err(|e| self.failure(e)),
            SolidEdit::ReliefCut { on, map } => {
                let plane = self.step.plane_on(solid, &on.0, self.parameters)?;
                let tool = self
                    .relief(&map)?
                    .moved(Affine::onto(plane))
                    .map_err(self.step.shape())?;
                solid.cut(&tool).map_err(self.step.shape())
            }
            SolidEdit::FilletEach { rounds } => {
                let rounds = rounds.iter().map(|own| {
                    Ok(k::EdgeRound {
                        edges: self.found_edges(solid, &own.edges.0)?,
                        radius: own.radius.0,
                    })
                });
                let rounds = rounds.collect::<Result<Vec<_>, RebuildError>>()?;
                solid.fillet_each(&rounds, t).map_err(|e| self.failure(e))
            }
            SolidEdit::VaryingFillet { edges, stops } => {
                let stop = |own: &RadiusStop<Evaluated>| k::FilletStop {
                    share: own.share.0,
                    radius: own.radius.0,
                };
                let stops: Vec<_> = stops.iter().map(stop).collect();
                solid
                    .fillet_varying(&self.found_edges(solid, &edges.0)?, &stops, t)
                    .map_err(|e| self.failure(e))
            }
            SolidEdit::UnevenChamfer {
                edges,
                reference,
                on,
                across,
            } => solid
                .chamfer(
                    &self.found_edges(solid, &edges.0)?,
                    k::ChamferSize::Uneven {
                        on: on.0,
                        across: across.0,
                    },
                    Some(&solid.choose_named(&reference.0).map_err(self.step.lost())?),
                )
                .map_err(|e| self.failure(e)),
            SolidEdit::RemoveFaces { faces } => solid
                .without_faces(&self.named_faces(solid, faces)?)
                .map_err(|e| self.failure(e)),
        }
    }

    fn lattice(
        &self,
        kind: LatticeKind,
        period: f64,
        wall: f64,
    ) -> Result<k::Implicit, RebuildError> {
        let pitch = k::Graded::constant(period).map_err(|e| self.failure(e))?;
        let wall = k::LatticeWall::mm(wall).map_err(|e| self.failure(e))?;
        k::Implicit::lattice(kind.into(), &pitch, &wall).map_err(|e| self.failure(e))
    }

    /// The solid of a classic operand
    pub(super) fn input(
        &self,
        tool: &Operand,
        states: &mut Vec<SketchState>,
    ) -> Result<Arc<Solid>, RebuildError> {
        Ok(match tool {
            Operand::Prism { on, sketch, height } => {
                let sheet = self.sheet(on, sketch, states)?;
                let made = sheet.extrude(self.value(height)?, Tolerance::STANDARD);
                Arc::new(made.map_err(self.step.shape())?)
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

    /// The outlines of a drawing, with its sketches on the plane where they lie
    pub(super) fn drawing(
        &self,
        own: &PlannedDrawing,
        plane: Plane,
        states: &mut Vec<SketchState>,
    ) -> Result<k::Drawing, RebuildError> {
        let of = || self.step.to_string();
        let mut solved = |made: &SolvedPlan| {
            states.push(SketchState {
                feature: self.step.name.clone(),
                plane,
                places: made.places.clone(),
                freedom: made.freedom,
            });
        };
        own.drawn(self.parameters, &mut solved)
            .map_err(|why| match why {
                DrawFault::Formula(why) => RebuildError::Formula { of: of(), why },
                DrawFault::Content(ContentError::Shape(why)) => {
                    RebuildError::Shape { of: of(), why }
                }
                DrawFault::Content(why) => self.failure(why),
                DrawFault::Sketch(why) => RebuildError::Sketch { of: of(), why },
            })
    }
}
