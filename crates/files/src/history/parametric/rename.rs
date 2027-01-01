//! New names for things in a model, which keep their ids and which everything that names them follows
//!
//! Each `match` here lists every case, so a new kind of step or check does not compile before
//! somebody looked at the names in it

use std::collections::BTreeSet;

use feruscad_kernel::{FaceName, FacePart};

use super::solid_op::{JointChange, LapWall};
use super::surface_detail::{InlayPlace, SkinSource, SurfaceDetail};
use super::{
    AssemblyCheck, Insertion, PlannedSolid, PlannedSolidEdit, SolidMeasure, SolidRecipe, SolidTerm,
};
use super::{
    AssemblyPlan, Check, EdgeName, Ids, Key, ModelError, ModelParts, MotionCheck, MotionStock,
    MotionTest, OccurrenceTarget, Operand, ParametricModel, PatternOp, PlannedAdvancedOp,
    PlannedBody, PlannedMate, PlannedPart, PlannedShapeOp, PlannedTransform, Support, Work,
};

/// The face with this selection of the feature with this name
pub(super) fn face_of(feature: &str, part: FacePart) -> FaceName {
    let own = FaceName::feature(feature);
    match part {
        FacePart::All => own,
        FacePart::Start => own.start(),
        FacePart::End => own.end(),
        FacePart::Side { n, of } => own.side(n, of),
    }
}

/// One name that becomes another one
#[derive(Clone, Copy)]
struct Renaming<'a> {
    from: &'a Key,
    to: &'a Key,
}

