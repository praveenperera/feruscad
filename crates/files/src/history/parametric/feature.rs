//! The steps of a part, each with sizes from formulas and faces by their names

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::Arc;

use feruscad_kernel::{FaceName, PlaneName, Solid};

use super::sketch::Sized;
use super::{Formula, Key, Parameters, PlannedSketch};
use crate::history::Origin;

/// What a sketch lies on
#[derive(Clone, Debug, PartialEq)]
pub enum Support {
    /// A plane through the origin
    Plane(PlaneName),
    /// A flat face of an earlier feature, wherever that goes
    ///
    /// The sketch counts from the place of the face that is closest to the origin of the part. Its
    /// x runs along x of the part, or along y on a face that looks along x
    Face(FaceName),
}

/// How far a pocket goes into the material
#[derive(Clone, Debug, PartialEq)]
pub enum Depth {
    /// This far against the support normal
    Blind(Formula),
    /// This far along the support normal, preserving the tool's sketch axes
    AlongNormal(Formula),
    /// Out of the other side, however thick the part gets
    Through,
}

/// An edge by the two faces that meet there, which stays the same edge when they move
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EdgeName(pub [FaceName; 2]);

/// Who came up with a step. An imported solid has none, so there is no word for it here
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum StepOrigin {
    /// Whoever made the part wrote it
    #[default]
    Authored,
    /// Somebody or something read it out of finished faces
    Inferred,
    /// A program chose it
    Generated,
}

impl From<StepOrigin> for Origin {
    fn from(own: StepOrigin) -> Self {
        match own {
            StepOrigin::Authored => Self::Authored,
            StepOrigin::Inferred => Self::Inferred,
            StepOrigin::Generated => Self::Generated,
        }
    }
}

/// The first step of a part
#[derive(Clone, Debug, PartialEq)]
pub enum FirstWork {
    /// A sketch on a plane through the origin, pushed along the normal of it
    Pad {
        /// Where it lies
        on: PlaneName,
        /// What it pushes
        sketch: PlannedSketch,
        /// How far
        height: Formula,
        /// Who came up with it
        origin: StepOrigin,
    },
    /// A finished solid of another program. Nobody knows its steps, so its origin is always
    /// [`Origin::Imported`]
    Imported(Arc<Solid>),
}

/// How a separately constructed solid changes the stock
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boolean {
    /// Add material
    Join,
    /// Remove material within the tool
    Cut,
    /// Keep only material shared with the tool
    Common,
}

impl Boolean {
    /// Why an extrusion-only writer cannot represent the remaining operation
    pub fn extrusion_limit(self) -> &'static str {
        match self {
            Self::Common => "intersection requires a separate Boolean operand",
            Self::Cut => "compound cut requires a separate Boolean operand",
            Self::Join => "compound join requires a separate Boolean operand",
        }
    }
}

/// A free solid in part coordinates, independent of the receiving faces
#[derive(Clone, Debug, PartialEq)]
pub enum Operand {
    /// A single finite extrusion
    Prism {
        /// Datum plane
        on: PlaneName,
        /// Profile and signed offset from the datum
        sketch: PlannedSketch,
        /// Travel along the normal
        height: Formula,
    },
    /// A separate feature chain evaluated before the Boolean
    Construction(Box<PlannedPart>),
}

/// A later step of a part
#[derive(Clone, Debug, PartialEq)]
pub enum Work {
    /// Apply an independently built tool
    Boolean {
        /// Set operation
        op: Boolean,
        /// Right operand
        tool: Operand,
    },
    /// Adds a sketch pushed out of its support
    Pad {
        /// Where it lies
        on: Support,
        /// What it pushes
        sketch: PlannedSketch,
        /// How far
        height: Formula,
    },
    /// Takes away the solid swept by a sketch
    Pocket {
        /// Where it lies
        on: Support,
        /// What it pushes
        sketch: PlannedSketch,
        /// How far
        depth: Depth,
    },
    /// Rounds edges
    Round {
        /// Which ones
        edges: Vec<EdgeName>,
        /// The radius of the round
        radius: Formula,
    },
    /// Takes edges off with a flat at 45 degrees
    Chamfer {
        /// Which ones
        edges: Vec<EdgeName>,
        /// How much it takes off both faces
        size: Formula,
    },
}

/// The first step of a part with its name
#[derive(Clone, Debug, PartialEq)]
pub struct FirstFeature {
    /// The name that later steps use
    pub name: Key,
    /// What it does
    pub work: FirstWork,
}

/// A later step of a part with its name
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedFeature {
    /// The name that later steps use. Its faces have it too, such as `hole` side 0 of 1
    pub name: Key,
    /// What it does
    pub work: Work,
    /// Who came up with it
    pub origin: StepOrigin,
}

