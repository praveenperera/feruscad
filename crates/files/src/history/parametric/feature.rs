//! The steps of a part, each with sizes from formulas and faces by their names

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::Arc;

use feruscad_kernel::{FaceName, Solid};
use serde::{Deserialize, Serialize};

use super::formula::text_inputs::PartArms;
use super::frame::{PlannedPlane, PlannedTransform};
use super::shapes::PlannedShape;
use super::shapes::seams::PlannedSplit;
use super::shapes::solid_op::{PlannedSolid, PlannedSolidEdit, SolidRecipe};
use super::sketch::Sized;
use super::{Formula, Key, Parameters, PlannedPattern, PlannedSketch};
use crate::history::Origin;

/// What a sketch lies on
#[derive(Clone, Debug, PartialEq)]
pub enum Support {
    /// A parametric datum plane
    Plane(PlannedPlane),
    /// A flat face of an earlier feature, wherever that goes
    ///
    /// The sketch counts from the place of the face that is closest to the origin of the part. Its
    /// x runs along x of the part, or along y on a face that looks along x
    Face(FaceName),
    /// A plane parallel to a flat face of an earlier feature, shifted along its outward normal
    FaceOffset {
        /// The flat face whose position and outward normal define the base plane
        face: FaceName,
        /// Signed distance along the face's outward normal
        offset: Box<Formula>,
    },
}

impl Support {
    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Plane(plane) => plane.formulas_mut(),
            Self::Face(_) => Vec::new(),
            Self::FaceOffset { offset, .. } => vec![offset.as_mut()],
        }
    }

    /// A support plane parallel to `face`, shifted along its outward normal by `offset`
    pub fn face_with_offset(face: FaceName, offset: Formula) -> Self {
        Self::FaceOffset {
            face,
            offset: Box::new(offset),
        }
    }

    pub(crate) fn has_zero_offset(&self, parameters: &Parameters) -> bool {
        match self {
            Self::Plane(plane) => plane.has_zero_offset(parameters),
            Self::Face(_) => false,
            Self::FaceOffset { offset, .. } => parameters.is_zero(offset),
        }
    }

    pub(crate) fn clear_offset(&mut self) {
        match self {
            Self::Plane(plane) => plane.clear_offset(),
            Self::Face(_) => {}
            Self::FaceOffset { face, .. } => {
                let face = face.clone();
                *self = Self::Face(face);
            }
        }
    }
}

/// How far a pocket goes into the material
#[derive(Clone, Debug, PartialEq)]
pub enum Depth {
    /// A round drill against the support normal
    Drill {
        /// How deep from the mouth, or none to cut along the entire axis
        depth: Option<Formula>,
        /// The widening where the drill enters. It needs the mouth to lie on the surface
        head: PlannedDrillHead,
    },
    /// This far against the support normal
    Blind(Formula),
    /// This far along the support normal, preserving the tool's sketch axes
    AlongNormal(Formula),
    /// Out of the other side, however thick the part gets
    Through,
}

impl Depth {
    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Drill { depth, head } => {
                let mut all: Vec<_> = depth.iter_mut().collect();
                match head {
                    PlannedDrillHead::Plain => {}
                    PlannedDrillHead::Counterbore { radius, depth } => all.extend([radius, depth]),
                    PlannedDrillHead::Countersink { radius, angle } => all.extend([radius, angle]),
                }
                all
            }
            Self::Blind(own) | Self::AlongNormal(own) => vec![own],
            Self::Through => Vec::new(),
        }
    }

    fn sizes(&self) -> Vec<Sized<'_>> {
        match self {
            Self::Drill { depth, head } => {
                let depth = depth.iter().map(|own| Sized::length("depth", own));
                depth.chain(head.sizes()).collect()
            }
            Self::Blind(own) | Self::AlongNormal(own) => vec![Sized::length("depth", own)],
            Self::Through => Vec::new(),
        }
    }
}

/// The widening where a drill enters
#[derive(Clone, Debug, Default, PartialEq)]
pub enum PlannedDrillHead {
    /// None, the hole has one radius
    #[default]
    Plain,
    /// A flat step for the head of a cap screw
    Counterbore {
        /// The radius of the step, more than that of the hole
        radius: Formula,
        /// How far down the step is
        depth: Formula,
    },
    /// A cone for a flat head screw
    Countersink {
        /// The radius at the surface, more than that of the hole
        radius: Formula,
        /// The full angle of the cone, usually 90 degrees
        angle: Formula,
    },
}

