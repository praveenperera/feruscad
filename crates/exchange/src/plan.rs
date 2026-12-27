//! Target-specific plans and output checks

use std::fmt::Display;
use std::ptr;

use crate::output::{MeshJob, Writer};
use crate::select::Geometry;
use crate::{
    ExchangeError, Format, Limits, Outcome, Policy, Refusal, Report, Selected, Session, Target,
    Transfer, drawing,
};
use feruscad_kernel::{check_budget, limit_now};

/// A conversion with its input, budget, options and expected losses fixed
#[derive(Debug)]
pub struct Plan<'a> {
    job: Job<'a>,
    report: Report<'a>,
    limits: &'a Limits,
}

#[derive(Debug)]
enum Job<'a> {
    Mesh(MeshJob<'a>),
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
                (
                    Format::Step | Format::Stl | Format::Obj | Format::Glb | Format::Threemf,
                    Target::Svg(_) | Target::Dxf,
                ) => Refusal::ProjectionRequired,
                (_, Target::Glb | Target::StlBinary | Target::Obj | Target::Threemf) => {
                    Refusal::SolidRequired
                }
                _ => Refusal::UnsupportedPair,
            });
        }
        if source.unit.is_none() {
            return Err(Refusal::UnitRequired);
        }
        let mut transfers = source.transfers.clone();
        let job = match (geometry, target) {
            (Geometry::Assembly(parts), target) => {
                let writer = match target {
                    Target::Threemf => Writer::Threemf,
                    Target::Obj => Writer::Obj,
                    Target::Glb => Writer::Glb,
                    Target::StlBinary => Writer::Stl,
                    _ => return Err(Refusal::UnsupportedPair),
                };
                Job::Mesh(MeshJob::new(
                    parts,
                    source.format,
                    writer,
                    policy,
                    &self.limits,
                    &mut transfers,
                )?)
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

pub(super) fn encoding(e: impl Display) -> Refusal {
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
        let bytes = self.limits.budget.run(|| -> Result<Vec<u8>, Refusal> {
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
                Job::Mesh(job) => {
                    let file = job.encode(self.limits.output_bytes)?;
                    ready(&file.bytes)?;
                    report.record(job.check(&file)?);
                    Ok(file.bytes)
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
