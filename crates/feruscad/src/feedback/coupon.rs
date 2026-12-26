//! Short through gauges with a notch at the smallest opening

use serde::Serialize;

use crate::{Fault, FaultCode, Length, Loop, Part, Plane, Point2, Result, Solid, mm};

use super::{
    CheckKind, FitResult, Label, MeasuredCheck, Orientation, PriorPrediction, Reading, Size,
};

/// Interface dimensions before printer compensation
#[derive(Clone, Debug)]
pub enum CouponSpec {
    /// Through holes for a pin or fastener
    HoleGauge {
        /// Reference diameter
        nominal: Length,
        /// Signed changes to diameter
        offsets_mm: Vec<f64>,
        /// Thickness of the plate
        depth: Length,
    },
    /// One loose peg and a row of mating holes
    PegInHole {
        /// Diameter of the peg
        nominal: Length,
        /// Total diametral gaps
        clearances_mm: Vec<f64>,
        /// Thickness of the plate
        depth: Length,
    },
    /// Rectangular through slots for a tab
    SlotFit {
        /// Width of the tab
        width: Length,
        /// Total gaps across the slot
        clearances_mm: Vec<f64>,
        /// Thickness of the plate
        depth: Length,
    },
}

/// Parts in print orientation and their dimension sheet
#[derive(Clone, Debug)]
pub struct Coupon {
    /// Gauge followed by the loose peg when requested
    pub parts: Vec<Part>,
    /// Dimensions for the operator
    pub manifest: CouponManifest,
}

/// A printable gauge's dimension sheet, without any claimed measurements
#[derive(Clone, Debug, Serialize)]
pub struct CouponManifest {
    /// Reference width or diameter before stepping
    pub nominal_mm: Size,
    /// Plate thickness
    pub depth_mm: Size,
    /// From the notched end, followed by the separate peg if present
    pub targets: Vec<Target>,
}

/// One dimension to check after printing
#[derive(Clone, Debug, Serialize)]
pub struct Target {
    /// Feature label for the log
    pub feature: Label,
    /// Dimension to measure, as it stands when the coupon prints the way it was built
    pub kind: CheckKind,
    /// Actual CAD target including the step
    pub target_mm: Size,
}

impl Target {
    /// Record a physical reading and what was expected before printing
    pub fn measured(
        &self,
        prediction: PriorPrediction,
        actual_mm: Reading,
        fit: Option<FitResult>,
    ) -> MeasuredCheck {
        MeasuredCheck {
            feature: self.feature.clone(),
            kind: self.kind,
            nominal_mm: self.target_mm,
            prediction,
            actual_mm,
            fit,
        }
    }
}

const WEB: f64 = 2.4;
const NOTCH: f64 = 2.0;
const BEVEL: f64 = 0.3;
/// The least straight wall between the bevels in mm, so that caliper jaws rest on several layers
/// instead of a bevel
const STRAIGHT: f64 = 1.0;