impl PlannedDrillHead {
    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Plain => Vec::new(),
            Self::Counterbore { radius, depth } => vec![radius, depth],
            Self::Countersink { radius, angle } => vec![radius, angle],
        }
    }

    pub(super) fn sizes(&self) -> Vec<Sized<'_>> {
        match self {
            Self::Plain => Vec::new(),
            Self::Counterbore { radius, depth } => vec![
                Sized::length("head_radius", radius),
                Sized::length("head_depth", depth),
            ],
            Self::Countersink { radius, angle } => vec![
                Sized::length("head_radius", radius),
                Sized::angle("head_angle", angle),
            ],
        }
    }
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

/// The first step of a body
#[derive(Clone, Debug, PartialEq)]
pub enum FirstWork {
    /// An authored mechanical solid.
    Mechanical(super::PlannedMechanical),
    /// Construct a free solid.
    Shape(PlannedShape),
    /// A sketch on a datum plane, pushed along its normal
    Pad {
        /// Where it lies
        on: PlannedPlane,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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
    /// A mechanical solid used as a tool.
    Mechanical(super::PlannedMechanical),
    /// Construct a free solid.
    Shape(PlannedShape),
    /// A single finite extrusion
    Prism {
        /// Datum plane
        on: PlannedPlane,
        /// Profile on the datum plane
        sketch: PlannedSketch,
        /// Travel along the normal
        height: Formula,
    },
    /// A separate single-body feature chain evaluated before the Boolean
    Construction(Box<PlannedBody>),
}

/// A later step of a body
#[derive(Clone, Debug, PartialEq)]
pub enum Work {
    /// Repeat a tool or the preceding body.
    Pattern(PlannedPattern),
    /// Transform or modify the preceding solid
    Move(PlannedTransform),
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

/// The first step of a body with its name
#[derive(Clone, Debug, PartialEq)]
pub struct FirstFeature {
    /// The name that later steps use
    pub name: Key,
    /// What it does
    pub work: FirstWork,
}

/// A later step of a body with its name
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedFeature {
    /// The name that later steps use. Its faces have it too, such as `hole` side 0 of 1
    pub name: Key,
    /// What it does
    pub work: Work,
    /// Who came up with it
    pub origin: StepOrigin,
}

/// One solid's construction chain in order (also used for nested Boolean tools)
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedBody {
    /// The name of the body within its part
    pub name: Key,
    /// What it starts from
    pub first: FirstFeature,
    /// What happens to it after that
    pub then: Vec<PlannedFeature>,
}

/// A part definition containing one or more uniquely named bodies in preserved order
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedPart {
    /// The name of the part
    pub name: Key,
    /// Rigid transform applied before the occurrence frame.
    pub place: Option<PlannedTransform>,
    /// Reference stock is present in the assembly but is not printed.
    pub reference: bool,
    /// Optional orientation for manufacturing, independent of assembly placement
    pub print: Option<PlannedTransform>,
    /// Authored manufacturing hints.
    pub print_settings: Option<super::PlannedPrintSettings>,
    /// Additional slicer policies, placement and manufacturing limits.
    pub manufacturing: super::mechanical::Manufacturing,
    bodies: Vec<PlannedBody>,
    recipes: Vec<(Key, SolidRecipe)>,
    split: Option<Box<PlannedSplit>>,
    pub(super) arms: Option<Box<PartArms>>,
}

impl PlannedPart {
    /// A part with one body of the same name, made in the steps of a recipe.
    pub fn from_steps(
        name: Key,
        first_name: Key,
        first: PlannedSolid,
        then: Vec<(Key, PlannedSolidEdit)>,
    ) -> Self {
        let recipe = SolidRecipe {
            name: first_name,
            first,
            then,
        };
        Self::empty(name.clone()).with_recipe(name, recipe)
    }

    fn empty(name: Key) -> Self {
        Self {
            name,
            place: None,
            reference: false,
            print: None,
            print_settings: None,
            manufacturing: Default::default(),
            bodies: vec![],
            recipes: vec![],
            split: None,
            arms: None,
        }
    }

