//! Named parts, how they fit and what they have to hold

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use crate::assembly::{Mated, Mating};
use crate::digest::{Digest, Digester, MARK};
use crate::fault::{Fault, FaultCode, InStep, Result};
use crate::filament::Filament;
use crate::group::RigidGroup;
use crate::input::Input;
use crate::motion::rule::is_equal;
use crate::name::Name;
use crate::parametric::{ParamScope, Scope};
use crate::part::{Body, Part, Stock};
use crate::place::Move;
use crate::print::is_free_name;
use crate::printer::Printer;
use crate::require::{PartFit, Question, Requirement};

/// Named parts of a finished object, for one printer
///
/// Files list the parts by plate, and then in the order of `parts`. [`Design::verify`] is the way
/// to files
#[derive(Clone, Debug)]
pub struct Design {
    pub(crate) name: Name,
    pub(crate) printer: Printer,
    pub(crate) parts: Vec<Part>,
    pub(crate) fits: Vec<PartFit>,
    pub(crate) requirements: Vec<Requirement>,
    /// With one for each declared parameter, of the same value
    pub(crate) inputs: Vec<Input>,
    pub(crate) rigid_groups: Vec<RigidGroup>,
    /// Each part of the assembly is one of `parts` in the same place
    pub(crate) mating: Option<Arc<Mating>>,
    /// All parts with parameters have those of this scope
    pub(crate) parameters: Option<Arc<Scope>>,
    /// Only for the note about a missing order, so the digest does not cover it
    pub(crate) order_at: Option<String>,
}

impl Design {
    /// Puts parts together, with the fits between them and what else has to hold
    ///
    /// At least one part prints, and any number of others are [`Part::reference`] parts. Names are
    /// unique, also beside those that the pieces of a split part have, a slot stands for one filament,
    /// and every fit and requirement is about a part of this design. A motion has a part of this
    /// design, and all of its parts with such a name are the same solids. Clearances and gaps between pieces printed together are large enough
    /// on this printer with these filaments to tell them from contact. Each question is asked once: a part has one
    /// limit of each kind, and two parts have one gap for each way that the second one is pulled, so
    /// that every answer has a name of its own
    pub fn new(
        printer: &Printer,
        parts: Vec<Part>,
        fits: Vec<PartFit>,
        requirements: Vec<Requirement>,
    ) -> Result<Self> {
        if parts.is_empty() {
            return Err(Fault::new(FaultCode::BadCount, "design", "it has no parts"));
        }
        if parts.iter().all(Part::is_reference) {
            let reason = "all of its parts are reference parts, so there is nothing to print";
            let fault = Fault::new(FaultCode::BadCount, "design", reason);
            return Err(fault.hint("add a part that prints. An assembly checks places without one"));
        }
        let names = part_names(&parts)?;
        let mut slots: BTreeMap<u32, (&Name, Filament)> = BTreeMap::new();
        for part in &parts {
            for filament in part.bodies().iter().flat_map(Body::filaments) {
                let (owner, known) = slots
                    .entry(filament.slot())
                    .or_insert_with(|| (part.name(), filament.clone()));
                if known != filament {
                    let place = if *owner == part.name() {
                        "another body of it".into()
                    } else {
                        format!("part {owner}")
                    };
                    let reason = format!(
                        "slot {} has another name or color in {place}: it is {} there, and {} here",
                        filament.slot(),
                        known.told(),
                        filament.told()
                    );
                    let subject = format!("part {}", part.name());
                    let fault = Fault::new(FaultCode::BadSlot, subject, reason);
                    return Err(fault.hint("a slot stands for one filament in all of a design"));
                }
            }
        }
        let wanted = fits
            .iter()
            .flat_map(PartFit::parts)
            .chain(requirements.iter().flat_map(Requirement::names));
        for name in wanted {
            if !names.contains(name) {
                let fault = Fault::new(
                    FaultCode::UnknownPart,
                    format!("part {name}"),
                    "a fit or a requirement is about it, and the design has no such part",
                );
                return Err(fault.hint(format!("the parts are {}", listed(&parts))));
            }
        }
        let mut resolved = Vec::with_capacity(fits.len());
        for fit in &fits {
            resolved.push(fit.is_about(&parts)?);
            fit.check_seat(&parts)?;
            let bodies: Vec<Body> = parts
                .iter()
                .filter(|p| fit.parts().contains(&p.name()))
                .flat_map(Part::bodies)
                .collect();
            let filaments = bodies.iter().map(Body::filament);
            fit.resolved(printer, printer.bias_for(filaments))?;
        }
        for part in &parts {
            if let Stock::Printed(own) = part.stock() {
                own.options
                    .gap_apart(part.name(), &part.bodies(), printer)?;
            }
        }
        let apart = requirements.iter().filter_map(Requirement::independent);
        let orders = requirements.iter().filter_map(Requirement::order);
        let refused = match (apart.count(), orders.count()) {
            (0, _) | (1, 0) => None,
            (1, _) => Some("it has an assembly order, and says that its parts never go together"),
            _ => Some("it says twice that its parts never go together"),
        };
        if let Some(reason) = refused {
            let fault = Fault::new(FaultCode::BadOptions, "design", reason);
            return Err(fault.hint("keep one `assembly_order` or one `independent_parts`"));
        }
        let mut questions = HashSet::new();
        for (fit, sides) in fits.iter().zip(&resolved) {
            ask_once(&mut questions, fit.question(sides))?;
        }
        for requirement in &requirements {
            for key in requirement.bind(&parts, &fits, &[])? {
                ask_once(&mut questions, key.into())?;
            }
        }
        Ok(Self {
            name: Name::new("design")?,
            printer: printer.clone(),
            parts,
            fits,
            requirements,
            inputs: Vec::new(),
            rigid_groups: Vec::new(),
            mating: None,
            parameters: None,
            order_at: None,
        })
    }