impl CouponSpec {
    /// Sort the distinct steps from smallest to largest and build the matching parts
    ///
    /// The plate needs a depth of at least 1.6 mm, which leaves 1 mm of straight wall to measure
    /// between its bevels of 0.3 mm
    pub fn build(&self) -> Result<Coupon> {
        let (reference, steps, depth) = match self {
            Self::HoleGauge {
                nominal,
                offsets_mm,
                depth,
            } => (nominal, offsets_mm, depth),
            Self::PegInHole {
                nominal,
                clearances_mm,
                depth,
            } => (nominal, clearances_mm, depth),
            Self::SlotFit {
                width,
                clearances_mm,
                depth,
            } => (width, clearances_mm, depth),
        };
        let nominal_mm = Size::try_from(reference.in_mm())?;
        let depth_mm = Size::try_from(depth.in_mm())?;
        let least = 2.0 * BEVEL + STRAIGHT;
        if depth.in_mm() < least {
            return Err(Fault::new(
                FaultCode::NoRoom,
                "coupon depth",
                format!(
                    "less than {STRAIGHT} mm of straight wall is left to measure between the bevels"
                ),
            )
            .measured(*depth, mm(least)));
        }
        let mut sizes = Vec::with_capacity(steps.len());
        for &step in steps {
            if step < 0.0 && !matches!(self, Self::HoleGauge { .. }) {
                return Err(Fault::new(
                    FaultCode::BadOptions,
                    "coupon",
                    "negative clearance",
                ));
            }
            sizes.push(Size::try_from(reference.in_mm() + step)?);
        }
        sizes.sort_by(|a, b| f64::from(*a).total_cmp(&f64::from(*b)));
        let Some(&largest) = sizes.last() else {
            return Err(Fault::new(FaultCode::BadCount, "coupon", "no steps"));
        };
        if sizes.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(Fault::new(
                FaultCode::BadOptions,
                "coupon",
                "duplicate step",
            ));
        }

        let slots = matches!(self, Self::SlotFit { .. });
        let span = if slots {
            (2.0 * f64::from(largest)).max(10.0)
        } else {
            f64::from(largest)
        };
        let half = span / 2.0 + WEB;
        let mut x = NOTCH + WEB;
        let mut holes = Vec::new();
        let mut targets = Vec::new();
        for (i, size) in sizes.into_iter().enumerate() {
            let (profile, kind, name) = if slots {
                (
                    Loop::rectangle(size.length(), mm(span))?,
                    CheckKind::SlotWidth(Orientation::Upright),
                    "slot",
                )
            } else {
                (
                    Loop::circle(size.length() / 2.0)?,
                    CheckKind::HoleDiameter(Orientation::Upright),
                    "hole",
                )
            };
            let center = x + f64::from(size) / 2.0;
            holes.push(profile.moved((mm(center), mm(half)))?);
            targets.push(Target {
                feature: format!("{name}-{}", i + 1).try_into()?,
                kind,
                target_mm: size,
            });
            x += f64::from(size) + WEB;
        }
        let outline = Loop::polygon(
            &[
                (0.0, 0.0),
                (x, 0.0),
                (x, 2.0 * half),
                (0.0, 2.0 * half),
                (0.0, half + NOTCH),
                (NOTCH, half),
                (0.0, half - NOTCH),
            ]
            .map(|(x, y)| Point2::new(mm(x), mm(y))),
        )?;
        // the same bevel clears the first layer and guides the mate into the top
        let plate =
            outline
                .with_holes(&holes)?
                .extrude_beveled(Plane::ground(), *depth, mm(BEVEL))?;
        let mut parts = vec![Part::new("gauge", &plate)?];
        if matches!(self, Self::PegInHole { .. }) {
            parts.push(peg(nominal_mm, depth_mm, x, half)?);
            targets.push(Target {
                feature: String::from("peg").try_into()?,
                kind: CheckKind::OuterWidth(Orientation::Upright),
                target_mm: nominal_mm,
            });
        }
        Ok(Coupon {
            parts,
            manifest: CouponManifest {
                nominal_mm,
                depth_mm,
                targets,
            },
        })
    }
}

// a flange provides bed contact and a grip even for a thin pin
fn peg(diameter: Size, depth: Size, end: f64, half: f64) -> Result<Part> {
    let radius = diameter.length() / 2.0;
    let grip = (radius.in_mm() + 2.0).max(4.0);
    let center = (mm(end + WEB + grip), mm(half));
    let flange = Loop::circle(mm(grip))?
        .moved(center)?
        .drawing()
        .extrude_beveled(Plane::ground(), mm(2.0), mm(BEVEL))?;
    let pin = Solid::cylinder(
        radius,
        depth.length() + mm(3.0),
        (center.0, center.1, mm(1.0)),
    )?;
    Part::new("peg", &flange.join(&pin)?)
}
