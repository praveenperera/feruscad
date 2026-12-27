//! One target plan and one independent check per placed solid

use std::borrow::Cow;

use feruscad_files::{
    FileUnit, MOST_TRIANGLES, PartName, StepChild, StepGroup, StepPart, StepRepair, ThreeMfObject,
    read_glb, read_obj, read_stl, read_threemf, write_glb, write_obj, write_threemf,
};
use feruscad_kernel::{Affine, Bounds, FileMesh, Mesh, Painted, Placement, Solid, V3, limit_now};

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
    triangles: usize,
}

fn label(part: &Part<'_>) -> PartName {
    PartName::from_label(part.name).unwrap_or_else(|_| part.id.parse().expect("generated part ID"))
}

impl<'a> MeshJob<'a> {
    pub(super) fn new(
        parts: Vec<Part<'a>>,
        source: Format,
        writer: Writer,
        policy: Policy,
        limits: &Limits,
        transfers: &mut Vec<Transfer>,
    ) -> Result<Self, Refusal> {
        let max = limits.triangles.min(MOST_TRIANGLES);
        let mut remaining = max;
        for part in &parts {
            if part.repair != StepRepair::None && policy != Policy::AllowRepairs {
                return Err(Refusal::RepairRequired);
            }
            let count = part
                .shape
                .solid()
                .triangle_count()
                .saturating_mul(part.places.len());
            remaining = remaining.checked_sub(count).ok_or(Refusal::LimitExceeded)?;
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
        Ok(Self {
            writer,
            parts,
            triangles: max - remaining,
        })
    }

    fn occurrences(&self) -> impl Iterator<Item = (&Part<'a>, Affine)> {
        self.parts
            .iter()
            .flat_map(|p| p.places.iter().map(move |&at| (p, at)))
    }

    pub(super) fn encode(&self, limit: usize) -> Result<Vec<u8>, Refusal> {
        match self.writer {
            Writer::Threemf => {
                let objects: Vec<_> = self
                    .parts
                    .iter()
                    .map(|p| ThreeMfObject {
                        name: p.name,
                        shape: p.shape,
                        places: &p.places,
                    })
                    .collect();
                write_threemf(&objects).map_err(encoding)
            }
            Writer::Glb => self.glb(),
            Writer::Stl => {
                if 84 + 50 * self.triangles > limit {
                    return Err(Refusal::LimitExceeded);
                }
                // check each part independently so flush faces survive
                let mut meshes = Vec::new();
                for (part, at) in self.occurrences() {
                    let solid = placed(part.shape.solid(), at)?;
                    meshes.push(FileMesh::new([solid.as_ref()]).map_err(encoding)?);
                }
                FileMesh::to_stl_many(&meshes).map_err(encoding)
            }
            Writer::Obj => {
                let mut solids = Vec::new();
                for (part, at) in self.occurrences() {
                    solids.push((label(part), placed(part.shape.solid(), at)?.into_owned()));
                }
                write_obj(&solids).map(String::into_bytes).map_err(encoding)
            }
        }
    }

    fn glb(&self) -> Result<Vec<u8>, Refusal> {
        // only rigid maps fit a GLB placement in the solid writer
        let mut nodes = Vec::new();
        for part in &self.parts {
            let name = label(part);
            for &at in &part.places {
                let (shape, place): (Cow<'_, Painted>, _) = match Placement::new(at) {
                    Ok(place) => (Cow::Borrowed(part.shape), place),
                    Err(_) => (
                        Cow::Owned(part.shape.moved(at).map_err(encoding)?),
                        Placement::STILL,
                    ),
                };
                nodes.push((name.clone(), shape, place));
            }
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

    pub(super) fn check(&self, bytes: &[u8]) -> Result<(), Refusal> {
        match self.writer {
            Writer::Threemf => {
                let file = read_threemf(bytes).map_err(readback)?;
                self.check_parts(
                    file.skipped,
                    file.parts.iter().map(|p| (p.name.as_str(), p.mesh.mesh())),
                )
            }
            Writer::Glb => {
                let file = read_glb(bytes, FileUnit::Meter).map_err(readback)?;
                self.check_parts(
                    file.skipped,
                    file.parts.iter().map(|p| (p.name.as_str(), p.mesh.mesh())),
                )
            }
            Writer::Obj => {
                let file = read_obj(bytes, FileUnit::Millimeter).map_err(readback)?;
                self.check_parts(0, file.iter().map(|p| (p.name.as_str(), &p.mesh)))
            }
            Writer::Stl => {
                let file = read_stl(bytes, FileUnit::Millimeter).map_err(readback)?;
                if file.triangles().len() != self.triangles {
                    return Err(readback("STL triangle count changed"));
                }
                // STL has no object records. Check each consecutive run against its source
                let mut triangles = file.places();
                for (part, at) in self.occurrences() {
                    let count = part.shape.solid().triangle_count();
                    check_bounds(
                        part.shape.solid(),
                        at,
                        triangles.by_ref().take(count).flatten(),
                    )?;
                }
                Ok(())
            }
        }
    }

    fn check_parts<'m>(
        &self,
        skipped: usize,
        mut parts: impl Iterator<Item = (&'m str, &'m Mesh)>,
    ) -> Result<(), Refusal> {
        if skipped != 0 {
            return Err(readback("skipped output mesh"));
        }
        for (part, at) in self.occurrences() {
            let (name, mesh) = parts
                .next()
                .ok_or_else(|| readback("missing output occurrence"))?;
            let solid = part.shape.solid();
            if mesh.triangles().len() != solid.triangle_count() {
                return Err(readback("triangle count changed"));
            }
            let expected = if self.writer == Writer::Threemf {
                part.name.to_owned()
            } else {
                label(part).to_string()
            };
            if name != expected {
                return Err(readback("wrong output name"));
            }
            check_bounds(solid, at, mesh.points().iter().copied())?;
        }
        if parts.next().is_some() {
            return Err(readback("extra output occurrence"));
        }
        Ok(())
    }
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
    points: impl Iterator<Item = V3>,
) -> Result<(), Refusal> {
    limit_now().map_or(Ok(()), Err)?;
    let expected = bounds(solid.points().iter().map(|&p| at.point(p)));
    let actual = bounds(points);
    // binary formats round to f32, sometimes before applying a placement
    let scale = expected
        .low
        .len()
        .max(expected.high.len())
        .max(solid.bounds().size().len());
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
        if part.places.len() > 1 || part.places.iter().any(|&p| p != Affine::IDENTITY) {
            match self {
                Self::Obj | Self::Stl => {
                    add("instances", Unsupported, "placements_baked_into_triangles")
                }
                Self::Glb if part.places.iter().any(|&p| Placement::new(p).is_err()) => {
                    add("instances", Translated, "non_rigid_transform_baked")
                }
                _ => add("instances", Preserved, "shared_meshes_and_placements"),
            }
        }
        let colors = part.shape.triangle_colors();
        if colors.iter().any(Option::is_some) {
            match self {
                Self::Stl => add("color", Unsupported, "stl_has_no_metadata"),
                Self::Obj => add("color", Unsupported, "obj_without_mtl"),
                _ => add("color", Preserved, "triangle_colors"),
            }
        }
        if self == Self::Glb && colors.iter().any(Option::is_none) {
            add("appearance", Translated, "unpainted_faces_light_gray");
        }
        match self {
            Self::Stl => add("name", Unsupported, "stl_has_no_metadata"),
            Self::Threemf => add("name", Preserved, "named_mesh"),
            Self::Glb | Self::Obj => {
                let emitted = label(part).to_string();
                if emitted == part.name {
                    add("name", Preserved, "named_mesh");
                } else {
                    transfers.push(
                        Transfer::imported(part.id, "name", Translated, "part_name_sanitized")
                            .detail(format!("Output name is {emitted}")),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MeshJob, Writer};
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
                name: "box",
                shape: &paint,
                repair: StepRepair::None,
                places: vec![Affine::shift(v3(1., 0., 0.))],
            }],
            triangles: 12,
        };
        let bytes = write_obj(&[("box".parse().unwrap(), solid)]).unwrap();
        assert!(
            matches!(job.check(bytes.as_bytes()), Err(Refusal::ReadbackFailed { message }) if message == "placed bounds changed")
        );
        job.parts[0].places = vec![Affine::IDENTITY; 2];
        assert!(
            matches!(job.check(bytes.as_bytes()), Err(Refusal::ReadbackFailed { message }) if message == "missing output occurrence")
        );
    }
}
