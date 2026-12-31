//! A solid or a whole design as one model

mod procedure;

use std::collections::{BTreeMap, BTreeSet};

use feruscad_files::parametric::{
    AssemblyCheck, Check, FitClass, Formula, HeldFit, IntentKind, ItemId, Key, Limit, Measurement,
    ModelParts, Occurrence, Origin, Outcome, ParametricModel, PlannedDirection, PlannedMate,
    PlannedPart, PlannedRequirement, PlannedTransform, Purpose, Transfer, WallMeasure, WallTarget,
};
use feruscad_kernel::Placement;

use super::expr::{CheckName, ParamScope, Scope};
use super::lower::{self, Lowered};
use super::sketch::{Dimensions, exact};
use super::{ParametricCapture, ParametricError as Error, SolidRecipe};
use super::{mates, rigid};
use crate::assembly::{Mating, PlacedBy};
use crate::group::RigidGroup;
use crate::input::Input;
use crate::part::{Make, Stock};
use crate::require::{FitRule, GAP_WITHIN, PartRule, Rule};
use crate::{AssemblyOrder, Direction, Gap, Point3, Sides};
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
    draft.parts.push(lowered.part);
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
    /// Choices retain their lookup tables and calibrated printer gaps. At the solved places
    /// the model checks closest clearances, calibrated fits (including pulls), contact,
    /// standalone fastener installations, ordered insertions, driver access, removal and
    /// two-part clearance sweeps along a straight slide from rest.
    /// Print orientation, supports, brim policy, piece count, plate and spot, overhang,
    /// contact, reach and body gap limits and explicit relief go with the part. Other motions,
    /// filaments and unsupported print options stay outside the model.
    /// Each of them is one of the [omissions](crate::PartialParametricCapture::omissions), so the
    /// capture is only partial then. The printer calibration is retained for hole and gap rules.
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
            printer,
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
        draft.sizes.printer = Some(printer.clone());
        for part in parts {
            let selected = fits.iter().any(|fit| {
                matches!(fit.rule, FitRule::LineToLine { .. }) && fit.parts().contains(&part.name())
            });
            draft.part(part, selected)?;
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
            draft.requirement(requirement, fits, parts)?;
        }
        for fit in fits {
            fit.tag().within(scope)?;
            draft.fit(fit, parts)?;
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
    // These checks register their mode on the final parameter set.
    clearances: Vec<(Key, String, [Key; 2], Clearance)>,
}

enum Clearance {
    Fit(Key, Option<[Formula; 3]>),
    Sweep([Formula; 3], Formula),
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
            clearances: Vec::new(),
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

