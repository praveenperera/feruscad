//! Evidence from physical prints, with one identity per run

use std::collections::BTreeSet;
use std::num::NonZeroU16;

use serde::{Deserialize, Serialize};

use crate::{Fault, FaultCode, Length, Positive, Result, mm};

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

    /// Runs in entry order
    pub fn runs(&self) -> &[PrintRun] {
        &self.0
    }
}