    /// The same with a name for its file with all plates, in place of `design`
    pub fn with_name(self, name: &str) -> Result<Self> {
        let name = Name::new(name)?;
        if !is_free_name(name.as_str()) {
            let reason = "a file of each design has this name already";
            return Err(Fault::new(
                FaultCode::BadName,
                format!("design {name}"),
                reason,
            ));
        }
        Ok(Self { name, ..self })
    }

    /// The same with the sizes and files that it was made with, which the digest covers
    ///
    /// The parameters of [`with_parameters`](Self::with_parameters) stay among them with their own
    /// values
    #[must_use]
    pub fn with_inputs(self, inputs: Vec<Input>) -> Self {
        let inputs = match &self.parameters {
            Some(scope) => with_declared(inputs, scope),
            None => inputs,
        };
        Self { inputs, ..self }
    }

    /// Whether its report notes that nothing looks at how its parts get into their places
    pub fn lacks_order(&self) -> bool {
        let is_answered = |own: &Requirement| own.order().is_some() || own.independent().is_some();
        self.parts.len() > 1 && !self.requirements.iter().any(is_answered)
    }

    /// The same with the sizes that give the model an [`AssemblyOrder`](crate::AssemblyOrder), such as
    /// `scene=Closed`. The note about a missing order names them, and nothing else depends on them
    #[must_use]
    pub fn with_order_at(self, sizes: String) -> Self {
        Self {
            order_at: Some(sizes),
            ..self
        }
    }

