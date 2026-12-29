//! One target plan and one independent check per placed solid

use std::borrow::Cow;
use std::collections::HashSet;

use feruscad_files::{
    FileUnit, GlbPlacement, MeshAxes, PartName, StepChild, StepGroup, StepPart, StlWriter,
    ThreeMfObject, read_glb_placements, read_obj, read_stl_bounds, read_threemf, threemf_name,
    write_glb, write_obj_with_counts_within, write_threemf,
};
use feruscad_kernel::{
    Affine, Bounds, FileError, FileMesh, Mesh, Painted, Placement, Solid, V3, limit_now,
};

use crate::mesh::Occurrence;
use crate::plan::{encoding, readback};
use crate::select::Part;
use crate::{Format, Outcome, Refusal, Transfer};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Writer {
    Glb,
    Threemf,
    Stl,
    Obj,
}

#[derive(Debug)]
pub(super) struct MeshJob<'a> {
    writer: Writer,
    parts: Vec<Part<'a>>,
}

pub(super) struct Encoded {
    pub bytes: Vec<u8>,
    // in placement order, after the writer has rounded the coordinates
    counts: Vec<usize>,
}

/// What an output file says about one placed solid
struct Found<'m> {
    name: &'m str,
    triangles: usize,
    bounds: Bounds,
}

impl<'m> Found<'m> {
    fn mesh(name: &'m str, mesh: &Mesh) -> Self {
        Self {
            name,
            triangles: mesh.triangles().len(),
            bounds: bounds(mesh.points().iter().copied()),
        }
    }
}

impl<'m> From<&'m GlbPlacement> for Found<'m> {
    fn from(placed: &'m GlbPlacement) -> Self {
        Self {
            name: &placed.name,
            triangles: placed.triangles,
            bounds: placed.bounds,
        }
    }
}

pub(super) fn label(id: &str, name: &str) -> PartName {
    PartName::from_label(name).unwrap_or_else(|_| id.parse().expect("generated part ID"))
}

impl<'a> MeshJob<'a> {
    pub(super) fn new(
        mut parts: Vec<Part<'a>>,
        source: Format,
        writer: Writer,
        transfers: &mut Vec<Transfer>,
    ) -> Result<Self, Refusal> {
        for part in &mut parts {
            if part.shapes.is_empty() || part.places.is_empty() {
                return Err(Refusal::UnavailableItem { id: part.id.into() });
            }
            writer.describe(part, source, transfers);
            if writer == Writer::Threemf {
                // the writer groups build items by object. Keep the first name and
                // use the same order for encoding and independent bounds checks
                let first = part.places[0].at.mirrors();
                part.places.sort_by_key(|p| p.at.mirrors() != first);
            }
        }
        let mut document = |property, outcome, reason| {
            transfers.push(Transfer::imported("document", property, outcome, reason));
        };
        if writer == Writer::Glb {
            document("units", Outcome::Translated, "mm_to_m");
            document("axes", Outcome::Translated, "z_up_to_y_up");
        }
        if matches!(writer, Writer::Obj | Writer::Stl) {
            document("units", Outcome::Unsupported, "unitless_mm");
            let reason = if writer == Writer::Stl {
                "merged_placed_geometry"
            } else {
                "placed_objects"
            };
            transfers.push(
                Transfer::imported("document", "assembly", Outcome::Translated, reason).detail(
                    "Each placed solid uses millimeter coordinates without a Boolean union",
                ),
            );
        } else {
            transfers.push(
                Transfer::imported(
                    "document",
                    "assembly",
                    Outcome::Translated,
                    "shared_meshes_and_placements",
                )
                .detail("Nested groups become a flat list of placed parts"),
            );
        }
        Ok(Self { writer, parts })
    }

    fn occurrences(&self) -> impl Iterator<Item = (&Part<'a>, &'a Painted, Occurrence<&'a str>)> {
        self.parts.iter().flat_map(|part| {
            part.shapes
                .iter()
                .flat_map(move |shape| part.places.iter().map(move |&place| (part, shape, place)))
        })
    }

    fn placed_triangles(&self) -> usize {
        self.occurrences()
            .map(|(_, shape, _)| shape.solid().triangle_count())
            .fold(0, usize::saturating_add)
    }