impl Renaming<'_> {
    fn key(self, own: &mut Key) {
        if own == self.from {
            *own = self.to.clone();
        }
    }

    fn renamed(self, mut own: Key) -> Key {
        self.key(&mut own);
        own
    }

    fn face_suffix<'a>(face: &'a FaceName, step: &Key) -> Option<&'a str> {
        let suffix = face.feature_name().strip_prefix(step.as_str())?;
        let index = suffix.strip_prefix('[').and_then(|s| s.strip_suffix(']'));
        (suffix.is_empty() || index.is_some_and(|s| s.parse::<u32>().is_ok())).then_some(suffix)
    }

    fn face(self, own: &mut FaceName) {
        if let Some(suffix) = Self::face_suffix(own, self.from) {
            *own = face_of(&format!("{}{suffix}", self.to), own.selection());
        }
    }

    /// A step of a body or of a tool in it, with the faces that later steps name
    fn step_of(self, body: &mut PlannedBody) {
        self.key(&mut body.first.name);
        for step in &mut body.then {
            self.key(&mut step.name);
            for face in work_faces(&mut step.work) {
                self.face(face);
            }
            if let Some(Operand::Construction(tool)) = tool_of(&mut step.work) {
                self.step_of(tool);
            }
        }
    }

    fn step_of_recipe(self, recipe: &mut SolidRecipe) {
        self.key(&mut recipe.name);
        for (name, op) in &mut recipe.then {
            self.key(name);
            match edit_names(op) {
                EditNames::Feature(name) => self.key(name),
                EditNames::Faces(faces) => faces.into_iter().for_each(|f| self.face(f)),
                EditNames::Solid(_) | EditNames::None => {}
            }
        }
    }

    /// An occurrence, or a part in a model without any
    fn placed(self, check: &mut Check) {
        match check {
            Check::Motion(motion) => self.moving(motion),
            Check::Clearance { between, .. } => between.iter_mut().for_each(|own| self.key(own)),
            Check::RestsOn { upper, lower, .. } => {
                self.key(upper);
                self.key(lower);
            }
            Check::AssemblyOrder { base, steps } => {
                base.iter_mut().for_each(|own| self.key(own));
                steps.iter_mut().for_each(|own| self.key(&mut own.part));
            }
            Check::Formula { .. }
            | Check::Measured { .. }
            | Check::Diameter { .. }
            | Check::Distance { .. }
            | Check::IndependentParts
            | Check::Outside => {}
        }
    }

    fn solid(self, term: &mut SolidTerm) {
        match term {
            SolidTerm::Part(name) => self.key(name),
            SolidTerm::Common(pair) => pair.iter_mut().for_each(|t| self.solid(t)),
            SolidTerm::Moved(t, _) => self.solid(t),
            SolidTerm::Tool(_) => {}
        }
    }

    fn measure(self, measure: &mut SolidMeasure) {
        match measure {
            SolidMeasure::Volume(t) | SolidMeasure::Low(t, _) | SolidMeasure::High(t, _) => {
                self.solid(t)
            }
            SolidMeasure::Sum(pair) | SolidMeasure::Difference(pair) => {
                pair.iter_mut().for_each(|v| self.measure(v))
            }
            SolidMeasure::Size(_) => {}
        }
    }

    fn assembly_check(self, check: &mut AssemblyCheck) {
        let keys = |names: &mut [Key]| names.iter_mut().for_each(|k| self.key(k));
        match check {
            AssemblyCheck::Procedure(p) => {
                keys(&mut p.base);
                for step in &mut p.steps {
                    self.key(&mut step.part);
                    match &mut step.insertion {
                        Insertion::Slide { pressed, .. } => keys(pressed),
                        Insertion::Driven(driver) => keys(&mut driver.install.stack),
                    }
                }
                if let Some(removal) = &mut p.removal {
                    keys(removal);
                }
            }
            AssemblyCheck::Held { between, .. } | AssemblyCheck::MeshClearance { between, .. } => {
                keys(between)
            }
            AssemblyCheck::Play {
                moving,
                obstacles,
                pressed,
                ..
            } => {
                keys(moving);
                keys(obstacles);
                for pair in pressed {
                    keys(pair);
                }
            }
            AssemblyCheck::Joined { motion, pressed } => {
                self.moving(motion);
                for pair in pressed {
                    keys(pair);
                }
            }
            AssemblyCheck::Fastener(install) => {
                keys(&mut install.stack);
                keys(&mut install.around);
            }
            AssemblyCheck::ClearanceAll {
                members, touching, ..
            } => {
                if members.contains(self.from) {
                    keys(members);
                    for pair in touching {
                        keys(pair);
                    }
                }
            }
            AssemblyCheck::MassAtMost { part, .. } => self.key(part),
            AssemblyCheck::Solids(comparisons) => {
                for comparison in comparisons {
                    self.measure(&mut comparison.left);
                    self.measure(&mut comparison.right);
                }
            }
            AssemblyCheck::Mesh { .. } | AssemblyCheck::Nozzle { .. } => {}
        }
    }

    fn moving(self, motion: &mut MotionCheck) {
        match motion {
            MotionCheck::Assembly(check) => self.assembly_check(check),
            MotionCheck::Sweep {
                tracks,
                touching,
                test,
                ..
            } => {
                // the name can be that of a shaft, which hides an occurrence with the same name
                let is_placed = |(stock, _): &(MotionStock, _)| matches!(stock, MotionStock::Placed(own) if own == self.from);
                if !tracks.iter().any(is_placed) {
                    return;
                }
                for (stock, _) in tracks {
                    if let MotionStock::Placed(own) = stock {
                        self.key(own);
                    }
                }
                for (pair, _) in touching {
                    pair.iter_mut().for_each(|own| self.key(own));
                }
                match test {
                    MotionTest::KeepsClear(_) => {}
                    MotionTest::StaysDown { held, .. } => {
                        held.iter_mut().for_each(|own| self.key(own));
                    }
                }
            }
            MotionCheck::StopsAt {
                moving, obstacles, ..
            } => {
                let all = moving.iter_mut().chain(obstacles);
                all.for_each(|own| self.key(own));
            }
            MotionCheck::GearGap { .. } => {}
        }
    }

    fn measured_part(self, check: &mut Check) {
        match check {
            Check::Measured { part, .. }
            | Check::Diameter { part, .. }
            | Check::Distance { part, .. } => self.key(part),
            Check::Motion(_)
            | Check::Formula { .. }
            | Check::Clearance { .. }
            | Check::RestsOn { .. }
            | Check::AssemblyOrder { .. }
            | Check::IndependentParts
            | Check::Outside => {}
        }
    }

    fn measured_faces(self, on: &Key, check: &mut Check) {
        match check {
            Check::Diameter { part, face, .. } if part == on => self.face(face),
            Check::Distance { part, between, .. } if part == on => {
                between.iter_mut().for_each(|own| self.face(own));
            }
            Check::Diameter { .. }
            | Check::Distance { .. }
            | Check::Measured { .. }
            | Check::Motion(_)
            | Check::Formula { .. }
            | Check::Clearance { .. }
            | Check::RestsOn { .. }
            | Check::AssemblyOrder { .. }
            | Check::IndependentParts
            | Check::Outside => {}
        }
    }

    /// A body of a part, with what the part says about it
    fn body_of(self, part: &mut PlannedPart) {
        part.bodies_mut().for_each(|own| self.key(&mut own.name));
        part.recipes_mut().for_each(|(name, _)| self.key(name));
        let filaments = &mut part.manufacturing.filaments;
        if let Some(own) = filaments.remove(self.from) {
            filaments.insert(self.to.clone(), own);
        }
    }

    /// A step that only an operand of a recipe knows, in the one with this index or in the only one
    /// that has it. False if none has it, and refused if only operands with another index have it
    fn operand_step(
        self,
        body: &Key,
        recipe: &mut SolidRecipe,
        index: Option<usize>,
    ) -> Result<bool, ModelError> {
        let mut inputs = operands(recipe);
        let all = inputs.all.iter().enumerate();
        let known: Vec<_> = all
            .filter(|(_, stock)| stock.has_step(self.from))
            .map(|(i, _)| i)
            .collect();
        let selected = match (index, known.as_slice()) {
            (_, []) => return Ok(false),
            (Some(index), all) if all.contains(&index) => index,
            (Some(index), [known, ..]) => {
                return Err(ModelError::OtherOperand {
                    body: body.clone(),
                    step: self.from.clone(),
                    index,
                    known: *known,
                });
            }
            (None, [only]) => *only,
            (None, _) => return Err(taken(self.from)),
        };
        if self.changes_nothing() {
            return Ok(true);
        }
        if let Operand::Construction(tool) = &*inputs.all[selected].operand
            && tool.face_owners().contains(self.to.as_str())
        {
            return Err(taken(self.to));
        }
        let source = inputs.all[selected].source;
        for (range, wall) in &mut inputs.sources[source].walls {
            if !range.contains(&selected) {
                continue;
            }
            let follows = Renaming::face_suffix(wall, self.from).is_some();
            if !follows && Renaming::face_suffix(wall, self.to).is_none() {
                continue;
            }
            // A wall sees the whole stock, including both sides of nested
            // Booleans. It must neither gain a sibling's faces nor lose them.
            for i in range
                .clone()
                .filter(|&i| i != selected && inputs.all[i].source == source)
            {
                if let Operand::Construction(sibling) = &*inputs.all[i].operand {
                    let names = sibling.face_owners();
                    if follows && names.contains(self.from.as_str()) {
                        return Err(taken(self.from));
                    }
                    if names.contains(self.to.as_str()) {
                        return Err(taken(self.to));
                    }
                }
            }
            self.face(wall);
        }
        let stock = &mut inputs.all[selected];
        if let Operand::Construction(tool) = stock.operand {
            self.step_of(tool);
        }
        Ok(true)
    }

    /// A step of a body in one definition of a part. A definition without the step stays as it is,
    /// unless something else in it has one of the two names
    fn step_in(self, part: &mut PlannedPart, body: &Key) -> Result<(), ModelError> {
        let mut steps = part.steps().into_iter();
        let is_step = steps.any(|own| own.body == body && own.name == self.from);
        for (_, recipe) in part.recipes_mut().filter(|(name, _)| *name == body) {
            let inputs = operands(recipe).all;
            let has = |name| inputs.iter().any(|own| own.has_step(name));
            if has(self.to) {
                return Err(taken(self.to));
            }
            if !is_step && has(self.from) {
                return Err(taken(self.from));
            }
        }
        for own in part.bodies_mut().filter(|own| own.name == *body) {
            self.step_of(own);
        }
        for (_, recipe) in part.recipes_mut().filter(|(name, _)| *name == body) {
            self.step_of_recipe(recipe);
        }
        Ok(())
    }

    /// What the model around a part names of its faces
    fn faces_of(self, part: &Key, own: &mut ModelParts, plan: &mut AssemblyPlan) {
        let placed = own.occurrences.iter().filter(|own| own.part == *part);
        self.mate_faces(&placed.map(|own| &own.name).collect(), &mut own.mates);
        for requirement in &mut own.requirements {
            self.measured_faces(part, &mut requirement.check);
        }
        for def in &mut plan.subassemblies {
            let children = def.occurrences.iter();
            let placed = children.filter(|own| own.target.part() == Some(part));
            self.mate_faces(&placed.map(|own| &own.name).collect(), &mut def.mates);
        }
    }

    fn mate_faces(self, of: &BTreeSet<&Key>, mates: &mut [PlannedMate]) {
        for mate in mates {
            for side in [&mut mate.stays, &mut mate.moves] {
                if of.contains(&side.of) {
                    self.face(&mut side.face);
                }
            }
        }
    }

    /// A face of a part is one of its only body, which can be another body in another definition.
    /// The names of a step there do not change, so a face that follows this step would be lost
    fn check_single_bodies(self, part: &PlannedPart, body: &Key) -> Result<(), ModelError> {
        let single = part.definitions().filter(|own| !own.is_multi_body());
        for own in single.filter(|own| !own.body_names().eq([body])) {
            let steps = own.steps();
            for name in [self.from, self.to] {
                if steps.iter().any(|own| own.name == name) {
                    return Err(taken(name));
                }
            }
        }
        Ok(())
    }

    fn changes_nothing(self) -> bool {
        self.from == self.to
    }

    fn change(self) -> String {
        format!("{} renamed to {}", self.from, self.to)
    }
}

