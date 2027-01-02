//! Checks of finished assemblies: seats and press fits, play, screws, mass, gears that run together,
//! measures of solids, and details that a nozzle has to draw
//!
//! They follow the rules and the tolerances of the SDK, so that a rebuild gives the verdict that a new
//! build of the design would give

mod clearance;
mod fastener;
mod fits;
mod look;
mod nozzle;
mod procedure;
mod solids;
pub use procedure::{
    DriverInstall, Engagement, Insertion, PlannedDriver, PlannedHandle, PlannedProcedure,
    ProcedureStep,
};

pub use fastener::{
    HeadDrive, HeadSizes, PlannedInstall, PlannedScrew, ScrewHold, ScrewKind, ScrewRules,
    ScrewSize, ScrewThread, ScrewTool, SizedScrew,
};
pub use look::{
    HardwareAsk, SCREW_ASKS, SCREW_WAYS, ScrewFinding, ScrewLook, ScrewMeasure, ToolUnclear,
};
pub use nozzle::{
    GripRunOut, NozzleTest, PlannedGrip, PlannedGripPattern, PlannedNozzle, PlannedPrintedFace,
};
pub use solids::{BoxAxis, SolidCompare, SolidMeasure, SolidTerm};

use feruscad_kernel::{self as k, GearGeometry, GearKind, GearMesh, GearSpec, Teeth};
use feruscad_units::Dimension;

use super::rebuild::is_allowed;
use super::{
    Check, Formula, Key, Limit, ModelError, ModelParts, MotionCheck, Parameters, PlannedBody,
    PlannedGear, PlannedGearKind, PlannedLean, PlannedMechanical, PlannedSketch, PlannedUndercut,
    Rebuilt, Sized, Travel,
};

/// How many modules of its flanks a gear may lose to its feet, which is only rounding
const UNDERCUT: f64 = 1e-9;

/// Which walls to measure in addition to the closest pair.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum WallMeasure {
    /// Only the closest pair.
    #[default]
    Closest,
    /// Both directions along the axis.
    Along(super::PlannedDirection),
    /// Four directions perpendicular to the axis.
    Around(super::PlannedDirection),
}

/// Object selected within a placed part.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum WallTarget {
    /// The entire occurrence.
    #[default]
    Whole,
    /// Body containing this point in assembly coordinates.
    Body(Box<[Formula; 3]>),
    /// One-based piece number.
    Piece(usize),
    /// One-based loose pin number.
    Pin(usize),
}

/// How a part is held by another one that it shares its walls with
#[derive(Clone, Debug, PartialEq)]
pub enum HeldFit {
    /// The first part is wider than its hole in the second one
    Press {
        /// How deep the walls are in each other
        overlap: Formula,
        /// How far the overlap may be off
        within: Formula,
    },
    /// One part has the size of its seat in the other one, so that the two touch. At least one of them
    /// is a reference, which is a part that nobody prints
    Seat,
    /// Walls of the two are drawn in the same place, with nothing between them. Both parts may print
    LineToLine {
        /// Additional directions of measurement.
        measure: WallMeasure,
        /// Per-wall compensation derived from the printer's hole rule.
        allowance: Option<Formula>,
        /// Selection on each occurrence.
        targets: [WallTarget; 2],
        /// Per-wall gap by joint class and upright-hole flag, including compensation.
        joint_gaps: Vec<(super::FitClass, bool, Formula)>,
        /// How far apart or how deep in each other the walls may be
        within: Formula,
    },
}

/// How far a part should be able to go
#[derive(Clone, Debug, PartialEq)]
pub enum PlayLimit {
    /// Something stops it before it has gone farther
    AtMost(Formula),
    /// Nothing stops it before it has gone this far
    AtLeast(Formula),
    /// It goes no farther than this, neither this way nor back
    Locked(Formula),
    /// Nothing stops it
    Free,
}

