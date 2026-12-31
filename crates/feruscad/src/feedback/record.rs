//! Evidence from physical prints, with one identity per run

use std::collections::BTreeSet;
use std::fmt;
use std::num::NonZeroU16;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::{DesignedGap, Fault, FaultCode, Length, Positive, Result, mm};

/// A nonblank identifier or description, without surrounding whitespace
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Label(String);

impl TryFrom<String> for Label {
    type Error = Fault;

    fn try_from(value: String) -> Result<Self> {
        let text = value.trim();
        if text.is_empty() {
            return Err(Fault::new(
                FaultCode::BadName,
                "print record",
                "empty label",
            ));
        }
        Ok(Self(text.to_owned()))
    }
}

impl Label {
    /// The recorded text
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Calendar date of the run in YYYY-MM-DD form
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct PrintDate(String);

impl TryFrom<String> for PrintDate {
    type Error = Fault;

    fn try_from(value: String) -> Result<Self> {
        let bad = || Fault::new(FaultCode::BadOptions, "print date", "expected YYYY-MM-DD");
        let [y1, y2, y3, y4, b'-', m1, m2, b'-', d1, d2] = *value.as_bytes() else {
            return Err(bad());
        };
        if ![y1, y2, y3, y4, m1, m2, d1, d2]
            .iter()
            .all(u8::is_ascii_digit)
        {
            return Err(bad());
        }
        let year: u16 = value[..4].parse().map_err(|_| bad())?;
        let month: u8 = value[5..7].parse().map_err(|_| bad())?;
        let day: u8 = value[8..].parse().map_err(|_| bad())?;
        let leap =
            year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let last = match month {
            2 if leap => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            1..=12 => 31,
            _ => return Err(bad()),
        };
        if year == 0 || !(1..=last).contains(&day) {
            return Err(bad());
        }
        Ok(Self(value))
    }
}

impl PrintDate {
    /// The calendar date in YYYY-MM-DD form
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A positive finite length, stored as a number of millimeters in JSON
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "f64", into = "f64")]
pub struct Size(Positive<Length>);

impl TryFrom<f64> for Size {
    type Error = Fault;

    fn try_from(value: f64) -> Result<Self> {
        Positive::new(mm(value))
            .map(Self)
            .map_err(|e| Fault::new(FaultCode::OutOfRange, "print dimension", e.to_string()))
    }
}

impl From<Size> for f64 {
    fn from(size: Size) -> Self {
        size.0.get().in_mm()
    }
}

impl Size {
    /// The dimension in SDK units
    pub fn length(self) -> Length {
        self.0.get()
    }
}

/// A physical caliper reading, distinct from a target or a predicted size
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Reading(Size);

impl TryFrom<f64> for Reading {
    type Error = Fault;

    fn try_from(mm: f64) -> Result<Self> {
        Size::try_from(mm).map(Self)
    }
}

impl From<Reading> for f64 {
    fn from(reading: Reading) -> Self {
        reading.0.into()
    }
}

/// What the operator observed
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FailureMode {
    /// A hole would not accept its mate
    HoleTooTight,
    /// A hole allowed too much play
    HoleTooLoose,
    /// Material joined across a gap
    FusedClearance,
    /// Distortion or separation from the bed
    WarpedOrBedLift,
    /// A feature broke
    BrokenFeature,
    /// A thin wall did not print
    MissingThinWall,
    /// Support could not be removed
    TrappedSupport,
    /// Parts collided
    Interference,
    /// Another observed failure
    Other(Label),
}

/// At least one reason for a failed print
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<FailureMode>")]
pub struct FailureModes(Vec<FailureMode>);

impl TryFrom<Vec<FailureMode>> for FailureModes {
    type Error = Fault;

    fn try_from(modes: Vec<FailureMode>) -> Result<Self> {
        if modes.is_empty() {
            return Err(Fault::new(
                FaultCode::BadCount,
                "failed print",
                "missing failure mode",
            ));
        }
        Ok(Self(modes))
    }
}

impl FailureModes {
    /// All observed failures in record order
    pub fn modes(&self) -> &[FailureMode] {
        &self.0
    }
}

/// Overall result, independent of how many dimensions could be measured
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Outcome {
    /// The print worked as intended
    Worked,
    /// Only part of the print worked
    Partial,
    /// The print did not work
    Failed {
        /// Observed causes
        modes: FailureModes,
    },
}

/// A lean in whole degrees from upright, from 1 to 89
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct Lean(u8);

