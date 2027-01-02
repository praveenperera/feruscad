//! Writes a model with several parts as one design with a component for each of them
//!
//! The parts go through the writer for a single part first. All sizes of the model stand once in the
//! design, so that every component and every place follows them

mod check;
mod equation;
#[cfg(test)]
mod faults;
mod lift;
mod mates;
pub(super) mod replay;
mod stand;

use std::collections::BTreeMap;

use eyre::{OptionExt, Result, ensure};
use feruscad_files::parametric::{HistoryMode, Key, ParametricModel, PlannedPart, Rebuilt};
use feruscad_kernel::{Affine, Placement, Solid, v3};

use super::model::Names;
use super::model::assembly::{Shared, parameters, place};
use super::recipe::{Recipe, SizeId};
use super::structure::assembly::stored::Stored;
use super::structure::assembly::{self as structure, Held, Made, Pose, Stand, With, assemble};
use super::structure::package::Package;
use super::structure::segment::Segment;
use super::{
    Error, FusionEditability, FusionExport, RefusedPart, domain, encoding, evidence, readback,
    renamed_parameter, write, write_part,
};
use crate::parametric::AssemblyRelationships;
use crate::{Origin, Outcome, Transfer};
use equation::{Sizes, is_near};
use mates::Follows;
use stand::{Hold, Occurrence, standing};

/// How many mm the unit of a file has
const CM: f64 = 10.0;

/// How far in mm a place may be from the one of the model
const SPECK: f64 = 1e-6;

/// A checked F3D with several components, and what is needed to compute it again
#[derive(Debug)]
pub struct FusionAssembly {
    /// The archive with its evidence
    pub export: FusionExport,
    /// What holds each occurrence, and the mates that no joint keeps
    pub relationships: AssemblyRelationships,
    /// The sizes that all components share
    shared: Recipe,
    components: Vec<Component>,
    occurrences: Vec<Occurrence>,
}

/// An occurrence of a component as the steps of the file make it
#[derive(Clone, Debug)]
pub struct FusionOccurrence {
    /// The name in the model. The file only has the name of the component
    pub name: Key,
    /// The component in the file
    pub component: String,
    /// Where it stands. This includes the motions at the end of its part that the file has as its
    /// place
    pub place: Placement,
    /// Its body at this place
    pub solid: Solid,
}

/// One component of the file
#[derive(Debug)]
struct Component {
    name: String,
    /// The steps, or nothing for a stored body
    recipe: Option<Recipe>,
    /// The body that its steps make now, in its own space
    solid: Solid,
    /// The kinds of its steps in the file
    steps: Vec<String>,
    /// The names in the file of sizes that have another one in the recipe
    renamed: BTreeMap<String, String>,
    dimensions: structure::Dimensions,
}

/// What a file cannot keep, which strict mode refuses
struct Refusals {
    mode: HistoryMode,
    transfers: Vec<Transfer>,
    /// The parts that keep the file from being written, in the order in which they came up
    parts: Vec<RefusedPart>,
}

impl Refusals {
    fn new(mode: HistoryMode) -> Self {
        Self {
            mode,
            transfers: Vec::new(),
            parts: Vec::new(),
        }
    }

    /// Notes something that strict mode refuses and the other one only reports
    fn add(&mut self, of: &Key, reason: Transfer) {
        if self.mode == HistoryMode::Strict {
            self.refuse(of, vec![reason]);
        } else {
            self.transfers.push(reason);
        }
    }

    fn refuse(&mut self, of: &Key, reasons: Vec<Transfer>) {
        if let Some(own) = self.parts.iter_mut().find(|own| own.part == *of) {
            own.reasons.extend(reasons);
            return;
        }
        self.parts.push(RefusedPart {
            part: of.clone(),
            reasons,
        });
    }

    /// Fails with all reasons of all parts
    fn check(&mut self) -> Result<(), Error> {
        if self.parts.is_empty() {
            return Ok(());
        }
        Err(Error::AssemblyRefused(std::mem::take(&mut self.parts)))
    }
}