/// A question about how far parts go, as [`AssemblyCheck::Play`] has it
pub(super) struct PlannedPlay<'a> {
    pub(super) moving: &'a [Key],
    pub(super) obstacles: &'a [Key],
    pub(super) pressed: &'a [[Key; 2]],
    pub(super) way: &'a Travel,
    pub(super) limit: &'a PlayLimit,
    pub(super) deeper_than: Option<&'a Formula>,
}

impl PlayLimit {
    fn has_to_stop(&self) -> bool {
        match self {
            Self::AtMost(_) | Self::Locked(_) => true,
            Self::AtLeast(_) | Self::Free => false,
        }
    }

    fn formula(&self) -> Option<&Formula> {
        match self {
            Self::AtMost(own) | Self::AtLeast(own) | Self::Locked(own) => Some(own),
            Self::Free => None,
        }
    }

    fn formula_mut(&mut self) -> Option<&mut Formula> {
        match self {
            Self::AtMost(own) | Self::AtLeast(own) | Self::Locked(own) => Some(own),
            Self::Free => None,
        }
    }
}

/// Two gears that run together. Where they stand does not matter to their teeth
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedMesh([PlannedMechanical; 2]);

impl PlannedMesh {
    /// The first gear stays at the origin, and the second one may be a ring around it. None for a
    /// gear that is not on the ground, or for a member of a planetary train, whose teeth follow from
    /// the whole train
    pub fn new(gears: [PlannedGear; 2]) -> Option<Self> {
        let is_single = |gear: &PlannedGear| {
            gear.on.is_canonical_xy() && !matches!(gear.kind, PlannedGearKind::Planetary { .. })
        };
        gears
            .iter()
            .all(is_single)
            .then(|| Self(gears.map(|gear| PlannedMechanical::Gear(Box::new(gear)))))
    }

    /// Both gears, each on the ground
    pub fn gears(&self) -> impl Iterator<Item = &PlannedGear> {
        self.0.iter().filter_map(|own| match own {
            PlannedMechanical::Gear(gear) => Some(gear.as_ref()),
            _ => None,
        })
    }

    fn sizes(&self) -> Vec<Sized<'_>> {
        self.0.iter().flat_map(PlannedMechanical::sizes).collect()
    }

    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let gears = self.0.iter_mut();
        gears.flat_map(PlannedMechanical::formulas_mut).collect()
    }

    fn check(&self, by: &Key, parameters: &Parameters) -> Result<(), ModelError> {
        let mut gears = self.0.iter();
        gears.try_for_each(|own| own.check(by.as_str(), parameters))
    }

    fn measured(&self, parameters: &Parameters) -> Result<GearMesh, String> {
        let gears = self
            .gears()
            .map(|gear| geometry(gear, parameters))
            .collect::<Result<Vec<_>, String>>()?;
        let [(first, thin), (second, thick)] = gears.as_slice() else {
            return Err("a mesh has two single gears".into());
        };
        let turns_back =
            |gear: &PlannedGear| matches!(gear.tooth.lean, PlannedLean::Herringbone { .. });
        if self.gears().any(turns_back) && thin != thick {
            return Err(format!(
                "teeth that turn back at half the thickness need gears that are as thick, and these have {thin} and {thick} mm"
            ));
        }
        let mesh = k::mesh_gears(first, second, thin.min(*thick)).map_err(text)?;
        if mesh.tip_cut > 0. {
            return Err(format!(
                "the teeth of the ring run into the other gear, and a tip cut of {} modules makes room",
                mesh.tip_cut
            ));
        }
        if mesh.contact < 1. {
            return Err(format!(
                "the teeth lose each other, as {} of them touch on average",
                mesh.contact
            ));
        }
        Ok(mesh)
    }
}