    /// The same with the scope whose parameters its parts are built from, so that
    /// [`to_parametric`](Self::to_parametric) gives a model where they can be edited
    ///
    /// Every declared parameter is one of the [`inputs`](Self::inputs) too. Refused where a part has
    /// parameters of another scope, or an input has the name of a parameter and another value.
    /// Parameters that are declared later are not in the design
    pub fn with_parameters(self, scope: &ParamScope) -> Result<Self> {
        let scope = scope.scope();
        let refused = |reason: String| {
            let subject = format!("design {}", self.name);
            Err(Fault::new(FaultCode::BadOptions, subject, reason))
        };
        if let Some(own) = &self.parameters
            && !own.is_same(scope)
        {
            return refused("it has the parameters of another scope already".into());
        }
        for part in &self.parts {
            part.tag()
                .within(Some(scope))
                .step(&format!("part {}", part.name()))?;
        }
        for fit in &self.fits {
            fit.tag().within(Some(scope)).step("fit")?;
        }
        if let Some(mating) = &self.mating {
            mating.tag().within(Some(scope)).step("mates")?;
        }
        for (name, value) in scope.declared() {
            let mut same = self.inputs.iter().filter(|own| own.name() == name.as_str());
            if let Some(own) = same.find(|own| *own.value() != value) {
                return refused(format!(
                    "its input {name} is {}, and the parameter is {value}",
                    own.value()
                ));
            }
        }
        Ok(Self {
            inputs: with_declared(self.inputs, scope),
            parameters: Some(Arc::new(scope.clone())),
            ..self
        })
    }

    /// The same with parts that something binds together, for whoever reads the design
    ///
    /// All parts of the group are parts of the design, with the same shape in the same place, so take
    /// them from [`RigidGroup::parts`] or [`Assembly::parts`](crate::Assembly::parts). No part is in two
    /// groups. A requirement about how parts move takes all of a group or nothing of it, or it would be
    /// about something that never happens. A motion then has the parts of the group as one, as if they
    /// were joined with [`Motion::with_joined`](crate::Motion::with_joined)
    pub fn with_rigid_group(mut self, group: &RigidGroup) -> Result<Self> {
        let placed = group.placed()?;
        for own in self.rigid_groups.iter().flat_map(RigidGroup::walk) {
            if placed.iter().any(|new| new.name == own.name) {
                return Err(Fault::new(
                    FaultCode::NameTaken,
                    own.subject(),
                    "another rigid group of the design has this name in it",
                )
                .hint("put one of the groups into the other, so that all of it is one"));
            }
        }
        for own in &placed {
            let part = self.parts.iter().find(|p| p.name() == own.name);
            match (own.part, part) {
                (None, None) => {}
                (None, Some(_)) => {
                    return Err(Fault::new(
                        FaultCode::NameTaken,
                        own.subject(),
                        "a part of the design has this name",
                    ));
                }
                (Some(_), None) => {
                    let fault = Fault::new(
                        FaultCode::UnknownPart,
                        own.subject(),
                        "a rigid group has it, and the design has no such part",
                    );
                    return Err(fault.hint(format!("the parts are {}", listed(&self.parts))));
                }
                (Some(bound), Some(part)) => {
                    let bound = bound.with_place(Move(own.place.map()))?;
                    if !is_equal(&*bound.placed_whole()?, &*part.placed_whole()?) {
                        let fault = Fault::new(
                            FaultCode::WrongSolid,
                            own.subject(),
                            "a rigid group has it in another shape or place than the design",
                        );
                        return Err(fault.hint(
                            "give the design the parts of the group, or take the group from the assembly after its mates",
                        ));
                    }
                }
            }
        }
        self.rigid_groups.push(group.clone());
        for requirement in &self.requirements {
            requirement.bind(&self.parts, &self.fits, &self.rigid_groups)?;
        }
        Ok(self)
    }

