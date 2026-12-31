//! How two walls meet in the model, apart from how the printed parts feel

pub(crate) mod sheet;

use std::fmt;

use feruscad_kernel::REACH;
use serde::{Deserialize, Serialize};

use crate::fault::{Fault, FaultCode, Result};

use crate::text::{plain, tidy};
use crate::{Length, mm};

/// How two mating walls meet as they are drawn
///
/// It is geometry only. Whether printed parts slide, hold or refuse to go together is an
/// [`ObservedFit`](crate::feedback::ObservedFit), which only a trial can tell
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesignedFit {
    /// Room is left between the walls
    Clearance,
    /// Both walls are in the same place, with nothing between them
    LineToLine,
    /// The walls reach into each other
    Interference,
}

impl DesignedFit {
    /// The name in reports and manifests
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Clearance => "clearance",
            Self::LineToLine => "line_to_line",
            Self::Interference => "interference",
        }
    }
}

impl fmt::Display for DesignedFit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Clearance => "clearance (+)",
            Self::LineToLine => "line-to-line (0)",
            Self::Interference => "interference (−)",
        })
    }
}

/// What the number of a gap counts
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GapBasis {
    /// The room at one wall, such as the radial gap around a pin
    PerSide,
    /// The room at both walls together, such as the difference of two diameters
    Total,
}

impl GapBasis {
    /// The name in reports and manifests
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PerSide => "per_side",
            Self::Total => "total",
        }
    }
}

impl fmt::Display for GapBasis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::PerSide => "per side",
            Self::Total => "total",
        })
    }
}

/// The signed room that a design leaves between two parts, with what its number counts
///
/// Above zero it is a clearance, at zero the walls meet, and below zero they reach into each other
///
/// ```
/// use feruscad::{DesignedFit, DesignedGap, GapBasis};
///
/// # fn main() -> feruscad::Result<()> {
/// let gap = DesignedGap::new(-0.06, GapBasis::Total)?;
/// assert_eq!((gap.per_side_mm(), gap.total_mm()), (-0.03, -0.06));
/// assert_eq!(gap.designed(), DesignedFit::Interference);
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "GapText", into = "GapText")]
pub struct DesignedGap {
    total_nm: i64,
    basis: GapBasis,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GapText {
    value_mm: f64,
    basis: GapBasis,
}

impl TryFrom<GapText> for DesignedGap {
    type Error = Fault;

    fn try_from(own: GapText) -> Result<Self> {
        Self::new(own.value_mm, own.basis)
    }
}

impl From<DesignedGap> for GapText {
    fn from(own: DesignedGap) -> Self {
        Self {
            value_mm: own.value_mm(),
            basis: own.basis,
        }
    }
}

impl DesignedGap {
    /// A gap in mm, which is a finite number within reach. It is kept to a millionth of a millimeter
    pub fn new(value_mm: f64, basis: GapBasis) -> Result<Self> {
        if !(-REACH..=REACH).contains(&value_mm) {
            return Err(Fault::new(
                FaultCode::OutOfRange,
                "designed gap",
                format!("{value_mm} mm is no gap between two parts"),
            ));
        }
        Ok(Self::scaled(value_mm, basis))
    }

    fn scaled(value_mm: f64, basis: GapBasis) -> Self {
        // A millionth of a millimeter is one nanometer. Keeping the total
        // makes even odd nanometers exactly representable at each wall.
        let nm = (value_mm * 1e6).round() as i64;
        Self {
            total_nm: match basis {
                GapBasis::Total => nm,
                GapBasis::PerSide => 2 * nm,
            },
            basis,
        }
    }

    pub(crate) fn per_side(value_mm: f64) -> Self {
        Self::scaled(value_mm, GapBasis::PerSide)
    }

    /// The number as it was given
    pub fn value_mm(self) -> f64 {
        match self.basis {
            GapBasis::PerSide => self.per_side_mm(),
            GapBasis::Total => self.total_mm(),
        }
    }

    /// What that number counts
    pub fn basis(self) -> GapBasis {
        self.basis
    }

    /// The gap at one wall
    pub fn per_side_mm(self) -> f64 {
        self.total_nm as f64 / 2e6
    }

    /// The gap at both walls together
    pub fn total_mm(self) -> f64 {
        self.total_nm as f64 / 1e6
    }

    pub(crate) fn total_nm(self) -> i64 {
        self.total_nm
    }

    /// The size of the opening for a mate of this size
    pub(crate) fn opening(self, mate: Length) -> Length {
        mm(tidy(mate.in_mm() + self.total_mm()))
    }

    /// A chosen target keeps its sign even when it needs a tighter tolerance.
    pub fn checked_as(self) -> DesignedFit {
        self.designed()
    }

    /// How the walls meet, by the sign of the gap
    pub fn designed(self) -> DesignedFit {
        if self.total_nm > 0 {
            DesignedFit::Clearance
        } else if self.total_nm < 0 {
            DesignedFit::Interference
        } else {
            DesignedFit::LineToLine
        }
    }
}

impl fmt::Display for DesignedGap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} mm per side, {} mm total",
            signed(self.per_side_mm()),
            signed(self.total_mm())
        )
    }
}

/// A number with its sign, and zero without one
fn signed(value: f64) -> String {
    let sign = if value > 0.0 { "+" } else { "" };
    format!("{sign}{}", plain(value))
}

/// What a fit asks of the model on one printer, for the answer to it
///
/// The gap tells how the walls are drawn once the allowances of the printer are in it. It claims
/// nothing about how the printed parts feel
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AskedFit {
    pub(crate) designed: DesignedFit,
    pub(crate) gap: DesignedGap,
}

impl AskedFit {
    /// How the walls have to meet. A gap within the allowed error of zero counts as line to line
    pub fn designed(self) -> DesignedFit {
        self.designed
    }

    /// The gap that the model should have
    pub fn gap(self) -> DesignedGap {
        self.gap
    }
}

impl fmt::Display for AskedFit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}, {}", self.designed, self.gap)
    }
}