/// The form of the teeth of a gear, with its thickness in mm
fn geometry(gear: &PlannedGear, parameters: &Parameters) -> Result<(GearGeometry, f64), String> {
    let value = |formula: &Formula| parameters.value_of(formula).map(|q| q.value).map_err(text);
    let (kind, teeth, shift) = match &gear.kind {
        PlannedGearKind::External { teeth, shift } => (GearKind::External, teeth, shift),
        PlannedGearKind::Internal { teeth, shift, .. } => (GearKind::Internal, teeth, shift),
        PlannedGearKind::Planetary { .. } => {
            return Err("the gears of a train mesh as the train wants".into());
        }
    };
    let tooth = &gear.tooth;
    let lean = match &tooth.lean {
        PlannedLean::Straight => Teeth::Straight,
        PlannedLean::Helical { by, hand } => Teeth::Helical {
            degrees: value(by)?,
            hand: *hand,
        },
        PlannedLean::Herringbone { by, hand } => Teeth::Herringbone {
            degrees: value(by)?,
            hand: *hand,
        },
    };
    let spec = GearSpec {
        plane: tooth.measured,
        pressure_angle: value(&tooth.pressure_angle)?,
        shift: value(shift)?,
        clearance: value(&tooth.clearance)?,
        flank_thinning: value(&tooth.backlash)? / 2.,
        tip_cut: value(&tooth.tip_cut)?,
        lean,
        // the check of the model has made sure that this is a whole number
        ..GearSpec::new(value(teeth)? as usize, value(&tooth.module)?)
    };
    let geometry = GearGeometry::new(spec, kind).map_err(text)?;
    if tooth.undercut == PlannedUndercut::Refused && geometry.undercut() > UNDERCUT {
        return Err(format!(
            "{} teeth are so few that their feet lose a part of the flanks",
            spec.teeth
        ));
    }
    Ok((geometry, value(&gear.thickness)?))
}

/// What two gears that run together are measured for
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeshMeasure {
    /// The least way between their teeth, a length
    Gap,
    /// How many teeth touch on average
    Contact,
}

impl MeshMeasure {
    fn dimension(self) -> Dimension {
        match self {
            Self::Gap => Dimension::LENGTH,
            Self::Contact => Dimension::NONE,
        }
    }
}

/// Something that a finished assembly has to keep to
#[derive(Clone, Debug, PartialEq)]
pub enum AssemblyCheck {
    /// An order with tool access or removal checked from outside.
    Procedure(Box<PlannedProcedure>),
    /// Two parts share their walls
    Held {
        /// Both parts
        between: [Key; 2],
        /// How
        fit: HeldFit,
    },
    /// How far parts go before another one stops them
    Play {
        /// These go together
        moving: Vec<Key>,
        /// All others that are there. They stay where they are
        obstacles: Vec<Key>,
        /// Pairs of one that goes and one that stays, which a press fit holds together
        pressed: Vec<[Key; 2]>,
        /// The way
        way: Travel,
        /// How far that should be
        limit: PlayLimit,
        /// What stops them has to reach farther than this into their way. Only for a limit that needs a
        /// stop
        deeper_than: Option<Formula>,
    },
    /// A motion with parts that a press fit holds together. They go as one, and are not compared
    Joined {
        /// A sweep over the range of its drive
        motion: Box<MotionCheck>,
        /// Pairs of its placed parts
        pressed: Vec<[Key; 2]>,
    },
    /// A screw with all that has to hold around it
    Fastener(Box<PlannedInstall>),
    /// Every two parts keep a distance from each other
    ClearanceAll {
        /// The parts
        members: Vec<Key>,
        /// Solids beside them that the model has no part for, such as a key that has to reach a screw.
        /// Their names are as unique as those of the parts
        tools: Vec<PlannedBody>,
        /// The least distance
        least: Formula,
        /// These may meet, and not overlap. Each is one of the parts or solids
        touching: Vec<[Key; 2]>,
    },
    /// The part is no heavier, without hollows
    MassAtMost {
        /// The part
        part: Key,
        /// The most that it may weigh
        limit: Formula,
        /// Of its material
        density: Formula,
    },
    /// Measures of solids, all of which have to hold
    Solids(Vec<SolidCompare>),
    /// The teeth of two gears
    Mesh {
        /// The gears
        mesh: PlannedMesh,
        /// What is measured
        measure: MeshMeasure,
        /// How it compares
        limit: Limit,
        /// With this
        size: Formula,
    },
    /// The gap between two parts is the one between the teeth of two gears
    MeshClearance {
        /// Both parts
        between: [Key; 2],
        /// The gears
        mesh: PlannedMesh,
        /// How far the gap may be off
        within: Formula,
    },
    /// A detail that a nozzle can draw
    Nozzle {
        /// The line that it draws
        nozzle: PlannedNozzle,
        /// The detail
        test: NozzleTest,
    },
}