/// Write all parts of a rebuilt model at their places as one F3D with offline verification
///
/// Each part becomes a component and equal parts share one. The parameters of the model are shared by
/// all components and by the joints that hold a part whose place has formulas, so that an edit of
/// one parameter changes everything that follows it. The mates that hold an occurrence become one
/// joint, which leaves the same freedom. The motions at the end of a part stay in its
/// sketches, or become its place if no sketch can follow them. Strict mode refuses parts and places
/// that would lose this, and names all of them. `AllowFixed` can store the body of a part or its
/// place as it is now
pub fn write_fusion_assembly(
    rebuilt: &Rebuilt,
    mode: HistoryMode,
) -> Result<FusionAssembly, Error> {
    let model = rebuilt.model();
    let mut refusals = Refusals::new(mode);
    crate::parametric::assembly_plan_losses(model, &mut refusals.transfers);
    let keeps_plan = refusals.transfers.is_empty();
    if !keeps_plan && (mode == HistoryMode::Strict || !model.nested_occurrences().is_empty()) {
        return Err(Error::AssemblyRefused(vec![RefusedPart {
            part: model.name().clone(),
            reasons: refusals.transfers,
        }]));
    }
    let Shared {
        recipe: mut shared,
        names,
        omitted,
    } = parameters(model).map_err(encoding)?;
    for (name, why) in omitted {
        let reason = "equation_without_fusion_form";
        let lost = evidence(
            name.as_str(),
            "parameter",
            Origin::Authored,
            Outcome::Unsupported,
            reason,
        );
        refusals.transfers.push(lost.detail(why));
    }
    refusals
        .transfers
        .extend(shared_parameters(model, &names, &shared));

    let mut parts = Parts {
        rebuilt,
        sizes: shared.clone(),
        names,
        written: Vec::new(),
    };
    let mut uses = BTreeMap::new();
    for (index, part) in model.parts().iter().enumerate() {
        if !rebuilt.placed().iter().any(|own| own.part == index) {
            let lost = evidence(
                part.name.as_str(),
                "part",
                Origin::Authored,
                Outcome::Unsupported,
                "part_without_occurrence",
            );
            refusals.add(&part.name, lost);
            continue;
        }
        match parts.component(part, mode) {
            Ok(own) => {
                let shares = &parts.written[own.component].part.name;
                if *shares != part.name {
                    let same = evidence(
                        part.name.as_str(),
                        "name",
                        Origin::Authored,
                        Outcome::Translated,
                        "occurrence_of_an_equal_part",
                    );
                    let detail = format!("the file has it as an occurrence of {shares}");
                    refusals.transfers.push(same.detail(detail));
                }
                if own.core.is_some() {
                    let lifted = evidence(
                        part.name.as_str(),
                        "placement",
                        Origin::Authored,
                        Outcome::Translated,
                        "motions_as_placement",
                    );
                    let detail = "the motions at the end of its steps are its place in the file";
                    refusals.transfers.push(lifted.detail(detail));
                }
                crate::parametric::part_intent(part, &mut refusals.transfers);
                uses.insert(index, own);
            }
            Err(Error::StrictHistoryRefused { reasons, .. }) => {
                refusals.refuse(&part.name, reasons);
            }
            Err(why) => return Err(why),
        }
    }
    let follows: Vec<Option<Follows>> = (0..model.parts().len())
        .map(|index| {
            let written = &parts.written[uses.get(&index)?.component];
            Some(written.follows(model))
        })
        .collect();
    let mut standing = standing(rebuilt, &uses, &follows, &mut shared, &mut refusals)?;
    refusals.check()?;
    if parts.written.is_empty() {
        return Err(Error::InvalidInput("the model has no part".into()));
    }

    let mut levels = Vec::with_capacity(parts.written.len());
    let mut made = Vec::with_capacity(parts.written.len());
    let mut own = Vec::with_capacity(parts.written.len());
    for part in parts.written {
        let package = Package::read(&part.export.bytes).map_err(encoding)?;
        let name = part.part.name.to_string();
        let about = part.export.transfers.into_iter().filter(is_about_part);
        refusals.transfers.extend(about.map(|own| Transfer {
            item: if own.item == name {
                own.item
            } else {
                format!("{name}/{}", own.item)
            },
            ..own
        }));
        own.push(Component {
            name,
            recipe: part.recipe,
            solid: part.solid,
            steps: steps(&package).map_err(encoding)?,
            renamed: BTreeMap::new(),
            dimensions: structure::Dimensions::default(),
        });
        levels.push(part.export.editability);
        made.push(package);
    }
    model_losses(model, &mut refusals.transfers);
    let joints = standing.occurrences.iter().flat_map(Occurrence::equations);
    let equations = shared.equations().chain(joints);
    refusals
        .transfers
        .extend(domain::limits(equations, &shared));

    let is_kept = keeps_plan && standing.is_kept();
    let editability = if is_kept
        && levels
            .iter()
            .all(|own| *own == FusionEditability::EditableHistory)
    {
        FusionEditability::EditableHistory
    } else if levels
        .iter()
        .all(|own| *own == FusionEditability::CheckedFixedSolid)
    {
        FusionEditability::CheckedFixedSolid
    } else {
        FusionEditability::CheckedIntermediateSolid
    };
    let occurrences = &mut standing.occurrences;
    let bytes = joined_file(model, &shared, (&mut own, &made), occurrences).map_err(encoding)?;
    refusals.transfers.push(evidence(
        "document",
        "assembly",
        Origin::Generated,
        Outcome::Preserved,
        "assembly_readback",
    ));
    let assembly = FusionAssembly {
        export: FusionExport {
            bytes,
            editability,
            transfers: refusals.transfers,
            native_validation: "0 native Fusion runs — unverified in Autodesk Fusion",
        },
        relationships: standing.relationships,
        shared,
        components: own,
        occurrences: standing.occurrences,
    };
    assembly.check(&assembly.export.bytes)?;
    Ok(assembly)
}

