//! Writes a model with several parts as one design with a component for each of them
//!
//! The parts go through the writer for a single part first. All sizes of the model stand once in the
//! design, so that every component and every place follows them

mod check;
mod equation;
#[cfg(test)]
mod faults;
mod replay;

use std::collections::BTreeMap;

use eyre::{OptionExt, Result, ensure};
use feruscad_files::parametric::{HistoryMode, Key, ParametricModel, PlannedPart, Rebuilt};
use feruscad_kernel::{Affine, Placement, Solid, v3};

use super::formula::Kind;
use super::model::assembly::{Joint, Place, Shared, joined, parameters, place};
use super::recipe::Recipe;
use super::structure::assembly::stored::Stored;
use super::structure::assembly::{Held, Made, Pose, Stand, assemble};
use super::structure::package::Package;
use super::structure::segment::Segment;
use super::{Error, FusionEditability, FusionExport, encoding, evidence, write, write_part};
use crate::{Origin, Outcome, Transfer};
use equation::{Sizes, is_near};

/// How many mm the unit of a file has
const CM: f64 = 10.0;

/// How far in mm a place may be from the one of the model
const SPECK: f64 = 1e-6;

/// A checked F3D with several components, and what is needed to compute it again
#[derive(Debug)]
pub struct FusionAssembly {
    /// The archive with its evidence
    pub export: FusionExport,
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
    /// Where it stands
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
}

/// One occurrence of a component
#[derive(Debug)]
struct Occurrence {
    name: Key,
    component: usize,
    /// Its record in the design
    record: u64,
    /// How the sizes place it
    place: Place,
    /// Where the model has it
    world: Placement,
}

/// What a file cannot keep, which strict mode refuses
struct Refusals {
    mode: HistoryMode,
    transfers: Vec<Transfer>,
}

impl Refusals {
    fn add(&mut self, of: &Key, reason: Transfer) -> Result<(), Error> {
        if self.mode == HistoryMode::Strict {
            return Err(Error::StrictHistoryRefused {
                part: of.clone(),
                reasons: vec![reason],
            });
        }
        self.transfers.push(reason);
        Ok(())
    }
}

/// Write all parts of a rebuilt model at their places as one F3D with offline verification
///
/// Each part becomes a component and equal parts share one. The parameters of the model are shared by
/// all components and by the joints that hold a part whose place has formulas, so that an edit of
/// one parameter changes everything that follows it. Strict mode refuses a part or a place that
/// would lose this. `AllowFixed` can store the body of a part or its place as it is now
pub fn write_fusion_assembly(
    rebuilt: &Rebuilt,
    mode: HistoryMode,
) -> Result<FusionAssembly, Error> {
    let model = rebuilt.model();
    let mut refusals = Refusals {
        mode,
        transfers: Vec::new(),
    };
    let (parts, component_of) = components(rebuilt, &mut refusals)?;

    let mut levels = Vec::with_capacity(parts.len());
    let mut made = Vec::with_capacity(parts.len());
    let mut own = Vec::with_capacity(parts.len());
    for part in &parts {
        let (export, recipe) = write_part(rebuilt, &part.name, mode)?;
        let package = Package::read(&export.bytes).map_err(encoding)?;
        // the steps can follow a curve of the model within an error that the export reports
        let solid = match &recipe {
            Some(recipe) => replay::solid(recipe).map_err(encoding)?,
            None => {
                let body = rebuilt.part(&part.name).and_then(|own| own.single_body());
                let body = body.ok_or_else(|| Error::UnknownPart(part.name.clone()))?;
                Solid::clone(&body.solid)
            }
        };
        own.push(Component {
            name: part.name.to_string(),
            recipe,
            solid,
            steps: steps(&package).map_err(encoding)?,
            renamed: BTreeMap::new(),
        });
        levels.push(export.editability);
        made.push(package);
        refusals
            .transfers
            .extend(export.transfers.into_iter().filter(is_about_part));
    }

    let Shared {
        recipe: mut shared,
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
    for (name, _) in model.parameters().formulas() {
        if shared.parameter(name.as_str()).is_some() {
            refusals.transfers.push(evidence(
                name.as_str(),
                "parameter",
                Origin::Authored,
                Outcome::Translated,
                "driving_parameter",
            ));
        }
    }
    let mut occurrences = placed(rebuilt, &component_of, &mut shared, &mut refusals)?;

    let is_kept = occurrences.iter().all(|own| own.is_kept);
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
    let bytes =
        joined_file(model, &shared, (&mut own, &made), &mut occurrences).map_err(encoding)?;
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
        shared,
        components: own,
        occurrences: occurrences.into_iter().map(|own| own.occurrence).collect(),
    };
    assembly.check(&assembly.export.bytes)?;
    Ok(assembly)
}

