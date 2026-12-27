//! One target plan and one independent check per placed solid

use std::borrow::Cow;
use std::collections::HashSet;

use feruscad_files::{
    FileUnit, MOST_TRIANGLES, PartName, StepChild, StepGroup, StepPart, StepRepair, ThreeMfObject,
    read_glb, read_obj, read_stl, read_threemf, threemf_name, write_glb, write_obj_with_counts,
    write_threemf,
};
use feruscad_kernel::{Affine, Bounds, FileMesh, Mesh, Painted, Placement, Solid, V3, limit_now};

use crate::mesh::Occurrence;
use crate::plan::{encoding, readback};
use crate::select::Part;
use crate::{Format, Limits, Outcome, Policy, Refusal, Transfer};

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

fn label(id: &str, name: &str) -> PartName {
    PartName::from_label(name).unwrap_or_else(|_| id.parse().expect("generated part ID"))
}

impl<'a> MeshJob<'a> {
    pub(super) fn new(
        mut parts: Vec<Part<'a>>,
        source: Format,
        writer: Writer,
        policy: Policy,
        limits: &Limits,
        transfers: &mut Vec<Transfer>,
    ) -> Result<Self, Refusal> {
        let max = limits.triangles.min(MOST_TRIANGLES);
        let mut remaining = max;
        for part in &mut parts {
            if part.repair != StepRepair::None && policy != Policy::AllowRepairs {
                return Err(Refusal::RepairRequired);
            }
            let count = part
                .shape
                .solid()
                .triangle_count()
                .saturating_mul(part.places.len());
            remaining = remaining.checked_sub(count).ok_or(Refusal::LimitExceeded)?;
            if part.places.is_empty() {
                return Err(Refusal::UnavailableItem { id: part.id.into() });
            }
            if source == Format::Threemf && writer == Writer::Glb {
                let mut rounded = false;
                for copy in &mut part.places {
                    if let Some(rotation) = rounded_rotation(copy.at) {
                        copy.at = rotation.map();
                        rounded = true;
                    }
                }
                if rounded {
                    transfers.push(
                        Transfer::imported(
                            part.id,
                            "rotation",
                            Outcome::Approximated,
                            "rounded_rotation_normalized",
                        )
                        .detail("Rounded 3MF axes were restored to a rigid rotation"),
                    );
                }
            }
            writer.describe(part, source, transfers);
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

    fn occurrences(&self) -> impl Iterator<Item = (&Part<'a>, Occurrence<&'a str>)> {
        self.parts
            .iter()
            .flat_map(|p| p.places.iter().map(move |&place| (p, place)))
    }

    pub(super) fn encode(&self, limit: usize) -> Result<Encoded, Refusal> {
        let exact = |bytes| Encoded {
            bytes,
            counts: self
                .occurrences()
                .map(|(p, _)| p.shape.solid().triangle_count())
                .collect(),
        };
        match self.writer {
            Writer::Threemf => {
                let definitions: Vec<_> = self
                    .parts
                    .iter()
                    .map(|p| {
                        let places: Vec<_> = p.places.iter().map(|place| place.at).collect();
                        (threemf_name(p.places[0].name), p.shape, places)
                    })
                    .collect();
                let objects: Vec<_> = definitions
                    .iter()
                    .map(|(name, shape, places)| ThreeMfObject {
                        name,
                        shape,
                        places,
                    })
                    .collect();
                write_threemf(&objects).map(exact).map_err(encoding)
            }
            Writer::Glb => self.glb().map(exact),
            Writer::Stl => {
                let mut size = 84;
                let mut meshes = Vec::new();
                let mut counts = Vec::new();
                for (part, place) in self.occurrences() {
                    let solid = placed(part.shape.solid(), place.at)?;
                    let mesh = FileMesh::new([solid.as_ref()]).map_err(encoding)?;
                    let count = mesh.triangles().len();
                    size += 50 * count;
                    if size > limit {
                        return Err(Refusal::LimitExceeded);
                    }
                    counts.push(count);
                    meshes.push(mesh);
                }
                let bytes = FileMesh::to_stl_many(&meshes).map_err(encoding)?;
                Ok(Encoded { bytes, counts })
            }
            Writer::Obj => {
                let mut solids = Vec::new();
                for (part, place) in self.occurrences() {
                    solids.push((
                        label(part.id, place.name),
                        placed(part.shape.solid(), place.at)?.into_owned(),
                    ));
                }
                let (text, counts) = write_obj_with_counts(&solids).map_err(encoding)?;
                Ok(Encoded {
                    bytes: text.into_bytes(),
                    counts,
                })
            }
        }
    }

    fn glb(&self) -> Result<Vec<u8>, Refusal> {
        // only rigid maps fit a GLB placement in the solid writer
        let mut nodes = Vec::new();
        for (part, node) in self.occurrences() {
            let (shape, place): (Cow<'_, Painted>, _) = match Placement::new(node.at) {
                Ok(place) => (Cow::Borrowed(part.shape), place),
                Err(_) => (
                    Cow::Owned(part.shape.moved(node.at).map_err(encoding)?),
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
                    file.parts.iter().map(|p| (p.name.as_str(), p.mesh.mesh())),
                )
            }
            Writer::Glb => {
                let file = read_glb(bytes, FileUnit::Meter).map_err(readback)?;
                self.check_parts(
                    counts,
                    file.skipped,
                    file.parts.iter().map(|p| (p.name.as_str(), p.mesh.mesh())),
                )
            }
            Writer::Obj => {
                let file = read_obj(bytes, FileUnit::Millimeter).map_err(readback)?;
                self.check_parts(counts, 0, file.iter().map(|p| (p.name.as_str(), &p.mesh)))
            }
            Writer::Stl => {
                let file = read_stl(bytes, FileUnit::Millimeter).map_err(readback)?;
                if file.triangles().len() != counts.iter().sum::<usize>() {
                    return Err(readback("STL triangle count changed"));
                }
                // STL has no object records. Check each consecutive run against its source
                let mut triangles = file.places();
                for ((part, place), &count) in self.occurrences().zip(counts) {
                    check_bounds(
                        part.shape.solid(),
                        place.at,
                        self.writer,
                        triangles.by_ref().take(count).flatten(),
                    )?;
                }
                Ok(())
            }
        }?;
        let mut changes = Vec::new();
        for ((part, _), &count) in self.occurrences().zip(counts) {
            let before = part.shape.solid().triangle_count();
            if count < before {
                changes.push(
                    Transfer::imported(
                        part.id,
                        "surface_geometry",
                        Outcome::Approximated,
                        "float32_triangles_collapsed",
                    )
                    .detail(format!(
                        "Rounding reduced one copy from {before} triangles to {count}"
                    )),
                );
            }
        }
        Ok(changes)
    }

    fn check_parts<'m>(
        &self,
        counts: &[usize],
        skipped: usize,
        mut parts: impl Iterator<Item = (&'m str, &'m Mesh)>,
    ) -> Result<(), Refusal> {
        if skipped != 0 {
            return Err(readback("skipped output mesh"));
        }
        for ((part, place), &count) in self.occurrences().zip(counts) {
            let (name, mesh) = parts
                .next()
                .ok_or_else(|| readback("missing output occurrence"))?;
            let solid = part.shape.solid();
            if mesh.triangles().len() != count {
                return Err(readback("triangle count changed"));
            }
            let expected = if self.writer == Writer::Threemf {
                threemf_name(part.places[0].name).into_owned()
            } else {
                label(part.id, place.name).to_string()
            };
            if name != expected {
                return Err(readback("wrong output name"));
            }
            check_bounds(solid, place.at, self.writer, mesh.points().iter().copied())?;
        }
        if parts.next().is_some() {
            return Err(readback("extra output occurrence"));
        }
        Ok(())
    }
}

// six decimal places can put a true rotation outside Placement's 1e-9 limit.
// bound the change to each axis and leave reflections and stretches for baking
fn rounded_rotation(at: Affine) -> Option<Placement> {
    if Placement::new(at).is_ok() || at.x.cross(at.y).dot(at.z) <= 0. {
        return None;
    }
    let x = at.x.unit();
    let z = x.cross(at.y).unit();
    let y = z.cross(x);
    let delta = (at.x - x).len().max((at.y - y).len()).max((at.z - z).len());
    if delta > 2e-6 {
        return None;
    }
    Placement::new(Affine {
        x,
        y,
        z,
        origin: at.origin,
    })
    .ok()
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

fn check_bounds(
    solid: &Solid,
    at: Affine,
    writer: Writer,
    points: impl Iterator<Item = V3>,
) -> Result<(), Refusal> {
    limit_now().map_or(Ok(()), Err)?;
    let expected = bounds(solid.points().iter().map(|&p| at.point(p)));
    let actual = bounds(points);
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
    let tolerance = 1e-6 + scale * f64::from(f32::EPSILON) * 2.;
    if (actual.low - expected.low).len() > tolerance
        || (actual.high - expected.high).len() > tolerance
    {
        return Err(readback("placed bounds changed"));
    }
    Ok(())
}

impl Writer {
    fn describe(self, part: &Part<'_>, source: Format, transfers: &mut Vec<Transfer>) {
        use Outcome::{Approximated, Preserved, Translated, Unsupported};
        let mut add = |property, outcome, reason| {
            transfers.push(Transfer::imported(part.id, property, outcome, reason));
        };
        if source == Format::Step {
            add(
                "surface_geometry",
                Approximated,
                "target_requires_triangles",
            );
        } else if self == Writer::Threemf {
            add("surface_geometry", Preserved, "mesh_triangles");
        } else {
            add("surface_geometry", Approximated, "float32_coordinates");
        }
        if part.places.len() > 1 || part.places.iter().any(|p| p.at != Affine::IDENTITY) {
            match self {
                Self::Obj | Self::Stl => {
                    add("instances", Unsupported, "placements_baked_into_triangles")
                }
                Self::Glb if part.places.iter().any(|p| Placement::new(p.at).is_err()) => {
                    add("instances", Translated, "non_rigid_transform_baked")
                }
                _ => add("instances", Preserved, "shared_meshes_and_placements"),
            }
        }
        let colors = part.shape.triangle_colors();
        let painted = colors.iter().any(Option::is_some);
        if painted {
            match self {
                Self::Stl => add("color", Unsupported, "stl_has_no_metadata"),
                Self::Obj => add("color", Unsupported, "obj_without_mtl"),
                _ if part.color_approximated => {}
                _ => add("color", Preserved, "triangle_colors"),
            }
        }
        if (self == Self::Glb || (self == Self::Threemf && painted))
            && colors.iter().any(Option::is_none)
        {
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
    use crate::select::Part;
    use feruscad_files::{StepRepair, write_obj};
    use feruscad_kernel::{Affine, BoxPosition, ORIGIN, block, v3};

    #[test]
    fn valid_obj_with_wrong_placement_or_occurrence_count_fails_readback() {
        let solid = block(v3(1., 2., 3.), BoxPosition::Corner(ORIGIN)).unwrap();
        let paint = solid.painted();
        let mut job = MeshJob {
            writer: Writer::Obj,
            parts: vec![Part {
                id: "mesh-1",
                color_approximated: false,
                shape: &paint,
                repair: StepRepair::None,
                places: vec![Occurrence {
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
}
