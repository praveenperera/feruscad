//! Kinematic relations in a single assembly scope.

use super::super::{FormulaError, Parameters};
use super::{Formula, Key, OccurrencePath, Sized};
use feruscad_units::Dimension;
use thiserror::Error;

/// Units of the bounded coordinate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionLimitKind {
    /// Millimeters.
    Linear,
    /// Degrees.
    Angular,
}

impl MotionLimitKind {
    fn dimension(self) -> Dimension {
        match self {
            Self::Linear => Dimension::LENGTH,
            Self::Angular => Dimension::ANGLE,
        }
    }
}

/// Authored with formulas, resolved to numbers and absolute paths at rebuild.
#[derive(Clone, Debug, PartialEq)]
pub enum CouplingRule<F = Formula> {
    /// Output turns per input turn.
    GearRatio {
        /// Input gear.
        driver: OccurrencePath,
        /// Output gear.
        driven: OccurrencePath,
        /// Positive dimensionless ratio.
        ratio: F,
        /// Reverse the output direction.
        reversed: bool,
    },
    /// Linear travel along the rack.
    RackAndPinion {
        /// Rotary input.
        pinion: OccurrencePath,
        /// Linear output.
        rack: OccurrencePath,
        /// Pitch radius in millimeters.
        pitch_radius: F,
        /// Reverse the output direction.
        reversed: bool,
    },
    /// Axial advance per revolution.
    Screw {
        /// Rotary input.
        shaft: OccurrencePath,
        /// Axial output.
        nut: OccurrencePath,
        /// Millimeters per turn.
        lead: F,
        /// Reverse the axial direction.
        left_handed: bool,
    },
    /// Members must keep their relative poses through the mate solve.
    RigidGroup {
        /// Distinct instances.
        members: Vec<OccurrencePath>,
    },
    /// Inclusive travel interval.
    MotionLimit {
        /// Occurrence in this scope.
        occurrence: OccurrencePath,
        /// Coordinate units.
        kind: MotionLimitKind,
        /// Lower bound.
        min: F,
        /// Upper bound.
        max: F,
    },
}

/// A named mechanical relation.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedCoupling {
    /// Unique in this scope.
    pub name: Key,
    /// Paths relative to this scope.
    pub rule: CouplingRule,
}

/// A mechanical relation instantiated at one assembly path.
#[derive(Clone, Debug, PartialEq)]
pub struct EvaluatedCoupling {
    /// Full path ending in the coupling name.
    pub path: OccurrencePath,
    /// Resolved values and full occurrence paths.
    pub rule: CouplingRule<f64>,
}

/// Failure to construct or use a mechanical relation.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum CouplingError {
    /// A parameter expression failed.
    #[error(transparent)]
    Formula(#[from] FormulaError),
    /// Invalid ratio, radius or lead.
    #[error("{0} must be finite and positive")]
    NonPositive(Key),
    /// The minimum exceeds the maximum.
    #[error("{0} has reversed limits")]
    Limits(Key),
    /// Missing or repeated members.
    #[error("{0} needs distinct occurrences")]
    Members(Key),
    /// The mate solve changed a relative pose.
    #[error("{0} changed relative placement")]
    NotRigid(OccurrencePath),
    /// This rule cannot convert a driver angle.
    #[error("this rule has no driven coordinate")]
    NoDriver,
    /// The result is not finite.
    #[error("non-finite displacement")]
    NonFinite,
}

impl PlannedCoupling {
    pub(in super::super) fn paths(&self) -> Vec<&OccurrencePath> {
        use CouplingRule::*;
        match &self.rule {
            GearRatio { driver, driven, .. } => vec![driver, driven],
            RackAndPinion { pinion, rack, .. } => vec![pinion, rack],
            Screw { shaft, nut, .. } => vec![shaft, nut],
            RigidGroup { members } => members.iter().collect(),
            MotionLimit { occurrence, .. } => vec![occurrence],
        }
    }

    pub(in super::super) fn rename_root(&mut self, from: &Key, to: &Key) {
        use CouplingRule::*;
        let rename = |path: &mut OccurrencePath| path.rename_root(from, to);
        match &mut self.rule {
            GearRatio {
                driver: a,
                driven: b,
                ..
            }
            | RackAndPinion {
                pinion: a, rack: b, ..
            }
            | Screw {
                shaft: a, nut: b, ..
            } => {
                rename(a);
                rename(b);
            }
            RigidGroup { members } => members.iter_mut().for_each(rename),
            MotionLimit { occurrence, .. } => rename(occurrence),
        }
    }