/// What becomes of the parameters of the model, which the file has once for all parts
fn shared_parameters(model: &ParametricModel, names: &Names, shared: &Recipe) -> Vec<Transfer> {
    let mut found = Vec::new();
    for (name, _) in model.parameters().formulas() {
        if !names.has(name) {
            let left_out = evidence(
                name.as_str(),
                "parameter",
                Origin::Authored,
                Outcome::Unsupported,
                "only_a_limit",
            );
            let why = "No step and no place reads it. The equations rely on its value of now in a requirement";
            found.push(left_out.detail(why));
            continue;
        }
        let Some(id) = shared.parameter(name.as_str()) else {
            continue;
        };
        found.push(evidence(
            name.as_str(),
            "parameter",
            Origin::Authored,
            Outcome::Translated,
            "driving_parameter",
        ));
        let own = shared.named(id).name();
        if own != name.as_str() {
            found.push(renamed_parameter(name, own));
        }
    }
    found
}

/// What the whole model loses, whatever becomes of its parts
fn model_losses(model: &ParametricModel, transfers: &mut Vec<Transfer>) {
    let mut lose = |name: &Key, property, reason, why: &str| {
        let lost = evidence(
            name.as_str(),
            property,
            Origin::Authored,
            Outcome::Unsupported,
            reason,
        );
        transfers.push(lost.detail(why));
    };
    for own in model.outputs() {
        let why = "The files that a model gives stay a matter of FerusCAD";
        lose(&own.name, "output", "output_not_written", why);
    }
    crate::parametric::model_intent(model, crate::ParametricTarget::Fusion, transfers);
}

/// A part with a file of its own, which becomes a component
struct Written {
    /// The part as that file has it
    part: PlannedPart,
    export: FusionExport,
    recipe: Option<Recipe>,
    /// The body that the steps in the file make
    solid: Solid,
}

