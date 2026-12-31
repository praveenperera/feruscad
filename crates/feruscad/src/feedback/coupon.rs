//! Short through gauges with a notch at the smallest opening, or with a number at each one

use serde::{Deserialize, Serialize};

use crate::{
    Design, DesignedGap, Fault, FaultCode, GapBasis, Length, Loop, Part, Plane, Point2, Printer,
    Result, Solid, mm,
};

use super::{
    CheckKind, FitGeometry, FitResult, FitTrial, Label, MeasuredCheck, ObservedFit, Orientation,
    PriorPrediction, Reading, Size, fit_coupon,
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
    /// Openings in steps around one or more sizes of a mate, with a mate for each size unless it is
    /// bought. Every opening has its step on it in hundredths of a millimeter, and every row its size
    /// and an underlined S or T, for steps that count one side or both together
    Fit {
        /// What goes into what. The gauge stands on its edge for openings that print `Sideways`, and
        /// the mates always print upright
        geometry: FitGeometry,
        /// Sizes of the mates, in whole hundredths of a millimeter
        nominals: Vec<Length>,
        /// Signed gaps in whole hundredths, which all count the same. Below zero the mate is larger
        /// than the opening
        steps: Vec<DesignedGap>,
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

impl Coupon {
    /// The coupon for a printer, to verify and export. Nothing in it is claimed to fit
    pub fn design(&self, printer: &Printer) -> Result<Design> {
        Design::new(printer, self.parts.clone(), Vec::new(), Vec::new())
    }
}

/// A printable gauge's dimension sheet, without any claimed measurements
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CouponManifest {
    /// Reference width or diameter before stepping, and the smallest one of several
    pub nominal_mm: Size,
    /// Plate thickness
    pub depth_mm: Size,
    /// Openings from the smallest to the largest, for one size after the other, followed by the separate
    /// mates if present
    #[serde(deserialize_with = "unique_targets")]
    pub targets: Vec<Target>,
}

fn unique_targets<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> std::result::Result<Vec<Target>, D::Error> {
    let targets = Vec::<Target>::deserialize(input)?;
    let mut names = std::collections::BTreeSet::new();
    for target in &targets {
        if !names.insert(target.feature.as_str()) {
            return Err(serde::de::Error::custom(format!(
                "duplicate feature {}",
                target.feature.as_str()
            )));
        }
    }
    Ok(targets)
}

/// One dimension to check after printing
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "TargetText", into = "TargetText")]
pub struct Target {
    /// Feature label for the log
    pub feature: Label,
    /// What is engraved beside it, if anything
    pub mark: Option<String>,
    /// Dimension or fit to check, as it stands when the coupon prints the way it was built
    pub kind: CheckKind,
    /// Drawn size of the mate
    pub nominal_mm: Size,
    /// Drawn room around the mate, for an opening
    pub designed_gap: Option<DesignedGap>,
    /// Actual CAD target including the step
    pub target_mm: Size,
    /// How deep the opening is, or how far the mate reaches out of its base
    pub depth_mm: Size,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TargetText {
    feature: Label,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mark: Option<String>,
    kind: CheckKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    orientation: Option<Orientation>,
    nominal_mm: Size,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    designed_gap: Option<GapSheet>,
    target_mm: Size,
    depth_mm: Size,
}

#[derive(Serialize, Deserialize)]
#[serde(transparent)]
struct GapSheet(#[serde(with = "crate::fit::sheet")] DesignedGap);

impl From<Target> for TargetText {
    fn from(own: Target) -> Self {
        Self {
            feature: own.feature,
            mark: own.mark,
            kind: own.kind,
            orientation: own.kind.orientation(),
            nominal_mm: own.nominal_mm,
            designed_gap: own.designed_gap.map(GapSheet),
            target_mm: own.target_mm,
            depth_mm: own.depth_mm,
        }
    }
}

impl TryFrom<TargetText> for Target {
    type Error = Fault;

    /// Refuses a sheet that somebody changed by hand until its numbers no longer go together
    fn try_from(own: TargetText) -> Result<Self> {
        let made = Self {
            feature: own.feature,
            mark: own.mark,
            kind: own.kind,
            nominal_mm: own.nominal_mm,
            designed_gap: own.designed_gap.map(|own| own.0),
            target_mm: own.target_mm,
            depth_mm: own.depth_mm,
        };
        let bad = |reason: &str| {
            let name = format!("coupon target {}", made.feature.as_str());
            Err(Fault::new(FaultCode::BadOptions, name, reason))
        };
        if own
            .orientation
            .is_some_and(|own| made.kind.orientation() != Some(own))
        {
            return bad("its orientation is not the one of its kind");
        }
        let opening = made
            .designed_gap
            .map(|gap| gap.opening(made.nominal_mm.length()).in_mm());
        if opening.is_some_and(|own| (own - f64::from(made.target_mm)).abs() > 1e-6) {
            return bad("its target is not its nominal size with the gap");
        }
        Ok(made)
    }
}

impl Target {
    /// Record how the mate went into this opening. Refuses a target that is no opening
    pub fn tried(&self, observed_fit: ObservedFit, actual_mm: Option<Reading>) -> Result<FitTrial> {
        let Some(designed_gap) = self.designed_gap else {
            return Err(Fault::new(
                FaultCode::BadOptions,
                format!("coupon target {}", self.feature.as_str()),
                "it is a mate, and only an opening has a fit",
            ));
        };
        Ok(FitTrial {
            feature: self.feature.clone(),
            kind: self.kind.try_into()?,
            nominal_mm: self.nominal_mm,
            designed_gap,
            observed_fit,
            engagement_mm: Some(self.depth_mm),
            actual_mm,
        })
    }

    /// Record a physical reading and what was expected before printing
    pub fn measured(
        &self,
        prediction: PriorPrediction,
        actual_mm: Reading,
        fit: Option<FitResult>,
    ) -> MeasuredCheck {
        MeasuredCheck {
            feature: self.feature.clone(),
            kind: match self.kind {
                CheckKind::PinInHole(own) => CheckKind::HoleDiameter(own),
                CheckKind::TabInSlot(own) => CheckKind::SlotWidth(own),
                own => own,
            },
            nominal_mm: self.target_mm,
            prediction,
            actual_mm,
            fit,
        }
    }
}

/// Material between openings and beside them
pub(super) const WEB: f64 = 2.4;
const NOTCH: f64 = 2.0;
pub(super) const BEVEL: f64 = 0.3;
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
            Self::Fit {
                geometry,
                nominals,
                steps,
                depth,
            } => {
                thick_enough(*depth)?;
                return fit_coupon::build(*geometry, nominals, steps, *depth);
            }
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
        thick_enough(*depth)?;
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
                mark: None,
                kind,
                nominal_mm,
                designed_gap: Some(DesignedGap::new(
                    f64::from(size) - f64::from(nominal_mm),
                    GapBasis::Total,
                )?),
                target_mm: size,
                depth_mm,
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
                mark: None,
                kind: CheckKind::OuterWidth(Orientation::Upright),
                nominal_mm,
                designed_gap: None,
                target_mm: nominal_mm,
                depth_mm: Size::try_from(f64::from(depth_mm) + 2.0)?,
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

/// Refuses a plate without enough straight wall between its bevels
fn thick_enough(depth: Length) -> Result<()> {
    let least = 2.0 * BEVEL + STRAIGHT;
    if depth.in_mm() >= least {
        return Ok(());
    }
    Err(Fault::new(
        FaultCode::NoRoom,
        "coupon depth",
        format!("less than {STRAIGHT} mm of straight wall is left to measure between the bevels"),
    )
    .measured(depth, mm(least)))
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
