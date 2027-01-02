//! Strain limits, root stress concentration and the scope of supporting evidence.

use super::{CantileverSizes, FlexError, RootTransition, beam::peak_strain, positive};
use crate::{Basis, Length, SpringMaterial, Verdict};

/// Lower `r/t` bound of the calibrated stepped-bar bending `K_t` curve.
pub const MIN_FILLET_RATIO: f64 = 0.05;

/// Stepped rectangular bar bending stress-concentration factor `K_t` for shoulder
/// ratio `H/h >= 1.5` (Peterson / Pilkey Chart 3.9):
/// `K_t(r/t) = 1 + 0.18 * (r/t)^(-0.66)`, calibrated for `r/t >= 0.05`.
///
/// Gives `2.30` at `r/t = 0.05`, `1.82` at `0.10`, `1.52` at `0.20`, `1.28` at
/// `0.50`, and `1.18` at `1.00`, decreasing monotonically toward `1.0`.
pub(crate) fn bending_kt(ratio: f64) -> f64 {
    1.0 + 0.18 * feruscad_kernel::trig::pow(ratio, -0.66)
}

/// Root stress-concentration status at the cantilever clamp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RootStress {
    /// Unfilleted 90-degree re-entrant corner: linear-elastic `K_t` is singular
    /// and actual concentration depends on uncontrolled print corner radius.
    SharpCorner,
    /// Fillet ratio `r/t < 0.05` lies below the calibrated stepped-bar bending
    /// domain; `factor` is conservatively extrapolated.
    SmallFillet {
        /// Fillet radius divided by beam thickness (`r / t`).
        ratio: f64,
        /// Conservatively extrapolated bending concentration factor `K_t`.
        factor: f64,
    },
    /// Fillet ratio `r/t >= 0.05` within the calibrated stepped-bar bending domain.
    Filleted {
        /// Fillet radius divided by beam thickness (`r / t`).
        ratio: f64,
        /// Bending stress-concentration factor `K_t`.
        factor: f64,
    },
}

impl RootStress {
    /// Compute root stress-concentration status from transition geometry and thickness.
    pub fn of(transition: RootTransition, thickness: Length) -> Self {
        match transition {
            RootTransition::Sharp => Self::SharpCorner,
            RootTransition::Filleted(radius) => {
                let ratio = radius.in_mm() / thickness.in_mm();
                let factor = bending_kt(ratio);
                if ratio < MIN_FILLET_RATIO {
                    Self::SmallFillet { ratio, factor }
                } else {
                    Self::Filleted { ratio, factor }
                }
            }
        }
    }

    /// Bending stress-concentration factor `K_t`, or `None` for an unfilleted sharp corner.
    pub fn factor(self) -> Option<f64> {
        match self {
            Self::SharpCorner => None,
            Self::SmallFillet { factor, .. } | Self::Filleted { factor, .. } => Some(factor),
        }
    }

    /// Fillet radius to thickness ratio `r / t`, or `None` for a sharp corner.
    pub fn ratio(self) -> Option<f64> {
        match self {
            Self::SharpCorner => None,
            Self::SmallFillet { ratio, .. } | Self::Filleted { ratio, .. } => Some(ratio),
        }
    }

    /// Whether the root is an unfilleted sharp 90-degree corner.
    pub fn is_sharp(self) -> bool {
        matches!(self, Self::SharpCorner)
    }

    /// Whether the root transition requires an explicit concentration warning.
    pub fn needs_warning(self) -> bool {
        matches!(self, Self::SharpCorner | Self::SmallFillet { .. })
    }

    /// Stable label for reports and JSON output.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SharpCorner => "sharp",
            Self::SmallFillet { .. } => "small_fillet",
            Self::Filleted { .. } => "filleted",
        }
    }
}

/// Bending strain evaluated at one tip displacement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TravelStrain {
    /// Tip displacement used in the calculation.
    pub deflection: Length,
    /// Nominal root strain, `1.5 * thickness * deflection / length^2`.
    pub nominal_peak: f64,
    /// Concentrated root strain (`nominal_peak * K_t`) when a root fillet is declared.
    pub concentrated_peak: Option<f64>,
    /// Whether tip travel stays within 20% of the free length.
    pub within_small_deflection: bool,
}

impl TravelStrain {
    /// Concentrated strain when a fillet `K_t` applies, otherwise nominal strain.
    pub fn effective_peak(&self) -> f64 {
        self.concentrated_peak.unwrap_or(self.nominal_peak)
    }
}

