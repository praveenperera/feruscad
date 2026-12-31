//! The fit that somebody wants, before any gap is drawn and any part is printed

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::{DesignedGap, Fault, FaultCode, Fit, Result};

use super::{
    FitAnswer, FitGeometry, KnownSetup, ObservedFit, PrintLog, Size, SupportedFit, SupportedGap,
    observed_fit, query_fit,
};

/// How two printed parts should go together in the hand
///
/// It is a wish. The gap that a design draws for it is a [`DesignedGap`], and what came of it on a
/// printer is an [`ObservedFit`]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesiredFit {
    /// Goes together with force and stays
    #[serde(rename = "press")]
    PressFit,
    /// Goes together by hand, and holds
    Snug,
    /// Moves freely, without play
    Sliding,
    /// Moves with play
    Loose,
}

impl DesiredFit {
    /// All of them, from the tightest to the loosest
    pub const ALL: [Self; 4] = [Self::PressFit, Self::Snug, Self::Sliding, Self::Loose];

    /// The name in commands and tables
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PressFit => "press",
            Self::Snug => "snug",
            Self::Sliding => "sliding",
            Self::Loose => "loose",
        }
    }

    /// The trial that shows that it came true. No wish is for a mate that does not go in
    pub fn shown_by(self) -> ObservedFit {
        match self {
            Self::PressFit => ObservedFit::PressRequired,
            Self::Snug => ObservedFit::Snug,
            Self::Sliding => ObservedFit::Sliding,
            Self::Loose => ObservedFit::Loose,
        }
    }
}

impl fmt::Display for DesiredFit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for DesiredFit {
    type Err = Fault;

    fn from_str(text: &str) -> Result<Self> {
        let mut all = Self::ALL.into_iter();
        all.find(|own| own.as_str() == text).ok_or_else(|| {
            let names = Self::ALL.map(Self::as_str).join(", ");
            let reason = format!("{text:?} is no fit to ask for, which are {names}");
            Fault::new(FaultCode::BadOptions, "desired fit", reason)
        })
    }
}

/// A class of fit in a model asks for the same
impl From<Fit> for DesiredFit {
    fn from(own: Fit) -> Self {
        match own {
            Fit::Press => Self::PressFit,
            Fit::Snug => Self::Snug,
            Fit::Sliding => Self::Sliding,
            Fit::Loose => Self::Loose,
        }
    }
}

/// A gap that somebody chose, beside what trials say about it. The gap stays as it is
#[derive(Clone, Debug, PartialEq)]
pub struct GapReview {
    /// The chosen gap
    pub gap: DesignedGap,
    /// The fit that it should give
    pub desired: DesiredFit,
    /// Which fit it gave
    pub observed: FitAnswer<SupportedFit>,
    /// Which gap gave the desired fit, to tell and never to put in the place of the chosen one
    pub recommended: FitAnswer<SupportedGap>,
}

/// Whether trials support a chosen gap
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GapVerdict {
    /// Every trial of it gave the desired fit
    GivesDesiredFit,
    /// Every trial of it gave another fit
    GivesAnotherFit,
    /// The trials cannot tell
    Unknown,
}

impl GapReview {
    /// Whether the chosen gap gave the desired fit
    pub fn verdict(&self) -> GapVerdict {
        match self.observed.supported() {
            None => GapVerdict::Unknown,
            Some(own) if own.observed_fit == self.desired.shown_by() => GapVerdict::GivesDesiredFit,
            Some(_) => GapVerdict::GivesAnotherFit,
        }
    }
}

/// Compares a gap that a person or a model chose with the trials, by the rules of [`query_fit`]
///
/// ```
/// use feruscad::feedback::{DesiredFit, FitGeometry, GapVerdict, KnownSetup, Orientation, PrintLog, Setup, Size, review_gap};
/// use feruscad::{DesignedGap, GapBasis};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let setup: Setup = serde_json::from_str(r#"{"printer": "printer-a", "profile_digest": "p1",
///     "filament": "PLA Pro", "slicer": "slicer 2", "nozzle_mm": 0.4, "layer_mm": 0.2, "walls": 3,
///     "flow_percent": 100, "temperature_c": 215}"#)?;
/// let chosen = DesignedGap::new(0.1, GapBasis::PerSide)?;
/// let review = review_gap(
///     &PrintLog::from_jsonl("")?,
///     &KnownSetup::try_from(setup)?,
///     FitGeometry::PinInHole(Orientation::Upright),
///     Size::try_from(4.0)?,
///     DesiredFit::Snug,
///     chosen,
/// );
/// assert_eq!((review.gap, review.verdict()), (chosen, GapVerdict::Unknown));
/// # Ok(())
/// # }
/// ```
pub fn review_gap(
    log: &PrintLog,
    setup: &KnownSetup,
    geometry: FitGeometry,
    nominal: Size,
    desired: DesiredFit,
    gap: DesignedGap,
) -> GapReview {
    GapReview {
        gap,
        desired,
        observed: observed_fit(log, setup, geometry, nominal, gap),
        recommended: query_fit(log, setup, geometry, nominal, desired),
    }
}