    /// Triangles stored before rounding, including a mesh for each baked placement
    pub(super) fn encoded_triangles(&self) -> usize {
        let copies = |part: &Part<'_>, shape: &Solid| match self.writer {
            Writer::Stl | Writer::Obj => part.places.len(),
            Writer::Threemf => threemf_groups(part).count(),
            Writer::Glb => {
                let baked = part
                    .places
                    .iter()
                    .filter(|p| matches!(p.glb_transform(shape), GlbTransform::Bake))
                    .count();
                baked + usize::from(baked < part.places.len())
            }
        };
        self.parts
            .iter()
            .flat_map(|part| {
                part.shapes.iter().map(move |s| {
                    let solid = s.solid();
                    solid.triangle_count().saturating_mul(copies(part, solid))
                })
            })
            .fold(0, usize::saturating_add)
    }

    pub(super) fn encode(&self, limit: usize) -> Result<Encoded, Refusal> {
        let exact = |bytes| Encoded {
            bytes,
            counts: self
                .occurrences()
                .map(|(_, shape, _)| shape.solid().triangle_count())
                .collect(),
        };
        match self.writer {
            Writer::Threemf => self.threemf().map(exact),
            Writer::Glb => self.glb().map(exact),
            Writer::Stl => {
                // only the writer reports a full file, a mesh can also be too large by itself
                let full = |e| match e {
                    FileError::TooLarge => Refusal::LimitExceeded,
                    e => encoding(e),
                };
                let mut writer = StlWriter::new(self.placed_triangles(), limit).map_err(full)?;
                let mut counts = Vec::new();
                for (_, shape, place) in self.occurrences() {
                    let solid = placed(shape.solid(), place.at)?;
                    let mesh = FileMesh::new([solid.as_ref()]).map_err(encoding)?;
                    writer.push(&mesh).map_err(full)?;
                    counts.push(mesh.triangles().len());
                }
                let bytes = writer.finish().map_err(encoding)?;
                Ok(Encoded { bytes, counts })
            }
            Writer::Obj => {
                let full = |e| match e {
                    FileError::TooLarge => Refusal::LimitExceeded,
                    e => encoding(e),
                };
                let mut solids = Vec::new();
                for (part, shape, place) in self.occurrences() {
                    solids.push((
                        label(part.id, place.name),
                        placed(shape.solid(), place.at)?.into_owned(),
                    ));
                }
                let (text, counts) = write_obj_with_counts_within(&solids, limit).map_err(full)?;
                Ok(Encoded {
                    bytes: text.into_bytes(),
                    counts,
                })
            }
        }
    }

    fn threemf(&self) -> Result<Vec<u8>, Refusal> {
        let mut definitions = Vec::new();
        for part in &self.parts {
            let name = threemf_name(part.places[0].name);
            for shape in part.shapes {
                for group in threemf_groups(part) {
                    let (mesh, places) = if group[0].at.mirrors() {
                        // moving the painted solid reverses winding with the reflection
                        let moved = shape.moved(group[0].at).map_err(encoding)?;
                        (Cow::Owned(moved), vec![Affine::IDENTITY])
                    } else {
                        (Cow::Borrowed(shape), group.iter().map(|p| p.at).collect())
                    };
                    definitions.push((name.clone(), mesh, places));
                }
            }
        }
        let objects: Vec<_> = definitions
            .iter()
            .map(|(name, shape, places)| ThreeMfObject {
                name,
                shape,
                places,
            })
            .collect();
        write_threemf(&objects).map_err(encoding)
    }

    fn glb(&self) -> Result<Vec<u8>, Refusal> {
        // only rigid maps fit a GLB placement in the solid writer
        let mut nodes = Vec::new();
        for (part, shape, node) in self.occurrences() {
            let (shape, place): (Cow<'_, Painted>, _) = match node.glb_transform(shape.solid()) {
                GlbTransform::Rigid(place) | GlbTransform::Rounded(place) => {
                    (Cow::Borrowed(shape), place)
                }
                GlbTransform::Bake => (
                    Cow::Owned(shape.moved(node.at).map_err(encoding)?),
                    Placement::STILL,
                ),
            };
            nodes.push((label(part.id, node.name), shape, place));
        }
        let children = nodes
            .iter()
            .map(|(name, shape, place)| {
                StepChild::Part(StepPart {
                    name: name.clone(),
                    shape: shape.as_ref(),
                    places: vec![*place],
                })
            })
            .collect();
        let group = StepGroup {
            children,
            ..StepGroup::default()
        };
        Ok(write_glb(&group).map_err(encoding)?.into_bytes())
    }

    pub(super) fn check(&self, file: &Encoded) -> Result<Vec<Transfer>, Refusal> {
        let Encoded { bytes, counts } = file;
        if counts.len() != self.occurrences().count() {
            return Err(readback("incorrect number of emitted meshes"));
        }
        match self.writer {
            Writer::Threemf => {
                let file = read_threemf(bytes).map_err(readback)?;
                self.check_parts(
                    counts,
                    file.skipped,
                    file.parts
                        .iter()
                        .map(|p| Found::mesh(&p.name, p.mesh.mesh())),
                )
            }
            Writer::Glb => {
                let (parts, skipped) =
                    read_glb_placements(bytes, FileUnit::Meter).map_err(readback)?;
                self.check_parts(counts, skipped, parts.iter().map(Found::from))
            }
            Writer::Obj => {
                let file = read_obj(bytes, FileUnit::Millimeter).map_err(readback)?;
                self.check_parts(
                    counts,
                    0,
                    file.iter().map(|p| Found::mesh(&p.name, &p.mesh)),
                )
            }
            Writer::Stl => {
                // STL has no object records. Check each consecutive run against its source
                let boxes = read_stl_bounds(bytes, counts).map_err(readback)?;
                for ((_, shape, place), found) in self.occurrences().zip(boxes) {
                    check_bounds(shape.solid(), place.at, self.writer, found)?;
                }
                Ok(())
            }
        }?;
        let mut changes = Vec::new();
        let mut emitted = counts.iter();
        for part in &self.parts {
            let mut reduced = 0;
            let mut before = 0;
            let mut after = 0;
            for shape in part.shapes {
                let original = shape.solid().triangle_count();
                for &count in emitted.by_ref().take(part.places.len()) {
                    if count < original {
                        reduced += 1;
                        before += original;
                        after += count;
                    }
                }
            }
            if reduced > 0 {
                let detail = if reduced == 1 {
                    format!("Rounding reduced one copy from {before} triangles to {after}")
                } else {
                    format!(
                        "Rounding reduced {reduced} placed solids from {before} triangles to {after} in total"
                    )
                };
                changes.push(
                    Transfer::imported(
                        part.id,
                        "surface_geometry",
                        Outcome::Approximated,
                        "float32_triangles_collapsed",
                    )
                    .detail(detail),
                );
            }
        }
        Ok(changes)
    }

    fn check_parts<'m>(
        &self,
        counts: &[usize],
        skipped: usize,
        mut parts: impl Iterator<Item = Found<'m>>,
    ) -> Result<(), Refusal> {
        if skipped != 0 {
            return Err(readback("skipped output mesh"));
        }
        for ((part, shape, place), &count) in self.occurrences().zip(counts) {
            let found = parts
                .next()
                .ok_or_else(|| readback("missing output occurrence"))?;
            if found.triangles != count {
                return Err(readback("triangle count changed"));
            }
            let expected = if self.writer == Writer::Threemf {
                threemf_name(part.places[0].name).into_owned()
            } else {
                label(part.id, place.name).to_string()
            };
            if found.name != expected {
                return Err(readback("wrong output name"));
            }
            check_bounds(shape.solid(), place.at, self.writer, found.bounds)?;
        }
        if parts.next().is_some() {
            return Err(readback("extra output occurrence"));
        }
        Ok(())
    }
}

