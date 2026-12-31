//! Solids that the kernel makes in one operation, edits of whole solids, and the recipes of the
//! shared model that come from both.
use feruscad_files::parametric::freeform_topo::{Curve, FrameBar, PathFrame, PathTwist, Wiring};
use feruscad_files::parametric::solid_op::{
    EdgeRounds, RadiusStop, ReliefMap, WormMember, WormSpec,
};
use feruscad_files::parametric::terms::{
    Edges as ChosenEdges, Face, Inner, On, Positive, Rest, Seed, Term,
};
use feruscad_files::parametric::{
    PlannedPart, PlannedSolid, PlannedUndercut, SolidEdit, SolidOp, SolidRecipe,
};

use super::recorded::*;
use super::*;
use crate::field::Sampling;
use crate::implicit::ConstantLattice;
use crate::machining::ReliefGrid;
use crate::parametric::DrawingRecipe;
use crate::{Angle, DimPlane, Solid, Undercut, WormOptions};

/// An edit of a program that ran
pub(crate) type RecordedEdit = SolidEdit<Recorded>;

type Op = Recording<RecordedOp>;

impl Solid {
    /// Keeps the edit that made it out of the solid before
    pub(crate) fn of_edit(self, base: &Self, edit: impl Into<Recording<RecordedEdit>>) -> Self {
        self.of_edit_with(base, edit, Vec::new())
    }

    /// The same for an edit that looks at other solids
    pub(super) fn of_edit_with(
        self,
        base: &Self,
        edit: impl Into<Recording<RecordedEdit>>,
        tools: Vec<Arc<Recipe>>,
    ) -> Self {
        self.with_recipe(Recipe::Edit {
            base: base.recipe().clone(),
            edit: Box::new(edit.into()),
            tools,
        })
    }
}

pub(crate) fn polyhedron(points: &[V3], faces: &[Vec<usize>]) -> RecordedOp {
    SolidOp::Polyhedron {
        points: points.iter().copied().map(fixed_point).collect(),
        faces: faces.to_vec(),
    }
}

pub(crate) fn hull_of_points(points: &[V3]) -> RecordedOp {
    SolidOp::PointHull {
        points: points.iter().copied().map(fixed_point).collect(),
    }
}

/// The sum of the first solid of a step and the second one
pub(crate) fn sum() -> RecordedOp {
    SolidOp::Minkowski {
        base: tool(0),
        tool: tool(1),
    }
}

/// A set operation of both solids of a step on a grid
pub(crate) fn on_voxels(op: Boolean, cells: Sampling) -> RecordedOp {
    SolidOp::Voxel {
        base: tool(0),
        op,
        tool: tool(1),
        sampling: fixed_sampling(cells),
    }
}

fn relief_map(grid: &ReliefGrid) -> ReliefMap<Recorded> {
    let size = |mm| Positive(Given::Fixed(mm));
    let row = |row: &Vec<f64>| {
        let heights = row.iter().map(|&z| Given::Fixed(z));
        heights.map(terms::Distance).collect()
    };
    let options = &grid.options;
    ReliefMap {
        heights: grid.rows.iter().map(row).collect(),
        width: options.width.map(size),
        depth: options.depth.map(size),
        scale_z: fixed(options.scale_z),
        base: size(options.base),
    }
}

pub(crate) fn relief(grid: &ReliefGrid) -> RecordedOp {
    SolidOp::Relief {
        map: relief_map(grid),
    }
}

/// The share of the last leg that the last round and half of the line after it take
fn last_round([before, corner, end]: [V3; 3], bend: Length) -> f64 {
    let [a, b] = [corner - before, end - corner].map(V3::unit);
    let round = bend.in_mm() * (a - b).len() / (a + b).len();
    (1. + round / (end - corner).len()) / 2.
}