    /// The same with the mates that placed its parts, so that they place them again after an edit of the
    /// [parametric model](Self::to_parametric)
    ///
    /// The design needs every part of the assembly in the same shape and place, so take them from
    /// [`Assembly::parts`](crate::Assembly::parts) of [`Mated::assembly`]. It can have others too, which
    /// stay where they are. Without this, the model has the places that the mates gave as numbers, and
    /// reports it
    ///
    /// Refused where a design has the mates of an assembly already, or parameters of another scope
    ///
    /// ```
    /// use feruscad::{
    ///     Assembly, Design, FaceName, Formula, Mate, ParamScope, Part, Point3, Printer, Seat, Solid, mm,
    /// };
    ///
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut scope = ParamScope::new();
    /// let gap = scope.declare("gap", mm(1.0), mm(0.5)..=mm(5.0))?;
    /// let block = |name| Solid::block(mm(20.0), mm(20.0), mm(4.0), Point3::ORIGIN)?.named(name);
    /// let (base, lid) = (Part::new("base", &block("base")?)?, Part::new("lid", &block("lid")?)?);
    /// let mated = Assembly::group("box")?
    ///     .with(Assembly::of(&base)?)?
    ///     .with(Assembly::of(&lid)?)?
    ///     .mated(
    ///         &["base"],
    ///         &[Mate::distance_dim(
    ///             &Seat::named_face(&base, &FaceName::feature("base").end())?,
    ///             &Seat::named_face(&lid, &FaceName::feature("lid").start())?,
    ///             &gap,
    ///         )?],
    ///     )?;
    /// let design = Design::new(&Printer::unmeasured(), mated.assembly().parts()?, vec![], vec![])?
    ///     .with_assembly(&mated)?
    ///     .with_parameters(&scope)?;
    ///
    /// let model = design.to_parametric()?.into_complete().unwrap();
    /// let wider = model.with_parameter(gap.key(), Formula::mm(3.0))?.rebuild()?;
    /// let lid = wider.place(&"lid".parse()?).unwrap();
    /// assert!((lid.map().origin.z - 7.0).abs() < 1e-9);
    /// # Ok(())
    /// # }
    /// ```
    pub fn with_assembly(self, mated: &Mated) -> Result<Self> {
        if self.mating.is_some() {
            let fault = Fault::new(
                FaultCode::BadOptions,
                format!("design {}", self.name),
                "it has the mates of an assembly already",
            );
            return Err(fault.hint("put all parts into one assembly, and give all mates at once"));
        }
        for own in mated.assembly().parts()? {
            let subject = format!("part {}", own.name());
            let Some(part) = self.parts.iter().find(|part| part.name() == own.name()) else {
                let reason = "the assembly has it, and the design has no such part";
                let fault = Fault::new(FaultCode::UnknownPart, subject, reason);
                return Err(fault.hint(format!("the parts are {}", listed(&self.parts))));
            };
            if part.place() != own.place() || !is_equal(&*part.whole()?, &*own.whole()?) {
                let reason = "the assembly has it in another shape or place than the design";
                let fault = Fault::new(FaultCode::WrongSolid, subject, reason);
                return Err(fault.hint("give the design the parts of the assembly after its mates"));
            }
        }
        if let Some(scope) = &self.parameters {
            mated.mating().tag().within(Some(scope)).step("mates")?;
        }
        Ok(Self {
            mating: Some(mated.mating().clone()),
            ..self
        })
    }

    /// The parts that something binds together, as far as somebody has said so.
    /// [`RigidGroup::member_names`] lists those of each
    pub fn rigid_groups(&self) -> &[RigidGroup] {
        &self.rigid_groups
    }

    /// Its name, which its file with all plates has too
    pub fn name(&self) -> &Name {
        &self.name
    }

    /// The sizes and files that it was made with
    pub fn inputs(&self) -> &[Input] {
        &self.inputs
    }

    /// The printer that it is for
    pub fn printer(&self) -> &Printer {
        &self.printer
    }

    /// Its parts in order
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// The fits between its parts
    pub fn fits(&self) -> &[PartFit] {
        &self.fits
    }

    /// What else has to hold
    pub fn requirements(&self) -> &[Requirement] {
        &self.requirements
    }

    /// Searches for certificates for the design's motion requirements, in requirement order.
    ///
    /// A deliberate `skips_rest` warning has no claim. Other unsupported requirements have
    /// typed outcomes. This is independent of the ordinary design checks and their exceptions.
    pub fn certify_motion(
        &self,
        options: crate::motion_certificate::Options,
    ) -> Vec<crate::MotionCertification> {
        self.requirements
            .iter()
            .filter_map(Requirement::motion)
            .filter_map(|rule| rule.certify(&self.fits, options))
            .collect()
    }