impl TryFrom<u8> for Lean {
    type Error = Fault;

    fn try_from(degrees: u8) -> Result<Self> {
        if !(1..=89).contains(&degrees) {
            return Err(Fault::new(
                FaultCode::BadAngle,
                "print orientation",
                format!("a lean of {degrees} degrees is outside 1 to 89. Use Upright or Sideways"),
            ));
        }
        Ok(Self(degrees))
    }
}

impl From<Lean> for u8 {
    fn from(lean: Lean) -> Self {
        lean.0
    }
}

/// How a feature stood on the bed while it printed
///
/// It goes by the axis of a hole, peg or thread, and by the walls on both sides of a slot, gap or
/// width
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Orientation {
    /// Along the build direction, so each layer traces the whole outline
    Upright,
    /// Along the bed, so layers step around the feature and its top can sag
    Sideways,
    /// Between the two
    Leaning(Lean),
}

/// Dimensions with distinct printer behavior, which never share a calibration
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheckKind {
    /// Inside diameter
    HoleDiameter(Orientation),
    /// Outside width or peg diameter
    OuterWidth(Orientation),
    /// Space between surfaces
    ClearanceGap(Orientation),
    /// Distance between slot walls
    SlotWidth(Orientation),
    /// Measured thread dimension
    ThreadFit(Orientation),
    /// Dimension along the build direction, which leaves no choice of orientation
    Height,
    /// How a printed pin goes into a round printed hole. The orientation is that of the hole
    PinInHole(Orientation),
    /// How a printed tab goes into a printed slot. The orientation is that of the slot
    TabInSlot(Orientation),
}

impl CheckKind {
    /// How the feature stood on the bed. None for a height, which leaves no choice
    pub fn orientation(self) -> Option<Orientation> {
        match self {
            Self::HoleDiameter(own)
            | Self::OuterWidth(own)
            | Self::ClearanceGap(own)
            | Self::SlotWidth(own)
            | Self::ThreadFit(own)
            | Self::PinInHole(own)
            | Self::TabInSlot(own) => Some(own),
            Self::Height => None,
        }
    }
}

/// What goes into what in a fit trial. No two of them share their evidence
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "CheckKind", into = "CheckKind")]
pub enum FitGeometry {
    /// A printed pin in a round printed hole, by how the hole stood on the bed
    PinInHole(Orientation),
    /// A printed tab in a printed slot, by how the slot stood on the bed
    TabInSlot(Orientation),
    /// A bought pin of the nominal size in a round printed hole. A log has it as `HoleDiameter`
    HoleGauge(Orientation),
}

impl FitGeometry {
    /// The name in commands
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PinInHole(_) => "pin-in-hole",
            Self::TabInSlot(_) => "tab-in-slot",
            Self::HoleGauge(_) => "hole-gauge",
        }
    }

    /// How the opening stood on the bed
    pub fn orientation(self) -> Orientation {
        match self {
            Self::PinInHole(own) | Self::TabInSlot(own) | Self::HoleGauge(own) => own,
        }
    }
}

impl From<FitGeometry> for CheckKind {
    fn from(own: FitGeometry) -> Self {
        match own {
            FitGeometry::PinInHole(own) => Self::PinInHole(own),
            FitGeometry::TabInSlot(own) => Self::TabInSlot(own),
            FitGeometry::HoleGauge(own) => Self::HoleDiameter(own),
        }
    }
}

impl TryFrom<CheckKind> for FitGeometry {
    type Error = Fault;

    fn try_from(kind: CheckKind) -> Result<Self> {
        match kind {
            CheckKind::PinInHole(own) => Ok(Self::PinInHole(own)),
            CheckKind::TabInSlot(own) => Ok(Self::TabInSlot(own)),
            CheckKind::HoleDiameter(own) => Ok(Self::HoleGauge(own)),
            _ => Err(Fault::new(
                FaultCode::BadOptions,
                "fit trial",
                "it is about PinInHole, TabInSlot or HoleDiameter",
            )),
        }
    }
}

/// Result of trying the mating part
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FitResult {
    /// Needed a press
    Pressed,
    /// Close fit by hand
    Snug,
    /// Moves freely
    Sliding,
    /// Moves with play
    Loose,
    /// Too little room
    TooTight,
    /// Too much room
    TooLoose,
}

