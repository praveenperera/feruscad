//! Compares an archive with the assembly that it was made from

use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;

use cadmpeg_codec_f3d::F3dCodec;
use cadmpeg_ir::design::construction::FrameAxis;
use cadmpeg_ir::design::feature::FeatureOperation;
use cadmpeg_ir::design::ops::shared::{JointKind as DecodedKind, JointMotion};
use cadmpeg_ir::design::selection::StepRef;
use cadmpeg_ir::{CadIr, Codec, index::ModelIndex, topology::BodyKind, validate::validate_neutral};
use eyre::{OptionExt, Result, bail, ensure};
use feruscad_kernel::Placement;

use super::equation::Sizes;
use super::stand::{Hold, Occurrence};
use super::{FusionAssembly, SPECK, distance, place_of};
use crate::fusion::writer::joint::{Along, Freedom, Stands};
use crate::fusion::writer::readback::{self, JoinedMove, bindings};
use crate::fusion::writer::structure::assembly::dimension_links;
use crate::fusion::writer::structure::assembly::layout::Design;
use crate::fusion::writer::structure::assembly::stored::{self, Stored, With};
use crate::fusion::writer::structure::names;
use crate::fusion::writer::structure::package::Package;
use crate::fusion::writer::structure::segment::Segment;
use crate::fusion::writer::verify::{likeness, streams};
use crate::fusion::writer::words;
use crate::fusion::{self, assembly::Assembly};
use crate::geometry;

/// What the occurrences of the file get as their places with these sizes, by their records
///
/// The free motions of a joint stay at 0
pub(super) fn places(stored: &Stored, sizes: &Sizes) -> Result<BTreeMap<u64, Placement>> {
    let mut places = BTreeMap::new();
    let mut left: Vec<_> = stored.occurrences.iter().collect();
    while !left.is_empty() {
        let before = left.len();
        let mut later = Vec::new();
        for (record, own) in left {
            let place = match &own.joint {
                None => place_of(&own.at)?,
                Some(joint) => {
                    let first = stands(joint, sizes)?.first;
                    match joint.with {
                        With::Design => first,
                        With::Occurrence {
                            record: other,
                            is_first,
                        } => {
                            let Some(other) = places.get(&other) else {
                                later.push((record, own));
                                continue;
                            };
                            let own = if is_first { first.inverse() } else { first };
                            own.then(*other)
                        }
                    }
                }
            };
            places.insert(*record, place);
        }
        left = later;
        ensure!(left.len() < before, "the joints lead to no place");
    }
    Ok(places)
}

/// Where a joint has its sides, from its sizes alone
fn stands(joint: &stored::Joint, sizes: &Sizes) -> Result<Stands> {
    joint.joint.try_map(|_, name| sizes.value(name))?.stands()
}

pub(super) fn archive(of: &FusionAssembly, bytes: &[u8]) -> Result<()> {
    let package = Package::read(bytes)?;
    let moves = records(of, &package)?;
    decoded(of, bytes, &moves)
}

/// Compares what the records state
pub(super) fn records(
    of: &FusionAssembly,
    package: &Package,
) -> Result<BTreeMap<usize, JoinedMove>> {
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
    words::check(&design)?;
    let unrecorded = design.unrecorded();
    ensure!(
        unrecorded.is_empty(),
        "types list {unrecorded:?} without a record"
    );
    let stored = Stored::read(&design)?;
    let listed = one_list(&design, &stored)?;
    let moves = steps(of, &stored.steps, &design)?;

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
    let records = Design::of(&design)?;
    for own in &of.components {
        if let Some(recipe) = &own.recipe {
            own.check_sizes(recipe, &sizes)?;
            sizes.check_component(own, recipe)?;
        }
        dimensions(own, &records, &listed, &sizes)?;
    }

    ensure!(
        stored.occurrences.len() == of.occurrences.len(),
        "{} occurrences and not {}",
        stored.occurrences.len(),
        of.occurrences.len()
    );
    let places = places(&stored, &sizes)?;
    for own in &of.occurrences {
        let missing = || format!("{} is missing", own.name);
        let found = stored.occurrences.get(&own.record);
        let found = found.ok_or_eyre(missing())?;
        let place = places.get(&own.record).ok_or_eyre(missing())?;
        occurrence(of, own, (found, *place), &sizes)?;
    }
    Ok(moves)
}

/// Follow the checked part's bindings in the joined design. This covers emitted
/// sketch and feature parameters, including aliases and unnamed step amounts.
/// Joint equations are checked separately against the occurrence that owns them.
fn dimensions(
    component: &super::Component,
    records: &Design,
    listed: &BTreeMap<u64, String>,
    sizes: &Sizes,
) -> Result<()> {
    for (&id, binding) in &component.dimensions.parameters {
        let name = &binding.name;
        ensure!(
            listed.get(&id) == Some(name),
            "record {id} no longer names {name}"
        );
        let size = sizes.parameter(name)?;
        ensure!(
            size.owner == binding.owner
                && size.ordinal == binding.ordinal
                && size.unit == binding.unit
                && size.role == binding.role,
            "{name} has a different dimension binding"
        );
        if let Some(owner) = binding.owner {
            let own = records.read(owner)?;
            ensure!(
                own.link("size")? == id
                    && own.word("ordinal")? == binding.ordinal
                    && own.names().eq(binding.owner_links.iter().copied()),
                "owner {owner} no longer uses {name}"
            );
            sizes.check_equation(component, name, &binding.equation)?;
        }
    }
    for (&id, wanted) in &component.dimensions.links {
        ensure!(
            dimension_links(records, id)? == *wanted,
            "record {id} uses different dimensions"
        );
    }
    Ok(())
}

