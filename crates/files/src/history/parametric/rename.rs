//! New names for things in a model, which keep their ids and which everything that names them follows
//!
//! Each `match` here lists every case, so a new kind of step or check does not compile before
//! somebody looked at the names in it

use std::collections::BTreeSet;

use feruscad_kernel::{FaceName, FacePart};

use super::shapes::surfaces::SurfaceSolid;
use super::shapes::wave2e::joinery::{Change, Joinery, Wall};
use super::shapes::wave2e::{Wave2EBody, Wave2EOp, Wave2EShape};
use super::{
    AssemblyPlan, Check, EdgeName, Ids, Key, ModelError, MotionCheck, MotionStock, MotionTest,
    OccurrenceTarget, Operand, ParametricModel, PatternOp, PlannedAdvancedOp, PlannedBody,
    PlannedPart, PlannedShapeOp, PlannedTransform, Support, Work,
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

    fn step_of_recipe(self, recipe: &mut Wave2EBody) {
        self.key(&mut recipe.name);
        for (name, op) in &mut recipe.then {
            self.key(name);
            for face in op_faces(op) {
                self.face(face);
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
            | Check::Outside => {}
        }
    }

    fn moving(self, motion: &mut MotionCheck) {
        match motion {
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

fn op_faces(op: &mut Wave2EOp) -> Vec<&mut FaceName> {
    match op {
        Wave2EOp::AnyShell { open: faces, .. }
        | Wave2EOp::AnyShellAround { open: faces, .. }
        | Wave2EOp::RemoveFaces { faces } => faces.iter_mut().collect(),
        Wave2EOp::UnevenChamfer { reference, .. } => vec![reference],
        Wave2EOp::ReliefCut { on, .. } => support_face(on).into_iter().collect(),
        Wave2EOp::AnyHollow { .. }
        | Wave2EOp::AnyOffset { .. }
        | Wave2EOp::VoxelOffset { .. }
        | Wave2EOp::VoxelShell { .. }
        | Wave2EOp::Simplify {}
        | Wave2EOp::FewerTriangles { .. }
        | Wave2EOp::Split { .. }
        | Wave2EOp::FilletEach { .. }
        | Wave2EOp::VaryingFillet { .. }
        | Wave2EOp::Raised { .. }
        | Wave2EOp::Engraved { .. }
        | Wave2EOp::Pierced { .. } => Vec::new(),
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

/// Each named lap wall can only refer to operands within its stock subtree.
#[derive(Default)]
struct Operands<'a> {
    all: Vec<&'a mut Operand>,
    walls: Vec<(std::ops::Range<usize>, &'a mut FaceName)>,
}

fn joinery_operands<'a>(own: &'a mut Joinery, inputs: &mut Operands<'a>) {
    match own {
        Joinery::Stock(stock) => inputs.all.push(stock),
        Joinery::Move { stock, .. } | Joinery::Pin { stock, .. } => joinery_operands(stock, inputs),
        Joinery::Lap { stock, wall, .. } => {
            let start = inputs.all.len();
            joinery_operands(stock, inputs);
            if let Wall::Named(face) = wall {
                inputs.walls.push((start..inputs.all.len(), face));
            }
        }
        Joinery::Part { bodies, .. } => {
            for (_, own) in bodies {
                joinery_operands(own, inputs);
            }
        }
        Joinery::Boolean { base, tool, .. } => {
            joinery_operands(base, inputs);
            joinery_operands(tool, inputs);
        }
        Joinery::Joint { changes, .. } => {
            for change in changes {
                match change {
                    Change::Join(own) | Change::Cut(own) => joinery_operands(own, inputs),
                    Change::Latch { .. } => {}
                }
            }
        }
    }
}

fn surface_operands<'a>(own: &'a mut SurfaceSolid, all: &mut Vec<&'a mut Operand>) {
    match own {
        SurfaceSolid::Stock(stock) => all.push(stock),
        SurfaceSolid::Blend { base, tool, .. }
        | SurfaceSolid::Boolean { base, tool, .. }
        | SurfaceSolid::Pattern {
            base, seed: tool, ..
        } => {
            surface_operands(base, all);
            surface_operands(tool, all);
        }
        SurfaceSolid::Split { base, .. }
        | SurfaceSolid::OpenShell { base, .. }
        | SurfaceSolid::ExtrudeTo { target: base, .. }
        | SurfaceSolid::Moved { base, .. }
        | SurfaceSolid::Finish { base, .. }
        | SurfaceSolid::Drill { base, .. } => surface_operands(base, all),
        SurfaceSolid::Sweep { .. }
        | SurfaceSolid::Worm { .. }
        | SurfaceSolid::Gear { .. }
        | SurfaceSolid::Bar { .. }
        | SurfaceSolid::ShapedExtrude { .. }
        | SurfaceSolid::Surface { .. } => {}
    }
}

fn operands(shape: &mut Wave2EShape) -> Operands<'_> {
    use Wave2EShape as S;
    let mut inputs = Operands::default();
    match shape {
        S::Surface { solid } => surface_operands(solid, &mut inputs.all),
        S::JoineryBody { body } => joinery_operands(body, &mut inputs),
        S::VoxelJoin { left, right, .. }
        | S::VoxelCut {
            base: left,
            tool: right,
            ..
        }
        | S::VoxelCommon { left, right, .. }
        | S::Minkowski { left, right } => inputs.all.extend([left, right]),
        S::Lattice { base: own, .. }
        | S::Infill { base: own, .. }
        | S::Stock { operand: own }
        | S::ExtrudeTo { target: own, .. } => inputs.all.push(own),
        S::Polyhedron { .. }
        | S::PointHull { .. }
        | S::Relief { .. }
        | S::RoundedPipe { .. }
        | S::Bar { .. }
        | S::Frame { .. }
        | S::Roof { .. }
        | S::GearDrive { .. }
        | S::StepDrive { .. }
        | S::PlanetaryGears { .. } => {}
    }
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

impl ParametricModel {
    /// The model with another name for a part, which occurrences, mates and requirements follow
    ///
    /// The part, its bodies, steps and sketches keep their ids. The only body of a part gets the new
    /// name too if it had the one of the part
    pub fn with_part_renamed(&self, from: &Key, to: &Key) -> Result<Self, ModelError> {
        let by = Renaming { from, to };
        let follows = is_named_like_its_body(self.own.part(from, &self.name)?);
        if by.changes_nothing() {
            return Ok(self.clone());
        }
        if self.own.parts.iter().any(|own| own.name == *to) {
            return Err(taken(to));
        }
        let mut own = self.own.clone();
        for part in own.parts.iter_mut().filter(|own| own.name == *from) {
            if follows {
                by.body_of(part);
            }
            by.key(&mut part.name);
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

    /// The model with another name for a body of a part. The body, its steps and sketches keep their
    /// ids
    pub fn with_body_renamed(&self, part: &Key, from: &Key, to: &Key) -> Result<Self, ModelError> {
        let by = Renaming { from, to };
        let known = self.own.part(part, from)?;
        self.check_body_of(known, from, part)?;
        if by.changes_nothing() {
            return Ok(self.clone());
        }
        if known.body_names().any(|own| own == to) {
            return Err(taken(to));
        }
        let mut own = self.own.clone();
        for known in own.parts.iter_mut().filter(|own| own.name == *part) {
            by.body_of(known);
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
        let (_, recipe) = known
            .recipes_mut()
            .find(|(name, _)| *name == body)
            .ok_or_else(missing)?;
        let mut inputs = operands(&mut recipe.first);
        let mut found = None;
        for (i, operand) in inputs.all.iter().enumerate() {
            if index.is_some_and(|wanted| wanted != i) {
                continue;
            }
            if let Operand::Construction(tool) = operand
                && tool.members().iter().any(|step| step.name == by.from)
            {
                if found.is_some() {
                    return Err(taken(by.from));
                }
                found = Some((i, tool));
            }
        }
        let (selected, tool) = found.ok_or_else(missing)?;
        if by.changes_nothing() {
            return Ok(self.clone());
        }
        if self.feature_id(part, body, by.to).is_some()
            || tool.face_owners().contains(by.to.as_str())
        {
            return Err(taken(by.to));
        }
        for (scope, wall) in inputs.walls {
            if !scope.contains(&selected) {
                continue;
            }
            let follows = Renaming::face_suffix(wall, by.from).is_some();
            if !follows && Renaming::face_suffix(wall, by.to).is_none() {
                continue;
            }
            // A wall sees the whole stock, including both sides of nested
            // Booleans. It must neither gain a sibling's faces nor lose them.
            for i in scope.filter(|&i| i != selected) {
                if let Operand::Construction(sibling) = &*inputs.all[i] {
                    let names = sibling.face_owners();
                    if follows && names.contains(by.from.as_str()) {
                        return Err(taken(by.from));
                    }
                    if names.contains(by.to.as_str()) {
                        return Err(taken(by.to));
                    }
                }
            }
            by.face(wall);
        }
        if let Operand::Construction(tool) = &mut *inputs.all[selected] {
            by.step_of(tool);
        }
        self.renamed(self.ids.clone(), own, by)
    }

    /// The model with another name for a step of a body, which every face of the step follows: in
    /// supports, edges and shells of later steps, in mates and in requirements
    ///
    /// For a name shared by several operands, use [Self::with_operand_step_renamed].
    /// The step and its sketch keep their ids. It can also be a step of a tool inside the body. One
    /// inside an operand of a [kernel recipe](Wave2EBody) has no id of its own, and only the operand
    /// and the walls of its joints know its name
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
            for own in known.bodies_mut().filter(|own| own.name == *body) {
                if own.face_owners().contains(to.as_str()) {
                    return Err(taken(to));
                }
                by.step_of(own);
            }
            for (_, recipe) in known.recipes_mut().filter(|(name, _)| *name == body) {
                for operand in operands(&mut recipe.first).all {
                    if let Operand::Construction(tool) = operand
                        && tool.face_owners().contains(to.as_str())
                    {
                        return Err(taken(to));
                    }
                }
                by.step_of_recipe(recipe);
            }
        }
        // mates and requirements only name faces of parts with a single body, so it is this one
        let placed: BTreeSet<Key> = own
            .occurrences
            .iter()
            .filter(|own| own.part == *part)
            .map(|own| own.name.clone())
            .collect();
        for mate in &mut own.mates {
            for side in [&mut mate.stays, &mut mate.moves] {
                if placed.contains(&side.of) {
                    by.face(&mut side.face);
                }
            }
        }
        for requirement in &mut own.requirements {
            by.measured_faces(part, &mut requirement.check);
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
        self.renamed_in_assembly(ids, own, by, |plan| {
            for def in &mut plan.subassemblies {
                let local: BTreeSet<_> = def
                    .occurrences
                    .iter()
                    .filter(|o| o.target.part() == Some(part))
                    .map(|o| &o.name)
                    .collect();
                for mate in &mut def.mates {
                    for side in [&mut mate.stays, &mut mate.moves] {
                        if local.contains(&side.of) {
                            by.face(&mut side.face);
                        }
                    }
                }
            }
        })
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
        if part.body_names().any(|own| own == body) {
            return Ok(());
        }
        Err(ModelError::Missing {
            by: by.to_string(),
            name: format!("body {body} of {}", part.name),
        })
    }

    fn renamed(
        &self,
        ids: Ids,
        own: super::ModelParts,
        by: Renaming<'_>,
    ) -> Result<Self, ModelError> {
        self.renamed_in_assembly(ids, own, by, |_| {})
    }

    fn renamed_in_assembly(
        &self,
        ids: Ids,
        own: super::ModelParts,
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