    fn with_recipe(mut self, name: Key, recipe: SolidRecipe) -> Self {
        self.recipes.push((name, recipe));
        self
    }

    /// The same part with seams that cut it into pieces for the bed. The solid stays whole, and
    /// [`Rebuilt::split`](super::Rebuilt::split) says where the seams are.
    #[must_use]
    pub fn with_split(mut self, split: PlannedSplit) -> Self {
        self.split = Some(Box::new(split));
        self
    }

    /// The seams of a part that is cut into pieces.
    pub fn planned_split(&self) -> Option<&PlannedSplit> {
        self.split.as_deref()
    }

    /// The first body outside the classic vocabulary.
    pub fn first_recipe(&self) -> Option<&SolidRecipe> {
        self.recipes.first().map(|(_, recipe)| recipe)
    }

    /// Named recipe bodies in assembly order.
    pub fn recipes(&self) -> impl Iterator<Item = (&Key, &SolidRecipe)> {
        self.recipes.iter().map(|(name, recipe)| (name, recipe))
    }

    pub(super) fn recipes_mut(&mut self) -> impl Iterator<Item = (&mut Key, &mut SolidRecipe)> {
        self.recipes.iter_mut().map(|(k, b)| (k, b))
    }

    /// Construct a part from independently replayable kernel recipes.
    pub fn from_recipes(
        name: Key,
        bodies: Vec<(Key, SolidRecipe)>,
    ) -> Result<Self, super::ModelError> {
        if bodies.is_empty() {
            return Err(super::ModelError::EmptyBodies(name));
        }
        super::unique(bodies.iter().map(|(k, _)| k))?;
        Ok(Self {
            recipes: bodies,
            ..Self::empty(name)
        })
    }

    /// A single-body part whose sole body shares the part's name
    pub fn single(name: Key, first: FirstFeature, then: Vec<PlannedFeature>) -> Self {
        let body = PlannedBody {
            name: name.clone(),
            first,
            then,
        };
        Self::from_body(name, body)
    }

    /// A part containing one named body whose name may differ from the part's name
    pub fn from_body(name: Key, body: PlannedBody) -> Self {
        Self {
            bodies: vec![body],
            ..Self::empty(name)
        }
    }

    /// A part composed of one or more independently constructed named bodies in preserved order
    pub fn of_bodies(
        name: Key,
        first_body: PlannedBody,
        extra_bodies: Vec<PlannedBody>,
    ) -> Result<Self, super::ModelError> {
        let mut seen = BTreeSet::new();
        seen.insert(&first_body.name);
        for body in &extra_bodies {
            if !seen.insert(&body.name) {
                return Err(super::ModelError::Twice {
                    name: body.name.clone(),
                });
            }
        }
        Ok(Self {
            bodies: std::iter::once(first_body).chain(extra_bodies).collect(),
            ..Self::empty(name)
        })
    }

    /// A part built from a non-empty list of uniquely named bodies in preserved order
    pub fn new_bodies(name: Key, bodies: Vec<PlannedBody>) -> Result<Self, super::ModelError> {
        let mut iter = bodies.into_iter();
        let Some(first_body) = iter.next() else {
            return Err(super::ModelError::EmptyBodies(name));
        };
        Self::of_bodies(name, first_body, iter.collect())
    }

    /// Classic bodies in authored order. See also [Self::first_recipe].
    pub fn bodies(&self) -> impl Iterator<Item = &PlannedBody> {
        self.bodies.iter()
    }

    /// Number of bodies in the part (always at least 1)
    pub fn body_count(&self) -> usize {
        self.bodies.len() + self.recipes.len()
    }

    /// Whether this part contains more than one named body
    pub fn is_multi_body(&self) -> bool {
        self.body_count() > 1
    }

    /// The sole classic body. For a kernel recipe use [Self::first_recipe].
    pub fn single_body(&self) -> Option<&PlannedBody> {
        if let [body] = self.bodies.as_slice() {
            Some(body)
        } else {
            None
        }
    }

    /// Mutable reference to the sole classic body.
    pub fn single_body_mut(&mut self) -> Option<&mut PlannedBody> {
        if let [body] = self.bodies.as_mut_slice() {
            Some(body)
        } else {
            None
        }
    }

    /// The named body, if present
    pub fn body(&self, name: &Key) -> Option<&PlannedBody> {
        self.bodies().find(|own| own.name == *name)
    }