fn support_face(on: &mut Support) -> Option<&mut FaceName> {
    match on {
        Support::Plane(_) => None,
        Support::Face(face) | Support::FaceOffset { face, .. } => Some(face),
    }
}

fn edge_faces(edges: &mut [EdgeName]) -> Vec<&mut FaceName> {
    edges.iter_mut().flat_map(|own| &mut own.0).collect()
}

fn work_faces(work: &mut Work) -> Vec<&mut FaceName> {
    match work {
        Work::Pad { on, .. } | Work::Pocket { on, .. } => support_face(on).into_iter().collect(),
        Work::Round { edges, .. } | Work::Chamfer { edges, .. } => edge_faces(edges),
        Work::Move(PlannedTransform::ShapeOp(op)) => shape_op_faces(op),
        Work::Move(
            PlannedTransform::Translate(_)
            | PlannedTransform::RotateAxis { .. }
            | PlannedTransform::Compose(_),
        )
        | Work::Pattern(_)
        | Work::Boolean { .. } => Vec::new(),
    }
}

fn shape_op_faces(op: &mut PlannedShapeOp) -> Vec<&mut FaceName> {
    match op {
        PlannedShapeOp::Shell { open_faces, .. } => open_faces.iter_mut().collect(),
        PlannedShapeOp::Advanced(op) => match op.as_mut() {
            PlannedAdvancedOp::ShellAround {
                open_faces: faces, ..
            }
            | PlannedAdvancedOp::Thicken { faces, .. }
            | PlannedAdvancedOp::Draft { faces, .. }
            | PlannedAdvancedOp::MoveFaces { faces, .. }
            | PlannedAdvancedOp::PushFaces { faces, .. } => faces.iter_mut().collect(),
            PlannedAdvancedOp::Blend { .. }
            | PlannedAdvancedOp::Stretch { .. }
            | PlannedAdvancedOp::RoundFiltered { .. }
            | PlannedAdvancedOp::ChamferFiltered { .. } => Vec::new(),
        },
        PlannedShapeOp::Mirror(_)
        | PlannedShapeOp::Resize { .. }
        | PlannedShapeOp::Hollow { .. }
        | PlannedShapeOp::Offset { .. } => Vec::new(),
    }
}

