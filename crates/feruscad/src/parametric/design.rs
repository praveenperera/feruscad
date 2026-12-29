//! A solid or a whole design as one model

use std::collections::{BTreeMap, BTreeSet};

use feruscad_files::parametric::{
    Check, Formula, IntentKind, ItemId, Key, Limit, Measurement, ModelParts, Occurrence, Origin,
    Outcome, ParametricModel, PlannedMate, PlannedPart, PlannedRequirement, PlannedTransform,
    Purpose, Transfer,
};
use feruscad_kernel::Placement;

use super::expr::{CheckName, ParamScope, Scope};
use super::lower::{self, Lowered};
use super::sketch::Dimensions;
use super::{ParametricCapture, ParametricError as Error, SolidRecipe};
use super::{mates, rigid};
use crate::assembly::{Mating, PlacedBy};
use crate::group::RigidGroup;
use crate::input::Input;
use crate::part::{Make, Stock};
use crate::require::{PartRule, Rule};
use crate::{Body, Design, Move, Name, Part, PartFit, Requirement, Solid};

type Result<T> = std::result::Result<T, Error>;

impl Solid {
    /// Capture a single body for editing and rebuilding in the shared parametric model.
    /// Unsupported construction returns an error with the lost intent.
    ///
    /// A solid that a [`ParamScope`] has sizes for needs
    /// [`to_parametric_in`](Self::to_parametric_in)
    pub fn to_parametric(&self, name: &Name) -> Result<ParametricCapture> {
        capture(self.recipe(), name, None)
    }

    /// The same for a solid that is built from the parameters of a scope. The model has all of them,
    /// with their equations, and checks their ranges and guards after every edit
    pub fn to_parametric_in(&self, name: &Name, scope: &ParamScope) -> Result<ParametricCapture> {
        capture(self.recipe(), name, Some(scope.scope()))
    }
}

fn capture(root: &SolidRecipe, name: &Name, scope: Option<&Scope>) -> Result<ParametricCapture> {
    let name = key_of(name)?;
    let mut draft = Draft::new(scope);
    root.tag().within(scope)?;
    let lowered = lower::body(root, name.clone(), &mut draft.sizes)?;
    for why in lowered.omissions {
        draft.lose(About::Model, IntentKind::Features, why);
    }
    draft
        .parts
        .push(PlannedPart::from_body(name.clone(), lowered.body));
    draft.finish(name)
}

