//! Compares an archive with the assembly that it was made from

use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;

use cadmpeg_codec_f3d::F3dCodec;
use cadmpeg_ir::{
    Codec, design::selection::StepRef, index::ModelIndex, topology::BodyKind,
    validate::validate_neutral,
};
use eyre::{OptionExt, Result, bail, ensure};
use feruscad_kernel::Placement;

use super::equation::Sizes;
use super::{FusionAssembly, Occurrence, SPECK, distance, joined, place_of};
use crate::fusion::writer::model::assembly::Place;
use crate::fusion::writer::structure::assembly::stored::{self, Stored};
use crate::fusion::writer::structure::names;
use crate::fusion::writer::structure::package::Package;
use crate::fusion::writer::structure::segment::Segment;
use crate::fusion::writer::verify::{likeness, streams};
use crate::fusion::{self, assembly::Assembly};
use crate::geometry;

/// What an occurrence of the file with these sizes gets as its place
pub(super) fn place(own: &stored::Occurrence, sizes: &Sizes) -> Result<Placement> {
    let Some(joint) = &own.joint else {
        return place_of(&own.at);
    };
    let [seat, base] = &joint.frames;
    let [angle, x, y, z] = joint.sizes.each_ref().map(|name| sizes.value(name));
    joined([place_of(seat)?, place_of(base)?], angle?, [x?, y?, z?])
}

pub(super) fn archive(of: &FusionAssembly, bytes: &[u8]) -> Result<()> {
    let package = Package::read(bytes)?;
    records(of, &package)?;
    decoded(of, bytes)
}

/// Compares what the records state
fn records(of: &FusionAssembly, package: &Package) -> Result<()> {
    for ending in [".smb", ".smbh"] {
        let all = package.find("Breps.BlobParts", ending);
        ensure!(
            all.len() == of.components.len(),
            "{} streams of solids and {} components",
            all.len(),
            of.components.len()
        );
    }
    streams(package)?;
    let design = Segment::of(package, "Design")?.1;
    names::check(&design)?;
    let unrecorded = design.unrecorded();
    ensure!(
        unrecorded.is_empty(),
        "types list {unrecorded:?} without a record"
    );
    let stored = Stored::read(&design)?;
    one_list(&design, &stored)?;
    steps(of, &stored.steps)?;

    let sizes = Sizes::read(&stored.sizes, &BTreeMap::new())?;
    sizes.check(&stored.sizes)?;
    for (id, size) in of.shared.sizes() {
        let mut found = stored.sizes.iter().filter(|own| own.name == size.name());
        let (Some(found), None) = (found.next(), found.next()) else {
            bail!("{} is not there exactly once", size.name());
        };
        ensure!(
            found.owner.is_none() && found.equation == of.shared.equation(id),
            "{} is computed as {}",
            found.name,
            found.equation
        );
    }
    for own in &of.components {
        if let Some(recipe) = &own.recipe {
            own.check_sizes(recipe, &sizes)?;
        }
    }

    ensure!(
        stored.occurrences.len() == of.occurrences.len(),
        "{} occurrences and not {}",
        stored.occurrences.len(),
        of.occurrences.len()
    );
    for own in &of.occurrences {
        let found = stored.occurrences.get(&own.record);
        let found = found.ok_or_eyre(format!("{} is missing", own.name))?;
        occurrence(of, own, found, &sizes)?;
    }
    Ok(())
}

/// Checks that the root has all sizes, as in files from Fusion. There the lists of the components are
/// empty, and all sizes share a family and have a name of their own
fn one_list(design: &Segment, stored: &Stored) -> Result<()> {
    let lists = names::collections(design)?;
    let used = lists.iter().filter(|own| !own.members.is_empty()).count();
    ensure!(used <= 1, "{used} components have sizes of their own");
    let families: BTreeSet<u32> = stored.sizes.iter().map(|own| own.family).collect();
    ensure!(
        families.len() <= 1,
        "the sizes have the families {families:?}"
    );
    let mut taken = BTreeSet::new();
    for own in &stored.sizes {
        let name = own.name.to_ascii_lowercase();
        ensure!(taken.insert(name), "two sizes are called {}", own.name);
    }
    Ok(())
}

/// Checks that each component has its own steps, and that all occurrences come after them
fn steps(of: &FusionAssembly, found: &[String]) -> Result<()> {
    use stored::{JOINT, PASTED, PLACED};
    let mut wanted = Vec::new();
    for own in &of.components {
        wanted.push(PLACED);
        wanted.extend(own.steps.iter().map(String::as_str));
    }
    let copies = of.occurrences.len() - of.components.len();
    wanted.extend(std::iter::repeat_n(PASTED, copies));
    let is_driven = |own: &&Occurrence| matches!(own.place, Place::Driven(_));
    let joints = of.occurrences.iter().filter(is_driven).count();
    wanted.extend(std::iter::repeat_n(JOINT, joints));
    ensure!(found == wanted, "the timeline is {found:?}");
    Ok(())
}