impl Written {
    /// What the faces of the part follow
    fn follows(&self, model: &ParametricModel) -> Follows {
        let mut names = model.parameters().formulas().iter();
        match &self.recipe {
            Some(recipe) if names.any(|own| recipe.parameter(own.0.as_str()).is_some()) => {
                if self.export.editability == FusionEditability::EditableHistory {
                    Follows::Steps
                } else {
                    Follows::SomeSteps
                }
            }
            Some(_) | None => Follows::Nothing,
        }
    }
}

/// How a part of the model is in the file
struct Use {
    component: usize,
    /// The part without the motions that became its place, if it has any
    core: Option<Rebuilt>,
}

/// The components so far
struct Parts<'a> {
    rebuilt: &'a Rebuilt,
    /// The sizes that all places can use
    sizes: Recipe,
    /// The parameters that the file can have
    names: Names,
    written: Vec<Written>,
}

impl Parts<'_> {
    /// Finds or writes the component of a part
    fn component(&mut self, part: &PlannedPart, mode: HistoryMode) -> Result<Use, Error> {
        if let Some(component) = self.known(part) {
            return Ok(Use {
                component,
                core: None,
            });
        }
        let refused = match self.write(self.rebuilt, part, HistoryMode::Strict) {
            Ok(component) => {
                return Ok(Use {
                    component,
                    core: None,
                });
            }
            Err(why @ Error::StrictHistoryRefused { .. }) => why,
            Err(why) => return Err(why),
        };
        let refused = match self.lifted(part).map_err(encoding)? {
            None => refused,
            Some(core) => {
                let own = &core.model().parts()[0];
                let written = match self.known(own) {
                    Some(component) => Ok(component),
                    None => self.write(&core, own, HistoryMode::Strict),
                };
                match written {
                    Ok(component) => {
                        return Ok(Use {
                            component,
                            core: Some(core),
                        });
                    }
                    Err(why @ Error::StrictHistoryRefused { .. }) => why,
                    Err(why) => return Err(why),
                }
            }
        };
        if mode == HistoryMode::Strict {
            return Err(refused);
        }
        let component = self.write(self.rebuilt, part, mode)?;
        Ok(Use {
            component,
            core: None,
        })
    }

    fn known(&self, part: &PlannedPart) -> Option<usize> {
        let mut written = self.written.iter();
        written.position(|own| has_same_bodies(&own.part, part))
    }

    fn write(
        &mut self,
        rebuilt: &Rebuilt,
        part: &PlannedPart,
        mode: HistoryMode,
    ) -> Result<usize, Error> {
        let (export, recipe) = write_part(rebuilt, &part.name, Some(&self.names), mode)?;
        // the steps can follow a curve of the model within an error that the export reports
        let solid = match &recipe {
            Some(recipe) => replay::solid(recipe).map_err(encoding)?,
            None => {
                let body = rebuilt.part(&part.name).and_then(|own| own.single_body());
                let body = body.ok_or_else(|| Error::UnknownPart(part.name.clone()))?;
                Solid::clone(&body.solid)
            }
        };
        self.written.push(Written {
            part: part.clone(),
            export,
            recipe,
            solid,
        });
        Ok(self.written.len() - 1)
    }

    /// The part without the motions at its end, if they can be its place
    fn lifted(&self, part: &PlannedPart) -> Result<Option<Rebuilt>> {
        let model = self.rebuilt.model();
        let mut placed = self.rebuilt.placed().iter();
        let is_mated = placed.any(|own| {
            let mut mates = model.mates().iter();
            model.parts()[own.part].name == part.name
                && mates.any(|mate| mate.stays.of == own.name || mate.moves.of == own.name)
        });
        // mates name faces where the part has them, and they compute its place
        if is_mated {
            return Ok(None);
        }
        lift::lifted(model, part, |core| {
            let mut sizes = self.sizes.clone();
            place(model, &mut sizes, core, (&core.name, Placement::STILL)).is_ok()
        })
    }
}