/// Which deflection envelope exceeded the allowable strain limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailingTravel {
    /// Nominal engagement travel exceeds the allowable limit.
    Nominal,
    /// Nominal engagement fits, but maximum over-travel exceeds the allowable limit.
    MaxTravel,
}

impl FailingTravel {
    /// Stable label for reports and JSON output.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Nominal => "nominal",
            Self::MaxTravel => "max_travel",
        }
    }
}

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
    /// Small-deflection screening using a material data sheet.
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

impl StrainBasis {
    /// Stable label for reports and JSON output.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CouponCalibrated => "coupon_calibrated",
            Self::OutsideMeasuredRange => "outside_measured_range",
            Self::BeamTooStubby => "beam_too_stubby",
            Self::OutsideSmallDeflectionLimit => "outside_small_deflection_limit",
            Self::AnalyticScreening => "analytic_screening",
        }
    }
}

/// Bending strain in the uniform end-loaded model.
#[derive(Clone, Debug, PartialEq)]
pub struct FlexStrain {
    /// Nominal tip displacement used in the calculation.
    pub deflection: Length,
    /// Nominal peak root strain at `deflection`, `1.5 * thickness * deflection / length^2`.
    pub peak: f64,
    /// Concentrated peak root strain at `deflection` (`peak * K_t`) when a root fillet is declared.
    pub concentrated_peak: Option<f64>,
    /// Root stress-concentration status at the clamp.
    pub root_stress: RootStress,
    /// Strain at the declared maximum over-travel / travel-stop deflection, if any.
    pub max_travel: Option<TravelStrain>,
    /// Which travel envelope exceeded the allowable limit, if any.
    pub failing_travel: Option<FailingTravel>,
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
    /// Concentrated nominal strain when a root fillet `K_t` applies, otherwise nominal strain.
    pub fn effective_peak(&self) -> f64 {
        self.concentrated_peak.unwrap_or(self.peak)
    }

    /// Worst-case evaluated strain across nominal deflection and any declared `max_travel`.
    pub fn governing_peak(&self) -> f64 {
        self.max_travel
            .map_or(self.effective_peak(), |m| m.effective_peak())
    }

    /// Whether the root transition lacks a calibrated fillet (`SharpCorner` or `r/t < 0.05`).
    pub fn has_root_warning(&self) -> bool {
        self.root_stress.needs_warning()
    }

    /// Whether manual over-travel was left undeclared / unstopped.
    pub fn is_unstopped(&self) -> bool {
        self.max_travel.is_none()
    }

    /// Whether a data-sheet screen passed within the linear model across declared travels.
    /// This alone leaves the installation verdict inconclusive.
    pub fn screening_passed(&self) -> bool {
        self.basis == StrainBasis::AnalyticScreening
            && self.failing_travel.is_none()
            && self.governing_peak() <= self.allowable
    }
}