impl From<AssemblyCheck> for Check {
    fn from(own: AssemblyCheck) -> Self {
        Self::Motion(Box::new(MotionCheck::Assembly(Box::new(own))))
    }
}

impl Check {
    /// What it wants of a finished assembly, if it does
    fn assembly(&self) -> Option<&AssemblyCheck> {
        match self {
            Self::Motion(own) => match own.as_ref() {
                MotionCheck::Assembly(own) => Some(own),
                _ => None,
            },
            _ => None,
        }
    }

    /// The solids that only this check builds
    pub(super) fn tools(&self) -> Vec<&PlannedBody> {
        self.assembly().map_or_else(Vec::new, AssemblyCheck::tools)
    }

    /// Looks at what names and a list of sizes cannot tell, such as whether teeth are counted in whole
    /// numbers
    pub(super) fn check_values(&self, by: &Key, model: &ModelParts) -> Result<(), ModelError> {
        if let Self::Motion(own) = self
            && let MotionCheck::GearGap { mesh, .. } = own.as_ref()
        {
            return mesh.check(by.as_str(), &model.parameters);
        }
        match self.assembly() {
            Some(AssemblyCheck::Mesh { mesh, .. } | AssemblyCheck::MeshClearance { mesh, .. }) => {
                mesh.check(by, &model.parameters)
            }
            Some(AssemblyCheck::Nozzle {
                test: NozzleTest::Drawing(drawing),
                ..
            }) => drawing.check(by, model),
            Some(AssemblyCheck::Held {
                between,
                fit: HeldFit::Seat,
            }) if !between.iter().any(|name| model.is_reference(name)) => {
                Err(ModelError::InvalidShape {
                    feature: by.clone(),
                    why: "a seat needs a reference part. Two parts that print meet line to line",
                })
            }
            _ => Ok(()),
        }
    }
}

impl ModelParts {
    /// Whether nobody prints this placed part
    fn is_reference(&self, name: &Key) -> bool {
        let placed = self.occurrences.iter().find(|own| own.name == *name);
        let part = placed.map_or(name, |own| &own.part);
        self.parts
            .iter()
            .any(|own| own.name == *part && own.reference)
    }
}

/// All sizes of a body with those of the tools that it needs
fn body_sizes(body: &PlannedBody) -> Vec<Sized<'_>> {
    let mut all = body.first.sizes();
    all.extend(
        body.first
            .sketch()
            .into_iter()
            .flat_map(PlannedSketch::sizes),
    );
    for step in &body.then {
        all.extend(step.sizes());
        all.extend(step.sketch().into_iter().flat_map(PlannedSketch::sizes));
        all.extend(step.construction().into_iter().flat_map(body_sizes));
    }
    all
}

fn once<'a>(names: impl Iterator<Item = &'a Key>) -> Vec<&'a Key> {
    let mut all = Vec::new();
    for name in names {
        if !all.contains(&name) {
            all.push(name);
        }
    }
    all
}