// each reflected copy needs its own mesh. All other copies share one
fn threemf_groups<'a, 'n>(part: &'a Part<'n>) -> impl Iterator<Item = &'a [Occurrence<&'n str>]> {
    part.places
        .chunk_by(|a, b| !a.at.mirrors() && !b.at.mirrors())
}

enum GlbTransform {
    Rigid(Placement),
    Rounded(Placement),
    Bake,
}

impl<N> Occurrence<N> {
    fn glb_transform(&self, solid: &Solid) -> GlbTransform {
        let at = self.at;
        if let Ok(place) = Placement::new(at) {
            return GlbTransform::Rigid(place);
        }
        if self.axes != MeshAxes::Matrix {
            return GlbTransform::Bake;
        }

        let Some(rotation) = rounded_rotation(at) else {
            return GlbTransform::Bake;
        };

        let unit = rotation.map();
        let local = solid.bounds();
        let extent = local.high.high(-local.low);
        let abs = |v: V3| v.high(-v);
        let drift = abs(at.x - unit.x) * extent.x
            + abs(at.y - unit.y) * extent.y
            + abs(at.z - unit.z) * extent.z;
        // reserve one float32 epsilon for vertex rounding during encoding
        let radius = local.low.len().max(local.high.len());
        if drift.len() <= bounds_tolerance(radius) - radius * f64::from(f32::EPSILON) {
            GlbTransform::Rounded(rotation)
        } else {
            GlbTransform::Bake
        }
    }
}

