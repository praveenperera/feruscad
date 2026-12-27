//! Target-specific plans and output checks

use std::fmt::Display;
use std::ptr;

use crate::select::{Geometry, Part};
use crate::{
    ExchangeError, Format, Limits, Outcome, Policy, Refusal, Report, Selected, Session, Target,
    Transfer, drawing,
};
use feruscad_files::{
    FileUnit, MOST_TRIANGLES, PartName, StepChild, StepGroup, StepPart, StepRepair, read_glb,
    read_stl, write_glb,
};
use feruscad_kernel::{FileMesh, Placement, check_budget, limit_now};

/// A conversion with its input, budget, options and expected losses fixed
#[derive(Debug)]
pub struct Plan<'a> {
    job: Job<'a>,
    report: Report<'a>,
    limits: &'a Limits,
}

#[derive(Debug)]
enum Job<'a> {
    Glb {
        group: StepGroup<'a>,
        occurrences: usize,
    },
    Stl(Vec<Part<'a>>),
    Drawing(drawing::Drawing),
}

/// Execution stages in order
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// Building output bytes
    Encoding,
    /// Reading the complete encoded file
    Readback,
}

/// Evidence for successfully checked bytes
#[derive(Debug)]
pub struct Artifact<'a>(Report<'a>);

impl Artifact<'_> {
    /// Written report with readback evidence
    pub fn report(&self) -> &Report<'_> {
        &self.0
    }
}

impl Session {
    /// Check the target and policy before any encoding
    pub fn plan<'a>(
        &'a self,
        selected: Selected<'a>,
        target: Target,
        policy: Policy,
    ) -> Result<Plan<'a>, Refusal> {
        self.limits.budget.run(|| {
            if let Some(limit) = limit_now() {
                return Err(limit.into());
            }
            self.plan_within(selected, target, policy)
        })?
    }

    fn plan_within<'a>(
        &'a self,
        selected: Selected<'a>,
        target: Target,
        policy: Policy,
    ) -> Result<Plan<'a>, Refusal> {
        let Selected {
            source,
            chosen,
            geometry,
        } = selected;
        if !ptr::eq(source, self.inspect()) {
            return Err(Refusal::WrongSession);
        }
        if !source.targets.contains(&target.format()) {
            return Err(match (source.format, target) {
                (Format::Step, Target::Svg(_) | Target::Dxf) => Refusal::ProjectionRequired,
                (_, Target::Glb | Target::StlBinary) => Refusal::SolidRequired,
                _ => Refusal::UnsupportedPair,
            });
        }
        if source.unit.is_none() {
            return Err(Refusal::UnitRequired);
        }
        let mut transfers = source.transfers.clone();
        let job = match (geometry, target) {
            (Geometry::Assembly(parts), Target::Glb | Target::StlBinary) => {
                prepare(&parts, policy, &self.limits, &mut transfers, target)?;
                if matches!(target, Target::Glb) {
                    transfers.push(Transfer::imported(
                        "document",
                        "units",
                        Outcome::Translated,
                        "mm_to_m",
                    ));
                    transfers.push(Transfer::imported(
                        "document",
                        "axes",
                        Outcome::Translated,
                        "z_up_to_y_up",
                    ));
                    transfers.push(
                        Transfer::imported(
                            "document",
                            "assembly",
                            Outcome::Translated,
                            "shared_meshes_and_placements",
                        )
                        .detail("Nested groups are flattened to placed parts"),
                    );
                    Job::Glb {
                        occurrences: chosen.occurrences,
                        group: StepGroup {
                            children: parts
                                .into_iter()
                                .map(|p| glb_part(p, &mut transfers))
                                .collect(),
                            ..StepGroup::default()
                        },
                    }
                } else {
                    transfers.push(
                        Transfer::imported(
                            "document",
                            "assembly",
                            Outcome::Translated,
                            "merged_placed_geometry",
                        )
                        .detail("Placement is baked into triangles without a Boolean union"),
                    );
                    transfers.push(
                        Transfer::imported(
                            "document",
                            "units",
                            Outcome::Unsupported,
                            "unitless_mm",
                        )
                        .detail("Interpret STL coordinates as millimeters"),
                    );
                    Job::Stl(parts)
                }
            }
            (Geometry::Drawing(layers), Target::Svg(_) | Target::Dxf) => {
                let look = if let Target::Svg(look) = target {
                    Some(look)
                } else {
                    None
                };
                transfers.push(
                    Transfer::imported(
                        "document",
                        "coordinates",
                        Outcome::Translated,
                        "svg_page_y_down",
                    )
                    .detail("SVG uses the page corner as its origin"),
                );
                Job::Drawing(drawing::Drawing::new(layers, look, &mut transfers)?)
            }
            _ => return Err(Refusal::UnsupportedPair),
        };
        Ok(Plan {
            job,
            report: Report::planned(source, chosen, target, transfers),
            limits: &self.limits,
        })
    }
}