    /// Body names in their authored order
    pub fn body_names(&self) -> impl Iterator<Item = &Key> {
        self.bodies()
            .map(|own| &own.name)
            .chain(self.recipes.iter().map(|(name, _)| name))
    }

    /// Every step that has an id, also those of the tools inside classic bodies
    pub fn steps(&self) -> Vec<PartStep<'_>> {
        let classic = self.bodies().flat_map(|body| {
            let members = body.members().into_iter();
            members.map(|own| PartStep {
                body: &body.name,
                name: own.name,
                has_sketch: own.sketch.is_some(),
            })
        });
        let recipes = self.recipes().flat_map(|(body, recipe)| {
            let then = recipe.then.iter().map(|(name, _)| name);
            let names = std::iter::once(&recipe.name).chain(then);
            names.map(move |name| PartStep {
                body,
                name,
                has_sketch: false,
            })
        });
        classic.chain(recipes).collect()
    }

    /// Mutable iterator over all bodies in their authored order
    pub fn bodies_mut(&mut self) -> impl Iterator<Item = &mut PlannedBody> {
        self.bodies.iter_mut()
    }

    /// The solids from files, each with its body and the step that starts from it
    pub fn imported_solids(&self) -> impl Iterator<Item = (&Key, &Key, &Arc<Solid>)> {
        let bodies = self.bodies().filter_map(|body| match &body.first.work {
            FirstWork::Imported(solid) => Some((&body.name, &body.first.name, solid)),
            FirstWork::Pad { .. } | FirstWork::Mechanical(_) | FirstWork::Shape(_) => None,
        });
        let recipes = self.recipes();
        bodies.chain(recipes.filter_map(|(name, body)| Some((name, &body.name, body.imported()?))))
    }

    /// Whether any definition of the part has a solid from a file
    pub fn has_imported_solid(&self) -> bool {
        self.definitions()
            .any(|own| own.imported_solids().next().is_some())
    }

    /// The solids from files, to put others in their place
    pub fn imported_solids_mut(&mut self) -> impl Iterator<Item = (Key, Key, &mut Arc<Solid>)> {
        let bodies = self.bodies.iter_mut();
        let bodies = bodies.filter_map(|body| match &mut body.first.work {
            FirstWork::Imported(solid) => Some((body.name.clone(), body.first.name.clone(), solid)),
            FirstWork::Pad { .. } | FirstWork::Mechanical(_) | FirstWork::Shape(_) => None,
        });
        let recipes = self.recipes.iter_mut().filter_map(|(name, body)| {
            let first = body.name.clone();
            Some((name.clone(), first, body.imported_mut()?))
        });
        bodies.chain(recipes)
    }

    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        self.print
            .iter_mut()
            .flat_map(PlannedTransform::formulas_mut)
            .chain(
                self.place
                    .iter_mut()
                    .flat_map(PlannedTransform::formulas_mut),
            )
            .chain(self.manufacturing.formulas_mut())
            .chain(self.recipes.iter_mut().flat_map(|(_, w)| w.formulas_mut()))
            .chain(
                self.print_settings
                    .iter_mut()
                    .flat_map(super::PlannedPrintSettings::formulas_mut),
            )
            .chain(self.bodies.iter_mut().flat_map(PlannedBody::formulas_mut))
            .chain(self.split.iter_mut().flat_map(|own| own.formulas_mut()))
            .chain(self.arms.iter_mut().flat_map(|own| own.formulas_mut()))
            .collect()
    }

    pub(super) fn placement_driven(&self, parameters: &BTreeSet<Key>) -> bool {
        self.is_switched(parameters)
            || self
                .place
                .as_ref()
                .is_some_and(|motion| !driving(motion.sizes(), None).is_disjoint(parameters))
    }