/// A tube of one outline along lines with round bends
///
/// A bent curve that ends where it starts has a round there too, and this pipe has a corner. So a
/// line from the middle of the last straight part closes it
pub(crate) fn rounded_pipe(
    corners: &[DimPoint3],
    bend: &Dim<Length>,
    drawing: &Arc<DrawingRecipe>,
) -> Op {
    let mut places: Vec<_> = corners.iter().map(held_point).collect();
    let mut closing = None;
    if let [first, .., earlier, corner, last] = corners
        && first.value() == last.value()
    {
        let legs = [earlier, corner, last].map(|own| own.value().into());
        let share = last_round(legs, bend.value());
        let part = |from: &Dim<Length>, to: &Dim<Length>| from * (1. - share) + to * share;
        let near = held_point(&DimPoint3::new(
            part(&corner.x, &last.x),
            part(&corner.y, &last.y),
            part(&corner.z, &last.z),
        ));
        let end = places.pop().into_iter();
        places.push(near.clone());
        closing = Some(Curve::Lines {
            points: std::iter::once(near).chain(end).collect(),
        });
    }
    let bent = Curve::Bent {
        corners: places,
        radius: Positive(driven(bend)),
    };
    let op = SolidOp::Sweep {
        outline: outline(drawing),
        path: Wiring {
            pieces: std::iter::once(bent).chain(closing).collect(),
        },
        frame: PathFrame::Steady {},
        twist: PathTwist::None {},
    };
    op.into()
}

/// From a plane to the first solid of a step
pub(crate) fn extrude_to(
    drawing: &Arc<DrawingRecipe>,
    plane: crate::Plane,
    into: &Dim<Length>,
) -> RecordedOp {
    SolidOp::ExtrudeTo {
        area: area(Arc::clone(drawing), plane),
        target: tool(0),
        into: terms::Distance(driven(into)),
    }
}

pub(crate) fn bar(from: &DimPoint3, to: &DimPoint3, radius: &Dim<Length>) -> Op {
    let op = SolidOp::Bar {
        from: held_point(from),
        to: held_point(to),
        radius: Positive(driven(radius)),
    };
    op.into()
}

/// Bars between numbered points, or none if one of the points is not there
pub(crate) fn frame(points: &[DimPoint3], pairs: &[(usize, usize)], radius: &Dim<Length>) -> Op {
    let radius = Positive(driven(radius));
    let bar = |&(from, to): &(usize, usize)| {
        Some(FrameBar {
            from: held_point(points.get(from)?),
            to: held_point(points.get(to)?),
            radius: radius.clone(),
        })
    };
    let bars = pairs.iter().map(bar).collect::<Option<Vec<_>>>();
    Recording::new(
        bars.ok_or("a bar starts or ends at no point")
            .map(|bars| SolidOp::Frame {
                bars,
                ball: None,
                several: false,
                trim: None,
            }),
    )
}

pub(crate) fn roof(drawing: &Arc<DrawingRecipe>, slope: &Dim<Angle>) -> RecordedOp {
    SolidOp::Roof {
        outline: outline(drawing),
        angle: driven_turn(slope),
    }
}

pub(crate) fn rack_drive(
    [teeth, rack]: [&Dim<f64>; 2],
    [module, thickness, backlash]: [&Dim<Length>; 3],
) -> Op {
    let op = SolidOp::RackDrive {
        teeth: driven_count(teeth),
        rack: driven_count(rack),
        module: Positive(driven(module)),
        thickness: Positive(driven(thickness)),
        backlash: Positive(driven(backlash)),
    };
    op.into()
}

pub(crate) fn step_drive(steps: &Dim<f64>, distance: &Dim<Length>, pin: &Dim<Length>) -> Op {
    let op = SolidOp::StepDrive {
        steps: driven_count(steps),
        distance: Positive(driven(distance)),
        pin: Positive(driven(pin)),
    };
    op.into()
}

pub(crate) fn planetary_drive(
    [sun, planet, planets]: [&Dim<f64>; 3],
    [module, thickness, backlash]: [&Dim<Length>; 3],
) -> Op {
    let op = SolidOp::PlanetaryDrive {
        sun: driven_count(sun),
        planet: driven_count(planet),
        planets: driven_count(planets),
        module: Positive(driven(module)),
        thickness: Positive(driven(thickness)),
        backlash: Positive(driven(backlash)),
    };
    op.into()
}

