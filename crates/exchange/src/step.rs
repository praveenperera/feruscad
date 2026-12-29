//! Keep original STEP curves for the exact writer. The normal STEP reader
//! exposes the solid and placements but releases its trim loops after import

use crate::{ExactBody, Refusal, geometry, plan::encoding};
use cadmpeg_codec_step::StepCodec;
use cadmpeg_ir::{Codec, index::ModelIndex, topology::BodyKind};
use eyre::{Result, WrapErr, ensure};
use feruscad_kernel::{Placement, Solid, Surface, Tolerance};
use std::{io::Cursor, sync::OnceLock};

#[derive(Debug)]
pub(super) struct Boundaries {
    source: Vec<u8>,
    start: usize,
    decoded: OnceLock<Decoded>,
}

impl Boundaries {
    pub fn new(source: Vec<u8>, start: usize) -> Self {
        Self {
            source,
            start,
            decoded: OnceLock::new(),
        }
    }

    pub fn for_solid(&self, solid: &Solid) -> Result<&ExactBody, Refusal> {
        let bodies = if let Some(decoded) = self.decoded.get() {
            decoded
        } else {
            let decoded = decode(&self.source[self.start..])
                .map_err(|e| encoding(format!("STEP boundary: {e:#}")))?;
            // a cancelled plan can retry in the next budget
            if let Some(limit) = feruscad_kernel::limit_now() {
                return Err(limit.into());
            }
            self.decoded.get_or_init(|| decoded)
        };
        // never assume two readers enumerate definitions in the same order
        if solid.face_numbers().iter().any(|&id| {
            solid.smooth_patch(id).is_none()
                && !matches!(
                    solid.surface(id),
                    Some(
                        Surface::Flat { .. }
                            | Surface::Cylinder { .. }
                            | Surface::Cone { .. }
                            | Surface::Sphere { .. }
                            | Surface::Torus { .. }
                    )
                )
        }) {
            return Err(encoding("unsupported STEP surface. No faceting"));
        }
        bodies.matching(solid)
    }
}

impl Decoded {
    fn matching(&self, solid: &Solid) -> Result<&ExactBody, Refusal> {
        let key = solid.topology().map_err(encoding)?;
        let mut found = None;
        for candidate in &self.solids {
            let topology = candidate.solid.topology().map_err(encoding)?;
            if crate::exact::matches(&key, &topology).map_err(encoding)? {
                found = Some(choose(found, candidate)?);
            }
        }
        found.ok_or_else(|| {
            encoding(format!(
                "cannot identify the selected exact STEP boundary{}",
                self.failure.as_deref().unwrap_or("")
            ))
        })
    }
}

fn choose<'a>(
    previous: Option<&'a ExactBody>,
    candidate: &'a ExactBody,
) -> Result<&'a ExactBody, Refusal> {
    let Some(first) = previous else {
        return Ok(candidate);
    };
    if !first
        .same_trims(candidate, Placement::STILL)
        .map_err(encoding)?
    {
        return Err(encoding("ambiguous STEP boundary for this occurrence"));
    }
    Ok(first)
}

#[derive(Debug, Default)]
struct Decoded {
    solids: Vec<ExactBody>,
    failure: Option<String>,
}

fn decode(bytes: &[u8]) -> Result<Decoded> {
    let decoded =
        StepCodec::default().decode(&mut Cursor::new(bytes), &geometry::decode_options())?;
    let ir = decoded.ir();
    let index = ModelIndex::new_model_only(ir);
    let mut bodies = Decoded::default();
    // an unusable definition must not prevent selecting a different one
    for body in &ir.geometry.bodies {
        let build = || {
            ensure!(
                body.kind == BodyKind::Solid && body.unstated.is_none(),
                "open shell or incomplete solid"
            );
            geometry::build(&ir.geometry, &index, &body.id, Tolerance::STANDARD)
        };
        match build().wrap_err_with(|| format!("body {}", body.id.as_str())) {
            Ok(exact) => bodies.solids.push(exact),
            Err(error) => bodies.failure = Some(format!(". Rejected {error:#}")),
        }
    }
    Ok(bodies)
}

#[cfg(test)]
mod tests {
    use super::{Decoded, decode};
    use crate::ExactBody;
    use feruscad_files::{RoundFaces, StepChild, StepGroup, StepPart, StepSchema, write_step};
    use feruscad_kernel::{BoxPosition, block, v3};

    fn cube(x: f64) -> ExactBody {
        let shape = block(v3(2., 2., 2.), BoxPosition::Corner(v3(x, 0., 0.)))
            .unwrap()
            .painted();
        let group = StepGroup {
            name: "test".parse().unwrap(),
            children: vec![StepChild::Part(StepPart {
                name: "cube".parse().unwrap(),
                shape: &shape,
                places: vec![Default::default()],
            })],
        };
        let step = write_step(&group, RoundFaces::Exact, StepSchema::Ap242).unwrap();
        decode(step.text().as_bytes())
            .unwrap()
            .solids
            .pop()
            .unwrap()
    }

    #[test]
    fn equivalent_matches_are_interchangeable_but_distinct_candidates_are_ambiguous() {
        let reference = cube(0.);
        let mut candidates = Decoded {
            solids: vec![cube(-0.00000075), cube(-0.00000074)],
            failure: None,
        };
        let selected = candidates.matching(&reference.solid).unwrap();
        assert!(std::ptr::eq(selected, &candidates.solids[0]));
        // each fits the reference within 1e-6 mm but they disagree with each other
        candidates.solids[1] = cube(0.00000075);
        let error = candidates.matching(&reference.solid).unwrap_err();
        assert!(error.to_string().contains("ambiguous STEP boundary"));
    }

    #[test]
    fn a_shared_edge_cannot_be_traversed_twice_in_the_same_direction() {
        let mut trim = cube(0.).boundary().clone();
        let edge = &mut trim.faces.iter_mut().next().unwrap().outlines[0][0];
        *edge = edge.turned();
        let err =
            ExactBody::with_point_loops(trim, Default::default(), Default::default()).unwrap_err();
        assert!(err.to_string().contains("non-manifold boundary"));
    }
}