    pub(super) fn driven_recipes<'a>(
        &'a self,
        parameters: &BTreeSet<Key>,
    ) -> Vec<(&'a Key, &'a Key)> {
        if self.is_switched(parameters) {
            let steps = self.steps().into_iter();
            return steps.map(|own| (own.body, own.name)).collect();
        }
        self.recipes()
            .filter_map(|(name, body)| {
                let changed = body
                    .clone()
                    .formulas_mut()
                    .into_iter()
                    .any(|f| !f.parameters().is_disjoint(parameters));
                changed.then_some((name, &body.name))
            })
            .collect()
    }

    /// Direct parameter references in the bodies and their printing instructions.
    pub fn parameters(&self) -> BTreeSet<Key> {
        let mut keys = BTreeSet::new();
        for (_, w) in &self.recipes {
            keys.extend(
                w.clone()
                    .formulas_mut()
                    .into_iter()
                    .flat_map(|f| f.parameters()),
            );
        }
        if let Some(split) = &self.split {
            let mut split = split.clone();
            keys.extend(split.formulas_mut().iter().flat_map(|own| own.parameters()));
        }
        keys.extend(self.bodies().flat_map(PlannedBody::parameters));
        for print in self.print.iter().chain(&self.place) {
            keys.extend(driving(print.sizes(), None));
        }
        keys.extend(self.manufacturing.formulas().flat_map(Formula::parameters));
        if let Some(settings) = &self.print_settings {
            keys.extend(settings.formulas().flat_map(Formula::parameters));
        }
        keys.extend(self.chosen_by().map(|(choice, _)| choice.clone()));
        keys
    }

    /// Whether the part or its printing instructions depend on this driver.
    pub fn affected_by(&self, parameters: &super::Parameters, driver: &Key) -> bool {
        !self.parameters().is_disjoint(&parameters.driven_by(driver))
    }

    /// Sketch equations across all bodies, with the name and provenance of each step
    pub fn constraints(&self) -> impl Iterator<Item = (&Key, Origin, &super::PlannedRule)> {
        self.bodies()
            .flat_map(PlannedBody::constraints)
            .chain(self.recipes().flat_map(|(_, body)| body.constraints()))
    }
}

impl FirstFeature {
    /// Where the knowledge about it comes from
    pub fn origin(&self) -> Origin {
        match self.work {
            FirstWork::Shape(_) => Origin::Authored,
            FirstWork::Imported(_) => Origin::Imported,
            FirstWork::Mechanical(_) => Origin::Authored,
            FirstWork::Pad { origin, .. } => origin.into(),
        }
    }

    pub(crate) fn sketch(&self) -> Option<&PlannedSketch> {
        match &self.work {
            FirstWork::Pad { sketch, .. } => Some(sketch),
            FirstWork::Shape(shape) => shape.sketch(),
            FirstWork::Imported(_) | FirstWork::Mechanical(_) => None,
        }
    }

    pub(crate) fn sizes(&self) -> Vec<Sized<'_>> {
        match &self.work {
            FirstWork::Pad { on, height, .. } => {
                let mut all = on.sizes();
                all.push(Sized::length("height", height));
                all
            }
            FirstWork::Mechanical(m) => m.sizes(),
            FirstWork::Shape(shape) => shape.sizes(),
            FirstWork::Imported(_) => Vec::new(),
        }
    }
}