enum EditNames<'a> {
    Faces(Vec<&'a mut FaceName>),
    Feature(&'a mut Key),
    Solid(&'a mut PlannedSolid),
    None,
}

fn edit_names(edit: &mut PlannedSolidEdit) -> EditNames<'_> {
    use PlannedSolidEdit as E;
    match edit {
        E::AnyShell { open: faces, .. }
        | E::AnyShellAround { open: faces, .. }
        | E::RemoveFaces { faces } => {
            EditNames::Faces(faces.iter_mut().map(|face| &mut face.0).collect())
        }
        E::UnevenChamfer { reference, .. } => EditNames::Faces(vec![&mut reference.0]),
        E::ReliefCut { on, .. } => EditNames::Faces(support_face(&mut on.0).into_iter().collect()),
        E::Lap { wall, .. } => match wall {
            LapWall::Named { face } => EditNames::Faces(vec![&mut face.0]),
            LapWall::Facing { .. } => EditNames::None,
        },
        E::Detail { detail } => {
            let on = match detail {
                SurfaceDetail::Drawn { on, .. }
                | SurfaceDetail::Pierced { on, .. }
                | SurfaceDetail::Grip { on, .. }
                | SurfaceDetail::Texture { on, .. }
                | SurfaceDetail::Inlay {
                    place: InlayPlace::On { on },
                    ..
                } => on,
                SurfaceDetail::Along { .. }
                | SurfaceDetail::Inlay {
                    place: InlayPlace::Along { .. },
                    ..
                } => return EditNames::None,
            };
            match &mut on.of {
                SkinSource::Feature { name } => EditNames::Feature(&mut name.0),
                SkinSource::Solid { solid } => EditNames::Solid(&mut solid.0),
                SkinSource::Current {} => EditNames::None,
            }
        }
        E::AnyHollow { .. }
        | E::AnyOffset { .. }
        | E::VoxelOffset { .. }
        | E::VoxelShell { .. }
        | E::Simplify {}
        | E::FewerTriangles { .. }
        | E::Split { .. }
        | E::FilletEach { .. }
        | E::VaryingFillet { .. }
        | E::Move { .. }
        | E::Drill { .. }
        | E::Punch { .. }
        | E::Finish { .. }
        | E::OpenShell { .. }
        | E::Pin { .. }
        | E::Feature { .. }
        | E::VoxelRepair { .. }
        | E::Lattice { .. }
        | E::Infill { .. } => EditNames::None,
    }
}

/// The tool of a step, whose own steps have ids in the same body
fn tool_of(work: &mut Work) -> Option<&mut Operand> {
    match work {
        Work::Boolean { tool, .. } => Some(tool),
        Work::Pattern(pattern) => match &mut pattern.op {
            PatternOp::Cut(tool) | PatternOp::Join(tool) => Some(tool),
            PatternOp::Body => None,
        },
        Work::Move(PlannedTransform::ShapeOp(op)) => match op.as_mut() {
            PlannedShapeOp::Advanced(op) => match op.as_mut() {
                PlannedAdvancedOp::Blend { other, .. } => Some(other),
                PlannedAdvancedOp::ShellAround { .. }
                | PlannedAdvancedOp::Thicken { .. }
                | PlannedAdvancedOp::Draft { .. }
                | PlannedAdvancedOp::Stretch { .. }
                | PlannedAdvancedOp::MoveFaces { .. }
                | PlannedAdvancedOp::PushFaces { .. }
                | PlannedAdvancedOp::RoundFiltered { .. }
                | PlannedAdvancedOp::ChamferFiltered { .. } => None,
            },
            PlannedShapeOp::Mirror(_)
            | PlannedShapeOp::Resize { .. }
            | PlannedShapeOp::Shell { .. }
            | PlannedShapeOp::Hollow { .. }
            | PlannedShapeOp::Offset { .. } => None,
        },
        Work::Move(_)
        | Work::Pad { .. }
        | Work::Pocket { .. }
        | Work::Round { .. }
        | Work::Chamfer { .. } => None,
    }
}

#[derive(Default)]
struct StockFaces<'a> {
    walls: Vec<(std::ops::Range<usize>, &'a mut FaceName)>,
}

struct StockOperand<'a> {
    source: usize,
    operand: &'a mut Operand,
}

