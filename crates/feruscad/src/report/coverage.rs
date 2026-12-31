//! Which paths were requested, independent of the answers.

use crate::{Design, MotionCertification, Requirement, motion_certificate::Outcome};
use std::fmt;

/// Assembly procedures supplied by the author. Counts refer only to separate motion claims.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct ProcedureCoverage {
    /// At least one insertion procedure was specified.
    pub has_assembly_order: bool,
    /// Moving parts in authored step order.
    pub ordered_parts: Vec<String>,
    /// Obstacles present before the first insertion.
    pub base_parts: Vec<String>,
    /// Parts omitted from at least one procedure, or all parts if there is none.
    pub unlisted_parts: Vec<String>,
    /// Parts whose checked insertion starts inside the existing obstacles' projected span.
    /// None if placement failed for any order needing a stroke check.
    pub short_stroke_steps: Option<Vec<String>>,
    /// At least one procedure asks for removal.
    pub has_removal_order: bool,
    /// Separate motion claims submitted for certification.
    pub motion_certificates_requested: usize,
    /// Claims for which the checker verified a certificate.
    pub motion_certificates_verified: usize,
}

impl ProcedureCoverage {
    pub(crate) fn of(design: &Design) -> Self {
        let mut own = Self {
            short_stroke_steps: Some(Vec::new()),
            ..Self::default()
        };
        let orders = design.requirements().iter().filter_map(Requirement::order);
        for order in orders.clone() {
            own.has_assembly_order = true;
            own.has_removal_order |= order.removal().is_some();
            own.base_parts
                .extend(order.base().iter().map(ToString::to_string));
            own.ordered_parts
                .extend(order.steps().iter().map(|s| s.part_name().to_string()));
            if let Some(steps) = &mut own.short_stroke_steps {
                match order.short_strokes(design.parts()) {
                    Some(found) => steps.extend(found),
                    None => own.short_stroke_steps = None,
                }
            }
        }
        for part in design.parts() {
            if !own.has_assembly_order
                || orders
                    .clone()
                    .any(|order| !order.names().any(|name| name == part.name()))
            {
                own.unlisted_parts.push(part.name().to_string());
            }
        }
        own
    }

    pub(crate) fn certify(
        &mut self,
        design: &Design,
        options: crate::motion_certificate::Options,
    ) -> Vec<MotionCertification> {
        let results = design.certify_motion(options);
        self.motion_certificates_requested = results.len();
        self.motion_certificates_verified = results
            .iter()
            .filter(|r| matches!(r.outcome, Outcome::Holds(_)))
            .count();
        results
    }
}

impl fmt::Display for ProcedureCoverage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = |list: &[String]| {
            if list.is_empty() {
                "none".to_string()
            } else {
                list.join(", ")
            }
        };
        write!(
            f,
            "procedure coverage: assembly order {}, base [{}], ordered [{}], unlisted [{}], short strokes [{}], removal order {}. Motion certificates: {} requested, {} verified",
            self.has_assembly_order,
            names(&self.base_parts),
            names(&self.ordered_parts),
            names(&self.unlisted_parts),
            self.short_stroke_steps
                .as_deref()
                .map_or_else(|| "unknown".to_string(), names),
            self.has_removal_order,
            self.motion_certificates_requested,
            self.motion_certificates_verified
        )
    }
}