impl PlannedFeature {
    pub(super) fn tool(&self) -> Option<&Operand> {
        match &self.work {
            Work::Boolean { tool, .. } => Some(tool),
            Work::Pattern(p) => p.tool(),
            _ => self
                .work
                .advanced()
                .and_then(super::PlannedAdvancedOp::tool),
        }
    }
    pub(crate) fn construction(&self) -> Option<&PlannedBody> {
        match self.tool() {
            Some(Operand::Construction(body)) => Some(body),
            _ => None,
        }
    }

    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match &mut self.work {
            Work::Pattern(pattern) => pattern.formulas_mut(),
            Work::Boolean { tool, .. } => tool.formulas_mut(),
            Work::Pad { on, sketch, height } => {
                let mut all = on.formulas_mut();
                all.extend(with_sketch(sketch, Some(height)));
                all
            }
            Work::Pocket { on, sketch, depth } => {
                let mut all = on.formulas_mut();
                all.extend(with_sketch(sketch, depth.formulas_mut()));
                all
            }
            Work::Move(by) => by.formulas_mut(),
            Work::Round { radius: own, .. } | Work::Chamfer { size: own, .. } => vec![own],
        }
    }

    pub(crate) fn sketch(&self) -> Option<&PlannedSketch> {
        match &self.work {
            Work::Pad { sketch, .. } | Work::Pocket { sketch, .. } => Some(sketch),
            Work::Pattern(_) | Work::Boolean { .. } | Work::Move(PlannedTransform::ShapeOp(_)) => {
                self.tool().and_then(Operand::sketch)
            }
            Work::Move(_) | Work::Round { .. } | Work::Chamfer { .. } => None,
        }
    }

    /// The sizes of the step itself (including datum plane formulas), without those of its sketch
    pub(crate) fn sizes(&self) -> Vec<Sized<'_>> {
        match &self.work {
            Work::Boolean { tool, .. } => tool.sizes(),
            Work::Pad { on, height, .. } => {
                let mut all = match on {
                    Support::Plane(plane) => plane.sizes(),
                    Support::Face(_) => Vec::new(),
                    Support::FaceOffset { offset, .. } => vec![Sized::length("offset", offset)],
                };
                all.push(Sized::length("height", height));
                all
            }
            Work::Pocket { on, depth, .. } => {
                let mut all = match on {
                    Support::Plane(plane) => plane.sizes(),
                    Support::Face(_) => Vec::new(),
                    Support::FaceOffset { offset, .. } => vec![Sized::length("offset", offset)],
                };
                all.extend(depth.sizes());
                all
            }
            Work::Pattern(pattern) => pattern.sizes(),
            Work::Move(by) => by.sizes(),
            Work::Round { radius, .. } => vec![Sized::length("radius", radius)],
            Work::Chamfer { size, .. } => vec![Sized::length("size", size)],
        }
    }

    /// The faces of earlier features that it needs
    pub fn faces(&self) -> Vec<&FaceName> {
        match &self.work {
            Work::Move(PlannedTransform::ShapeOp(op)) => op.faces(),
            Work::Pattern(_) | Work::Move(_) | Work::Boolean { .. } => Vec::new(),
            Work::Pad { on, .. } | Work::Pocket { on, .. } => match on {
                Support::Plane(_) => Vec::new(),
                Support::Face(face) | Support::FaceOffset { face, .. } => vec![face],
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
    own: impl IntoIterator<Item = &'a mut Formula>,
) -> Vec<&'a mut Formula> {
    let mut all = sketch.formulas_mut();
    all.extend(own);
    all
}

/// A step of a part
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartStep<'a> {
    /// The body that it makes
    pub body: &'a Key,
    /// Name within the body
    pub name: &'a Key,
    /// Whether it starts from a sketch of its own
    pub has_sketch: bool,
}

/// A construction step and the stage of the body that consumes it
#[derive(Clone, Copy, Debug)]
pub struct Member<'a> {
    /// Stage in the receiving body, shared by all steps of a compound tool
    pub stage: usize,
    /// Name within the body
    pub name: &'a Key,
    /// Source of the step
    pub origin: Origin,
    /// Profile for a step that has one
    pub sketch: Option<&'a PlannedSketch>,
}