/// Checks that the root has all sizes, as in files from Fusion. There the lists of the components are
/// empty, and all sizes share a family and have a name of their own
fn one_list(design: &Segment, stored: &Stored) -> Result<BTreeMap<u64, String>> {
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
    let Some(list) = lists.iter().find(|list| !list.members.is_empty()) else {
        ensure!(stored.sizes.is_empty(), "sizes have no list");
        return Ok(BTreeMap::new());
    };
    ensure!(
        stored.sizes.iter().all(|size| size.collection == list.id)
            && list.members.len() == stored.sizes.len(),
        "sizes belong to another list"
    );
    names::read(design, list)
}

/// Checks that each component has its own steps, and that all occurrences come after them
fn steps(
    of: &FusionAssembly,
    found: &[String],
    design: &Segment,
) -> Result<BTreeMap<usize, JoinedMove>> {
    use stored::{JOINT, PASTED, PLACED};
    let mut wanted = Vec::new();
    for own in &of.components {
        wanted.push(PLACED);
        wanted.extend(own.steps.iter().map(String::as_str));
    }
    let copies = of.occurrences.len() - of.components.len();
    wanted.extend(std::iter::repeat_n(PASTED, copies));
    let is_held = |own: &&Occurrence| own.hold.joint().is_some();
    let joints = of.occurrences.iter().filter(is_held).count();
    wanted.extend(std::iter::repeat_n(JOINT, joints));
    ensure!(found == wanted, "the timeline is {found:?}");
    let (timeline, identities) = stored::step_tables(design)?;
    let mut moves = BTreeMap::new();
    let mut rest = timeline.as_slice();
    for component in &of.components {
        let (_, after_placement) = rest
            .split_first()
            .ok_or_eyre("missing component placement")?;
        let (ids, next) = after_placement
            .split_at_checked(component.steps.len())
            .ok_or_eyre("missing component steps")?;
        if let Some(recipe) = &component.recipe {
            bindings::component_moves(
                recipe,
                design,
                ids,
                &identities,
                timeline.len() - after_placement.len(),
                &mut moves,
            )?;
        }
        rest = next;
    }
    Ok(moves)
}

fn occurrence(
    of: &FusionAssembly,
    own: &Occurrence,
    (found, place): (&stored::Occurrence, Placement),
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
        found.is_grounded == matches!(own.hold, Hold::Grounded),
        "{} is not on the ground as it should be",
        own.name
    );
    for (what, at) in [("stands", place_of(&found.at)?), ("is held", place)] {
        let off = distance(at, own.world);
        ensure!(off <= SPECK, "{} {what} {off} mm away", own.name);
    }
    let (joint, wanted) = match (&found.joint, own.hold.joint()) {
        (None, None) => return Ok(()),
        (Some(joint), Some(wanted)) => (joint, wanted),
        _ => bail!("{} is held in another way", own.name),
    };
    let with = match &own.hold {
        Hold::Mated(mated) => With::Occurrence {
            record: of.occurrences[mated.parent].record,
            is_first: mated.is_parent_first,
        },
        Hold::Grounded | Hold::Put | Hold::Driven(_) => With::Design,
    };
    ensure!(joint.with == with, "{} is held to something else", own.name);
    let (form, wanted_form) = (joint.joint.form()?, wanted.form()?);
    ensure!(
        form == wanted_form,
        "{} has the joint {form:?} and not {wanted_form:?}",
        own.name
    );
    let now = stands(joint, sizes)?;
    for (found, wanted) in joint.rests.iter().zip(now.rests()) {
        let off = distance(place_of(found)?, wanted);
        ensure!(
            off <= SPECK,
            "the motions of {} start {off} mm away",
            own.name
        );
    }
    for (frame, wanted) in joint.frames.iter().zip(now.frames) {
        let off = distance(place_of(frame)?, wanted);
        ensure!(off <= SPECK, "a frame of {} is {off} mm away", own.name);
    }
    for ((_, name), (_, wanted)) in joint.joint.sizes().zip(wanted.sizes()) {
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
fn decoded(of: &FusionAssembly, bytes: &[u8], moves: &BTreeMap<usize, JoinedMove>) -> Result<()> {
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
    motions(of, ir)?;
    readback::joined_moves(ir, moves)?;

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

/// Checks that the reader finds the same motions as the joints were made for
fn motions(of: &FusionAssembly, ir: &CadIr) -> Result<()> {
    let mut found = Vec::new();
    for own in &ir.design.features {
        let FeatureOperation::Joint(joint) = &own.definition.operation else {
            continue;
        };
        let DecodedKind::Motion { motion, .. } = &joint.kind else {
            bail!("a joint is read as {:?}", joint.kind);
        };
        found.push(match motion {
            JointMotion::Rigid => Freedom::Rigid,
            JointMotion::Revolute { axis: FrameAxis::Z } => Freedom::Revolute,
            JointMotion::Slider { axis: FrameAxis::X } => Freedom::Slider(Along::X),
            JointMotion::Slider { axis: FrameAxis::Y } => Freedom::Slider(Along::Y),
            JointMotion::Slider { axis: FrameAxis::Z } => Freedom::Slider(Along::Z),
            JointMotion::Cylindrical { axis: FrameAxis::Z } => Freedom::Cylindrical,
            JointMotion::Planar { axis: FrameAxis::Z } => Freedom::Planar,
            other => bail!("a joint is read as {other:?}"),
        });
    }
    let joints = of.occurrences.iter().filter_map(|own| own.hold.joint());
    let mut wanted: Vec<_> = joints.map(|own| own.freedom).collect();
    found.sort_unstable();
    wanted.sort_unstable();
    ensure!(
        found == wanted,
        "the joints are read as {found:?} and not as {wanted:?}"
    );
    Ok(())
}