impl Design {
    /// The whole design as a model whose parameters can be edited without this program
    ///
    /// Its [`ParamScope`] gives the parameters, and their ranges and guards become requirements.
    /// Every part becomes a part at its place, with each of its bodies. The mates of
    /// [`with_assembly`](Self::with_assembly) place the parts again after an edit. The room and the
    /// volume that a part may have are measured again by every rebuild, and an edit takes back what was
    /// known about them. A part with a [`Relief`](crate::Relief) or with seams prints in another shape
    /// than the one in the model, so nothing there judges its limits. The same goes for the volume of a
    /// [reference part](Part::as_reference) of several bodies, which can share room. The model never says
    /// that a design is verified
    ///
    /// The turn of [`Part::with_print`] goes with its part. Anything else, such as fits, motions,
    /// filaments and other options for printing, is not in the model.
    /// Each of them is one of the [omissions](crate::PartialParametricCapture::omissions), so the
    /// capture is only partial then. The [`Printer`](crate::Printer) stays with the design
    ///
    /// The model follows sizes that go into a solid as a [`Dim`](crate::Dim). A plain length that was
    /// read out of a parameter or measured on a solid is a literal
    ///
    /// ```
    /// use feruscad::{Design, Formula, ParamScope, Part, Printer, Requirement, Solid, mm};
    ///
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut scope = ParamScope::new();
    /// let width = scope.declare("width", mm(40.0), mm(20.0)..=mm(80.0))?;
    /// let plate = Solid::block_dim(&width, &width / 2.0, mm(4.0), (mm(0.0), mm(0.0), mm(2.0)))?;
    /// let plate = Part::new("plate", &plate)?;
    /// let room = Requirement::fits_in(&plate, (mm(60.0), mm(60.0), mm(60.0)))?;
    /// let design = Design::new(&Printer::unmeasured(), vec![plate], vec![], vec![room])?;
    ///
    /// let model = design.with_parameters(&scope)?.to_parametric()?.into_complete().unwrap();
    /// let wider = model.with_parameter(width.key(), Formula::mm(50.0))?.rebuild()?;
    /// assert_eq!(wider.parts()[0].bounds().high.y, 12.5);
    /// # Ok(())
    /// # }
    /// ```
    pub fn to_parametric(&self) -> Result<ParametricCapture> {
        let Self {
            name,
            // what it says about gaps is in the solids already
            printer: _,
            parts,
            fits,
            requirements,
            inputs,
            rigid_groups,
            mating,
            parameters,
        } = self;
        let scope = parameters.as_deref();
        for part in parts {
            part.tag().within(scope)?;
        }
        if let Some(mating) = mating {
            mating.tag().within(scope)?;
        }
        let mut draft = Draft::new(scope);
        for part in parts {
            draft.part(part)?;
        }
        if let Some(mating) = mating {
            draft.mates(mating, parts)?;
        }
        for part in parts {
            let is_told = match mating {
                Some(mating) => mating.accounts_for(part),
                None => part.placed_by() == PlacedBy::Author,
            };
            if !is_told {
                let why = format!(
                    "part {}: the design does not have the mates that placed it. Give all mates at \
                     once with Design::with_assembly",
                    part.name()
                );
                draft.lose(
                    About::Occurrence(key_of(part.name())?),
                    IntentKind::Mates,
                    why,
                );
            }
        }
        for requirement in requirements {
            draft.requirement(requirement)?;
        }
        for fit in fits {
            draft.fit(fit);
        }
        for group in rigid_groups {
            draft.group(group);
        }
        for input in inputs {
            draft.input(input, scope);
        }
        draft.finish(key_of(name)?)
    }
}

pub(super) fn key_of(name: &Name) -> Result<Key> {
    Ok(name.as_str().replace('-', "_").parse()?)
}

/// What a loss is about, by the name that it gets in the model
pub(super) enum About {
    Model,
    Body { part: Key, body: Key },
    Occurrence(Key),
    Requirement(Key),
}

struct Loss {
    of: About,
    what: IntentKind,
    why: String,
}

impl Loss {
    fn transfer(self, model: Option<&ParametricModel>) -> Transfer {
        let id = model.and_then(|model| match &self.of {
            About::Model => None,
            About::Body { part, body } => model.body_id(part, body).map(ItemId::Body),
            About::Occurrence(name) => model.occurrence_id(name).map(ItemId::Occurrence),
            About::Requirement(name) => model.requirement_id(name).map(ItemId::Requirement),
        });
        Transfer {
            of: id.unwrap_or(ItemId::Model),
            what: self.what,
            origin: Origin::Authored,
            outcome: Outcome::Unsupported,
            why: self.why,
        }
    }
}

/// Names of one kind of thing in the model
#[derive(Default)]
pub(super) struct Names(BTreeSet<Key>);

impl Names {
    /// A name that no other one has
    pub fn free(&mut self, about: &str, tail: &str) -> Key {
        let about = about.replace('-', "_");
        let name = (1..)
            .map(|n| {
                let tail = match n {
                    1 => tail.to_owned(),
                    n => format!("{tail}_{n}"),
                };
                let room = Key::MOST - tail.len();
                let about: String = about.chars().take(room).collect();
                format!("{about}{tail}")
                    .parse()
                    .expect("the start of a key and a tail are a key")
            })
            .find(|name| !self.0.contains(name))
            .expect("a free number");
        self.0.insert(Key::clone(&name));
        name
    }
}

/// A model in the making
pub(super) struct Draft {
    pub sizes: Dimensions,
    parts: Vec<PlannedPart>,
    /// For each part in the model, where the faces of each of its bodies are
    pub faces: BTreeMap<Key, Vec<lower::Names>>,
    pub occurrences: Vec<Occurrence>,
    pub mates: Vec<PlannedMate>,
    requirements: Vec<PlannedRequirement>,
    /// How the design measures a part in another way than the model
    unlike: BTreeMap<Key, Unlike>,
    /// The names of requirements, also of those to come that nobody may take before
    names: Names,
    losses: Vec<Loss>,
}

