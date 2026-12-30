//! Compare the archive with the source stages and the lowered construction

use super::{
    formula::Kind,
    readback::bindings::{Dimensions, Makers},
    recipe::{BodyId, Recipe, Step},
    structure::{
        design::{SKETCH, named_bodies},
        item,
        kernel::Stream,
        names,
        package::Package,
        parameter, plane,
        segment::Segment,
        tables::{Need, Needs, Table, Timeline},
    },
    write::kind,
};
use crate::{
    exact,
    fusion::{self, assembly::Assembly},
    geometry,
};
use cadmpeg_codec_f3d::F3dCodec;
use cadmpeg_ir::{Codec, index::ModelIndex, topology::BodyKind, validate::validate_neutral};
use eyre::{OptionExt, Result, WrapErr, bail, ensure};
use feruscad_kernel::{ShapeErrorKind, Solid, Surface};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Cursor,
};

const CM: f64 = 10.;
const SPECK: f64 = 1e-6;

// a Boolean can leave a mesh vertex on a chord where a plane cuts a cylinder.
// STEP restores the analytic intersection. Use the exact trims as the reference
// only when the original topology comparison fails, without relaxing edge checks
fn restored(source: &Solid) -> Result<Solid> {
    let step = super::lower::exchange(
        std::slice::from_ref(source),
        feruscad_files::RoundFaces::Exact,
    )?;
    ensure!(step.curved.facets == 0, "cannot restore exact trims");
    let model = feruscad_files::read_step(step.into_text().as_bytes(), fusion::tolerance())?;
    let solids = model.solids()?;
    let [restored] = solids.as_slice() else {
        bail!("expected one exact solid")
    };
    crate::brep::check_surfaces(source, std::iter::once(restored))?;
    Ok(restored.clone())
}

fn restored_matches(source: &Solid, saved: &Solid) -> Result<bool> {
    let source = restored(source)?;
    let source = source.topology()?;
    Ok(exact::matches(&source, &saved.topology()?)?
        || exact::matches(&source, &restored(saved)?.topology()?)?)
}

pub(super) fn same(source: &Solid, saved: &Solid) -> Result<()> {
    let (a, b) = (source.topology()?, saved.topology()?);
    ensure!(
        exact::matches(&a, &b)? || restored_matches(source, saved)?,
        "face or edge mismatch ({} vs {} faces, {} vs {} edges)",
        a.faces().len(),
        b.faces().len(),
        a.edges().len(),
        b.edges().len()
    );
    // curved faces can use different chord subdivisions in the two solids
    let mut allowance = source.volume() * 1e-8;
    let mut gap = 1e-6_f64;
    for (body, topology) in [(source, &a), (saved, &b)] {
        for face in topology
            .faces()
            .iter()
            .filter(|f| !matches!(f.surface(), Surface::Flat { .. }))
        {
            let chord = body
                .chord_bound(face.number())
                .unwrap_or(2. * STANDARD_CHORD);
            allowance += face.area() * chord;
            gap = gap.max(chord);
        }
    }
    let (a, b) = (source.bounds(), saved.bounds());
    ensure!(
        a.low.distance_to(b.low) <= gap * 3_f64.sqrt() * 2.
            && a.high.distance_to(b.high) <= gap * 3_f64.sqrt() * 2.,
        "solid bounds changed"
    );
    ensure!(source.area() > 0., "empty boundary");
    exact::check_volume(source, saved, allowance / source.area())
}

/// How a body that the steps make is like the one of the source
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Likeness {
    /// Each face and edge is the same
    Same,
    /// Only the facets of curved faces lie elsewhere, which can leave or close a sliver where such
    /// a face touches another one
    Facets,
}

pub(super) fn likeness(source: &Solid, built: &Solid) -> Result<Likeness> {
    let Err(unlike) = same(source, built) else {
        return Ok(Likeness::Same);
    };
    let chords = [source, built].map(|body| -> Result<f64> {
        let topology = body.topology()?;
        let faces = topology.faces().iter();
        let curved = faces.filter(|own| !matches!(own.surface(), Surface::Flat { .. }));
        let chords = curved.map(|own| body.chord_bound(own.number()));
        let chords = chords.map(|own| own.unwrap_or(2. * STANDARD_CHORD));
        Ok(chords.fold(0.0, f64::max))
    });
    let [own, other] = chords;
    let within = own? + other?;
    if within > 0.0 && close(source, built, within).is_ok() && is_film_apart(source, built, within)?
    {
        return Ok(Likeness::Facets);
    }
    Err(unlike)
}