impl AssemblyCheck {
    pub(super) fn label(&self) -> &'static str {
        match self {
            Self::Held {
                fit: HeldFit::Press { .. },
                ..
            } => "press fit",
            Self::Held {
                fit: HeldFit::Seat, ..
            } => "seat",
            Self::Held {
                fit: HeldFit::LineToLine { .. },
                ..
            } => "line-to-line fit",
            Self::Play { .. } => "play",
            Self::Joined { motion, .. } => motion.label(),
            Self::Procedure(_) => "assembly order",
            Self::Fastener(_) => "screw",
            Self::ClearanceAll { .. } => "clearance between all parts",
            Self::MassAtMost { .. } => "mass",
            Self::Solids(_) => "measures of solids",
            Self::Mesh { .. } => "gear mesh",
            Self::MeshClearance { .. } => "gap of a gear mesh",
            Self::Nozzle { .. } => "detail for a nozzle",
        }
    }

    /// Every placed part that the verdict depends on. A repeated one is a mistake, except in measures,
    /// which may be about the same part many times
    pub(super) fn placed(&self) -> Vec<&Key> {
        match self {
            Self::Held {
                between,
                fit: HeldFit::LineToLine { targets, .. },
            } if targets[0] != targets[1] => once(between.iter()),
            Self::Held { between, .. } | Self::MeshClearance { between, .. } => {
                between.iter().collect()
            }
            Self::Play {
                moving, obstacles, ..
            } => moving.iter().chain(obstacles).collect(),
            Self::Joined { motion, .. } => motion.placed(),
            Self::Procedure(own) => own.placed(),
            Self::Fastener(own) => own.stack.iter().chain(&own.around).collect(),
            Self::ClearanceAll { members, .. } => members.iter().collect(),
            Self::MassAtMost { part, .. } => vec![part],
            Self::Solids(all) => once(all.iter().flat_map(SolidCompare::parts)),
            Self::Mesh { .. } | Self::Nozzle { .. } => Vec::new(),
        }
    }

    pub(super) fn check(&self, by: &Key) -> Result<(), ModelError> {
        let bad = |why| {
            Err(ModelError::InvalidShape {
                feature: by.clone(),
                why,
            })
        };
        match self {
            Self::Play {
                moving,
                obstacles,
                pressed,
                limit,
                deeper_than,
                ..
            } => {
                if moving.is_empty() {
                    return bad("play needs a moving part");
                }
                if deeper_than.is_some() && !limit.has_to_stop() {
                    return bad("only a part that has to stop can ask how deep its stop is");
                }
                let is_pair = |[a, b]: &[Key; 2]| moving.contains(a) && obstacles.contains(b);
                if !pressed.iter().all(is_pair) {
                    return bad("a press fit holds a part that goes in one that stays");
                }
                Ok(())
            }
            Self::Joined { motion, pressed } => {
                let MotionCheck::Sweep { touching, .. } = motion.as_ref() else {
                    return bad("parts go as one only in a motion");
                };
                motion.check(by)?;
                let placed = motion.placed();
                let is_same =
                    |[a, b]: &[Key; 2], [c, d]: &[Key; 2]| (a, b) == (c, d) || (a, b) == (d, c);
                for (i, pair) in pressed.iter().enumerate() {
                    let [a, b] = pair;
                    if a == b || !placed.contains(&a) || !placed.contains(&b) {
                        return bad("a press fit holds two parts of the motion");
                    }
                    let is_known = pressed[..i].iter().any(|own| is_same(own, pair))
                        || touching.iter().any(|(own, _)| is_same(own, pair));
                    if is_known {
                        return bad("a motion says twice what two parts do");
                    }
                }
                Ok(())
            }
            Self::Procedure(own) => own.check(by),
            Self::Fastener(own) => own.check(by),
            Self::ClearanceAll { members, .. } if members.is_empty() => {
                bad("a clearance needs parts that keep it")
            }
            Self::ClearanceAll {
                members,
                tools,
                touching,
                ..
            } => {
                let mut names: Vec<_> = members.iter().collect();
                for tool in tools {
                    solids::check_tool(tool, by)?;
                    if names.contains(&&tool.name) {
                        return bad("a clearance has two solids of the same name");
                    }
                    names.push(&tool.name);
                }
                let is_pair =
                    |[a, b]: &[Key; 2]| a != b && names.contains(&a) && names.contains(&b);
                if !touching.iter().all(is_pair) {
                    return bad("only two of the parts that keep a clearance may touch");
                }
                Ok(())
            }
            Self::Solids(all) if all.is_empty() => bad("nothing is measured"),
            Self::Solids(all) => all.iter().try_for_each(|own| own.check(by)),
            Self::Nozzle { test, .. } => test.check(by),
            Self::Held { .. }
            | Self::MassAtMost { .. }
            | Self::Mesh { .. }
            | Self::MeshClearance { .. } => Ok(()),
        }
    }

    pub(super) fn sizes(&self) -> Vec<Sized<'_>> {
        match self {
            Self::Held { fit, .. } => match fit {
                HeldFit::Press { overlap, within } => vec![
                    Sized::positive("overlap", overlap),
                    Sized::positive("within", within),
                ],
                HeldFit::Seat => Vec::new(),
                HeldFit::LineToLine {
                    within,
                    measure,
                    allowance,
                    targets,
                    joint_gaps,
                } => {
                    let mut all = vec![Sized::positive("within", within)];
                    for (_, _, gap) in joint_gaps {
                        all.push(Sized::length("joint gap", gap));
                    }
                    if let Some(gap) = allowance {
                        all.push(Sized::length("allowance", gap));
                    }
                    if let WallMeasure::Along(axis) | WallMeasure::Around(axis) = measure {
                        all.extend(axis.sizes());
                    }
                    for target in targets {
                        if let WallTarget::Body(at) = target {
                            all.extend(at.iter().map(|v| Sized::length("inside", v)));
                        }
                    }
                    all
                }
            },
            Self::Play {
                way,
                limit,
                deeper_than,
                ..
            } => {
                let mut all = way.sizes();
                all.extend(limit.formula().map(|own| way.drive().size(own)));
                let give = deeper_than.iter();
                all.extend(give.map(|own| Sized::positive("deeper_than", own)));
                all
            }
            Self::Joined { motion, .. } => motion.sizes(),
            Self::Procedure(own) => own.sizes(),
            Self::Fastener(own) => own.sizes(),
            Self::ClearanceAll { least, tools, .. } => {
                let mut all = vec![Sized::length("least", least)];
                all.extend(tools.iter().flat_map(body_sizes));
                all
            }
            Self::MassAtMost { limit, density, .. } => vec![
                Sized {
                    dimension: Dimension::MASS,
                    ..Sized::positive("mass", limit)
                },
                Sized {
                    dimension: Dimension::DENSITY,
                    ..Sized::positive("density", density)
                },
            ],
            Self::Solids(all) => all.iter().flat_map(SolidCompare::sizes).collect(),
            Self::Mesh {
                mesh,
                measure,
                size,
                ..
            } => {
                let mut all = mesh.sizes();
                all.push(Sized {
                    dimension: measure.dimension(),
                    ..Sized::length("limit", size)
                });
                all
            }
            Self::MeshClearance { mesh, within, .. } => {
                let mut all = mesh.sizes();
                all.push(Sized::positive("within", within));
                all
            }
            Self::Nozzle { nozzle, test } => {
                let mut all = nozzle.sizes();
                all.extend(test.sizes());
                all
            }
        }
    }

    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Held { fit, .. } => match fit {
                HeldFit::Press { overlap, within } => vec![overlap, within],
                HeldFit::Seat => Vec::new(),
                HeldFit::LineToLine {
                    within,
                    measure,
                    allowance,
                    targets,
                    joint_gaps,
                } => {
                    let mut all = vec![within];
                    all.extend(allowance);
                    all.extend(joint_gaps.iter_mut().map(|(_, _, gap)| gap));
                    if let WallMeasure::Along(axis) | WallMeasure::Around(axis) = measure {
                        all.extend(axis.formulas_mut());
                    }
                    for target in targets {
                        if let WallTarget::Body(at) = target {
                            all.extend(at.iter_mut());
                        }
                    }
                    all
                }
            },
            Self::Play {
                way,
                limit,
                deeper_than,
                ..
            } => {
                let mut all = way.formulas_mut();
                all.extend(limit.formula_mut());
                all.extend(deeper_than);
                all
            }
            Self::Joined { motion, .. } => motion.formulas_mut(),
            Self::Procedure(own) => own.formulas_mut(),
            Self::Fastener(own) => own.formulas_mut(),
            Self::ClearanceAll { least, tools, .. } => {
                let mut all = vec![least];
                all.extend(tools.iter_mut().flat_map(PlannedBody::formulas_mut));
                all
            }
            Self::MassAtMost { limit, density, .. } => vec![limit, density],
            Self::Solids(all) => all
                .iter_mut()
                .flat_map(SolidCompare::formulas_mut)
                .collect(),
            Self::Mesh { mesh, size, .. } => {
                let mut all = mesh.formulas_mut();
                all.push(size);
                all
            }
            Self::MeshClearance { mesh, within, .. } => {
                let mut all = mesh.formulas_mut();
                all.push(within);
                all
            }
            Self::Nozzle { nozzle, test } => {
                let mut all = nozzle.formulas_mut();
                all.extend(test.formulas_mut());
                all
            }
        }
    }

    fn tools(&self) -> Vec<&PlannedBody> {
        match self {
            Self::Procedure(own) => own.tools(),
            Self::ClearanceAll { tools, .. } => tools.iter().collect(),
            Self::Solids(all) => all.iter().flat_map(SolidCompare::tools).collect(),
            Self::Nozzle { test, .. } => test.tools(),
            _ => Vec::new(),
        }
    }
}