/// The wheel and the worm of a drive, the way that both print. They share all sizes
pub(crate) fn worm_drive(own: &WormOptions) -> [RecordedOp; 2] {
    let spec = WormSpec {
        wheel_teeth: count(own.wheel_teeth),
        starts: count(own.starts),
        module: long(own.module),
        measured: own.measured.into(),
        worm_diameter: long(own.worm_diameter),
        worm_length: long(own.worm_length),
        wheel_thickness: long(own.wheel_thickness),
        pressure_angle: turn(own.pressure_angle),
        hand: own.hand.into(),
        clearance: number(own.root_clearance),
        backlash: far(own.backlash),
        worm_bore: own.worm_bore.map(long),
        wheel_bore: own.wheel_bore.map(long),
        undercut: own.undercut.into(),
        throated: own.throated,
    };
    [WormMember::Wheel, WormMember::Worm].map(|member| SolidOp::Worm {
        spec: Box::new(spec.clone()),
        member,
    })
}

impl From<Undercut> for PlannedUndercut {
    fn from(own: Undercut) -> Self {
        match own {
            Undercut::Refused => Self::Refused,
            Undercut::Allowed => Self::Allowed,
        }
    }
}

fn wall(
    thickness: Length,
    cell: Option<Length>,
) -> (Positive<Recorded>, Option<Positive<Recorded>>) {
    (
        Positive(still(thickness)),
        cell.map(|cell| Positive(still(cell))),
    )
}

pub(crate) fn any_shell(
    open: &FaceOrigin,
    thickness: Length,
    cell: Option<Length>,
) -> RecordedEdit {
    let (thickness, cell) = wall(thickness, cell);
    SolidEdit::AnyShell {
        open: vec![Face(open.clone())],
        thickness,
        cell,
    }
}

pub(crate) fn any_shell_around(
    open: &FaceOrigin,
    thickness: Length,
    cell: Option<Length>,
) -> RecordedEdit {
    let (thickness, cell) = wall(thickness, cell);
    SolidEdit::AnyShellAround {
        open: vec![Face(open.clone())],
        thickness,
        cell,
    }
}

pub(crate) fn any_hollow(thickness: Length, cell: Option<Length>) -> RecordedEdit {
    let (thickness, cell) = wall(thickness, cell);
    SolidEdit::AnyHollow { thickness, cell }
}

pub(crate) fn any_offset(distance: Length, cell: Option<Length>) -> RecordedEdit {
    SolidEdit::AnyOffset {
        distance: terms::Distance(still(distance)),
        cell: cell.map(|cell| Positive(still(cell))),
    }
}

pub(crate) fn voxel_offset(distance: Length, cells: Sampling) -> RecordedEdit {
    SolidEdit::VoxelOffset {
        distance: terms::Distance(still(distance)),
        sampling: fixed_sampling(cells),
    }
}

pub(crate) fn voxel_shell(wall: Length, cells: Sampling) -> RecordedEdit {
    SolidEdit::VoxelShell {
        wall: Positive(still(wall)),
        sampling: fixed_sampling(cells),
    }
}

const GRADED: &str = "lattice and infill require a lattice with constant period and wall";

/// The part of a lattice that is inside of the solid before it
pub(crate) fn lattice(own: Option<ConstantLattice>, cells: Sampling) -> Recording<RecordedEdit> {
    Recording::new(own.ok_or(GRADED).map(|own| SolidEdit::Lattice {
        kind: own.surface.into(),
        period: long(own.period),
        wall: long(own.wall),
        sampling: fixed_sampling(cells),
    }))
}

/// A lattice in a closed wall
pub(crate) fn infill(
    own: Option<ConstantLattice>,
    shell_wall: Length,
    cells: Sampling,
) -> Recording<RecordedEdit> {
    Recording::new(own.ok_or(GRADED).map(|own| SolidEdit::Infill {
        kind: own.surface.into(),
        period: long(own.period),
        lattice_wall: long(own.wall),
        shell_wall: long(shell_wall),
        sampling: fixed_sampling(cells),
    }))
}