impl PlannedBody {
    /// Express finite, single-prism cuts and joins as datum extrusions for CAD writers
    ///
    /// Keep intersections, compound tools and drills with a head explicit, as no extrusion has the
    /// step or the cone of a head. Resolve zero offsets against
    /// the current equations only on the writer's copy, so edits can break aliases
    pub(crate) fn extrusion_plan(
        &self,
        parameters: &Parameters,
        built: &super::RebuiltBody,
    ) -> Cow<'_, Self> {
        let mut plan = Cow::Borrowed(self);
        if let FirstWork::Pad { on, .. } = &self.first.work
            && on.has_zero_offset(parameters)
            && let FirstWork::Pad { on, .. } = &mut plan.to_mut().first.work
        {
            on.clear_offset();
        }
        if let FirstWork::Pad { height, .. } = &self.first.work
            && matches!(height.view(), super::FormulaExpr::PositiveLength(_))
            && let FirstWork::Pad { height, .. } = &mut plan.to_mut().first.work
        {
            *height = height.travel();
        }
        for (i, step) in self.then.iter().enumerate() {
            if let Work::Pocket {
                depth:
                    Depth::Drill {
                        depth: length,
                        head: PlannedDrillHead::Plain,
                    },
                ..
            } = &step.work
                && built.stock_below(i, &step.name)
                && let Work::Pocket { depth, .. } = &mut plan.to_mut().then[i].work
            {
                *depth = length.clone().map_or(Depth::Through, Depth::Blind);
            }
            if let Work::Boolean {
                op,
                tool: Operand::Prism { on, sketch, height },
            } = &step.work
            {
                if parameters.value_of(height).is_ok_and(|q| q.value < 0.) {
                    continue;
                }
                let mut plane = on.clone();
                if plane.has_zero_offset(parameters) {
                    plane.clear_offset();
                }
                let on = Support::Plane(plane);
                plan.to_mut().then[i].work = match op {
                    Boolean::Join => Work::Pad {
                        on,
                        sketch: sketch.clone(),
                        height: height.travel(),
                    },
                    Boolean::Cut => Work::Pocket {
                        on,
                        sketch: sketch.clone(),
                        depth: Depth::AlongNormal(height.travel()),
                    },
                    Boolean::Common => continue,
                };
            }
            if let Work::Pad { height, .. } = &step.work
                && matches!(height.view(), super::FormulaExpr::PositiveLength(_))
                && let Work::Pad { height, .. } = &mut plan.to_mut().then[i].work
            {
                *height = height.travel();
            }
            if let Work::Pad { on, .. } | Work::Pocket { on, .. } = &step.work
                && on.has_zero_offset(parameters)
                && let Work::Pad { on, .. } | Work::Pocket { on, .. } =
                    &mut plan.to_mut().then[i].work
            {
                on.clear_offset();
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
            FirstWork::Mechanical(m) => m.formulas_mut(),
            FirstWork::Pad {
                on, sketch, height, ..
            } => {
                let mut all = on.formulas_mut();
                all.extend(with_sketch(sketch, Some(height)));
                all
            }
            FirstWork::Shape(shape) => shape.formulas_mut(),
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
        let mut rules = Vec::new();
        self.collect_constraints(&mut rules);
        rules.into_iter()
    }

    /// The parameters that the sizes and sketches of its steps name
    pub fn parameters(&self) -> BTreeSet<Key> {
        let mut keys = driving(self.first.sizes(), self.first.sketch());
        for step in &self.then {
            if let Some(tool) = step.construction() {
                keys.extend(tool.parameters());
            }
            keys.extend(driving(step.sizes(), step.sketch()));
        }
        keys
    }

    /// Face names from stock that a driven operation can relocate.
    pub(super) fn moved_faces(&self, parameters: &BTreeSet<Key>) -> BTreeSet<String> {
        let last = self.then.iter().rposition(|step| {
            matches!(&step.work, Work::Move(by) if !driving(by.sizes(), None).is_disjoint(parameters))
        });
        let mut moved = last
            .map(|i| self.face_owners_through(i))
            .unwrap_or_default();
        for tool in self.then[last.map_or(0, |i| i + 1)..]
            .iter()
            .filter_map(PlannedFeature::construction)
        {
            moved.extend(tool.moved_faces(parameters));
        }
        moved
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

    /// The names that faces of the finished body can have
    pub(super) fn face_owners(&self) -> BTreeSet<String> {
        self.face_owners_through(self.then.len())
    }

    fn face_owners_through(&self, stage: usize) -> BTreeSet<String> {
        let mut all: BTreeSet<String> = self
            .members()
            .into_iter()
            .filter(|member| member.stage <= stage)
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
            FirstWork::Pad { .. } | FirstWork::Mechanical(_) | FirstWork::Shape(_) => Vec::new(),
        }
    }
}

impl Operand {
    pub(super) fn sizes(&self) -> Vec<Sized<'_>> {
        match self {
            Self::Shape(shape) => shape.sizes(),
            Self::Construction(_) => Vec::new(),
            Self::Mechanical(m) => m.sizes(),
            Self::Prism { on, height, .. } => {
                let mut all = on.sizes();
                all.push(Sized::length("height", height));
                all
            }
        }
    }
    fn sketch(&self) -> Option<&PlannedSketch> {
        match self {
            Self::Shape(shape) => shape.sketch(),
            Self::Prism { sketch, .. } => Some(sketch),
            _ => None,
        }
    }
    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Shape(shape) => shape.formulas_mut(),
            Self::Mechanical(m) => m.formulas_mut(),
            Self::Construction(body) => body.formulas_mut(),
            Self::Prism { on, sketch, height } => {
                let mut all = on.formulas_mut();
                all.extend(with_sketch(sketch, Some(height)));
                all
            }
        }
    }
}