/// How two printed parts went together in the hand, from the tightest to the loosest
///
/// Only a trial tells it. How the walls are drawn is a [`DesignedFit`](crate::DesignedFit), and the same
/// drawn gap can end up anywhere in this list on another printer, or at another size
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ObservedFit {
    /// They do not go together, also with force
    #[serde(alias = "TooTight")]
    WontFit,
    /// They go together with force only
    #[serde(alias = "Pressed")]
    PressRequired,
    /// They go together by hand, and hold
    Snug,
    /// They move freely, without play
    Sliding,
    /// They move with play
    #[serde(alias = "TooLoose")]
    Loose,
}

impl ObservedFit {
    /// All of them, from the tightest to the loosest
    pub const ALL: [Self; 5] = [
        Self::WontFit,
        Self::PressRequired,
        Self::Snug,
        Self::Sliding,
        Self::Loose,
    ];

    /// The name in commands and tables
    pub fn as_str(self) -> &'static str {
        match self {
            Self::WontFit => "wont-fit",
            Self::PressRequired => "press-required",
            Self::Snug => "snug",
            Self::Sliding => "sliding",
            Self::Loose => "loose",
        }
    }
}

impl fmt::Display for ObservedFit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ObservedFit {
    type Err = Fault;

    fn from_str(text: &str) -> Result<Self> {
        let mut all = Self::ALL.into_iter();
        all.find(|own| own.as_str() == text).ok_or_else(|| {
            Fault::new(
                FaultCode::BadOptions,
                "observed fit",
                format!(
                    "{text:?} is none of {}",
                    Self::ALL.map(Self::as_str).join(", ")
                ),
            )
        })
    }
}

impl From<FitResult> for ObservedFit {
    fn from(own: FitResult) -> Self {
        match own {
            FitResult::TooTight => Self::WontFit,
            FitResult::Pressed => Self::PressRequired,
            FitResult::Snug => Self::Snug,
            FitResult::Sliding => Self::Sliding,
            FitResult::Loose | FitResult::TooLoose => Self::Loose,
        }
    }
}

/// One try of a mate in one opening, with how both were drawn
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FitTrial {
    /// Name on the coupon manifest, or on the model
    pub feature: Label,
    /// What goes into what, and how the opening stood on the bed
    pub kind: FitGeometry,
    /// Drawn size of the mate, such as the diameter of the pin or the width of the tab
    pub nominal_mm: Size,
    /// Drawn room between the mate and the opening
    pub designed_gap: DesignedGap,
    /// How the two went together
    pub observed_fit: ObservedFit,
    /// How deep the mate goes into the opening, if recorded
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engagement_mm: Option<Size>,
    /// Caliper reading of the opening, if somebody took one
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actual_mm: Option<Reading>,
}

/// What was expected of a dimension before the print
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum PriorPrediction {
    /// Nothing was known yet, as for the first coupon of a setup
    Uncalibrated,
    /// An estimate written down before the print
    Predicted {
        /// Expected size
        mm: Size,
        /// Where the estimate came from, such as the runs behind a calibration
        source: Label,
    },
}

/// A physical check with the original prediction preserved for comparison
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeasuredCheck {
    /// Name on the model or coupon manifest
    pub feature: Label,
    /// Dimension measured, and how it stood on the bed
    pub kind: CheckKind,
    /// As drawn
    pub nominal_mm: Size,
    /// Expected before printing
    pub prediction: PriorPrediction,
    /// Caliper reading
    pub actual_mm: Reading,
    /// Optional physical fit trial
    pub fit: Option<FitResult>,
}

/// The settings of a run as far as somebody recorded them
///
/// Only a [`KnownSetup`] can ask for a calibration
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setup {
    /// Physical machine
    pub printer: Label,
    /// Fingerprint of the printer profile, such as the text of [`Printer::digest`](crate::Printer::digest)
    pub profile_digest: Label,
    /// Material and filament specification
    pub filament: Label,
    /// Slicer name, version and print preset
    pub slicer: Label,
    /// Nozzle diameter
    pub nozzle_mm: Size,
    /// Layer height
    pub layer_mm: Size,
    /// Number of perimeters
    pub walls: NonZeroU16,
    /// Flow as a whole percentage, if recorded
    pub flow_percent: Option<NonZeroU16>,
    /// Nozzle temperature in whole degrees Celsius, if recorded
    pub temperature_c: Option<NonZeroU16>,
}

/// A setup with every setting recorded, so that equal ones are known to match
#[derive(Clone, Debug, PartialEq)]
pub struct KnownSetup(Setup);

impl TryFrom<Setup> for KnownSetup {
    type Error = Fault;