pub(crate) fn simplify() -> RecordedEdit {
    SolidEdit::Simplify {}
}

pub(crate) fn fewer_triangles(within: Length, sharp: Angle) -> RecordedEdit {
    SolidEdit::FewerTriangles {
        within: Positive(still(within)),
        sharp: terms::Turn(Given::Fixed(sharp.in_degrees())),
    }
}

pub(crate) fn relief_cut(on: DimPlane, grid: &ReliefGrid) -> RecordedEdit {
    SolidEdit::ReliefCut {
        on: Rest(Arc::new(on).into()),
        map: relief_map(grid),
    }
}

/// The part in front of a plane, or the one behind it
pub(crate) fn split(at: DimPlane, positive: bool) -> RecordedEdit {
    SolidEdit::Split {
        plane: On(Arc::new(at).into()),
        positive,
    }
}

pub(crate) fn fillet_each<'a>(
    rounds: impl IntoIterator<Item = (&'a EdgeOrigin, Length)>,
) -> RecordedEdit {
    let round = |(edges, radius): (&EdgeOrigin, _)| EdgeRounds {
        edges: ChosenEdges(edges.clone()),
        radius: long(radius),
    };
    SolidEdit::FilletEach {
        rounds: rounds.into_iter().map(round).collect(),
    }
}

pub(crate) fn varying_fillet(edges: &EdgeOrigin, stops: &[crate::RadiusAt]) -> RecordedEdit {
    let stop = |own: &crate::RadiusAt| RadiusStop {
        share: fixed(own.part),
        radius: long(own.radius),
    };
    SolidEdit::VaryingFillet {
        edges: ChosenEdges(edges.clone()),
        stops: stops.iter().map(stop).collect(),
    }
}

pub(crate) fn uneven_chamfer(
    edges: &EdgeOrigin,
    reference: &FaceOrigin,
    on: Length,
    across: Length,
) -> RecordedEdit {
    SolidEdit::UnevenChamfer {
        edges: ChosenEdges(edges.clone()),
        reference: Face(reference.clone()),
        on: long(on),
        across: long(across),
    }
}

pub(crate) fn remove_faces(faces: &FaceOrigin) -> RecordedEdit {
    SolidEdit::RemoveFaces {
        faces: vec![Face(faces.clone())],
    }
}

/// Whether an edit leaves none of the faces before it, so that a name for the whole solid is one for
/// the edit
fn renews_all_faces(edit: &Recording<RecordedEdit>) -> bool {
    matches!(
        edit.recipe(),
        Ok(SolidEdit::Lattice { .. }
            | SolidEdit::Infill { .. }
            | SolidEdit::VoxelOffset { .. }
            | SolidEdit::VoxelShell { .. }
            | SolidEdit::VoxelRepair { .. })
    )
}

impl Recording<RecordedOp> {
    /// Whether moves and set operations can follow it, which the model then keeps as operations on
    /// the solids inside of them
    pub(crate) fn is_assembled(&self) -> bool {
        match self.recipe() {
            Ok(SolidOp::Joint { .. } | SolidOp::Worm { .. }) => true,
            Ok(SolidOp::Edited { edit, .. }) => matches!(
                **edit,
                SolidEdit::Pin { .. } | SolidEdit::Lap { .. } | SolidEdit::Move { .. }
            ),
            _ => false,
        }
    }
}

/// Whether a solid needs operations of the kernel, as no classic feature gives it
pub(super) fn applies(mut recipe: &Recipe) -> bool {
    while let Recipe::Named { base, .. } = recipe {
        recipe = base;
    }
    matches!(recipe, Recipe::Op { .. } | Recipe::Edit { .. }) || recipe.is_assembled()
}