/// The parts that become a component, and the component of each part that is placed
fn components<'a>(
    rebuilt: &'a Rebuilt,
    refusals: &mut Refusals,
) -> Result<(Vec<&'a PlannedPart>, BTreeMap<usize, usize>), Error> {
    let model = rebuilt.model();
    let mut parts: Vec<&PlannedPart> = Vec::new();
    let mut component_of = BTreeMap::new();
    for (index, part) in model.parts().iter().enumerate() {
        if !rebuilt.placed().iter().any(|own| own.part == index) {
            let lost = evidence(
                part.name.as_str(),
                "part",
                Origin::Authored,
                Outcome::Unsupported,
                "part_without_occurrence",
            );
            refusals.add(&part.name, lost)?;
            continue;
        }
        if let Some(component) = parts.iter().position(|own| has_same_bodies(own, part)) {
            let same = evidence(
                part.name.as_str(),
                "name",
                Origin::Authored,
                Outcome::Translated,
                "occurrence_of_an_equal_part",
            );
            let detail = format!(
                "the file has it as an occurrence of {}",
                parts[component].name
            );
            refusals.transfers.push(same.detail(detail));
            component_of.insert(index, component);
            continue;
        }
        component_of.insert(index, parts.len());
        parts.push(part);
    }
    if parts.is_empty() {
        return Err(Error::Encoding("the model has no part".into()));
    }
    Ok((parts, component_of))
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
/// whether or not this part uses them
fn is_about_part(own: &Transfer) -> bool {
    let is_shared = ["driving_parameter", "not_used_by_part"].contains(&own.reason);
    !(own.item == "document" || own.property == "parameter" && is_shared)
}

/// The kinds of the steps of a file
fn steps(package: &Package) -> Result<Vec<String>> {
    super::structure::assembly::stored::steps(&Segment::of(package, "Design")?.1)
}

/// An occurrence, and whether its place follows the sizes as it does in the model
struct Standing {
    occurrence: Occurrence,
    is_kept: bool,
}

/// Where all occurrences go
fn placed(
    rebuilt: &Rebuilt,
    component_of: &BTreeMap<usize, usize>,
    shared: &mut Recipe,
    refusals: &mut Refusals,
) -> Result<Vec<Standing>, Error> {
    let model = rebuilt.model();
    let mut all = Vec::with_capacity(rebuilt.placed().len());
    for own in rebuilt.placed() {
        let part = &model.parts()[own.part];
        let of = |property, reason| {
            evidence(
                own.name.as_str(),
                property,
                Origin::Authored,
                Outcome::Unsupported,
                reason,
            )
        };
        if own.name != part.name {
            let lost = of("name", "occurrence_name");
            refusals
                .transfers
                .push(lost.detail("the file names an occurrence like its component"));
        }
        let beyond = model
            .occurrences()
            .iter()
            .find(|other| other.name == own.name);
        let beyond = beyond.map_or(Placement::STILL, |other| other.place);
        let found = if model.mates().is_empty() {
            let mut sizes = shared.clone();
            let found = place(model, &mut sizes, part, (&own.name, beyond));
            found.and_then(|found| {
                let off = distance(found.now()?, own.place);
                ensure!(off <= SPECK, "{} would be {off} mm away", own.name);
                *shared = sizes;
                Ok(found)
            })
        } else {
            Err(eyre::eyre!("mates place it"))
        };
        let (place, is_kept) = match found {
            Ok(place) => (place, true),
            Err(error) => {
                refusals.add(
                    &part.name,
                    of("placement", "fixed_placement").detail(format!("{error:#}")),
                )?;
                (Place::Fixed(own.place), false)
            }
        };
        all.push(Standing {
            occurrence: Occurrence {
                name: own.name.clone(),
                component: component_of[&own.part],
                record: 0,
                place,
                world: own.place,
            },
            is_kept,
        });
    }
    Ok(all)
}

/// Puts all parts into one file
fn joined_file(
    model: &ParametricModel,
    shared: &Recipe,
    (components, made): (&mut [Component], &[Package]),
    occurrences: &mut [Standing],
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
        let own = &own.occurrence;
        Ok(Stand {
            part: own.component,
            at: pose_of(own.world),
            held: match &own.place {
                Place::Fixed(_) => None,
                Place::Driven(joint) => Some(held(shared, joint)),
            },
        })
    });
    let stands = stands.collect::<Result<Vec<_>>>()?;
    let sizes = shared
        .sizes()
        .map(|(_, own)| own.name().to_ascii_lowercase());
    let sizes = sizes.collect();
    let host = (model.name().as_str(), &sizes, shared.taken().clone(), host);
    let assembled = assemble(host.3, (host.0, host.1, host.2), &parts, &stands)?;
    drop(parts);
    for (own, renamed) in components.iter_mut().zip(assembled.renamed) {
        own.renamed = renamed;
    }
    for (own, record) in occurrences.iter_mut().zip(assembled.occurrences) {
        own.occurrence.record = record;
    }
    assembled.package.write()
}

/// The joint in the units of the file
fn held(shared: &Recipe, joint: &Joint) -> Held {
    let [x, y, z] = joint
        .shift
        .each_ref()
        .map(|own| write::stated(shared, own, Kind::Length));
    Held {
        frames: [joint.seat, joint.base].map(pose_of),
        sizes: [write::stated(shared, &joint.angle, Kind::Angle), x, y, z],
    }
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
        check::archive(self, bytes).map_err(|error| Error::Readback(format!("{error:#}")))
    }

    /// Compute the assembly again after an edit of one parameter of the model, in mm, degrees or
    /// ones
    ///
    /// This follows the equations and joints that the archive has and builds each component again
    /// from its steps, as Fusion is expected to do after the same edit. It is no run of Fusion
    pub fn edited(&self, parameter: &str, value: f64) -> Result<Vec<FusionOccurrence>, Error> {
        self.replay(parameter, value)
            .map_err(|error| Error::Readback(format!("{error:#}")))
    }

    fn replay(&self, parameter: &str, value: f64) -> Result<Vec<FusionOccurrence>> {
        let id = self.shared.parameter(parameter);
        let id = id.ok_or_eyre(format!("the file has no parameter {parameter}"))?;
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
        let all = self.occurrences.iter().map(|own| {
            let found = stored.occurrences.get(&own.record);
            let place = check::place(found.ok_or_eyre("an occurrence is missing")?, &sizes)?;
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