    pub(in super::super) fn sizes(&self) -> Vec<Sized<'_>> {
        use CouplingRule::*;
        match &self.rule {
            GearRatio { ratio, .. } => vec![Sized {
                label: "ratio",
                positive: true,
                dimension: Dimension::NONE,
                formula: ratio,
            }],
            RackAndPinion { pitch_radius, .. } => {
                vec![Sized::positive("pitch radius", pitch_radius)]
            }
            Screw { lead, .. } => vec![Sized::positive("lead", lead)],
            RigidGroup { .. } => vec![],
            MotionLimit { kind, min, max, .. } => [("minimum", min), ("maximum", max)]
                .map(|(label, formula)| Sized {
                    label,
                    formula,
                    dimension: kind.dimension(),
                    positive: false,
                })
                .into(),
        }
    }

    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        use CouplingRule::*;
        match &mut self.rule {
            GearRatio { ratio, .. } => vec![ratio],
            RackAndPinion { pitch_radius, .. } => vec![pitch_radius],
            Screw { lead, .. } => vec![lead],
            RigidGroup { .. } => vec![],
            MotionLimit { min, max, .. } => vec![min, max],
        }
    }

    pub(in super::super) fn evaluate(
        &self,
        p: &Parameters,
        prefix: &[Key],
    ) -> Result<EvaluatedCoupling, CouplingError> {
        use CouplingRule::*;
        let positive = |formula: &Formula, dimension| {
            let value = p.as_kind(formula, dimension)?;
            if value.is_finite() && value > 0. {
                Ok(value)
            } else {
                Err(CouplingError::NonPositive(self.name.clone()))
            }
        };
        let full = |path: &OccurrencePath| path.prefixed(prefix);
        let rule = match &self.rule {
            GearRatio {
                driver,
                driven,
                ratio,
                reversed,
            } => GearRatio {
                driver: full(driver),
                driven: full(driven),
                ratio: positive(ratio, Dimension::NONE)?,
                reversed: *reversed,
            },
            RackAndPinion {
                pinion,
                rack,
                pitch_radius,
                reversed,
            } => RackAndPinion {
                pinion: full(pinion),
                rack: full(rack),
                pitch_radius: positive(pitch_radius, Dimension::LENGTH)?,
                reversed: *reversed,
            },
            Screw {
                shaft,
                nut,
                lead,
                left_handed,
            } => Screw {
                shaft: full(shaft),
                nut: full(nut),
                lead: positive(lead, Dimension::LENGTH)?,
                left_handed: *left_handed,
            },
            RigidGroup { members } => RigidGroup {
                members: members.iter().map(full).collect(),
            },
            MotionLimit {
                occurrence,
                kind,
                min,
                max,
            } => {
                let min = p.as_kind(min, kind.dimension())?;
                let max = p.as_kind(max, kind.dimension())?;
                if min > max {
                    return Err(CouplingError::Limits(self.name.clone()));
                }
                MotionLimit {
                    occurrence: full(occurrence),
                    kind: *kind,
                    min,
                    max,
                }
            }
        };
        Ok(EvaluatedCoupling {
            path: OccurrencePath::child(prefix, &self.name),
            rule,
        })
    }
}

impl EvaluatedCoupling {
    /// Output rotation in degrees or linear travel in millimeters, from zero.
    pub fn driven_displacement(&self, driver_angle_deg: f64) -> Result<f64, CouplingError> {
        use CouplingRule::*;
        let (amount, reverse) = match &self.rule {
            GearRatio {
                ratio, reversed, ..
            } => (ratio * driver_angle_deg, *reversed),
            RackAndPinion {
                pitch_radius,
                reversed,
                ..
            } => (pitch_radius * driver_angle_deg.to_radians(), *reversed),
            Screw {
                lead, left_handed, ..
            } => (lead * (driver_angle_deg / 360.), *left_handed),
            _ => return Err(CouplingError::NoDriver),
        };
        if !amount.is_finite() {
            return Err(CouplingError::NonFinite);
        }
        Ok(if reverse { -amount } else { amount })
    }
    /// Inclusive containment, or None for rules without a limit.
    pub fn within_limit(&self, value: f64) -> Option<bool> {
        match self.rule {
            CouplingRule::MotionLimit { min, max, .. } => Some(min <= value && value <= max),
            _ => None,
        }
    }
}