/// Whether two parts only differ in their names, their places and how they are printed
fn has_same_bodies(own: &PlannedPart, other: &PlannedPart) -> bool {
    let mut other = other.clone();
    other.name.clone_from(&own.name);
    other.place.clone_from(&own.place);
    other.reference = own.reference;
    other.print.clone_from(&own.print);
    other.print_settings.clone_from(&own.print_settings);
    other.manufacturing.clone_from(&own.manufacturing);
    // the only body of a part has the name of the part
    if let (Some(one), Some(two)) = (own.single_body(), other.single_body_mut()) {
        two.name.clone_from(&one.name);
    }
    other == *own
}

/// Whether a report about the file of one part still holds in the assembly, which has all parameters
/// once, whether or not this part uses them
fn is_about_part(own: &Transfer) -> bool {
    own.item != "document" && !["parameter", "parameter_name"].contains(&own.property)
}

/// The kinds of the steps of a file
fn steps(package: &Package) -> Result<Vec<String>> {
    super::structure::assembly::stored::steps(&Segment::of(package, "Design")?.1)
}

/// Puts all parts into one file
fn joined_file(
    model: &ParametricModel,
    shared: &Recipe,
    (components, made): (&mut [Component], &[Package]),
    occurrences: &mut [Occurrence],
) -> Result<Vec<u8>> {
    let host = Package::read(&write::sizes_alone(shared)?.bytes)?;
    let parts: Vec<Made> = components
        .iter()
        .zip(made)
        .map(|(own, package)| Made {
            name: &own.name,
            package,
        })
        .collect();
    let stands = occurrences.iter().map(|own| {
        Ok(Stand {
            part: own.component,
            at: pose_of(own.world),
            hold: match &own.hold {
                Hold::Grounded => structure::Hold::Grounded,
                Hold::Put => structure::Hold::Put,
                Hold::Driven(_) | Hold::Mated(_) => {
                    structure::Hold::Joint(Box::new(held(shared, &own.hold)?))
                }
            },
        })
    });
    let stands = stands.collect::<Result<Vec<_>>>()?;
    let sizes = shared
        .sizes()
        .map(|(_, own)| own.name().to_ascii_lowercase());
    let sizes = sizes.collect();
    let host = (model.name().as_str(), &sizes, shared.taken().clone(), host);
    let mut assembled = assemble(host.3, (host.0, host.1, host.2), &parts, &stands)?;
    drop(parts);
    for own in components {
        let sizes = assembled
            .sizes
            .remove(&own.name)
            .ok_or_eyre("missing component sizes")?;
        own.renamed = sizes.renamed;
        own.dimensions = sizes.dimensions;
    }
    for (own, record) in occurrences.iter_mut().zip(assembled.occurrences) {
        own.record = record;
    }
    assembled.package.write()
}

/// The joint in the units of the file
fn held(shared: &Recipe, hold: &Hold) -> Result<Held> {
    let joint = hold.joint().ok_or_eyre("nothing holds an occurrence")?;
    let now = joint.now()?;
    Ok(Held {
        with: match hold {
            Hold::Mated(mated) => With::Occurrence {
                place: mated.parent,
                is_first: mated.is_parent_first,
            },
            Hold::Grounded | Hold::Put | Hold::Driven(_) => With::Design,
        },
        joint: joint.try_map(|slot, own| Ok(write::stated(shared, own, slot.role.kind())))?,
        frames: now.frames.map(pose_of),
        rests: now.rests().map(pose_of),
    })
}