/// The steps of a part in their order
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedPart {
    /// The name of the part
    pub name: Key,
    /// What it starts from
    pub first: FirstFeature,
    /// What happens to it after that
    pub then: Vec<PlannedFeature>,
}

impl FirstFeature {
    /// Where the knowledge about it comes from
    pub fn origin(&self) -> Origin {
        match self.work {
            FirstWork::Imported(_) => Origin::Imported,
            FirstWork::Pad { origin, .. } => origin.into(),
        }
    }

    pub(crate) fn sketch(&self) -> Option<&PlannedSketch> {
        match &self.work {
            FirstWork::Pad { sketch, .. } => Some(sketch),
            FirstWork::Imported(_) => None,
        }
    }

    pub(crate) fn sizes(&self) -> Vec<Sized<'_>> {
        match &self.work {
            FirstWork::Pad { height, .. } => vec![Sized::length("height", height)],
            FirstWork::Imported(_) => Vec::new(),
        }
    }
}

impl PlannedFeature {
    pub(crate) fn construction(&self) -> Option<&PlannedPart> {
        match &self.work {
            Work::Boolean {
                tool: Operand::Construction(part),
                ..
            } => Some(part),
            _ => None,
        }
    }

    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match &mut self.work {
            Work::Boolean {
                tool: Operand::Construction(part),
                ..
            } => part.formulas_mut(),
            Work::Boolean {
                tool: Operand::Prism { sketch, height, .. },
                ..
            }
            | Work::Pad { sketch, height, .. } => with_sketch(sketch, Some(height)),
            Work::Pocket { sketch, depth, .. } => with_sketch(
                sketch,
                match depth {
                    Depth::Blind(own) | Depth::AlongNormal(own) => Some(own),
                    Depth::Through => None,
                },
            ),
            Work::Round { radius: own, .. } | Work::Chamfer { size: own, .. } => vec![own],
        }
    }

    pub(crate) fn sketch(&self) -> Option<&PlannedSketch> {
        match &self.work {
            Work::Boolean {
                tool: Operand::Construction(_),
                ..
            } => None,
            Work::Boolean {
                tool: Operand::Prism { sketch, .. },
                ..
            }
            | Work::Pad { sketch, .. }
            | Work::Pocket { sketch, .. } => Some(sketch),
            Work::Round { .. } | Work::Chamfer { .. } => None,
        }
    }

    /// The sizes of the step itself, without those of its sketch
    pub(crate) fn sizes(&self) -> Vec<Sized<'_>> {
        match &self.work {
            Work::Boolean {
                tool: Operand::Construction(_),
                ..
            } => Vec::new(),
            Work::Boolean {
                tool: Operand::Prism { height, .. },
                ..
            }
            | Work::Pad { height, .. } => vec![Sized::length("height", height)],
            Work::Pocket {
                depth: Depth::Blind(depth) | Depth::AlongNormal(depth),
                ..
            } => vec![Sized::length("depth", depth)],
            Work::Pocket {
                depth: Depth::Through,
                ..
            } => Vec::new(),
            Work::Round { radius, .. } => vec![Sized::length("radius", radius)],
            Work::Chamfer { size, .. } => vec![Sized::length("size", size)],
        }
    }

    /// The faces of earlier features that it needs
    pub fn faces(&self) -> Vec<&FaceName> {
        match &self.work {
            Work::Boolean { .. } => Vec::new(),
            Work::Pad { on, .. } | Work::Pocket { on, .. } => match on {
                Support::Plane(_) => Vec::new(),
                Support::Face(face) => vec![face],
            },
            Work::Round { edges, .. } | Work::Chamfer { edges, .. } => {
                edges.iter().flat_map(|own| &own.0).collect()
            }
        }
    }
}

fn driving<'a>(own: Vec<Sized<'a>>, sketch: Option<&'a PlannedSketch>) -> BTreeSet<Key> {
    let sketched = sketch.into_iter().flat_map(PlannedSketch::sizes);
    let all = own.into_iter().chain(sketched);
    all.flat_map(|own| own.formula.parameters()).collect()
}

fn with_sketch<'a>(
    sketch: &'a mut PlannedSketch,
    own: Option<&'a mut Formula>,
) -> Vec<&'a mut Formula> {
    let mut all = sketch.formulas_mut();
    all.extend(own);
    all
}

/// A construction step and the stage of the part that consumes it
#[derive(Clone, Copy, Debug)]
pub struct Member<'a> {
    /// Stage in the receiving part, shared by all steps of a compound tool
    pub stage: usize,
    /// Name within the part
    pub name: &'a Key,
    /// Source of the step
    pub origin: Origin,
    /// Profile for a step that has one
    pub sketch: Option<&'a PlannedSketch>,
}