    /// Of the name, the inputs, the printer, the geometry and the requirements. Any change gives
    /// another one
    pub fn digest(&self) -> Digest {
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
            order_at: _,
        } = self;
        let mut d = Digester::default();
        d.text(MARK);
        d.all(&[name, inputs, printer, parts, fits, requirements]);
        d.added(
            "rigid groups",
            (!rigid_groups.is_empty()).then_some(rigid_groups),
        );
        d.added("mates", mating.as_deref());
        d.added("parameters", parameters.as_deref());
        d.end()
    }
}

/// The inputs with the declared parameters among them
fn with_declared(mut inputs: Vec<Input>, scope: &Scope) -> Vec<Input> {
    for (name, value) in scope.declared() {
        let mut is_first = true;
        inputs.retain(|own| own.name() != name.as_str() || std::mem::take(&mut is_first));
        match inputs.iter_mut().find(|own| own.name() == name.as_str()) {
            Some(own) if *own.value() == value => {}
            Some(own) => *own = Input::new(name.as_str(), value),
            None => inputs.push(Input::new(name.as_str(), value)),
        }
    }
    inputs
}

fn listed(parts: &[Part]) -> String {
    let names: Vec<&str> = parts.iter().map(|p| p.name().as_str()).collect();
    names.join(", ")
}

/// Indexes the names after checking that none collides with another part or piece
///
/// The number of pieces follows from sizes and seams, so all names that a piece could get are taken.
/// Otherwise one size of a model could do what another one cannot
fn part_names(parts: &[Part]) -> Result<HashSet<&Name>> {
    let mut names: HashSet<&Name> = HashSet::new();
    for part in parts {
        if !names.insert(part.name()) {
            let reason = "two parts of the design have this name";
            return Err(Fault::new(
                FaultCode::NameTaken,
                format!("part {}", part.name()),
                reason,
            ));
        }
    }
    let splits: HashSet<&str> = parts
        .iter()
        .filter(|p| p.cut().is_some())
        .map(|p| p.name().as_str())
        .collect();
    for part in parts {
        let name = part.name().as_str();
        let of_piece = piece_owners(name);
        // the first piece of a split `rail-pin` would have the name of the first pin of `rail`
        let of_pins = name.strip_suffix("-pin").filter(|_| splits.contains(name));
        let mut owners = of_piece.chain(of_pins);
        if let Some(owner) = owners.find(|owner| splits.contains(owner)) {
            let reason = format!(
                "the pieces of the split part {owner} are named {owner}-1 and so on, and its loose pins {owner}-pin-1, so this name could stand for two things"
            );
            let fault = Fault::new(FaultCode::NameTaken, format!("part {name}"), reason);
            return Err(fault.hint("choose another name"));
        }
    }
    Ok(names)
}

/// The names of the split parts that could have a piece or a loose pin of this name
fn piece_owners(name: &str) -> impl Iterator<Item = &str> {
    let numbered = name.rsplit_once('-').filter(|(_, number)| {
        // numbers of pieces count from 1 and have no zeros in front
        number.bytes().all(|b| b.is_ascii_digit()) && !number.starts_with('0')
    });
    let of_piece = numbered.map(|(owner, _)| owner);
    let of_pin = of_piece.and_then(|owner| owner.strip_suffix("-pin"));
    of_piece.into_iter().chain(of_pin)
}

/// Requires that no two answers will be about the same thing. An exception for one of them would also
/// be for the other, and one answer cannot carry two limits
fn ask_once(asked: &mut HashSet<Question>, question: Question) -> Result<()> {
    if let Some(question) = asked.replace(question) {
        let fault = Fault::new(
            FaultCode::AskedTwice,
            question.to_string(),
            "the design asks for this twice, and one answer cannot have two limits",
        );
        return Err(fault.hint("keep one of the two"));
    }
    Ok(())
}
