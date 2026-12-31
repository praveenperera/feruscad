//! Strain limits and the scope of the supporting evidence.

use super::{CantileverSizes, FlexError};
use crate::{Basis, Length, SpringMaterial, Verdict};

/// Evidence for all arms of one clip in the stated print orientation.
#[derive(Clone, Debug, PartialEq)]
pub enum FlexEvidence {
    /// Limits from a physical coupon made and loaded like the beam.
    CouponCalibrated {
        /// Material of the coupon.
        material: String,
        /// Layer orientation relative to the arm.
        print_orientation: String,
        /// Fractional strain limit, e.g. 0.02 for two percent.
        max_safe_strain: f64,
        /// Number of cycles actually tested.
        tested_cycles: u32,
        /// Largest tip displacement in the experiment, in mm.
        max_tested_deflection_mm: f64,
    },
    /// Small-deflection screening using a material data sheet.
    AnalyticScreening {
        /// Allowable elastic strain and Young's modulus.
        material: SpringMaterial,
    },
}

/// How the declared evidence applies at the required tip displacement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrainBasis {
    /// Inside the coupon's tested deflection range.
    CouponCalibrated,
    /// The required deflection exceeds the measured range.
    OutsideMeasuredRange,
    /// Material data alone.
    AnalyticScreening,
}

/// Bending strain in the uniform end-loaded model.
#[derive(Clone, Debug, PartialEq)]
pub struct FlexStrain {
    /// Tip displacement used in the calculation.
    pub deflection: Length,
    /// Peak root strain, 1.5 × thickness × deflection / length², all lengths in mm.
    pub peak: f64,
    /// Allowable fractional strain from the evidence.
    pub allowable: f64,
    /// Scope of the comparison.
    pub basis: StrainBasis,
    /// Limitations on interpreting this result.
    pub note: &'static str,
    /// Excess strain fails even outside the coupon range.
    pub verdict: Verdict,
}

impl FlexEvidence {
    pub(super) fn validate(&self) -> Result<(), FlexError> {
        let valid = |limit: f64| limit > 0.0 && limit < 1.0;
        let ok = match self {
            Self::CouponCalibrated {
                material,
                print_orientation,
                max_safe_strain,
                tested_cycles,
                max_tested_deflection_mm,
            } => {
                !material.trim().is_empty()
                    && !print_orientation.trim().is_empty()
                    && valid(*max_safe_strain)
                    && *tested_cycles > 0
                    && max_tested_deflection_mm.is_finite()
                    && *max_tested_deflection_mm > 0.0
            }
            Self::AnalyticScreening { material } => {
                let modulus = material.modulus.in_mpa();
                valid(material.allowed_strain) && modulus.is_finite() && modulus > 0.0
            }
        };
        if ok {
            Ok(())
        } else {
            Err(FlexError::InvalidEvidence)
        }
    }

    pub(super) fn check(&self, sizes: CantileverSizes) -> FlexStrain {
        let (allowable, basis, note) = match self {
            Self::CouponCalibrated {
                max_safe_strain,
                max_tested_deflection_mm,
                ..
            } => {
                let (basis, note) = if sizes.deflection.in_mm() > *max_tested_deflection_mm {
                    (
                        StrainBasis::OutsideMeasuredRange,
                        "Deflection exceeds the physical coupon range. No extrapolation.",
                    )
                } else {
                    (
                        StrainBasis::CouponCalibrated,
                        "Limited to the coupon material, print orientation and tested cycles.",
                    )
                };
                (*max_safe_strain, basis, note)
            }
            Self::AnalyticScreening { material } => (
                material.allowed_strain,
                StrainBasis::AnalyticScreening,
                "Screening only. Printed-layer adhesion, creep and repeated-cycle fatigue \
                 are unverified without a physical coupon.",
            ),
        };
        let peak = sizes.peak_strain();
        let verdict = if peak > allowable {
            Verdict::Fails(Basis::Bounded)
        } else if basis == StrainBasis::OutsideMeasuredRange {
            Verdict::NotClear
        } else {
            Verdict::Holds(Basis::Bounded)
        };
        FlexStrain {
            deflection: sizes.deflection,
            peak,
            allowable,
            basis,
            note,
            verdict,
        }
    }
}