fn rounded_rotation(at: Affine) -> Option<Placement> {
    let aligned = |v: V3| [v.x, v.y, v.z].into_iter().filter(|&c| c != 0.).count() == 1;
    if [at.x, at.y, at.z].into_iter().all(aligned) {
        return None;
    }

    // Two polar iterations remove six-decimal rounding without favoring any axis.
    let mut turn = at;
    for _ in 0..2 {
        let Affine { x, y, z, .. } = turn;
        let cofactor = y.cross(z);
        let det = x.dot(cofactor);
        if !det.is_finite() || det <= 0. {
            return None;
        }
        turn.x = (x + cofactor * det.recip()) * 0.5;
        turn.y = (y + z.cross(x) * det.recip()) * 0.5;
        turn.z = (z + x.cross(y) * det.recip()) * 0.5;
    }
    let delta = (at.x - turn.x)
        .len()
        .max((at.y - turn.y).len())
        .max((at.z - turn.z).len());
    if delta > 2e-6 {
        return None;
    }
    Placement::new(turn).ok()
}

fn placed(solid: &Solid, at: Affine) -> Result<Cow<'_, Solid>, Refusal> {
    limit_now().map_or(Ok(()), Err)?;
    if at == Affine::IDENTITY {
        Ok(Cow::Borrowed(solid))
    } else {
        solid.moved(at).map(Cow::Owned).map_err(encoding)
    }
}

fn bounds(points: impl Iterator<Item = V3>) -> Bounds {
    points.fold(Bounds::NONE, |b, p| b.join(Bounds { low: p, high: p }))
}

fn bounds_tolerance(scale: f64) -> f64 {
    1e-6 + scale * f64::from(f32::EPSILON) * 2.
}

fn check_bounds(solid: &Solid, at: Affine, writer: Writer, actual: Bounds) -> Result<(), Refusal> {
    limit_now().map_or(Ok(()), Err)?;
    let expected = bounds(solid.points().iter().map(|&p| at.point(p)));
    // binary formats round to f32, sometimes before applying a placement
    let mut scale = expected
        .low
        .len()
        .max(expected.high.len())
        .max(solid.bounds().size().len());
    if writer == Writer::Glb {
        let local = solid.bounds();
        let gain = at.x.len().max(at.y.len()).max(at.z.len()).max(1.);
        scale = scale.max(local.low.len().max(local.high.len()) * gain);
    }
    let tolerance = bounds_tolerance(scale);
    if (actual.low - expected.low).len() > tolerance
        || (actual.high - expected.high).len() > tolerance
    {
        return Err(readback("placed bounds changed"));
    }
    Ok(())
}

