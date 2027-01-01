//! Compare the archive with the source stages and the lowered construction

use super::{
    formula::Kind,
    readback::bindings::{Dimensions, Items},
    recipe::{BodyId, Recipe, Step},
    structure::{
        design::{SKETCH, named_bodies},
        item,
        kernel::Stream,
        names,
        package::Package,
        parameter, plane,
        segment::Segment,
        solid::has_ball_seam,
        tables::{Need, Needs, Table, Timeline},
    },
    tolerance::{CM, SPECK},
    words,
    write::kind,
};
use crate::{
    fusion::{self, assembly::Assembly},
    geometry,
};
use cadmpeg_codec_f3d::F3dCodec;
use cadmpeg_ir::{Codec, index::ModelIndex, topology::BodyKind, validate::validate_neutral};
use eyre::{OptionExt, Result, WrapErr, bail, ensure};
use feruscad_kernel::Solid;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Cursor,
};

mod shape;

pub(super) use shape::{Likeness, close, likeness};

pub(super) fn archive(bytes: &[u8], expected: &[Solid], recipe: Option<&Recipe>) -> Result<()> {
    let package = Package::read(bytes)?;
    words::check(&Segment::of(&package, "Design")?.1)?;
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
        assembly.unresolved.is_empty()
            && assembly.instances.len() == expected.len()
            && ir.geometry.bodies.len() == expected.len(),
        "unexpected body inventory"
    );
    // only the replay of a recipe draws facets of its own
    let is_like = |source: &Solid, saved: &Solid| match recipe {
        Some(_) => likeness(source, saved).map(drop),
        None => shape::same(source, saved),
    };
    let index = ModelIndex::new_model_only(ir);
    let mut left: Vec<_> = expected.iter().collect();
    for instance in assembly.instances {
        let body = ir
            .geometry
            .bodies
            .iter()
            .find(|b| b.id == instance.body)
            .ok_or_eyre("missing body")?;
        ensure!(
            body.kind == BodyKind::Solid && body.unstated.is_none(),
            "incomplete solid"
        );
        let place = geometry::placement(instance.world.affine_rows())?;
        let decoded = geometry::build(&ir.geometry, &index, &body.id, fusion::tolerance())?;
        let saved = decoded.solid.moved(place.map())?;
        let i = if left.len() == 1 {
            0
        } else {
            left.iter()
                .position(|s| is_like(s, &saved).is_ok())
                .ok_or_eyre("unexpected placed body")?
        };
        is_like(left.swap_remove(i), &saved)?;
    }
    streams(&package)?;
    if let Some(recipe) = recipe {
        let segment = Segment::of(&package, "Design")?.1;
        names::check(&segment)?;
        sizes(recipe, &segment)?;
        let targets = timeline(recipe, &segment)?;
        dependencies(recipe, &segment)?;
        super::readback::features(recipe, ir, targets)?;
    }
    Ok(())
}

/// Checks that Fusion can open the stored solids and find their bodies again
pub(super) fn streams(package: &Package) -> Result<()> {
    for ending in [".smb", ".smbh"] {
        for path in package.find("Breps.BlobParts", ending) {
            let stream = Stream::read(package.get(path)?)?;
            stream
                .check_edges_name_uses()
                .wrap_err_with(|| path.to_owned())?;
            stream.check_body_tags().wrap_err_with(|| path.to_owned())?;
            let has_seam = has_ball_seam(&stream).wrap_err_with(|| path.to_owned())?;
            ensure!(!has_seam, "{path} has a whole ball with a seam");
        }
    }
    Ok(())
}

fn sizes(recipe: &Recipe, segment: &Segment) -> Result<()> {
    let all = parameter::all(segment)?;
    for (id, size) in recipe.sizes() {
        let name = size.name();
        let mut found = all.iter().filter(|(_, p)| p.name == name);
        let (Some((_, stored)), None) = (found.next(), found.next()) else {
            bail!("size {name} is not there exactly once");
        };
        let (value, unit) = match size.kind() {
            Kind::Length => (stored.value * CM, " mm"),
            Kind::Angle => (stored.value.to_degrees(), " deg"),
            Kind::Number => (stored.value, ""),
        };
        let wanted = size.value();
        ensure!(
            (value - wanted).abs() < SPECK,
            "{name} is {value}{unit} and not {wanted}"
        );
        ensure!(
            stored.equation == recipe.equation(id),
            "{name} is computed as {}",
            stored.equation
        );
    }
    Ok(())
}

fn items(segment: &Segment) -> Result<Vec<(u64, &'static str)>> {
    let mut items = Table::of(segment).map(|(_, items): (u64, Timeline)| items)?;
    let kinds = [
        (plane::PLANE, "Plane"),
        (SKETCH, "Sketch"),
        (item::CUT.guid(), "Extrude"),
        (item::TURNED.guid(), "Revolve"),
        (item::SWEPT.guid(), "Sweep"),
        (item::PATTERN.guid(), "Circular Pattern"),
        (item::HOLE.guid(), "Hole"),
        (item::FILLET.guid(), "Fillet"),
        (item::CHAMFER.guid(), "Chamfer"),
        (item::MOVE.guid(), "Move"),
        (item::LOFT.guid(), "Loft"),
        (item::COMBINE.guid(), "Combine"),
    ];
    let named = items.items().iter().map(|&id| {
        let guid = &segment.type_of(segment.get(id)?).guid;
        let kind = kinds.iter().find(|(known, _)| known == guid);
        Ok((id, kind.ok_or_eyre(format!("item {id} has type {guid}"))?.1))
    });
    named.collect()
}