impl StockOperand<'_> {
    fn has_step(&self, name: &Key) -> bool {
        match &*self.operand {
            Operand::Construction(tool) => tool.members().iter().any(|step| step.name == name),
            _ => false,
        }
    }
}

/// A separate skin supplies a drawing surface, never faces of the stock being edited.
struct Operands<'a> {
    all: Vec<StockOperand<'a>>,
    sources: Vec<StockFaces<'a>>,
    source: usize,
}

impl<'a> Operands<'a> {
    fn edit(&mut self, start: usize, edit: &'a mut PlannedSolidEdit) {
        match edit_names(edit) {
            EditNames::Faces(faces) => {
                let end = self.all.len();
                self.sources[self.source]
                    .walls
                    .extend(faces.into_iter().map(|face| (start..end, face)));
            }
            EditNames::Solid(solid) => {
                let parent = self.source;
                self.source = self.sources.len();
                self.sources.push(StockFaces::default());
                self.solid(solid);
                self.source = parent;
            }
            EditNames::Feature(_) | EditNames::None => {}
        }
    }

    fn recipe(&mut self, recipe: &'a mut SolidRecipe) {
        let start = self.all.len();
        self.solid(&mut recipe.first);
        for (_, edit) in &mut recipe.then {
            self.edit(start, edit);
        }
    }