fn glb_part<'a>(part: Part<'a>, transfers: &mut Vec<Transfer>) -> StepChild<'a> {
    let name = PartName::from_label(part.name).unwrap_or_else(|_| {
        part.id
            .parse()
            .expect("a generated body ID is a valid label")
    });
    let emitted = name.to_string();
    let transfer = if emitted == part.name {
        Transfer::imported(part.id, "name", Outcome::Preserved, "named_mesh")
    } else {
        Transfer::imported(part.id, "name", Outcome::Translated, "part_name_sanitized")
            .detail(format!("GLB name is {emitted}"))
    };
    transfers.push(transfer);
    StepChild::Part(StepPart {
        name,
        shape: &part.shape.painted,
        places: part.places,
    })
}

fn prepare(
    parts: &[Part<'_>],
    policy: Policy,
    limits: &Limits,
    transfers: &mut Vec<Transfer>,
    target: Target,
) -> Result<(), Refusal> {
    let mut remaining = limits.triangles.min(MOST_TRIANGLES);
    for part in parts {
        if part.shape.repair != StepRepair::None && policy != Policy::AllowRepairs {
            return Err(Refusal::RepairRequired);
        }
        let id = part.id;
        let triangles = part
            .shape
            .painted
            .solid()
            .triangle_count()
            .saturating_mul(part.places.len());
        remaining = remaining
            .checked_sub(triangles)
            .ok_or(Refusal::LimitExceeded)?;
        transfers.push(Transfer::imported(
            id,
            "surface_geometry",
            Outcome::Approximated,
            "target_requires_triangles",
        ));
        let (outcome, reason) = if matches!(target, Target::Glb) {
            (Outcome::Preserved, "named_mesh")
        } else {
            (Outcome::Unsupported, "stl_has_no_metadata")
        };
        if matches!(target, Target::StlBinary) {
            transfers.push(Transfer::imported(id, "name", outcome, reason));
        }
        if part.shape.painted.color().is_some() {
            transfers.push(Transfer::imported(id, "color", outcome, reason));
        }
    }
    Ok(())
}

fn encoding(e: impl Display) -> Refusal {
    Refusal::EncodingFailed {
        message: e.to_string(),
    }
}
pub(super) fn readback(e: impl Display) -> Refusal {
    Refusal::ReadbackFailed {
        message: e.to_string(),
    }
}

impl<'a> Plan<'a> {
    /// Planned report with no output or verification claim
    pub fn report(&self) -> &Report<'_> {
        &self.report
    }

    /// Replace the output buffer only after successful readback and final budget check
    pub fn execute(
        self,
        output: &mut Vec<u8>,
        mut progress: impl FnMut(Progress),
    ) -> Result<Artifact<'a>, ExchangeError> {
        let mut report = self.report;
        let bytes = self.limits.budget.run(|| {
            progress(Progress::Encoding);
            check_budget().map_err(encoding)?;
            let mut ready = |bytes: &[u8]| {
                if bytes.len() > self.limits.output_bytes {
                    return Err(Refusal::LimitExceeded);
                }
                progress(Progress::Readback);
                check_budget().map_err(readback)
            };
            match self.job {
                Job::Glb { group, occurrences } => {
                    let file = write_glb(&group).map_err(encoding)?;
                    ready(file.bytes())?;
                    let glb = read_glb(file.bytes(), FileUnit::Meter).map_err(readback)?;
                    let triangles: usize = glb
                        .parts
                        .iter()
                        .map(|p| p.mesh.mesh().triangles().len())
                        .sum();
                    if glb.parts.len() != occurrences
                        || glb.skipped != 0
                        || triangles != file.triangles
                    {
                        return Err(readback("missing GLB occurrences or triangles"));
                    }
                    Ok(file.into_bytes())
                }
                Job::Stl(parts) => {
                    // shared edges are valid between parts, but not in one part's surface
                    let mut meshes = Vec::new();
                    let mut count = 0;
                    for part in parts {
                        let solid = part.shape.painted.solid();
                        for place in part.places {
                            check_budget().map_err(encoding)?;
                            let moved;
                            let placed = if place == Placement::STILL {
                                solid
                            } else {
                                moved = solid.moved(place.map()).map_err(encoding)?;
                                &moved
                            };
                            let mesh = FileMesh::new([placed]).map_err(encoding)?;
                            count += mesh.triangles().len();
                            if 84 + 50 * count > self.limits.output_bytes {
                                return Err(Refusal::LimitExceeded);
                            }
                            meshes.push(mesh);
                        }
                    }
                    let bytes = FileMesh::to_stl_many(&meshes).map_err(encoding)?;
                    drop(meshes);
                    ready(&bytes)?;
                    let reread = read_stl(&bytes, FileUnit::Millimeter).map_err(readback)?;
                    if reread.triangles().len() != count {
                        return Err(readback("STL triangle count changed"));
                    }
                    Ok(bytes)
                }
                Job::Drawing(drawing) => {
                    let bytes = drawing.encode();
                    ready(&bytes)?;
                    report.record(drawing.check(&bytes)?);
                    Ok(bytes)
                }
            }
        })??;
        *output = bytes;
        Ok(Artifact(report.written(output.len())))
    }
}