impl Draft {
    fn new(scope: Option<&Scope>) -> Self {
        let mut draft = Self {
            sizes: Dimensions::of(scope),
            parts: Vec::new(),
            faces: BTreeMap::new(),
            occurrences: Vec::new(),
            mates: Vec::new(),
            requirements: Vec::new(),
            unlike: BTreeMap::new(),
            names: Names::default(),
            losses: Vec::new(),
        };
        let checks: Vec<_> = scope.into_iter().flat_map(Scope::checks).collect();
        // a name that somebody chose stays as it is
        let chosen = checks.iter().filter_map(|own| match &own.name {
            CheckName::Chosen(name) => Some(name.clone()),
            CheckName::Bound(..) => None,
        });
        draft.names = Names(chosen.collect());
        for own in checks {
            let name = match own.name {
                CheckName::Chosen(name) => name,
                CheckName::Bound(parameter, end) => draft.names.free(parameter.as_str(), end),
            };
            draft.requirements.push(PlannedRequirement {
                name,
                purpose: Purpose::Functional,
                reason: own.reason,
                check: own.check,
            });
        }
        draft
    }

    pub fn lose(&mut self, of: About, what: IntentKind, why: impl Into<String>) {
        self.losses.push(Loss {
            of,
            what,
            why: why.into(),
        });
    }

    fn requires(&mut self, about: &str, tail: &str, reason: String, check: Check) -> Key {
        let name = self.names.free(about, tail);
        self.requirements.push(PlannedRequirement {
            name: name.clone(),
            purpose: Purpose::Functional,
            reason,
            check,
        });
        name
    }

    /// A requirement that nothing in the model can judge
    fn requires_outside(&mut self, about: &str, tail: &str, reason: String, why: String) {
        let name = self.requires(about, tail, reason, Check::Outside);
        self.lose(About::Requirement(name), IntentKind::Requirements, why);
    }

    fn part(&mut self, part: &Part) -> Result<()> {
        let name = key_of(part.name())?;
        if self.parts.iter().any(|own| own.name == name) {
            return Err(Error::KeyCollision(name));
        }
        let bodies = part.bodies();
        let is_only = bodies.len() == 1;
        let told = |body: &Body| match is_only {
            true => format!("part {name}"),
            false => format!("part {name}, body {}", body.name()),
        };
        let before = self.sizes.clone();
        let mut lowered = Vec::with_capacity(bodies.len());
        for body in &bodies {
            let recipe = body.solid().recipe();
            match lower::body(recipe, key_of(body.name())?, &mut self.sizes) {
                Ok(own) => lowered.push(own),
                Err(Error::Unrepresentable { reason, .. }) => {
                    // without one of its bodies it would be another part
                    self.sizes = before;
                    let why = format!("{}: {reason}", told(body));
                    self.lose(About::Model, IntentKind::Features, why);
                    return Ok(());
                }
                Err(e) => return Err(e),
            }
        }
        let about = |own: &Lowered| About::Body {
            part: name.clone(),
            body: own.body.name.clone(),
        };
        for own in &lowered {
            for why in &own.omissions {
                self.lose(about(own), IntentKind::Features, why.as_str());
            }
        }
        let print = print_turn(part);
        for why in lost_making(part, print.is_some()) {
            let of = match &lowered[..] {
                [only] => about(only),
                _ => About::Occurrence(name.clone()),
            };
            self.lose(of, IntentKind::Requirements, format!("part {name}: {why}"));
        }
        for (own, body) in lowered.iter().zip(&bodies) {
            if let Some(why) = lost_look(body) {
                let why = format!("{}: {why}", told(body));
                self.lose(about(own), IntentKind::Requirements, why);
            }
        }
        let (planned, faces) = lowered.into_iter().map(|own| (own.body, own.faces)).unzip();
        let mut planned = PlannedPart::new_bodies(name.clone(), planned)?;
        planned.print = print;
        self.parts.push(planned);
        self.faces.insert(name.clone(), faces);
        if let Some(unlike) = Unlike::of(part) {
            self.unlike.insert(name.clone(), unlike);
        }
        self.place(part, name);
        Ok(())
    }