/// Whether what only one of two bodies has is nowhere thicker than twice some mm
fn is_film_apart(source: &Solid, built: &Solid, within: f64) -> Result<bool> {
    let mut volume = 0.0;
    for (own, other) in [(source, built), (built, source)] {
        let film = match own.cut(other) {
            Ok(film) => film,
            Err(error) if error.kind == ShapeErrorKind::Nothing => continue,
            Err(error) => return Err(error.into()),
        };
        volume += film.volume();
        let (probe, nearby) = (film.probe(), film.nearby());
        // a ball of this radius that touches the middle of a facet from inside
        let is_thick = film.places().any(|[a, b, c]| {
            let across = (b - a).cross(c - a);
            if across.len() == 0.0 {
                return false;
            }
            let middle = (a + b + c) * (1.0 / 3.0);
            let ball = middle - across * (1.01 * within / across.len());
            nearby.nearest(ball).distance_to(ball) > within && probe.contains(ball)
        });
        if is_thick {
            return Ok(false);
        }
    }
    Ok(volume <= within * source.area())
}

/// Whether no place of either surface is farther than some mm from the other one
pub(super) fn close(source: &Solid, built: &Solid, within: f64) -> Result<()> {
    ensure!(
        source.euler() == built.euler(),
        "the bodies have {} and {} tunnels",
        1 - source.euler() / 2,
        1 - built.euler() / 2
    );
    for (own, other) in [(source, built), (built, source)] {
        let nearby = other.nearby();
        let middles = own.places().map(|[a, b, c]| (a + b + c) * (1.0 / 3.0));
        for at in own.points().iter().copied().chain(middles) {
            let off = nearby.nearest(at).distance_to(at);
            ensure!(off <= within, "the bodies are {off:.4} mm apart at {at:?}");
        }
    }
    let gap = (source.volume() - built.volume()).abs() / source.area();
    ensure!(
        gap <= within,
        "the volumes differ by {gap:.4} mm all around"
    );
    Ok(())
}

// the kernel keeps the chord private. Check this value against STANDARD in tests
const STANDARD_CHORD: f64 = 0.01;

pub(super) fn archive(bytes: &[u8], expected: &[Solid], recipe: Option<&Recipe>) -> Result<()> {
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
        None => same(source, saved),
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
    let package = Package::read(bytes)?;
    ensure!(
        !package.find("Breps.BlobParts", ".smbh").is_empty(),
        "the file has no history of its solids"
    );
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

/// Checks that Fusion can open the stored solids and find their bodies again. A `.smbh` file has a
/// history, also where no step made its body, and gives a tag there that no body has or had
pub(super) fn streams(package: &Package) -> Result<()> {
    for ending in [".smb", ".smbh"] {
        for path in package.find("Breps.BlobParts", ending) {
            let stream = Stream::read(package.get(path)?)?;
            stream
                .check_edges_name_uses()
                .wrap_err_with(|| path.to_owned())?;
            stream.check_body_tags().wrap_err_with(|| path.to_owned())?;
            if ending == ".smbh" {
                stream.next_free_tag().wrap_err_with(|| path.to_owned())?;
            }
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
    let mut makers = Makers::new();
    for ((id, _), step) in timeline.into_iter().zip(recipe.steps()) {
        if let Some(body) = step.made() {
            makers.insert(body, id);
        }
        super::readback::bindings::check(recipe, segment, id, step, &makers, &mut targets)?;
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
mod tests {
    use super::{Likeness, STANDARD_CHORD, is_film_apart, likeness};
    use feruscad_kernel::{Affine, RoundOptions, Solid, Tolerance, cylinder, v3};

    fn post(radius: f64, height: f64) -> Solid {
        cylinder(radius, height, RoundOptions::default()).unwrap()
    }

    #[test]
    fn fallback_chord_tracks_the_kernel() {
        assert_eq!(
            Tolerance::new(STANDARD_CHORD, 8.).unwrap(),
            Tolerance::STANDARD
        );
    }

    #[test]
    fn a_narrow_deep_bore_cannot_vanish() {
        let post = post(10., 20.);
        assert_eq!(likeness(&post, &post).unwrap(), Likeness::Same);
        let pin = self::post(0.015, 18.);
        let pin = pin.moved(Affine::shift(v3(3., 2., 5.))).unwrap();
        let bored = post.cut(&pin).unwrap();
        assert_eq!(bored.euler(), post.euler());
        // what is missing is nowhere thick, and there is little of it
        assert!(is_film_apart(&bored, &post, 0.02).unwrap());
        for (source, built) in [(&bored, &post), (&post, &bored)] {
            let why = likeness(source, built).unwrap_err();
            assert!(!why.to_string().is_empty());
        }
    }
}

#[cfg(test)]
mod faults;