fn occurrence(
    of: &FusionAssembly,
    own: &Occurrence,
    found: &stored::Occurrence,
    sizes: &Sizes,
) -> Result<()> {
    let component = &of.components[own.component].name;
    ensure!(
        found.component == *component,
        "{} is a {} and not a {component}",
        own.name,
        found.component
    );
    ensure!(
        found.joint.is_some() == matches!(own.place, Place::Driven(_)),
        "{} is held in another way",
        own.name
    );
    for (what, at) in [
        ("stands", place_of(&found.at)?),
        ("is held", place(found, sizes)?),
    ] {
        let off = distance(at, own.world);
        ensure!(off <= SPECK, "{} {what} {off} mm away", own.name);
    }
    let (Some(joint), Place::Driven(wanted)) = (&found.joint, &own.place) else {
        return Ok(());
    };
    for (frame, wanted) in joint.frames.iter().zip([wanted.seat, wanted.base]) {
        let off = distance(place_of(frame)?, wanted);
        ensure!(off <= SPECK, "a frame of {} is {off} mm away", own.name);
    }
    let [x, y, z] = &wanted.shift;
    for (name, wanted) in joint.sizes.iter().zip([&wanted.angle, x, y, z]) {
        let words = of.shared.words(wanted.formula());
        let equation = sizes.equation(name)?;
        ensure!(
            equation == words,
            "{} is held at {equation} and not at {words}",
            own.name
        );
    }
    Ok(())
}

/// Compares what an independent reader of the format sees
fn decoded(of: &FusionAssembly, bytes: &[u8]) -> Result<()> {
    let read = F3dCodec.decode(&mut Cursor::new(bytes), &fusion::archive::own_options())?;
    let ir = read.ir();
    let report = validate_neutral(ir)?;
    ensure!(
        report.error_count() == 0 && report.coverage.is_complete(),
        "incomplete or invalid Fusion document"
    );
    let unread = read.report().losses.iter().find(|own| {
        let place = own.provenance.as_ref();
        place.and_then(|own| own.tag.as_deref()) == Some("parameter-frame")
    });
    if let Some(unread) = unread {
        bail!("a parameter cannot be read back: {}", unread.message);
    }
    let assembly = Assembly::resolve(ir)?;
    ensure!(
        assembly.unresolved.is_empty() && assembly.excluded.is_empty(),
        "an occurrence is not resolved"
    );
    ensure!(
        ir.geometry.bodies.len() == of.components.len(),
        "{} bodies and not {}",
        ir.geometry.bodies.len(),
        of.components.len()
    );
    ensure!(
        assembly.instances.len() == of.occurrences.len(),
        "{} placed bodies and not {}",
        assembly.instances.len(),
        of.occurrences.len()
    );

    let index = ModelIndex::new_model_only(ir);
    let mut left: Vec<&Occurrence> = of.occurrences.iter().collect();
    let mut bodies = BTreeMap::new();
    for instance in &assembly.instances {
        let [step] = instance.path.0.as_slice() else {
            bail!("a body is not in a component of the design");
        };
        let occurrence = ir
            .model
            .occurrences
            .iter()
            .find(|own| step.occurrence == StepRef::Occurrence(own.id.clone()));
        let prototype = &occurrence.ok_or_eyre("missing occurrence")?.prototype;
        let definitions = &ir.model.product_definitions;
        let definition = definitions.iter().find(|own| own.id == *prototype);
        let name = definition
            .ok_or_eyre("missing component")?
            .source_name
            .as_deref();
        let name = name.ok_or_eyre("a component has no name")?;
        let place = Placement::new(geometry::placement(instance.world.affine_rows())?.map())?;
        let is_same = |own: &&Occurrence| {
            of.components[own.component].name == name && distance(own.world, place) <= SPECK
        };
        let found = left.iter().position(is_same);
        let found = found.ok_or_eyre(format!("no {name} belongs at {place:?}"))?;
        let own = left.swap_remove(found);
        let body = ir
            .geometry
            .bodies
            .iter()
            .find(|own| own.id == instance.body);
        let body = body.ok_or_eyre("missing body")?;
        ensure!(
            body.kind == BodyKind::Solid && body.unstated.is_none(),
            "incomplete solid"
        );
        let old = bodies.insert(own.component, &body.id);
        ensure!(
            old.is_none_or(|old| *old == body.id),
            "two occurrences of {name} have different bodies"
        );
        if old.is_none() {
            let saved = geometry::build(&ir.geometry, &index, &body.id, fusion::tolerance())?;
            likeness(&of.components[own.component].solid, &saved.solid)?;
        }
    }
    Ok(())
}