    fn mates(&mut self, mating: &Mating, parts: &[Part]) -> Result<()> {
        mates::lower(self, mating, parts)
    }

    fn place(&mut self, part: &Part, name: Key) {
        let place = Placement::new(part.place().0).unwrap_or_else(|e| {
            let why = format!("part {name}: it stays where it was modeled, as {e}");
            self.lose(About::Occurrence(name.clone()), IntentKind::Places, why);
            Placement::STILL
        });
        self.occurrences.push(Occurrence {
            name: name.clone(),
            part: name,
            place,
            is_held: true,
        });
    }

    /// Why nothing can judge a limit on a part, if that is so
    fn why_untold(&self, part: &Key, measurement: Measurement) -> Option<String> {
        if self.parts.iter().any(|own| own.name == *part) {
            self.unlike.get(part)?.why_untold(measurement)
        } else {
            Some("the part is not in the model".into())
        }
    }

    fn requirement(&mut self, requirement: &Requirement) -> Result<()> {
        let Some(PartRule { part, rule }) = requirement.rule() else {
            let kind = requirement.kind();
            let parts: Vec<&str> = requirement.names().into_iter().map(Name::as_str).collect();
            let about = parts.first().copied().unwrap_or("design");
            let reason = format!("{kind} of {}", parts.join(", "));
            let why = format!("{reason}: the model cannot check this kind of requirement");
            self.requires_outside(about, &format!("_{}", kind.replace(' ', "_")), reason, why);
            return Ok(());
        };
        let key = key_of(part)?;
        let limits = match *rule {
            Rule::FitsIn(room) => [
                ("_fits_in_x", Measurement::SizeX),
                ("_fits_in_y", Measurement::SizeY),
                ("_fits_in_z", Measurement::SizeZ),
            ]
            .into_iter()
            .zip(room)
            .map(|((tail, measurement), most)| {
                let size = most.get();
                let axis = &tail[tail.len() - 1..];
                (
                    tail,
                    format!("{part} is no larger than {size} along {axis}"),
                    measurement,
                    Limit::AtMost,
                    Formula::fixed(size),
                )
            })
            .collect(),
            Rule::VolumeAtMost(most) => vec![(
                "_volume_at_most",
                format!("{part} has no more material than {}", most.get()),
                Measurement::Volume,
                Limit::LessOrEqual,
                Formula::fixed(most.get()),
            )],
            Rule::VolumeAtLeast(least) => vec![(
                "_volume_at_least",
                format!("{part} has no less material than {}", least.get()),
                Measurement::Volume,
                Limit::GreaterOrEqual,
                Formula::fixed(least.get()),
            )],
            Rule::MassAtMost { limit, density: _ } => {
                let reason = format!("{part} weighs no more than {}", limit.get());
                let why = format!("{reason}: the model has no densities");
                self.requires_outside(part.as_str(), "_mass_at_most", reason, why);
                return Ok(());
            }
        };
        for (tail, reason, measurement, limit, size) in limits {
            if let Some(untold) = self.why_untold(&key, measurement) {
                let why = format!("{reason}: {untold}");
                self.requires_outside(part.as_str(), tail, reason, why);
            } else {
                let part_name = key.clone();
                let check = Check::Measured {
                    part: part_name,
                    measurement,
                    limit,
                    size,
                };
                self.requires(part.as_str(), tail, reason, check);
            }
        }
        Ok(())
    }

    fn fit(&mut self, fit: &PartFit) {
        let [first, second] = fit.sides().map(|side| side.item().name());
        let kind = fit.kind();
        let reason = format!("{kind} between {first} and {second}");
        let why = format!("{reason}: the model cannot check how parts fit");
        let tail = format!("_{}", kind.replace(' ', "_"));
        self.requires_outside(&format!("{first}_{second}"), &tail, reason, why);
    }

    fn group(&mut self, group: &RigidGroup) {
        let why = format!(
            "rigid group {}: the model does not bind {} together",
            group.name(),
            group.member_names().join(", ")
        );
        self.lose(About::Model, IntentKind::Mates, why);
    }