pub(crate) fn model_limit(
    length: Length,
    thickness: Length,
    nominal: Length,
    max_travel: Option<Length>,
) -> Option<(StrainBasis, &'static str)> {
    if length < thickness * 3.0 {
        Some((
            StrainBasis::BeamTooStubby,
            "Free length must be at least three thicknesses.",
        ))
    } else if nominal > length * 0.20 {
        Some((
            StrainBasis::OutsideSmallDeflectionLimit,
            "Tip travel exceeds 20% of free length.",
        ))
    } else if max_travel.is_some_and(|travel| travel > length * 0.20) {
        Some((
            StrainBasis::OutsideSmallDeflectionLimit,
            "Maximum over-travel exceeds 20% of free length.",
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

    pub(super) fn check(
        &self,
        sizes: CantileverSizes,
        root_transition: RootTransition,
        max_travel: Option<Length>,
    ) -> FlexStrain {
        let peak = peak_strain(sizes.length, sizes.thickness, sizes.deflection);
        let root_stress = RootStress::of(root_transition, sizes.thickness);
        let factor = root_stress.factor();
        let concentrated_peak = factor.map(|k| peak * k);
        let nominal_effective = concentrated_peak.unwrap_or(peak);

        let max_travel_strain = max_travel.map(|deflection| {
            let nominal_peak = peak_strain(sizes.length, sizes.thickness, deflection);
            TravelStrain {
                deflection,
                nominal_peak,
                concentrated_peak: factor.map(|k| nominal_peak * k),
                within_small_deflection: deflection <= sizes.length * 0.20,
            }
        });
        let governing_travel = max_travel.unwrap_or(sizes.deflection);
        let governing_effective =
            max_travel_strain.map_or(nominal_effective, |m| m.effective_peak());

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
                let covered = model_limit(
                    *coupon_length,
                    *coupon_thickness,
                    *max_tested_deflection,
                    None,
                )
                .is_none()
                    && measured.is_finite()
                    && !matches!(root_stress, RootStress::SmallFillet { .. })
                    && governing_effective <= measured
                    && governing_travel <= *max_tested_deflection
                    && tested_cycles >= required_cycles;
                let allowable = max_safe_strain.min(measured);
                if covered {
                    let note = match root_stress {
                        RootStress::SharpCorner => {
                            "Limited to the coupon material, print orientation, sharp 90-degree root geometry and tested cycles."
                        }
                        RootStress::Filleted { .. } | RootStress::SmallFillet { .. } => {
                            "Limited to the coupon material, print orientation, root fillet and tested cycles."
                        }
                    };
                    (
                        *max_safe_strain,
                        allowable,
                        StrainBasis::CouponCalibrated,
                        note,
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
            Self::AnalyticScreening { material } => {
                let limit = material.allowed_strain;
                let note = if nominal_effective > limit {
                    if factor.is_some() {
                        "Nominal engagement concentrated root strain exceeds allowable limit. \
                         Screening only; printed-layer adhesion, creep and repeated-cycle fatigue \
                         are unverified without a physical coupon."
                    } else {
                        "Nominal engagement strain exceeds allowable limit (and sharp 90-degree \
                         root adds unmodeled stress concentration). Screening only; printed-layer \
                         adhesion, creep and repeated-cycle fatigue are unverified without a \
                         physical coupon."
                    }
                } else if max_travel_strain.is_some_and(|m| m.effective_peak() > limit) {
                    if factor.is_some() {
                        "Maximum over-travel concentrated root strain exceeds allowable limit. \
                         Screening only; printed-layer adhesion, creep and repeated-cycle fatigue \
                         are unverified without a physical coupon."
                    } else {
                        "Maximum over-travel strain exceeds allowable limit (and sharp 90-degree \
                         root adds unmodeled stress concentration). Screening only; printed-layer \
                         adhesion, creep and repeated-cycle fatigue are unverified without a \
                         physical coupon."
                    }
                } else {
                    match root_stress {
                        RootStress::SharpCorner => {
                            "Screening only; sharp 90-degree root has unmodeled stress \
                             concentration. Printed-layer adhesion, creep and repeated-cycle \
                             fatigue are unverified without a physical coupon."
                        }
                        RootStress::SmallFillet { .. } => {
                            "Screening only; root fillet r/t < 0.05 is below the calibrated K_t \
                             curve. Printed-layer adhesion, creep and repeated-cycle fatigue are \
                             unverified without a physical coupon."
                        }
                        RootStress::Filleted { .. } if max_travel.is_none() => {
                            "Screening only (root K_t applied); manual over-travel is unstopped \
                             and unchecked. Printed-layer adhesion, creep and repeated-cycle \
                             fatigue are unverified without a physical coupon."
                        }
                        RootStress::Filleted { .. } => {
                            "Screening only (root K_t applied across nominal and max travel). \
                             Printed-layer adhesion, creep and repeated-cycle fatigue are \
                             unverified without a physical coupon."
                        }
                    }
                };
                (limit, limit, StrainBasis::AnalyticScreening, note)
            }
        };

        let (basis, note) =
            model_limit(sizes.length, sizes.thickness, sizes.deflection, max_travel)
                .unwrap_or((basis, note));

        let failing_travel = if basis == StrainBasis::BeamTooStubby {
            None
        } else if nominal_effective > limit {
            Some(FailingTravel::Nominal)
        } else if max_travel_strain.is_some_and(|m| m.effective_peak() > limit) {
            Some(FailingTravel::MaxTravel)
        } else {
            None
        };

        let verdict = match basis {
            StrainBasis::BeamTooStubby => Verdict::NotClear,
            // Linear strain underestimates large-deflection strain. Missing
            // coverage cannot undo a failure against the material limit.
            _ if failing_travel.is_some() => Verdict::Fails(Basis::Bounded),
            StrainBasis::CouponCalibrated => Verdict::Holds(Basis::Bounded),
            _ => Verdict::NotClear,
        };

        FlexStrain {
            deflection: sizes.deflection,
            peak,
            concentrated_peak,
            root_stress,
            max_travel: max_travel_strain,
            failing_travel,
            allowable,
            basis,
            note,
            verdict,
        }
    }
}