impl PlannedPart {
    /// Express finite, single-prism cuts and joins as datum extrusions for CAD writers
    ///
    /// Keep intersections and compound tools explicit. Resolve zero offsets against
    /// the current equations only on the writer's copy, so edits can break aliases
    pub(crate) fn extrusion_plan(&self, parameters: &Parameters) -> Cow<'_, Self> {
        let mut plan = Cow::Borrowed(self);
        if let FirstWork::Pad { sketch, .. } = &self.first.work
            && sketch.has_zero_offset(parameters)
            && let FirstWork::Pad { sketch, .. } = &mut plan.to_mut().first.work
        {
            sketch.clear_offset();
        }
        for (i, step) in self.then.iter().enumerate() {
            if let Work::Boolean {
                op,
                tool: Operand::Prism { on, sketch, height },
            } = &step.work
            {
                let on = Support::Plane(*on);
                plan.to_mut().then[i].work = match op {
                    Boolean::Join => Work::Pad {
                        on,
                        sketch: sketch.clone(),
                        height: height.clone(),
                    },
                    Boolean::Cut => Work::Pocket {
                        on,
                        sketch: sketch.clone(),
                        depth: Depth::AlongNormal(height.clone()),
                    },
                    Boolean::Common => continue,
                };
            }
            if let Some(sketch) = step.sketch()
                && sketch.has_zero_offset(parameters)
                && let Work::Pad { sketch, .. } | Work::Pocket { sketch, .. } =
                    &mut plan.to_mut().then[i].work
            {
                sketch.clear_offset();
            }
        }
        plan
    }

    /// All steps in dependency order, including each tool before its Boolean
    pub fn members(&self) -> Vec<Member<'_>> {
        let mut all = Vec::with_capacity(self.then.len() + 1);
        self.collect_members(None, &mut all);
        all
    }

    fn collect_members<'a>(&'a self, parent: Option<usize>, all: &mut Vec<Member<'a>>) {
        all.push(Member {
            stage: parent.unwrap_or(0),
            name: &self.first.name,
            origin: self.first.origin(),
            sketch: self.first.sketch(),
        });
        for (i, step) in self.then.iter().enumerate() {
            let stage = parent.unwrap_or(i + 1);
            if let Some(tool) = step.construction() {
                tool.collect_members(Some(stage), all);
            }
            all.push(Member {
                stage,
                name: &step.name,
                origin: step.origin.into(),
                sketch: step.sketch(),
            });
        }
    }

    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = match &mut self.first.work {
            FirstWork::Pad { sketch, height, .. } => with_sketch(sketch, Some(height)),
            FirstWork::Imported(_) => Vec::new(),
        };
        all.extend(self.then.iter_mut().flat_map(PlannedFeature::formulas_mut));
        all
    }

    /// The name of a step and where it comes from, counted from 0
    pub(crate) fn step(&self, row: usize) -> Option<(&Key, Origin)> {
        match row.checked_sub(1) {
            None => Some((&self.first.name, self.first.origin())),
            Some(row) => {
                let own = self.then.get(row)?;
                Some((&own.name, own.origin.into()))
            }
        }
    }

    /// Sketch equations, with the name and provenance of the step that supplied them.
    /// A rule read off an inferred step is never an authored dimension.
    pub fn constraints(&self) -> impl Iterator<Item = (&Key, Origin, &super::PlannedRule)> {
        self.members().into_iter().flat_map(|member| {
            member
                .sketch
                .into_iter()
                .flat_map(PlannedSketch::rules)
                .map(move |rule| (member.name, member.origin, rule))
        })
    }

    /// Every step with the parameters in its stock and its own sizes
    pub(super) fn driven(&self) -> Vec<(&Key, BTreeSet<Key>, Vec<&FaceName>)> {
        let first = &self.first;
        // Each operation consumes the preceding solid, even a pocket on a
        // datum plane that never names a face of the stock.
        let mut inputs = driving(first.sizes(), first.sketch());
        let mut all = vec![(&first.name, inputs.clone(), Vec::new())];
        for step in &self.then {
            if let Some(tool) = step.construction() {
                let nested = tool.driven();
                if let Some((_, drivers, _)) = nested.last() {
                    inputs.extend(drivers.iter().cloned());
                }
                all.extend(nested);
            }
            inputs.extend(driving(step.sizes(), step.sketch()));
            all.push((&step.name, inputs.clone(), step.faces()));
        }
        all
    }

    /// The names that faces of the finished part can have
    pub(super) fn face_owners(&self) -> BTreeSet<String> {
        let mut all: BTreeSet<String> = self
            .members()
            .into_iter()
            .map(|m| m.name.to_string())
            .collect();
        all.extend(self.imported_names());
        all
    }

    /// The names that an imported solid brought along
    pub(super) fn imported_names(&self) -> Vec<String> {
        match &self.first.work {
            FirstWork::Imported(solid) => {
                let names = solid.face_names();
                names.iter().map(ToString::to_string).collect()
            }
            FirstWork::Pad { .. } => Vec::new(),
        }
    }
}