    fn solid(&mut self, solid: &'a mut PlannedSolid) {
        use PlannedSolid as S;
        match solid {
            S::Stock { solid } => self.all.push(StockOperand {
                source: self.source,
                operand: &mut solid.0,
            }),
            S::Steps { recipe } => self.recipe(&mut recipe.0),
            S::Edited { base, edit } => {
                let start = self.all.len();
                self.solid(&mut base.0);
                self.edit(start, edit);
            }
            S::Boolean { base, tools, .. } => {
                self.solid(&mut base.0);
                for tool in tools {
                    self.solid(&mut tool.0);
                }
            }
            S::Blend { base, tool, .. }
            | S::Voxel { base, tool, .. }
            | S::Minkowski { base, tool }
            | S::Pattern {
                base, seed: tool, ..
            } => {
                self.solid(&mut base.0);
                self.solid(&mut tool.0);
            }
            S::ExtrudeTo { target, .. } => self.solid(&mut target.0),
            S::Frame { trim, .. } => {
                if let Some(trim) = trim {
                    self.solid(&mut trim.0);
                }
            }
            S::Joint { changes, .. } => {
                for change in changes {
                    match change {
                        JointChange::Join { tool } | JointChange::Cut { tool } => {
                            self.solid(&mut tool.0)
                        }
                        JointChange::Latch { .. } => {}
                    }
                }
            }
            S::Imported { .. }
            | S::Extrude { .. }
            | S::Revolve { .. }
            | S::Sweep { .. }
            | S::SweepBetween { .. }
            | S::Surface { .. }
            | S::Ridge { .. }
            | S::Bar { .. }
            | S::Roof { .. }
            | S::Relief { .. }
            | S::Polyhedron { .. }
            | S::PointHull { .. }
            | S::Implicit { .. }
            | S::RepairedTriangles { .. }
            | S::Worm { .. }
            | S::RackDrive { .. }
            | S::StepDrive { .. }
            | S::PlanetaryDrive { .. } => {}
        }
    }
}

fn operands(recipe: &mut SolidRecipe) -> Operands<'_> {
    let mut inputs = Operands {
        all: Vec::new(),
        sources: vec![StockFaces::default()],
        source: 0,
    };
    inputs.recipe(recipe);
    inputs
}

impl Ids {
    /// The ids of bodies, steps and sketches after their paths changed
    fn rebound(
        self,
        body: impl Fn(Key, Key) -> (Key, Key),
        step: impl Fn(&Key, &Key, Key) -> Key,
    ) -> Self {
        let path = |(part, own, name): (Key, Key, Key)| {
            let name = step(&part, &own, name);
            let (part, own) = body(part, own);
            (part, own, name)
        };
        Self {
            bodies: self.bodies.rebound(|(part, own)| body(part, own)),
            features: self.features.rebound(path),
            sketches: self.sketches.rebound(path),
            ..self
        }
    }
}

fn taken(name: &Key) -> ModelError {
    ModelError::Twice { name: name.clone() }
}

/// The body of a part whose name is the one of the part, which it follows
fn is_named_like_its_body(part: &PlannedPart) -> bool {
    part.body_names().eq([&part.name])
}

/// Whether any definition of a part has a body with this name
fn has_body(part: &PlannedPart, name: &Key) -> bool {
    let mut all = part.definitions().flat_map(PlannedPart::body_names);
    all.any(|own| own == name)
}

/// Whether this is the only body of a part in any of its definitions
fn is_single_body(part: &PlannedPart, body: &Key) -> bool {
    part.definitions().any(|own| own.body_names().eq([body]))
}

/// An imported solid has face names of its own, which a new name for a step must not meet in any
/// definition of a part
fn check_switched_steps(part: &PlannedPart) -> Result<(), ModelError> {
    let is_switched = part.other_arms().next().is_some();
    if is_switched && part.has_imported_solid() {
        return Err(ModelError::SwitchedImport(part.name.clone()));
    }
    Ok(())
}