    fn try_from(setup: Setup) -> Result<Self> {
        let missing: Vec<_> = [
            ("flow_percent", setup.flow_percent.is_none()),
            ("temperature_c", setup.temperature_c.is_none()),
        ]
        .into_iter()
        .filter_map(|(name, is_missing)| is_missing.then_some(name))
        .collect();
        if !missing.is_empty() {
            return Err(Fault::new(
                FaultCode::BadOptions,
                "calibration setup",
                format!(
                    "{} not recorded, so nothing shows which runs match",
                    missing.join(" and ")
                ),
            ));
        }
        Ok(Self(setup))
    }
}

/// How the setup of a run compares with a known one
pub(super) enum SetupMatch {
    /// Every setting is recorded and equal
    Same,
    /// All recorded settings are equal, and at least one is missing
    Unrecorded,
    /// A recorded setting differs
    Different,
}

impl KnownSetup {
    /// The settings, all of them recorded
    pub fn setup(&self) -> &Setup {
        &self.0
    }

    pub(super) fn compare(&self, run: &Setup) -> SetupMatch {
        if run == &self.0 {
            return SetupMatch::Same;
        }
        let filled = Setup {
            flow_percent: run.flow_percent.or(self.0.flow_percent),
            temperature_c: run.temperature_c.or(self.0.temperature_c),
            ..run.clone()
        };
        if filled == self.0 {
            SetupMatch::Unrecorded
        } else {
            SetupMatch::Different
        }
    }
}

/// One physical print, including prints with no measurable features
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrintRun {
    /// Unique within the log
    pub id: Label,
    /// Day printed
    pub date: PrintDate,
    /// Design identifier
    pub model: Label,
    /// Git revision or content digest
    pub revision: Label,
    /// Machine, filament and slicing conditions
    pub setup: Setup,
    /// Physical result
    pub outcome: Outcome,
    /// Only dimensions actually measured
    pub checks: Vec<MeasuredCheck>,
    /// Mates that somebody tried. A log from before there were any has none
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trials: Vec<FitTrial>,
}

impl PrintRun {
    fn check_trials(&self) -> Result<()> {
        let mut features = BTreeSet::new();
        for trial in &self.trials {
            let bad = |code, reason| {
                let name = format!("{}, trial of {}", self.id.as_str(), trial.feature.as_str());
                Err(Fault::new(code, name, reason))
            };
            if !features.insert(&trial.feature) {
                return bad(FaultCode::BadName, "the run has this feature twice");
            }
            if Size::try_from(
                trial
                    .designed_gap
                    .opening(trial.nominal_mm.length())
                    .in_mm(),
            )
            .is_err()
            {
                return bad(FaultCode::OutOfRange, "the gap leaves no opening");
            }
        }
        Ok(())
    }
}

/// A JSON array of distinct runs, also readable one run per line
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Vec<PrintRun>")]
pub struct PrintLog(Vec<PrintRun>);

impl TryFrom<Vec<PrintRun>> for PrintLog {
    type Error = Fault;

    fn try_from(runs: Vec<PrintRun>) -> Result<Self> {
        let mut ids = BTreeSet::new();
        for run in &runs {
            if !ids.insert(&run.id) {
                return Err(Fault::new(
                    FaultCode::BadName,
                    run.id.as_str(),
                    "duplicate print run",
                ));
            }
            run.check_trials()?;
        }
        Ok(Self(runs))
    }
}

impl PrintLog {
    /// Parse one complete JSON object per line and refuse duplicate run IDs
    ///
    /// Blank lines are skipped, and faults name the line as an editor counts it
    pub fn from_jsonl(text: &str) -> Result<Self> {
        let runs = text
            .lines()
            .enumerate()
            .filter(|(_, line)| !line.trim().is_empty())
            .map(|(i, line)| {
                serde_json::from_str(line).map_err(|e| {
                    Fault::new(
                        FaultCode::BadOptions,
                        format!("print log line {}", i + 1),
                        e.to_string(),
                    )
                })
            })
            .collect::<Result<Vec<PrintRun>>>()?;
        runs.try_into()
    }

    /// The same log with one more run at the end, which needs an ID of its own
    pub fn with_run(self, run: PrintRun) -> Result<Self> {
        let mut runs = self.0;
        runs.push(run);
        runs.try_into()
    }

    /// Runs in entry order
    pub fn runs(&self) -> &[PrintRun] {
        &self.0
    }
}