    fn part(&mut self, part: &Part, selected: bool) -> Result<()> {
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
        // classic features and kernel recipes do not mix in one part
        let is_recipe = |own: &Lowered| own.part.wave2e_body().is_some();
        let recipes = lowered.iter().filter(|own| is_recipe(own)).count();
        if recipes != 0 && recipes != lowered.len() {
            let mixed = lowered.iter().position(is_recipe).map(|n| told(&bodies[n]));
            let why = format!(
                "{}: this construction requires a single-body part, or others of its kind beside it",
                mixed.unwrap_or_default()
            );
            self.sizes = before;
            self.lose(About::Model, IntentKind::Features, why);
            return Ok(());
        }
        let about = |own: &Lowered| About::Body {
            part: name.clone(),
            body: own.name.clone(),
        };
        for own in &lowered {
            for why in &own.omissions {
                self.lose(about(own), IntentKind::Features, why.as_str());
            }
        }
        let print = print_turn(part);
        let settings = super::mechanical::print_settings(part, &mut self.sizes);
        let split = if selected
            && let Stock::Printed(own) = part.stock()
            && let Make::Split { seams, .. } = &own.make
            && let [body] = &lowered[..]
            && let Some(base) = body.part.single_body()
        {
            split_recipe(&name, base, seams)?
        } else {
            None
        };
        for why in lost_making(part, print.is_some(), settings.as_ref(), split.is_some()) {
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
        let (mut planned, faces) = if is_only {
            let own = lowered.pop().unwrap();
            (own.part, vec![own.faces])
        } else if recipes != 0 {
            let (planned, faces) = lowered
                .into_iter()
                .filter_map(|own| {
                    let body = own.part.wave2e_body()?.clone();
                    Some(((own.name, body), own.faces))
                })
                .unzip();
            (PlannedPart::from_recipes(name.clone(), planned)?, faces)
        } else {
            let (planned, faces) = lowered
                .into_iter()
                .map(|own| (own.part.single_body().unwrap().clone(), own.faces))
                .unzip();
            (PlannedPart::new_bodies(name.clone(), planned)?, faces)
        };
        if let Some(split) = split {
            planned = split;
        }
        planned.name = name.clone();
        planned.reference = part.is_reference();
        planned.print = print;
        planned.print_settings = settings;
        super::mechanical::manufacturing(&mut planned, part, &mut self.sizes)?;
        let unlike = planned
            .planned_split()
            .and_then(|split| split.pin_fits())
            .map(Unlike::Split)
            .or_else(|| Unlike::of(part));
        self.parts.push(planned);
        self.faces.insert(name.clone(), faces);
        if let Some(unlike) = unlike {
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

    fn requirement(
        &mut self,
        requirement: &Requirement,
        fits: &[PartFit],
        parts: &[Part],
    ) -> Result<()> {
        let Some(PartRule { part, rule }) = requirement.rule() else {
            if let Some(([fixed, moving], travel, gap)) = requirement
                .motion()
                .and_then(|m| m.straight_clearance(fits))
            {
                let placed = |name| Name::new(name).ok().and_then(|n| self.placed(&n).ok());
                if let (Some(a), Some(b)) = (placed(fixed), placed(moving)) {
                    let name = self
                        .names
                        .free(&format!("{fixed}_{moving}"), "_keeps_clear");
                    let travel = [travel.x, travel.y, travel.z].map(Formula::mm);
                    self.clearances.push((
                        name,
                        format!("{moving} keeps clear of {fixed}"),
                        [a, b],
                        Clearance::Sweep(travel, Formula::mm(gap.in_mm())),
                    ));
                    return Ok(());
                }
            }
            if let Some(independent) = requirement.independent() {
                self.requires(
                    "design",
                    "_independent_parts",
                    independent.reason().to_owned(),
                    Check::IndependentParts,
                );
                return Ok(());
            }
            if let Some(install) = requirement.fastener() {
                let head = install.stack()[0].as_str();
                let reason = format!("{} seated on {head}", install.fastener());
                let check = self.fastener(install, parts);
                self.placed_check(head, requirement.kind(), reason, check);
                return Ok(());
            }
            let kind = requirement.kind();
            let parts: Vec<&str> = requirement.names().into_iter().map(Name::as_str).collect();
            let about = parts.first().copied().unwrap_or("design");
            let reason = match parts.is_empty() {
                true => kind.to_owned(),
                false => format!("{kind} of {}", parts.join(", ")),
            };
            let check = match requirement.order() {
                Some(order) => self.order(order, fits),
                None => Err("the model cannot check this kind of requirement"),
            };
            self.placed_check(about, kind, reason, check);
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

    fn placed_check(&mut self, about: &str, kind: &str, reason: String, check: PlacedCheck) {
        let tail = format!("_{}", kind.replace(' ', "_"));
        match check {
            Ok(check) => {
                self.requires(about, &tail, reason, check);
            }
            Err(detail) => {
                let why = format!("{reason}: {detail}");
                self.requires_outside(about, &tail, reason, why);
            }
        }
    }

    /// Rebuilt::placed uses part keys only when the model has no occurrences.
    fn placed(&self, part: &Name) -> std::result::Result<Key, &'static str> {
        self.placed_target(part, false)
    }

    fn placed_target(&self, part: &Name, numbered: bool) -> std::result::Result<Key, &'static str> {
        let key = key_of(part).map_err(|_| "invalid part name")?;
        if !self.faces.contains_key(&key) {
            return Err("the part is not in the model");
        }
        match (numbered, self.unlike.get(&key)) {
            (true, Some(Unlike::Split(_))) | (false, None) => {}
            (true, _) => return Err("the split joint cannot be replayed for a numbered fit"),
            (false, Some(_)) => {
                return Err("the part has a different printed shape or overlapping bodies");
            }
        }
        if self.occurrences.is_empty() {
            return Ok(key);
        }
        let mut occurrences = self.occurrences.iter().filter(|own| own.part == key);
        let Some(only) = occurrences.next() else {
            return Err("missing occurrence");
        };
        if occurrences.next().is_some() {
            return Err("ambiguous occurrence");
        }
        if self.losses.iter().any(|loss| match loss.what {
            IntentKind::Mates if matches!(loss.of, About::Model) => true,
            IntentKind::Mates | IntentKind::Places => {
                matches!(&loss.of, About::Occurrence(name) if *name == only.name)
            }
            _ => false,
        }) {
            return Err("the model cannot recover the placement after edits");
        }
        Ok(only.name.clone())
    }

    fn fit(&mut self, fit: &PartFit, parts: &[Part]) -> Result<()> {
        let [first, second] = fit.sides().map(|side| side.item().name());
        let kind = fit.kind();
        let reason = format!("{kind} between {first} and {second}");
        let about = format!("{first}_{second}");
        let dim = fit.dimensions.as_deref().and_then(|d| d.gap.as_ref());
        let calibrated = match (dim, fit.rule) {
            (Some(gap), _) => self.sizes.calibrated(&exact(gap)),
            (_, FitRule::Press { .. }) => Some(self.sizes.printer_gap(crate::Fit::Press)?),
            (
                _,
                FitRule::Clearance {
                    gap: Gap::Fit(class),
                    ..
                }
                | FitRule::OfClass { class, .. },
            ) => Some(self.sizes.printer_gap(class)?),
            _ => None,
        };
        let mut pin_fits = Vec::new();
        if matches!(fit.rule, FitRule::LineToLine { .. }) {
            for side in fit.sides() {
                if side.item().which() == crate::item::Which::Whole {
                    continue;
                }
                let key = key_of(side.part())?;
                if let Some(Unlike::Split(fits)) = self.unlike.get(&key) {
                    for &pin in fits {
                        if !pin_fits.contains(&pin) {
                            pin_fits.push(pin);
                        }
                    }
                }
            }
        }
        let round = matches!(
            fit.rule,
            FitRule::LineToLine {
                in_round_hole: true,
                ..
            }
        );
        let allowance = if round || pin_fits.iter().any(|(_, up)| *up) {
            let reference = Formula::mm(2.);
            let hole = self.sizes.printer_rule(
                "fit_hole",
                super::expr::PrinterRule::Hole(reference.clone()),
            )?;
            Some((Formula::of(&hole) - reference) / 2.)
        } else {
            None
        };
        let mut joint_gaps = Vec::new();
        for (class, upright) in pin_fits {
            let fit_class = match class {
                FitClass::Press => crate::Fit::Press,
                FitClass::Snug => crate::Fit::Snug,
                FitClass::Sliding => crate::Fit::Sliding,
                FitClass::Loose => crate::Fit::Loose,
            };
            let mut gap = Formula::of(&self.sizes.printer_gap(fit_class)?);
            if upright {
                gap = gap + allowance.clone().expect("upright hole allowance");
            }
            joint_gaps.push((class, upright, gap));
        }
        let allowance = allowance.filter(|_| round);
        let check = self.fit_check(fit, parts, calibrated.as_ref(), allowance, joint_gaps);
        if let (Some(key), Ok(Check::Clearance { within, .. }), FitRule::Clearance { .. }) =
            (&calibrated, &check, fit.rule)
        {
            // a calibrated fit meets line to line on a printer that needs no gap, and a clearance never does
            let room = Check::Formula {
                left: Formula::of(key) - within.clone(),
                limit: Limit::GreaterOrEqual,
                right: Formula::mm(LEAST_ROOM),
            };
            let reason = format!("{reason} tells the gap from contact");
            self.requires(&about, "_clearance_room", reason, room);
        }
        if let (
            Some(key),
            Ok(Check::Clearance {
                between,
                within,
                pulled,
                ..
            }),
        ) = (calibrated, &check)
            && *within == Formula::mm(GAP_WITHIN)
        {
            let name = self.names.free(&about, "_fit_of");
            self.clearances.push((
                name,
                reason,
                between.clone(),
                Clearance::Fit(key, pulled.clone()),
            ));
        } else {
            self.placed_check(&about, kind, reason, check);
        }
        Ok(())
    }

    fn fit_check(
        &self,
        fit: &PartFit,
        parts: &[Part],
        calibrated: Option<&Key>,
        allowance: Option<Formula>,
        joint_gaps: Vec<(FitClass, bool, Formula)>,
    ) -> PlacedCheck {
        if !matches!(fit.rule, FitRule::LineToLine { .. })
            && fit.sides().iter().any(|side| {
                side.inside().is_some() || side.item().which() != crate::item::Which::Whole
            })
        {
            return Err("the fit names a body, piece or pin instead of a whole part");
        }
        let [first, second] = fit.sides().map(|side| {
            self.placed_target(
                side.part(),
                side.item().which() != crate::item::Which::Whole,
            )
        });
        let (first, second) = (first?, second?);
        if fit
            .sides()
            .into_iter()
            .filter(|side| {
                calibrated.is_some()
                    || (!joint_gaps.is_empty() && side.item().which() != crate::item::Which::Whole)
            })
            .filter_map(|side| parts.iter().find(|part| part.name() == side.part()))
            .flat_map(Part::bodies)
            .any(|body| body.filament().is_some())
        {
            return Err("the model lacks the filament data that determines how parts fit");
        }
        let d = fit.dimensions.as_deref();
        let tolerance = |value: crate::Length| {
            d.and_then(|d| d.within.as_ref())
                .map_or_else(|| Formula::mm(value.in_mm()), exact)
        };
        let (gap, within, pull) = match fit.rule {
            FitRule::Clearance {
                in_round_hole: true,
                ..
            }
            | FitRule::OfClass {
                in_round_hole: true,
                ..
            }
            | FitRule::Press {
                in_round_hole: true,
                ..
            } => return Err("in_round_hole needs the printer's hole allowance"),
            FitRule::Clearance { sides, .. } | FitRule::OfClass { sides, .. }
                if sides != Sides::Closest =>
            {
                return Err("on_sides requires directional measurements");
            }
            FitRule::Clearance {
                gap, within, pull, ..
            } => (gap, tolerance(within.gap()), pull),
            FitRule::OfClass {
                class,
                within,
                pull,
                ..
            } => (Gap::Fit(class), tolerance(within.gap()), pull),
            FitRule::LineToLine { within, sides, .. } => {
                use crate::item::Which;
                let targets = fit
                    .sides()
                    .map(|side| match (side.inside(), side.item().which()) {
                        (Some(p), _) => WallTarget::Body(Box::new(
                            [p.x, p.y, p.z].map(|v| Formula::mm(v.in_mm())),
                        )),
                        (_, Which::Whole) => WallTarget::Whole,
                        (_, Which::Piece(n)) => WallTarget::Piece(n),
                        (_, Which::Pin(n)) => WallTarget::Pin(n),
                    });
                let measure = match sides {
                    Sides::Closest => WallMeasure::Closest,
                    Sides::Around(d) => WallMeasure::Around(direction(d)),
                    Sides::Along(d) => WallMeasure::Along(direction(d)),
                };
                return Ok(AssemblyCheck::Held {
                    between: [first, second],
                    fit: HeldFit::LineToLine {
                        targets,
                        joint_gaps,
                        measure,
                        allowance,
                        within: tolerance(within.gap()),
                    },
                }
                .into());
            }
            FitRule::Press { pull, .. } => {
                (Gap::Fit(crate::Fit::Press), Formula::mm(GAP_WITHIN), pull)
            }
            FitRule::RestsOn(options) => {
                return Ok(Check::RestsOn {
                    upper: first,
                    lower: second,
                    down: direction(options.down),
                    within: tolerance(options.within),
                });
            }
            FitRule::PressBy {
                overlap,
                within,
                in_round_hole: false,
            } => {
                use feruscad_files::parametric::{AssemblyCheck, HeldFit};
                return Ok(AssemblyCheck::Held {
                    between: [first, second],
                    fit: HeldFit::Press {
                        overlap: Formula::fixed(overlap.get()),
                        within: tolerance(within.gap()),
                    },
                }
                .into());
            }
            FitRule::PressBy { .. } => {
                return Err("in_round_hole needs the printer's hole allowance");
            }
            FitRule::Seats => return Err("seats require contact on multiple sides"),
        };
        let gap = if let Some(key) = calibrated {
            Formula::of(key)
        } else if let Some(dim) = d.and_then(|d| d.gap.as_ref()) {
            exact(dim)
        } else if let Gap::Exact(size) = gap {
            Formula::mm(size.gap().in_mm())
        } else {
            return Err("the fit has no printer calibration");
        };
        let pulled = match d.and_then(|d| d.pull.as_ref()) {
            Some(by) => Some([exact(&by.x), exact(&by.y), exact(&by.z)]),
            None if pull == Point3::ORIGIN => None,
            None => Some([pull.x, pull.y, pull.z].map(|v| Formula::mm(v.in_mm()))),
        };
        Ok(Check::Clearance {
            between: [first, second],
            gap,
            within,
            pulled,
        })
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
        let mut parameters = self.sizes.parameters()?;
        let mut requirements = self.requirements;
        for (name, reason, between, mode) in self.clearances {
            let mut requirement = match mode {
                Clearance::Fit(gap, pulled) => parameters.fit_of(name, between, gap, pulled)?,
                Clearance::Sweep(travel, gap) => {
                    parameters.keeps_clear(name, between, travel, gap)?
                }
            };
            requirement.reason = reason;
            requirements.push(requirement);
        }
        let mut model = ParametricModel::new(
            name,
            ModelParts {
                parameters,
                parts: self.parts,
                occurrences: self.occurrences,
                mates: self.mates,
                requirements,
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

/// The least that a clearance has to be larger than its allowed error, as the SDK rounds it, in mm
const LEAST_ROOM: f64 = 0.5e-6;

type PlacedCheck = std::result::Result<Check, &'static str>;

pub(super) fn direction(way: Direction) -> PlannedDirection {
    if let Some(axis) = rigid::cardinal(way.0) {
        return PlannedDirection::Cardinal(axis);
    }
    let v = way.0.vector();
    PlannedDirection::Vector([v.x, v.y, v.z].map(Formula::mm))
}

/// Why the model cannot judge limits on a part as a check of the design does
enum Unlike {
    /// It prints in another shape, which is about every limit
    Shape(&'static str),
    /// Only numbered pieces and pins can be measured, using these joint fits.
    Split(Vec<(FitClass, bool)>),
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
            (Self::Split(_), _) => Some("a split part has no single printed shape".into()),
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

/// Preserve seam locations and joint sizes for numbered fit selectors.
fn split_recipe(
    name: &Key,
    base: &feruscad_files::parametric::PlannedBody,
    seams: &[crate::Seam],
) -> Result<Option<PlannedPart>> {
    use feruscad_files::parametric::{
        CurvedSolid, Operand, Picked, PlannedPlane, PlannedSeam, PlannedSeams, PlannedSplit,
        SeamJoint, SurfaceSolid, Wave2EBody,
    };
    let mut list = Vec::new();
    for seam in seams {
        let joint = match seam.joint() {
            crate::Joint::Flat => SeamJoint::Flat,
            crate::Joint::Pins(p) => {
                let Gap::Fit(class) = p.gap else {
                    return Ok(None);
                };
                let gap = match class {
                    crate::Fit::Press => FitClass::Press,
                    crate::Fit::Snug => FitClass::Snug,
                    crate::Fit::Sliding => FitClass::Sliding,
                    crate::Fit::Loose => FitClass::Loose,
                };
                SeamJoint::Pins {
                    diameter: Formula::mm(p.diameter.in_mm()),
                    depth: Formula::mm(p.depth.in_mm()),
                    count: Formula::number(p.count as f64),
                    wall: Formula::mm(p.wall.in_mm()),
                    gap,
                    upright_holes: p.upright_holes,
                    fixed: p.fixed,
                }
            }
            _ => return Ok(None),
        };
        let plane = seam.plane();
        let at = plane.origin();
        let plane = PlannedPlane::facing(
            [at.x, at.y, at.z].map(|v| Formula::mm(v.in_mm())),
            direction(plane.normal()),
        )
        .with_x(direction(Direction(plane.0.x())));
        list.push(PlannedSeam {
            plane,
            joint: Picked::always(joint),
        });
    }
    let Ok(split) = PlannedSplit::new(PlannedSeams::Listed(list)) else {
        return Ok(None);
    };
    let whole = SurfaceSolid::Stock(Box::new(Operand::Construction(Box::new(base.clone()))));
    let solid = SurfaceSolid::Curved(Box::new(CurvedSolid::Split {
        whole: Box::new(whole),
        split: Box::new(split),
    }));
    let label = (1..)
        .map(|n| format!("split_{n}").parse::<Key>().expect("split label"))
        .find(|name| base.first.name != *name && base.then.iter().all(|step| step.name != *name))
        .expect("a free feature name");
    let body = Wave2EBody {
        name: label,
        first: PlannedPart::surface_solid(Box::new(solid)),
        then: vec![],
    };
    Ok(Some(PlannedPart::from_recipes(
        name.clone(),
        vec![(base.name.clone(), body)],
    )?))
}

/// What a part has beside its bodies, its place and a turn for the bed that the model has
fn lost_making(
    part: &Part,
    has_print: bool,
    settings: Option<&feruscad_files::parametric::PlannedPrintSettings>,
    has_split: bool,
) -> Vec<String> {
    let mut lost = Vec::new();
    match part.stock() {
        Stock::Printed(own) => {
            if let Make::Split { prints, .. } = &own.make {
                if !has_split {
                    lost.push("it is whole in the model, without the seams that split it".into());
                }
                if !prints.is_empty() {
                    lost.push("the model does not turn its pieces for the bed".into());
                }
            }
            // A named bed face determines the turn. Report the missing face once,
            // without treating its derived turn as a separate authored option.
            let has_turn = has_print || own.options.bed.is_some();
            let options = own.options.chosen_for_printing();
            let options = options.filter(|&name| {
                !(has_turn && name == "print" || super::mechanical::represented(settings, name))
            });
            lost.extend(options.map(|name| format!("the model has no option `{name}`")));
        }
        Stock::Reference(own) => {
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
