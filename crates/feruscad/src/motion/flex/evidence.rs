//! Strain limits and the scope of the supporting evidence.

use super::{CantileverSizes, FlexError, beam::peak_strain, positive};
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
        /// Required cycles at the design displacement.
        required_cycles: u32,
        /// Free length of the tested beam.
        coupon_length: Length,
        /// Uniform thickness of the tested beam.
        coupon_thickness: Length,
        /// Largest displacement demonstrated for the tested cycle count.
        max_tested_deflection: Length,
    },
    /// Small-deflection screening with the strain that the material takes again and again, not its
    /// elongation at break.
    AnalyticScreening {
        /// Allowable elastic strain and Young's modulus.
        material: SpringMaterial,
    },
}

/// How the declared evidence applies at the required tip displacement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrainBasis {
    /// Within the coupon's strain, travel and cycle coverage.
    CouponCalibrated,
    /// The coupon cannot establish the required strain, travel or cycles.
    OutsideMeasuredRange,
    /// Free length is less than three thicknesses.
    BeamTooStubby,
    /// Tip travel exceeds one fifth of the free length.
    OutsideSmallDeflectionLimit,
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
    /// Only a covered coupon comparison can establish a pass.
    pub verdict: Verdict,
}

impl FlexStrain {
    /// Whether a data-sheet screen passed within the linear model.
    /// This alone leaves the installation verdict inconclusive.
    pub fn screening_passed(&self) -> bool {
        self.basis == StrainBasis::AnalyticScreening && self.peak <= self.allowable
    }
}

fn model_limit(
    length: Length,
    thickness: Length,
    travel: Length,
) -> Option<(StrainBasis, &'static str)> {
    if length < thickness * 3.0 {
        Some((
            StrainBasis::BeamTooStubby,
            "Free length must be at least three thicknesses.",
        ))
    } else if travel > length * 0.20 {
        Some((
            StrainBasis::OutsideSmallDeflectionLimit,
            "Tip travel exceeds 20% of free length.",
        ))
    } else {
        None
    }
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
                required_cycles,
                coupon_length,
                coupon_thickness,
                max_tested_deflection,
            } => {
                !material.trim().is_empty()
                    && !print_orientation.trim().is_empty()
                    && valid(*max_safe_strain)
                    && *tested_cycles > 0
                    && *required_cycles > 0
                    && positive(*coupon_length).is_ok()
                    && positive(*coupon_thickness).is_ok()
                    && positive(*max_tested_deflection).is_ok()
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
        let peak = peak_strain(sizes.length, sizes.thickness, sizes.deflection);
        let (limit, allowable, basis, note) = match self {
            Self::CouponCalibrated {
                max_safe_strain,
                coupon_length,
                coupon_thickness,
                max_tested_deflection,
                tested_cycles,
                required_cycles,
                ..
            } => {
                let measured =
                    peak_strain(*coupon_length, *coupon_thickness, *max_tested_deflection);
                let covered =
                    model_limit(*coupon_length, *coupon_thickness, *max_tested_deflection)
                        .is_none()
                        && measured.is_finite()
                        && peak <= measured
                        && sizes.deflection <= *max_tested_deflection
                        && tested_cycles >= required_cycles;
                let allowable = max_safe_strain.min(measured);
                if covered {
                    (
                        *max_safe_strain,
                        allowable,
                        StrainBasis::CouponCalibrated,
                        "Limited to the coupon material, print orientation and tested cycles.",
                    )
                } else {
                    (
                        *max_safe_strain,
                        allowable,
                        StrainBasis::OutsideMeasuredRange,
                        "Coupon geometry, strain, travel or cycle count does not cover this beam.",
                    )
                }
            }
            Self::AnalyticScreening { material } => (
                material.allowed_strain,
                material.allowed_strain,
                StrainBasis::AnalyticScreening,
                "Screening only. Printed-layer adhesion, creep and repeated-cycle fatigue \
                 are unverified without a physical coupon.",
            ),
        };
        let (basis, note) =
            model_limit(sizes.length, sizes.thickness, sizes.deflection).unwrap_or((basis, note));
        let verdict = match basis {
            StrainBasis::BeamTooStubby => Verdict::NotClear,
            // Linear strain underestimates large-deflection strain. Missing
            // coverage cannot undo a failure against the material limit.
            _ if peak > limit => Verdict::Fails(Basis::Bounded),
            StrainBasis::CouponCalibrated => Verdict::Holds(Basis::Bounded),
            _ => Verdict::NotClear,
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