impl ParametricModel {
    /// The model with another name for a part, which occurrences, mates and requirements follow
    ///
    /// The part, its bodies, steps and sketches keep their ids. The only body of a part gets the new
    /// name too if it had the one of the part. All definitions of a part that a choice switches get
    /// the new name, and the body that follows it in one of them follows it in all
    pub fn with_part_renamed(&self, from: &Key, to: &Key) -> Result<Self, ModelError> {
        let by = Renaming { from, to };
        let known = self.own.part(from, &self.name)?;
        let follows = known.definitions().any(is_named_like_its_body);
        if by.changes_nothing() {
            return Ok(self.clone());
        }
        let is_part = self.own.parts.iter().any(|own| own.name == *to);
        if is_part || follows && has_body(known, to) {
            return Err(taken(to));
        }
        let mut own = self.own.clone();
        for part in own.parts.iter_mut().filter(|own| own.name == *from) {
            part.each_definition_mut(|part| {
                if follows {
                    by.body_of(part);
                }
                by.key(&mut part.name);
                Ok(())
            })?;
        }
        for occurrence in &mut own.occurrences {
            by.key(&mut occurrence.part);
        }
        let is_placed_by_name = own.occurrences.is_empty();
        for requirement in &mut own.requirements {
            by.measured_part(&mut requirement.check);
            if is_placed_by_name {
                by.placed(&mut requirement.check);
            }
        }
        let mut ids = self.ids.clone().rebound(
            |part, body| match part == *from {
                true if follows => (to.clone(), by.renamed(body)),
                true => (to.clone(), body),
                false => (part, body),
            },
            |_, _, step| step,
        );
        ids.parts = ids.parts.renamed(from, to.clone());
        self.renamed_in_assembly(ids, own, by, |plan| {
            for child in plan.occurrences.iter_mut().chain(
                plan.subassemblies
                    .iter_mut()
                    .flat_map(|d| &mut d.occurrences),
            ) {
                match &mut child.target {
                    OccurrenceTarget::Part(part) | OccurrenceTarget::MovingPart(part) => {
                        by.key(part)
                    }
                    OccurrenceTarget::Subassembly(_) => {}
                }
            }
            if is_placed_by_name && plan.occurrences.is_empty() {
                for rule in &mut plan.couplings {
                    rule.rename_root(from, to);
                }
            }
        })
    }

    /// The model with another name for a body of a part, in all definitions of the part that have it.
    /// The body, its steps and sketches keep their ids
    pub fn with_body_renamed(&self, part: &Key, from: &Key, to: &Key) -> Result<Self, ModelError> {
        let by = Renaming { from, to };
        let known = self.own.part(part, from)?;
        self.check_body_of(known, from, part)?;
        if by.changes_nothing() {
            return Ok(self.clone());
        }
        if has_body(known, to) {
            return Err(taken(to));
        }
        let mut own = self.own.clone();
        for known in own.parts.iter_mut().filter(|own| own.name == *part) {
            known.each_definition_mut(|own| {
                by.body_of(own);
                Ok(())
            })?;
        }
        let ids = self.ids.clone().rebound(
            |owner, body| {
                let body = if owner == *part {
                    by.renamed(body)
                } else {
                    body
                };
                (owner, body)
            },
            |_, _, step| step,
        );
        self.renamed(ids, own, by)
    }

    /// Rename a step in just one operand of a kernel recipe. The index is zero-based in
    /// depth-first order, visiting the base before the tool and part bodies in authored order.
    ///
    /// In a part that a choice switches, the step gets the new name in the operand with this index of
    /// every definition that has it there. It is refused if a definition has the step only in other
    /// operands of the recipe. One without the step or the recipe stays as it is. It is also refused
    /// if any definition has an imported solid.
    pub fn with_operand_step_renamed(
        &self,
        part: &Key,
        body: &Key,
        index: usize,
        from: &Key,
        to: &Key,
    ) -> Result<Self, ModelError> {
        self.rename_operand(part, body, Some(index), Renaming { from, to })
    }

    fn rename_operand(
        &self,
        part: &Key,
        body: &Key,
        index: Option<usize>,
        by: Renaming<'_>,
    ) -> Result<Self, ModelError> {
        let missing = || ModelError::Missing {
            by: part.to_string(),
            name: format!("step {}", by.from),
        };
        let mut own = self.own.clone();
        let mut parts = own.parts.iter_mut();
        let known = parts.find(|p| p.name == *part).ok_or_else(missing)?;
        check_switched_steps(known)?;
        let mut is_found = false;
        known.each_definition_mut(|own| {
            for (_, recipe) in own.recipes_mut().filter(|(name, _)| *name == body) {
                is_found |= by.operand_step(body, recipe, index)?;
            }
            Ok(())
        })?;
        if !is_found {
            return Err(missing());
        }
        if by.changes_nothing() {
            return Ok(self.clone());
        }
        if self.feature_id(part, body, by.to).is_some() {
            return Err(taken(by.to));
        }
        self.renamed(self.ids.clone(), own, by)
    }