/// A place in the form of the file, which counts in cm
fn pose_of(place: Placement) -> Pose {
    let [x, y, z, at] = place.map().columns();
    // the sum turns a negative 0 into a plain one
    let row = |x: f64, y: f64, z: f64, at: f64| [x + 0.0, y + 0.0, z + 0.0, at / CM + 0.0];
    [
        row(x.x, y.x, z.x, at.x),
        row(x.y, y.y, z.y, at.y),
        row(x.z, y.z, z.z, at.z),
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// A place from the form of the file
fn place_of(pose: &Pose) -> Result<Placement> {
    let column = |i: usize| v3(pose[0][i], pose[1][i], pose[2][i]);
    let map = Affine::from_columns(column(0), column(1), column(2), column(3) * CM)?;
    Ok(Placement::new(map)?)
}

/// How many mm the ends of the axes of two places are apart, where an axis is as long as a large part
fn distance(a: Placement, b: Placement) -> f64 {
    const REACH: f64 = 100.0;
    let (a, b) = (a.map().columns(), b.map().columns());
    let apart = |i: usize| (a[i] - b[i]).len() * if i == 3 { 1.0 } else { REACH };
    (0..4).map(apart).fold(0.0, f64::max)
}

impl Component {
    /// The name in the file of a size of the recipe
    fn name_of<'a>(&'a self, size: &'a str) -> &'a str {
        let new = self.renamed.get(&size.to_ascii_lowercase());
        new.map_or(size, String::as_str)
    }

    /// Checks that the recipe has the values that the file computes
    fn check_sizes(&self, recipe: &Recipe, file: &Sizes) -> Result<()> {
        for (_, size) in recipe.sizes() {
            let name = self.name_of(size.name());
            let found = file.value(name)?;
            ensure!(
                is_near(found, size.value()),
                "{name} is {found} in the file and {} in the steps of {}",
                size.value(),
                self.name
            );
        }
        Ok(())
    }
}

impl FusionAssembly {
    /// The names of all components in the file. Equal parts share the one of the first of them
    pub fn components(&self) -> impl ExactSizeIterator<Item = &str> {
        self.components.iter().map(|own| own.name.as_str())
    }

    /// Verify an archive like the one that was written: its components, occurrences, places, bodies,
    /// sizes and what computes them
    pub fn check(&self, bytes: &[u8]) -> Result<(), Error> {
        check::archive(self, bytes).map_err(readback)
    }

    /// Compute the assembly again after an edit of one parameter of the model, in mm, degrees or
    /// ones
    ///
    /// This follows the equations and joints that the archive has and builds each component again
    /// from its steps, as Fusion is expected to do after the same edit. It is no run of Fusion
    pub fn edited(&self, parameter: &str, value: f64) -> Result<Vec<FusionOccurrence>, Error> {
        let id = self
            .shared
            .parameter(parameter)
            .ok_or_else(|| Error::InvalidInput(format!("the file has no parameter {parameter}")))?;
        self.replay(id, value).map_err(readback)
    }

    fn replay(&self, id: SizeId, value: f64) -> Result<Vec<FusionOccurrence>> {
        let name = self.shared.named(id).name();
        let package = Package::read(&self.export.bytes)?;
        let stored = Stored::read(&Segment::of(&package, "Design")?.1)?;
        let edits = BTreeMap::from([(name.to_ascii_lowercase(), value)]);
        let sizes = Sizes::read(&stored.sizes, &edits)?;

        let solids = self.components.iter().map(|own| {
            let Some(recipe) = &own.recipe else {
                return Ok(own.solid.clone());
            };
            let now = replay::changed(recipe, name, value)?;
            own.check_sizes(&now, &sizes)?;
            replay::solid(&now)
        });
        let solids = solids.collect::<Result<Vec<_>>>()?;
        let places = check::places(&stored, &sizes)?;
        let all = self.occurrences.iter().map(|own| {
            let place = places.get(&own.record);
            let place = *place.ok_or_eyre("an occurrence is missing")?;
            Ok(FusionOccurrence {
                name: own.name.clone(),
                component: self.components[own.component].name.clone(),
                place,
                solid: solids[own.component].moved(place.map())?,
            })
        });
        all.collect()
    }
}