fn timeline(recipe: &Recipe, segment: &Segment) -> Result<Dimensions> {
    let mut targets = Dimensions::new();
    let timeline = items(segment)?;
    let found: Vec<_> = timeline.iter().map(|&(_, kind)| kind).collect();
    let wanted: Vec<_> = recipe.steps().map(kind).collect();
    ensure!(found == wanted, "the timeline is {found:?}");
    let mut items = Items::default();
    for ((id, _), step) in timeline.into_iter().zip(recipe.steps()) {
        if let Some(body) = step.made() {
            items.makers.insert(body, id);
        }
        if let Step::Sketch(sketch) = step {
            items.sketches.insert(*sketch, id);
        }
        super::readback::bindings::check(recipe, segment, id, step, &items, &mut targets)?;
    }
    Ok(targets)
}

fn dependencies(recipe: &Recipe, segment: &Segment) -> Result<()> {
    let needs: Needs = Table::of(segment)?.1;
    ensure!(
        needs.is_consistent(),
        "the halves of the table of needs differ"
    );
    let items = items(segment)?;
    let sketch_of = |sketch| {
        let mut steps = recipe.steps().zip(&items);
        let found = steps.find(|(step, _)| **step == Step::Sketch(sketch));
        found.map(|(_, item)| item.0)
    };
    // the first and last item of each body so far, and the last one of any body
    let mut bodies: BTreeMap<BodyId, [u64; 2]> = BTreeMap::new();
    let mut before = None;
    // the bodies whose steps a body depends on, which are itself and those that it used up
    let mut parts: BTreeMap<BodyId, BTreeSet<BodyId>> = BTreeMap::new();
    for (step, &(item, _)) in recipe.steps().zip(&items) {
        // everything that the item uses itself. The order of the timeline is no use, and what an
        // item before it uses says nothing about this one
        let (mut reached, mut left) = (BTreeSet::new(), vec![item]);
        while let Some(next) = left.pop() {
            let uses = needs.of_record(next).iter();
            for &(id, _) in uses.filter(|need| need.1 != Need::Later) {
                if reached.insert(id) && !items.iter().any(|other| other.0 == id) {
                    left.push(id);
                }
            }
        }
        let mut wanted = BTreeSet::new();
        if let Step::Sketch(sketch) = step {
            let is_plane =
                |own: &Step| matches!(own, Step::Plane { sketch: of, .. } if of == sketch);
            let mut steps = recipe.steps().zip(&items);
            wanted.extend(steps.find(|(own, _)| is_plane(own)).map(|(_, own)| own.0));
        }
        if let Some(sketch) = step.sketch() {
            wanted.insert(sketch_of(sketch).ok_or_eyre("a step has no sketch")?);
        }
        if let Step::Loft {
            sections: [_, other],
            ..
        } = step
        {
            wanted.insert(sketch_of(*other).ok_or_eyre("a loft has no second sketch")?);
        }
        if let Some(body) = step.body() {
            let own = bodies.get(&body);
            let is_of_edges = matches!(step, Step::Fillet { .. } | Step::Chamfer { .. });
            wanted.extend(own.into_iter().flat_map(|ends| match step {
                // an edge is named by the item that made the body, whatever changed that body since
                Step::Fillet { .. } | Step::Chamfer { .. } => &ends[..1],
                // a pattern only names the item that it repeats
                Step::Around { .. } => &ends[1..],
                _ => &ends[..],
            }));
            let mut made_by: BTreeSet<u64> = own.into_iter().map(|ends| ends[0]).collect();
            parts.entry(body).or_default().insert(body);
            if let Step::Combine { tool, .. } = step {
                let tools = parts.get(tool).cloned().unwrap_or_default();
                parts.entry(body).or_default().extend(tools);
                let ends = bodies.get(tool).ok_or_eyre("a tool is not there")?;
                wanted.extend(ends);
                made_by.insert(ends[0]);
            }
            if let (Some(_), Some(before)) = (own, before) {
                ensure!(
                    needs.of_record(item).contains(&(before, Need::Later)),
                    "item {item} does not come after {before}"
                );
            }
            before = Some(item);
            let mut others = bodies
                .iter()
                .filter(|other| !parts[&body].contains(other.0));
            let other = others.find(|(_, ends)| ends.iter().any(|id| reached.contains(id)));
            ensure!(
                other.is_none(),
                "item {item} changes {body:?} and uses {other:?}"
            );
            if own.is_some() && !is_of_edges {
                let named = named_bodies(segment, item)?;
                ensure!(
                    named == made_by,
                    "item {item} names the bodies of {named:?} and not those of {made_by:?}"
                );
            }
            bodies.entry(body).or_insert([item; 2])[1] = item;
        }
        for wanted in wanted {
            ensure!(
                reached.contains(&wanted),
                "item {item} does not depend on {wanted}"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod faults;