    /// The model with another name for a step of a body, which every face of the step follows: in
    /// supports, edges and shells of later steps, in mates and in requirements
    ///
    /// For a name shared by several operands, use [Self::with_operand_step_renamed].
    /// The step and its sketch keep their ids. It can also be a step of a tool inside the body. One
    /// inside an operand of a [kernel recipe](SolidRecipe) has no id of its own, and only the operand
    /// and the walls of its joints know its name
    ///
    /// The step gets the new name in all definitions of the part that have it. It is refused if one of
    /// the names means something else in any of them, or if any of them has an imported solid
    pub fn with_feature_renamed(
        &self,
        part: &Key,
        body: &Key,
        from: &Key,
        to: &Key,
    ) -> Result<Self, ModelError> {
        let by = Renaming { from, to };
        let known = self.own.part(part, from)?;
        self.check_body_of(known, body, from)?;
        check_switched_steps(known)?;
        if self.feature_id(part, body, from).is_none() {
            return self.rename_operand(part, body, None, by);
        }
        if by.changes_nothing() {
            return Ok(self.clone());
        }
        if self.feature_id(part, body, to).is_some() {
            return Err(taken(to));
        }
        let mut own = self.own.clone();
        for known in own.parts.iter_mut().filter(|own| own.name == *part) {
            known.each_definition_mut(|own| by.step_in(own, body))?;
        }
        let mut plan = self.assembly.clone();
        if is_single_body(known, body) {
            by.faces_of(part, &mut own, &mut plan);
            let is_named = own.mates != self.own.mates
                || own.requirements != self.own.requirements
                || plan != self.assembly;
            if is_named {
                by.check_single_bodies(known, body)?;
            }
        }
        let ids = self.ids.clone().rebound(
            |part, body| (part, body),
            |owner, own, step| {
                if owner == part && own == body {
                    by.renamed(step)
                } else {
                    step
                }
            },
        );
        self.renamed_in_assembly(ids, own, by, |own| *own = plan)
    }

    /// The same as [`with_feature_renamed`](Self::with_feature_renamed) for a part with a single body
    pub fn with_step_renamed(&self, part: &Key, from: &Key, to: &Key) -> Result<Self, ModelError> {
        let known = self.own.part(part, from)?;
        let mut bodies = known.body_names();
        let (Some(body), None) = (bodies.next(), bodies.next()) else {
            return Err(ModelError::MultiBodyReference {
                by: from.clone(),
                part: part.clone(),
            });
        };
        self.with_feature_renamed(part, body, from, to)
    }

    /// Rename a flat or nested root occurrence and its references. Flat occurrences keep their IDs.
    pub fn with_occurrence_renamed(&self, from: &Key, to: &Key) -> Result<Self, ModelError> {
        let by = Renaming { from, to };
        if self.nested_occurrences().iter().any(|o| &o.name == from) {
            if by.changes_nothing() {
                return Ok(self.clone());
            }
            let mut plan = self.assembly.clone();
            for child in &mut plan.occurrences {
                by.key(&mut child.name);
            }
            for rule in &mut plan.couplings {
                rule.rename_root(from, to);
            }
            return self.with_assembly(plan);
        }
        self.own.occurrence(from, &self.name)?;
        if by.changes_nothing() {
            return Ok(self.clone());
        }
        if self.own.occurrences.iter().any(|own| own.name == *to) {
            return Err(taken(to));
        }
        let mut own = self.own.clone();
        for occurrence in &mut own.occurrences {
            by.key(&mut occurrence.name);
        }
        for mate in &mut own.mates {
            by.key(&mut mate.stays.of);
            by.key(&mut mate.moves.of);
        }
        for requirement in &mut own.requirements {
            by.placed(&mut requirement.check);
        }
        let ids = self.ids.clone();
        let ids = Ids {
            occurrences: ids.occurrences.renamed(from, to.clone()),
            ..ids
        };
        self.renamed_in_assembly(ids, own, by, |plan| {
            for rule in &mut plan.couplings {
                rule.rename_root(from, to);
            }
        })
    }

    fn check_body_of(&self, part: &PlannedPart, body: &Key, by: &Key) -> Result<(), ModelError> {
        if has_body(part, body) {
            return Ok(());
        }
        Err(ModelError::Missing {
            by: by.to_string(),
            name: format!("body {body} of {}", part.name),
        })
    }

    fn renamed(&self, ids: Ids, own: ModelParts, by: Renaming<'_>) -> Result<Self, ModelError> {
        self.renamed_in_assembly(ids, own, by, |_| {})
    }

    fn renamed_in_assembly(
        &self,
        ids: Ids,
        own: ModelParts,
        by: Renaming<'_>,
        update: impl FnOnce(&mut AssemblyPlan),
    ) -> Result<Self, ModelError> {
        let mut known = Self {
            ids,
            ..self.clone()
        };
        update(&mut known.assembly);
        known.changed(own, &by.change())
    }
}