impl Plan<'_> {
    fn named_operand(&mut self, own: &Recipe, name: &Key, names: &mut Names) -> Result<Operand> {
        let body = self.body(own, name.clone(), names)?;
        if matches!(body.first.work, FirstWork::Imported(_)) {
            return Err(Error::unsupported(
                "imported stock cannot be a kernel operand",
            ));
        }
        Ok(Operand::Construction(Box::new(body)))
    }

    /// A solid inside of an operation, with the names of its faces
    pub(super) fn solid(
        &mut self,
        own: &Recipe,
        name: &Key,
        names: &mut Names,
    ) -> Result<PlannedSolid> {
        if !applies(own) {
            return self
                .named_operand(own, name, names)
                .map(PlannedSolid::stock);
        }
        match own {
            Recipe::Op { op, tools } => self.op(op, tools, name),
            Recipe::Named { .. } | Recipe::Edit { .. } => {
                let recipe = Box::new(self.recipe(own, name, names)?);
                let recipe = terms::Recipe(recipe);
                Ok(PlannedSolid::Steps { recipe })
            }
            Recipe::Shift { base, .. }
            | Recipe::Turn { base, .. }
            | Recipe::Placed { base, .. } => {
                let Work::Move(by) = self.work(own, &Names::default())? else {
                    unreachable!("a move is a move");
                };
                Ok(self.solid(base, name, names)?.moved(by))
            }
            Recipe::Boolean { base, op, tools } => {
                let base = Inner::from(self.solid(base, name, names)?);
                let tools = tools.iter().map(|tool| {
                    let mut local = Names::default();
                    let solid = self.solid(tool, name, &mut local)?;
                    names.merge(local);
                    Ok(solid.into())
                });
                let tools = tools.collect::<Result<Vec<_>>>()?;
                Ok(PlannedSolid::Boolean {
                    base,
                    op: *op,
                    tools,
                })
            }
            _ => Err(Error::unsupported(
                "this feature cannot be applied to a joint body",
            )),
        }
    }

    pub(super) fn part(
        &mut self,
        root: &Recipe,
        name: Key,
        names: &mut Names,
    ) -> Result<PlannedPart> {
        let own = self.recipe(root, &name, names)?;
        Ok(PlannedPart::from_steps(name, own.name, own.first, own.then))
    }

    /// A solid with a step for each edit, from the first one on that no other step came before
    fn recipe(&mut self, mut root: &Recipe, name: &Key, names: &mut Names) -> Result<SolidRecipe> {
        let mut edits = Vec::new();
        let mut label = None;
        loop {
            match root {
                own if freeform_topo::is_import(own) => break,
                Recipe::Named { base, name, scope } if label.is_none() => {
                    match (scope, &**base) {
                        (NameScope::New(before), Recipe::Edit { base, .. })
                            if Arc::ptr_eq(before, base) => {}
                        (NameScope::Whole, Recipe::Edit { edit, .. }) if renews_all_faces(edit) => {
                        }
                        (NameScope::Whole, own) if !matches!(own, Recipe::Edit { .. }) => {}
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
                Recipe::Edit { base, edit, tools } => {
                    edits.push((label.take(), edit, tools));
                    root = base;
                }
                _ => break,
            }
        }
        let first_name = self.step(label, names)?;
        let first = match freeform_topo::seed(root)? {
            Some(solid) => PlannedSolid::Imported { solid: Seed(solid) },
            None => self.solid(root, name, &mut Names::default())?,
        };
        let mut recipe = SolidRecipe::of(first_name.clone(), first);
        let mut earlier = vec![first_name];
        for (label, edit, tools) in edits.into_iter().rev() {
            let step = self.step(label, names)?;
            let edit = edit.recipe().cloned().map_err(Error::unsupported)?;
            let edit = edit.translate(
                "",
                &mut Lowering {
                    plan: self,
                    tools,
                    name,
                    faces: Faces::OfStock(names),
                    earlier: &earlier,
                },
            )?;
            earlier.push(step.clone());
            recipe.then.push((step, edit));
        }
        Ok(recipe)
    }
}