impl Writer {
    fn describe(self, part: &Part<'_>, source: Format, transfers: &mut Vec<Transfer>) {
        use crate::select::Colors;
        use Outcome::{Approximated, Preserved, Translated, Unsupported};
        transfers.extend(part.colors.loss(part.id));
        let (outcome, reason) = if source.has_exact_solids() {
            (Approximated, "target_requires_triangles")
        } else if self == Writer::Threemf {
            (Preserved, "mesh_triangles")
        } else {
            (Approximated, "float32_coordinates")
        };
        transfers.push(Transfer::imported(
            part.id,
            "surface_geometry",
            outcome,
            reason,
        ));
        if part.places.len() > 1 || part.places.iter().any(|p| p.at != Affine::IDENTITY) {
            let instances =
                |outcome, reason| Transfer::imported(part.id, "instances", outcome, reason);
            match self {
                Self::Obj | Self::Stl => {
                    transfers.push(instances(Unsupported, "placements_baked_into_triangles"))
                }
                Self::Glb => {
                    let mut rounded = false;
                    let mut baked = false;
                    for shape in part.shapes {
                        for place in &part.places {
                            match place.glb_transform(shape.solid()) {
                                GlbTransform::Rigid(_) => {}
                                GlbTransform::Rounded(_) => rounded = true,
                                GlbTransform::Bake => baked = true,
                            }
                        }
                    }
                    if rounded {
                        transfers.push(
                            Transfer::imported(
                                part.id,
                                "rotation",
                                Approximated,
                                "rounded_rotation_normalized",
                            )
                            .detail(format!(
                                "Rounded {} axes were restored to a rigid rotation",
                                source.name().to_ascii_uppercase()
                            )),
                        );
                    }
                    transfers.push(if baked {
                        instances(Translated, "non_rigid_transform_baked")
                    } else {
                        instances(Preserved, "shared_meshes_and_placements")
                    });
                }
                Self::Threemf if part.places.iter().any(|p| p.at.mirrors()) => {
                    let mirrors = part.places.iter().filter(|p| p.at.mirrors()).count();
                    let shared = part.places.len() - mirrors;
                    transfers.push(instances(Translated, "mirrored_transform_baked").detail(
                        format!("Stored {mirrors} mirrored placements as outward-facing meshes"),
                    ));
                    if shared > 0 {
                        transfers.push(
                            instances(Preserved, "shared_meshes_and_placements")
                                .detail(format!("Kept {shared} placements on the original mesh")),
                        );
                    }
                }
                _ => transfers.push(instances(Preserved, "shared_meshes_and_placements")),
            }
        }
        let mut add = |property, outcome, reason| {
            transfers.push(Transfer::imported(part.id, property, outcome, reason));
        };
        let mut painted = false;
        let mut gray = false;
        for shape in part.shapes {
            let colors = shape.triangle_colors();
            let has_color = colors.iter().any(Option::is_some);
            painted |= has_color;
            gray |= (self == Self::Glb || (self == Self::Threemf && has_color))
                && colors.iter().any(Option::is_none);
        }
        if painted {
            match self {
                Self::Stl => add("color", Unsupported, "stl_has_no_metadata"),
                Self::Obj => add("color", Unsupported, "obj_without_mtl"),
                _ if !matches!(part.colors, Colors::Exact) => {}
                _ => add("color", Preserved, "triangle_colors"),
            }
        }
        if gray {
            add("appearance", Translated, "unpainted_faces_light_gray");
        }
        let named = part.places.iter().any(|p| !p.name.is_empty());
        match self {
            Self::Stl if !named => {}
            Self::Stl => add("name", Unsupported, "stl_has_no_metadata"),
            Self::Threemf => {
                let first = part.places[0].name;
                let shared = threemf_name(first);
                let distinct = part.places.iter().any(|p| p.name != first);
                if distinct {
                    transfers.push(
                        Transfer::imported(part.id, "name", Translated, "shared_object_name")
                            .detail(format!("All selected copies use the name {shared}")),
                    );
                }
                if first != shared {
                    renamed(part.id, &shared, transfers);
                } else if named && !distinct {
                    transfers.push(Transfer::imported(part.id, "name", Preserved, "named_mesh"));
                }
            }
            Self::Glb | Self::Obj => {
                let mut changed = false;
                let mut seen = HashSet::new();
                for p in &part.places {
                    if !seen.insert(p.name) {
                        continue;
                    }
                    let emitted = label(part.id, p.name).to_string();
                    if emitted != p.name {
                        renamed(part.id, &emitted, transfers);
                        changed = true;
                    }
                }
                if named && !changed {
                    transfers.push(Transfer::imported(part.id, "name", Preserved, "named_mesh"));
                }
            }
        }
    }
}

fn renamed(id: &str, name: &str, transfers: &mut Vec<Transfer>) {
    transfers.push(
        Transfer::imported(id, "name", Outcome::Translated, "part_name_sanitized")
            .detail(format!("Output name is {name}")),
    );
}

#[cfg(test)]
mod tests {
    use super::{Encoded, MeshJob, Occurrence, Writer};
    use crate::Refusal;
    use crate::select::{Colors, Part};
    use feruscad_files::{MeshAxes, write_obj};
    use feruscad_kernel::{Affine, BoxPosition, ORIGIN, Painted, block, v3};