    fn input(&mut self, input: &Input, scope: Option<&Scope>) {
        let is_parameter = scope.is_some_and(|scope| {
            scope
                .declared()
                .any(|(name, _)| name.as_str() == input.name())
        });
        if !is_parameter {
            let why = format!("input {}: it is not a parameter of the scope", input.name());
            self.lose(About::Model, IntentKind::Equations, why);
        }
    }

    fn finish(self, name: Key) -> Result<ParametricCapture> {
        if self.parts.is_empty() {
            let transfers = self.losses.into_iter().map(|own| own.transfer(None));
            return Err(Error::Unrepresentable {
                reason: "no part of the design has an editable construction".into(),
                transfers: transfers.collect(),
            });
        }
        let mut model = ParametricModel::new(
            name,
            ModelParts {
                parameters: self.sizes.parameters()?,
                parts: self.parts,
                occurrences: self.occurrences,
                mates: self.mates,
                requirements: self.requirements,
                ..ModelParts::default()
            },
        )?;
        for loss in self.losses {
            let note = loss.transfer(Some(&model));
            model = model.with_note(note)?;
        }
        Ok(ParametricCapture::from_model(model))
    }
}

/// Why the model cannot judge limits on a part as a check of the design does
enum Unlike {
    /// It prints in another shape, which is about every limit
    Shape(&'static str),
    /// Nobody prints its bodies, of which there are so many. The design counts the room that they share
    /// once, and the model for each of them
    SharedRoom(usize),
}

impl Unlike {
    fn of(part: &Part) -> Option<Self> {
        match part.stock() {
            Stock::Printed(own) if matches!(own.make, Make::Split { .. }) => Some(Self::Shape(
                "the model has the part without the seams that split it",
            )),
            Stock::Printed(own) if own.options.relief.is_some() => Some(Self::Shape(
                "the model has the part without its first-layer relief",
            )),
            Stock::Printed(_) => None,
            Stock::Reference(_) => {
                let bodies = part.bodies().len();
                (bodies > 1).then_some(Self::SharedRoom(bodies))
            }
        }
    }

    fn why_untold(&self, measurement: Measurement) -> Option<String> {
        match (self, measurement) {
            (Self::Shape(lacks), _) => Some((*lacks).into()),
            (Self::SharedRoom(bodies), Measurement::Volume) => Some(format!(
                "its {bodies} bodies can share room, which the model would count for each of them"
            )),
            (Self::SharedRoom(_), _) => None,
        }
    }
}

/// The turn for the bed that somebody chose, if the model can hold it
///
/// One that lays a named face on the bed follows from the face, so its numbers are not what was asked
fn print_turn(part: &Part) -> Option<PlannedTransform> {
    let Stock::Printed(own) = part.stock() else {
        return None;
    };
    let options = &own.options;
    if options.bed.is_some() || options.print == Move::NONE {
        return None;
    }
    rigid::fixed(Placement::new(options.print.0).ok()?)
}

/// What a part has beside its bodies, its place and a turn for the bed that the model has
fn lost_making(part: &Part, has_print: bool) -> Vec<String> {
    let mut lost = Vec::new();
    match part.stock() {
        Stock::Printed(own) => {
            if let Make::Split { prints, .. } = &own.make {
                lost.push("it is whole in the model, without the seams that split it".into());
                if !prints.is_empty() {
                    lost.push("the model does not turn its pieces for the bed".into());
                }
            }
            let options = own.options.chosen_for_printing();
            let options = options.filter(|&name| !(has_print && name == "print"));
            lost.extend(options.map(|name| format!("the model has no option `{name}`")));
        }
        Stock::Reference(own) => {
            lost.push("the model does not know that nobody prints it".into());
            if own.has_own_color() {
                lost.push("the model has no color for it".into());
            }
        }
    }
    lost
}

/// What a body has beside its shape
fn lost_look(body: &Body) -> Option<&'static str> {
    if body.has_painted_faces() {
        Some("the model has no filaments for its faces")
    } else if !body.filaments().is_empty() {
        Some("the model has no filament for it")
    } else {
        None
    }
}