impl Rebuilt {
    pub(super) fn assembly_check(&self, check: &AssemblyCheck) -> Result<(), String> {
        let parameters = self.model().parameters();
        match check {
            AssemblyCheck::Held { between, fit } => self.held(between, fit),
            AssemblyCheck::Play {
                moving,
                obstacles,
                pressed,
                way,
                limit,
                deeper_than,
            } => self.play(&PlannedPlay {
                moving,
                obstacles,
                pressed,
                way,
                limit,
                deeper_than: deeper_than.as_ref(),
            }),
            AssemblyCheck::Joined { motion, pressed } => self.motion_with_joined(motion, pressed),
            AssemblyCheck::Procedure(own) => own.judge(self),
            AssemblyCheck::Fastener(own) => self.fastener(own),
            AssemblyCheck::ClearanceAll {
                members,
                tools,
                least,
                touching,
            } => self.clearance_of_all(members, tools, least, touching),
            AssemblyCheck::MassAtMost {
                part,
                limit,
                density,
            } => self.mass_at_most(part, limit, density),
            AssemblyCheck::Solids(all) => self.compare_solids(all),
            AssemblyCheck::Mesh {
                mesh,
                measure,
                limit,
                size,
            } => {
                let mesh = mesh.measured(parameters)?;
                let (what, found) = match measure {
                    MeshMeasure::Gap => ("gap between the teeth in mm", mesh.gap.max(0.)),
                    MeshMeasure::Contact => ("number of teeth that touch", mesh.contact),
                };
                let size = parameters
                    .as_kind(size, measure.dimension())
                    .map_err(text)?;
                if is_allowed(found, *limit, size, 0.) {
                    Ok(())
                } else {
                    let sign = limit.as_str();
                    Err(format!("the {what} is {found}, expected {sign} {size}"))
                }
            }
            AssemblyCheck::MeshClearance {
                between,
                mesh,
                within,
            } => {
                let gap = mesh.measured(parameters)?.gap.max(0.);
                self.clearance(between, &Formula::mm(gap), within, None, false)
            }
            AssemblyCheck::Nozzle { nozzle, test } => test.judge(nozzle, parameters),
        }
    }
}

fn text(e: impl ToString) -> String {
    e.to_string()
}