    fn job<'a>(writer: Writer, shape: &'a Painted, shifts: &[(&'a str, f64)]) -> MeshJob<'a> {
        let places = shifts.iter().map(|&(name, x)| Occurrence {
            axes: MeshAxes::Rigid,
            name,
            at: Affine::shift(v3(x, 0., 0.)),
        });
        MeshJob {
            writer,
            parts: vec![Part {
                id: "mesh-1",
                colors: Colors::Exact,
                shapes: std::slice::from_ref(shape),
                places: places.collect(),
            }],
        }
    }

    #[test]
    fn streamed_checks_find_every_change_between_the_plan_and_the_file() {
        let shape = block(v3(1., 2., 3.), BoxPosition::Corner(ORIGIN))
            .unwrap()
            .painted();
        let refusal = |job: &MeshJob, file: &Encoded| match job.check(file) {
            Err(Refusal::ReadbackFailed { message }) => message,
            other => panic!("{other:?}"),
        };
        let written = [("a", 0.), ("b", 5.)];
        for writer in [Writer::Glb, Writer::Stl] {
            let mut file = job(writer, &shape, &written).encode(1 << 20).unwrap();
            assert_eq!(file.counts, [12, 12]);
            assert!(
                job(writer, &shape, &written)
                    .check(&file)
                    .unwrap()
                    .is_empty()
            );
            for moved in [[("a", 0.), ("b", 5.01)], [("a", 5.), ("b", 0.)]] {
                assert_eq!(
                    refusal(&job(writer, &shape, &moved), &file),
                    "placed bounds changed"
                );
            }
            file.counts = vec![11, 13];
            let message = refusal(&job(writer, &shape, &written), &file);
            let expected = match writer {
                Writer::Glb => "triangle count changed",
                _ => "placed bounds changed",
            };
            assert_eq!(message, expected);
        }
        let mut file = job(Writer::Glb, &shape, &written).encode(1 << 20).unwrap();
        let named = [("a", 0.), ("c", 5.)];
        assert_eq!(
            refusal(&job(Writer::Glb, &shape, &named), &file),
            "wrong output name"
        );
        file.counts.pop();
        assert_eq!(
            refusal(&job(Writer::Glb, &shape, &written[..1]), &file),
            "extra output occurrence"
        );
        file.counts = vec![12; 3];
        let more = [written[0], written[1], ("c", 9.)];
        assert_eq!(
            refusal(&job(Writer::Glb, &shape, &more), &file),
            "missing output occurrence"
        );
    }

    #[test]
    fn glb_readback_rejects_a_copy_that_lost_its_scale() {
        let shape = block(v3(1000., 1000., 1000.), BoxPosition::Corner(ORIGIN))
            .unwrap()
            .painted();
        let mut source = job(Writer::Glb, &shape, &[("a", 0.), ("b", 2000.)]);
        let rigid = source.encode(1 << 20).unwrap();
        let second = &mut source.parts[0].places[1];
        second.axes = MeshAxes::Scaled;
        second.at.x.x = 1.0000015;
        let plan = MeshJob::new(
            source.parts,
            crate::Format::Glb,
            Writer::Glb,
            &mut Vec::new(),
        )
        .unwrap();
        assert!(
            matches!(plan.check(&rigid), Err(Refusal::ReadbackFailed { message }) if message == "placed bounds changed")
        );
    }

    #[test]
    fn valid_obj_with_wrong_placement_or_occurrence_count_fails_readback() {
        let solid = block(v3(1., 2., 3.), BoxPosition::Corner(ORIGIN)).unwrap();
        let paint = solid.painted();
        let mut job = MeshJob {
            writer: Writer::Obj,
            parts: vec![Part {
                id: "mesh-1",
                colors: Colors::Exact,
                shapes: std::slice::from_ref(&paint),
                places: vec![Occurrence {
                    axes: MeshAxes::Rigid,
                    name: "box",
                    at: Affine::shift(v3(1., 0., 0.)),
                }],
            }],
        };
        let bytes = write_obj(&[("box".parse().unwrap(), solid)]).unwrap();
        let mut file = Encoded {
            bytes: bytes.into_bytes(),
            counts: vec![12],
        };
        assert!(
            matches!(job.check(&file), Err(Refusal::ReadbackFailed { message }) if message == "placed bounds changed")
        );
        job.parts[0].places = vec![
            Occurrence {
                axes: MeshAxes::Rigid,
                name: "box",
                at: Affine::IDENTITY
            };
            2
        ];
        file.counts.push(12);
        assert!(
            matches!(job.check(&file), Err(Refusal::ReadbackFailed { message }) if message == "missing output occurrence")
        );
    }

    #[test]
    fn obj_writer_enforces_output_byte_limit_incrementally() {
        let solid = block(v3(1., 2., 3.), BoxPosition::Corner(ORIGIN))
            .unwrap()
            .painted();
        let job = job(Writer::Obj, &solid, &[("box", 0.)]);
        let full = job.encode(1 << 20).unwrap();
        assert_eq!(
            job.encode(full.bytes.len() - 1).err(),
            Some(Refusal::LimitExceeded)
        );
        assert_eq!(job.encode(32).err(), Some(Refusal::LimitExceeded));
    }
}
