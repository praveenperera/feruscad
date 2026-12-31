//! Calibration against nominal dimensions, with entire prints held out

use std::collections::BTreeSet;
use std::fmt;

use serde::Serialize;

use crate::{Fault, FaultCode, Result};

use super::record::SetupMatch;
use super::{
    CheckKind, KnownSetup, Label, MeasuredCheck, Outcome, PrintLog, PrintRun, Reading, Size,
};

/// The least half-width of a predicted interval in mm
///
/// Calipers that read to 0.01 mm round each reading by up to 0.005 mm. The readings behind a
/// prediction and the one it is compared with are both rounded, so equal readings still leave
/// 0.01 mm open
pub const CALIPER_RESOLUTION_MM: f64 = 0.01;

/// Differences that come from arithmetic alone, far below what any caliper shows
const ROUNDOFF_MM: f64 = 1e-9;

/// The fewest prints that give an estimate of variation
const LEAST_RUNS: usize = 3;

/// How the prints of one setup count towards a calibration
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RunCounts {
    /// Prints in the fit that worked
    pub worked: usize,
    /// Prints in the fit that worked in part
    pub partial: usize,
    /// Every failed print of the setup, also without a reading of this kind. None is in the fit
    pub failed: usize,
    /// Prints that would count above, but whose flow or temperature nobody recorded. None is in the
    /// fit
    pub unrecorded: usize,
}

impl RunCounts {
    /// Prints whose readings are in the fit
    pub fn used(&self) -> usize {
        self.worked + self.partial
    }
}

/// Only three or more distinct measured prints give a variation estimate
#[derive(Clone, Debug, PartialEq)]
pub enum CalibrationStatus {
    /// No print can be used
    Uncalibrated {
        /// Prints that were left out
        counts: RunCounts,
    },
    /// One or two prints can be used
    InsufficientSamples {
        /// Prints used and left out
        counts: RunCounts,
    },
    /// A fit to measured prints
    Calibrated(MeasuredSummary),
}

/// The nominal sizes that somebody printed and measured, from the smallest to the largest
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct MeasuredRange {
    #[serde(rename = "min_nominal_mm")]
    min: Size,
    #[serde(rename = "max_nominal_mm")]
    max: Size,
}

impl MeasuredRange {
    /// From the smallest to the largest of these sizes
    pub(super) fn over(sizes: impl IntoIterator<Item = Size>) -> Option<Self> {
        let each = sizes.into_iter().map(|own| Self { min: own, max: own });
        each.reduce(Self::joined)
    }

    /// Smallest nominal size with a reading
    pub fn min_nominal_mm(&self) -> Size {
        self.min
    }

    /// Largest nominal size with a reading
    pub fn max_nominal_mm(&self) -> Size {
        self.max
    }

    /// Whether a nominal size lies between the two, ends included
    pub fn contains(&self, nominal: Size) -> bool {
        // 6.0 + 0.1 and a typed 6.1 may differ in the last bit
        let nominal = f64::from(nominal);
        nominal >= f64::from(self.min) - ROUNDOFF_MM && nominal <= f64::from(self.max) + ROUNDOFF_MM
    }

    fn joined(self, other: Self) -> Self {
        Self {
            min: if other.min < self.min {
                other.min
            } else {
                self.min
            },
            max: if other.max > self.max {
                other.max
            } else {
                self.max
            },
        }
    }
}

/// Why a calibration gives no prediction for a size
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unpredictable {
    /// Nobody measured a size this small or this large
    OutsideMeasuredRange {
        /// Size asked for
        nominal: Size,
        /// Sizes behind the calibration
        measured: MeasuredRange,
    },
    /// The correction leaves no finite size above zero
    NoSizeLeft {
        /// Size asked for
        nominal: Size,
        /// Mean actual minus nominal
        bias_mm: f64,
    },
}

impl fmt::Display for Unpredictable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutsideMeasuredRange { nominal, measured } => write!(
                f,
                "{} mm lies outside the measured sizes from {} to {} mm",
                f64::from(*nominal),
                f64::from(measured.min),
                f64::from(measured.max)
            ),
            Self::NoSizeLeft { nominal, bias_mm } => write!(
                f,
                "a bias of {bias_mm} mm leaves no finite size above zero of {} mm",
                f64::from(*nominal)
            ),
        }
    }
}

impl std::error::Error for Unpredictable {}

impl From<Unpredictable> for Fault {
    fn from(why: Unpredictable) -> Self {
        Self::new(FaultCode::OutOfRange, "print prediction", why.to_string())
    }
}

/// The numbers behind a prediction, from at least three prints
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fit {
    bias: f64,
    deviation: f64,
    variation: f64,
    range: MeasuredRange,
}

/// Observed errors for one setup and dimension kind
#[derive(Clone, Debug, PartialEq)]
pub struct MeasuredSummary {
    setup: KnownSetup,
    kind: CheckKind,
    counts: RunCounts,
    models: usize,
    revisions: usize,
    fit: Fit,
    variation: Box<SizeVariation>,
}

/// The readings of one nominal size, with equal weight per print
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SizeBias {
    /// Size as drawn
    pub nominal_mm: Size,
    /// Prints with a reading of it
    pub runs: usize,
    /// Mean actual minus nominal in mm
    pub bias_mm: f64,
    /// The least that a print came out off by, in mm
    pub least_mm: f64,
    /// The most that a print came out off by, in mm
    pub most_mm: f64,
}

impl SizeBias {
    /// Whether all prints of one are further off than those of the other, by more than calipers round
    fn is_apart_from(&self, other: &Self) -> bool {
        let room = (self.least_mm - other.most_mm).max(other.least_mm - self.most_mm);
        room > CALIPER_RESOLUTION_MM + ROUNDOFF_MM
    }
}

/// Whether one bias goes for every size of a calibration
///
/// A calibration takes one mean over all of its sizes. Where small features come out differently from
/// large ones, that mean is right for none of them
#[derive(Clone, Debug, PartialEq)]
pub enum SizeVariation {
    /// Only one nominal size was measured, so nothing shows whether others differ
    OneSize(SizeBias),
    /// The prints of all sizes are off by amounts that overlap
    NotSeen(Vec<SizeBias>),
    /// Two sizes are off by different amounts, and one of them has a single print. It may be that print
    Unclear(Vec<SizeBias>),
    /// Every print of one size is off by more than every print of another one, with two or more of each
    Differs(Vec<SizeBias>),
}

impl SizeVariation {
    fn of(samples: &[Sample<'_>]) -> Option<Self> {
        let mut sizes: Vec<Size> = samples
            .iter()
            .flat_map(|s| s.checks.iter().map(|c| c.nominal_mm))
            .collect();
        sizes.sort_by(|a, b| f64::from(*a).total_cmp(&f64::from(*b)));
        sizes.dedup_by(|a, b| is_same_size(*a, *b));
        let all: Vec<_> = sizes
            .into_iter()
            .filter_map(|size| SizeBias::of(samples, size))
            .collect();
        let apart = || {
            all.iter()
                .enumerate()
                .flat_map(|(i, a)| all[i + 1..].iter().map(move |b| (a, b)))
                .filter(|(a, b)| a.is_apart_from(b))
        };
        Some(match all.as_slice() {
            [] => return None,
            [one] => Self::OneSize(*one),
            _ if apart().any(|(a, b)| a.runs >= 2 && b.runs >= 2) => Self::Differs(all),
            _ if apart().next().is_some() => Self::Unclear(all),
            _ => Self::NotSeen(all),
        })
    }

    /// Every measured size, from the smallest to the largest
    pub fn sizes(&self) -> &[SizeBias] {
        match self {
            Self::OneSize(one) => std::slice::from_ref(one),
            Self::NotSeen(all) | Self::Unclear(all) | Self::Differs(all) => all,
        }
    }
}

impl SizeBias {
    fn of(samples: &[Sample<'_>], size: Size) -> Option<Self> {
        let means: Vec<f64> = samples
            .iter()
            .filter_map(|s| {
                let own = s.checks.iter();
                let off: Vec<_> = own
                    .filter(|c| is_same_size(c.nominal_mm, size))
                    .map(|c| residual(c))
                    .collect();
                (!off.is_empty()).then(|| off.iter().sum::<f64>() / off.len() as f64)
            })
            .collect();
        (!means.is_empty()).then(|| Self {
            nominal_mm: size,
            runs: means.len(),
            bias_mm: means.iter().sum::<f64>() / means.len() as f64,
            least_mm: means.iter().copied().fold(f64::INFINITY, f64::min),
            most_mm: means.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        })
    }
}

fn is_same_size(a: Size, b: Size) -> bool {
    (f64::from(a) - f64::from(b)).abs() <= ROUNDOFF_MM
}

impl MeasuredSummary {
    /// Whether the bias differs between the nominal sizes. If it does, ask for a calibration of the size
    /// that you need, from prints of that size
    pub fn size_variation(&self) -> &SizeVariation {
        &self.variation
    }

    /// Printing conditions for which the measurements apply
    pub fn setup(&self) -> &KnownSetup {
        &self.setup
    }

    /// Dimension kind and orientation used in the fit
    pub fn kind(&self) -> CheckKind {
        self.kind
    }

    /// Count of independent measured prints in the fit
    pub fn runs(&self) -> usize {
        self.counts.used()
    }

    /// Prints in the fit by outcome, and those left out
    pub fn counts(&self) -> RunCounts {
        self.counts
    }

    /// Count of distinct models in the fit
    pub fn models(&self) -> usize {
        self.models
    }

    /// Count of distinct revisions in the fit, over all models
    pub fn revisions(&self) -> usize {
        self.revisions
    }

    /// Nominal sizes that the fit covers
    pub fn measured_range(&self) -> MeasuredRange {
        self.fit.range
    }

    /// Mean actual minus nominal in mm, with equal weight per print
    ///
    /// Below zero, the feature prints smaller than drawn. An allowance that makes up for it, such
    /// as `hole_allowance_mm` of a printer profile, has the opposite sign
    pub fn bias_mm(&self) -> f64 {
        self.fit.bias
    }

    /// Sample standard deviation of the print means in mm
    pub fn sample_std_dev_mm(&self) -> f64 {
        self.fit.deviation
    }

    /// Largest absolute departure of any reading from the fitted bias in mm
    pub fn measured_variation_mm(&self) -> f64 {
        self.fit.variation
    }

    /// Predict a new dimension for this setup and kind from its nominal size
    ///
    /// The interval covers training residuals and at least two sample deviations either way, and is
    /// never narrower than [`CALIPER_RESOLUTION_MM`] either way. It says nothing about prints that
    /// fail. A size outside of [`Self::measured_range`] has no prediction
    pub fn predict(&self, nominal: Size) -> std::result::Result<Prediction, Unpredictable> {
        self.fit.predict(nominal)
    }
}

/// An estimate for an unseen print, without a caliper reading
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prediction {
    /// Nominal plus signed bias
    pub printed_mm: Size,
    /// Lower end of the empirical interval, limited by zero
    pub low_mm: f64,
    /// Upper end of the empirical interval
    pub high_mm: Size,
}

impl Prediction {
    /// Whether a reading lies in the interval, ends included
    pub fn covers(&self, actual: Reading) -> bool {
        let actual = f64::from(actual);
        actual >= self.low_mm - ROUNDOFF_MM && actual <= f64::from(self.high_mm) + ROUNDOFF_MM
    }
}

/// A held-out reading that the other prints cannot predict
#[derive(Clone, Debug, PartialEq)]
pub struct UnpredictedReading {
    /// Print that has the reading
    pub run: Label,
    /// Feature in that print
    pub feature: Label,
    /// Size as drawn
    pub nominal_mm: Size,
    /// Why there is no prediction
    pub reason: Unpredictable,
}

/// Errors over the held-out readings that have a prediction
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Accuracy {
    /// Readings with a prediction, over which both mean errors go
    pub predicted: usize,
    /// Those inside their intervals
    pub covered: usize,
    /// Mean absolute error of nominal dimensions in mm
    pub nominal_mae_mm: f64,
    /// Mean absolute error after correction in mm
    pub mae_mm: f64,
    /// Largest absolute error after correction in mm
    pub max_error_mm: f64,
}

impl Accuracy {
    /// Fraction of the predicted readings inside their intervals
    pub fn coverage_of_predicted(&self) -> f64 {
        self.covered as f64 / self.predicted as f64
    }
}

/// The result of holding out each print in turn, with each reading in exactly one place
#[derive(Clone, Debug, PartialEq)]
pub struct Validation {
    counts: RunCounts,
    accuracy: Option<Accuracy>,
    unpredicted: Vec<UnpredictedReading>,
}

impl Validation {
    /// Prints held out by outcome, and those left out of the validation altogether
    pub fn counts(&self) -> RunCounts {
        self.counts
    }

    /// Every held-out reading, with or without a prediction
    pub fn readings(&self) -> usize {
        self.accuracy.map_or(0, |a| a.predicted) + self.unpredicted.len()
    }

    /// Errors of the predictions, or none when no reading has one
    pub fn accuracy(&self) -> Option<&Accuracy> {
        self.accuracy.as_ref()
    }

    /// Readings without a prediction, in the order of the log
    pub fn unpredicted(&self) -> &[UnpredictedReading] {
        &self.unpredicted
    }

    /// Fraction of all held-out readings inside a predicted interval. One without a prediction
    /// counts as a miss
    pub fn coverage_of_all(&self) -> f64 {
        self.accuracy.map_or(0, |a| a.covered) as f64 / self.readings() as f64
    }
}

fn residual(check: &MeasuredCheck) -> f64 {
    f64::from(check.actual_mm) - f64::from(check.nominal_mm)
}

/// Group before fitting so more holes on a coupon never create more independent samples
struct Sample<'a> {
    run: &'a PrintRun,
    checks: Vec<&'a MeasuredCheck>,
    mean: f64,
    range: MeasuredRange,
}

impl<'a> Sample<'a> {
    fn new(run: &'a PrintRun, kind: CheckKind) -> Option<Self> {
        let checks: Vec<_> = run.checks.iter().filter(|c| c.kind == kind).collect();
        let range = MeasuredRange::over(checks.iter().map(|c| c.nominal_mm))?;
        let mean = checks.iter().map(|c| residual(c)).sum::<f64>() / checks.len() as f64;
        Some(Self {
            run,
            checks,
            mean,
            range,
        })
    }
}

/// What the prints that count have to say, and how many do not count
pub(super) struct Evidence<S> {
    pub(super) samples: Vec<S>,
    pub(super) counts: RunCounts,
}

impl<S> Evidence<S> {
    pub(super) fn gather<'a>(
        log: &'a PrintLog,
        setup: &KnownSetup,
        sample_of: impl Fn(&'a PrintRun) -> Option<S>,
    ) -> Self {
        let mut samples = Vec::new();
        let mut counts = RunCounts::default();
        for run in log.runs() {
            let sample = sample_of(run);
            let has_failed = matches!(run.outcome, Outcome::Failed { .. });
            match setup.compare(&run.setup) {
                SetupMatch::Different => continue,
                SetupMatch::Unrecorded => {
                    counts.unrecorded += usize::from(has_failed || sample.is_some());
                    continue;
                }
                SetupMatch::Same => {}
            }
            let used = match run.outcome {
                Outcome::Failed { .. } => {
                    counts.failed += 1;
                    continue;
                }
                Outcome::Worked => &mut counts.worked,
                Outcome::Partial => &mut counts.partial,
            };
            if let Some(sample) = sample {
                *used += 1;
                samples.push(sample);
            }
        }
        Self { samples, counts }
    }
}

impl Fit {
    /// None with fewer than three prints
    fn of<'a>(training: impl Iterator<Item = &'a Sample<'a>> + Clone) -> Result<Option<Self>> {
        let runs = training.clone().count();
        let ranges = training.clone().map(|s| s.range);
        let Some(range) = ranges
            .reduce(MeasuredRange::joined)
            .filter(|_| runs >= LEAST_RUNS)
        else {
            return Ok(None);
        };
        let bias = training.clone().map(|s| s.mean).sum::<f64>() / runs as f64;
        let squares = training
            .clone()
            .map(|s| {
                let difference = s.mean - bias;
                difference * difference
            })
            .sum::<f64>();
        let deviation = (squares / (runs - 1) as f64).sqrt();
        let variation = training
            .flat_map(|s| &s.checks)
            .map(|c| (residual(c) - bias).abs())
            .fold(0.0, f64::max);
        if !bias.is_finite() || !deviation.is_finite() || !variation.is_finite() {
            return Err(Fault::new(
                FaultCode::OutOfRange,
                "calibration",
                "measurement arithmetic overflowed",
            ));
        }
        Ok(Some(Self {
            bias,
            deviation,
            variation,
            range,
        }))
    }

    fn predict(&self, nominal: Size) -> std::result::Result<Prediction, Unpredictable> {
        if !self.range.contains(nominal) {
            return Err(Unpredictable::OutsideMeasuredRange {
                nominal,
                measured: self.range,
            });
        }
        let center = f64::from(nominal) + self.bias;
        let radius = self
            .variation
            .max(2.0 * self.deviation)
            .max(CALIPER_RESOLUTION_MM);
        let size = |mm: f64| {
            Size::try_from(mm).map_err(|_| Unpredictable::NoSizeLeft {
                nominal,
                bias_mm: self.bias,
            })
        };
        Ok(Prediction {
            printed_mm: size(center)?,
            low_mm: (center - radius).max(0.0),
            high_mm: size(center + radius)?,
        })
    }
}

/// Fit the mean dimensional bias and measured variation for matching runs
///
/// - A run matches when every setting of its setup is recorded and equal. Runs without a recorded
///   flow or temperature are left out and counted as `unrecorded`
/// - Readings match when their kind and orientation are equal
/// - A run whose outcome is `Failed` is left out for any failure mode and counted as `failed`, as
///   its sizes tell of the failure and not of the usual bias. `Worked` and `Partial` runs count
/// - Runs of different models and revisions share one fit, as the bias belongs to the setup.
///   [`MeasuredSummary::models`] and [`MeasuredSummary::revisions`] say how many there are
pub fn calibrate(log: &PrintLog, setup: &KnownSetup, kind: CheckKind) -> Result<CalibrationStatus> {
    let Evidence { samples, counts } = Evidence::gather(log, setup, |run| Sample::new(run, kind));
    let Some(variation) = SizeVariation::of(&samples) else {
        return Ok(CalibrationStatus::Uncalibrated { counts });
    };
    let Some(fit) = Fit::of(samples.iter())? else {
        return Ok(CalibrationStatus::InsufficientSamples { counts });
    };
    let runs = || samples.iter().map(|s| s.run);
    let models: BTreeSet<_> = runs().map(|run| &run.model).collect();
    let revisions: BTreeSet<_> = runs().map(|run| (&run.model, &run.revision)).collect();
    Ok(CalibrationStatus::Calibrated(MeasuredSummary {
        setup: setup.clone(),
        kind,
        counts,
        models: models.len(),
        revisions: revisions.len(),
        fit,
        variation: Box::new(variation),
    }))
}

/// Leave each whole print out once, returning no score without three other training prints
///
/// It uses the same runs as [`calibrate`], so failed prints are counted and not scored. A reading
/// that the other prints cannot predict, such as the only one of its size, is listed in
/// [`Validation::unpredicted`]
pub fn validate_calibration(
    log: &PrintLog,
    setup: &KnownSetup,
    kind: CheckKind,
) -> Result<Option<Validation>> {
    let Evidence { samples, counts } = Evidence::gather(log, setup, |run| Sample::new(run, kind));
    if samples.is_empty() {
        return Ok(None);
    }
    let mut unpredicted = Vec::new();
    let mut accuracy: Option<Accuracy> = None;
    for (i, test) in samples.iter().enumerate() {
        let training = samples[..i].iter().chain(&samples[i + 1..]);
        let Some(fit) = Fit::of(training)? else {
            return Ok(None);
        };
        for check in &test.checks {
            let forecast = match fit.predict(check.nominal_mm) {
                Ok(forecast) => forecast,
                Err(reason) => {
                    unpredicted.push(UnpredictedReading {
                        run: test.run.id.clone(),
                        feature: check.feature.clone(),
                        nominal_mm: check.nominal_mm,
                        reason,
                    });
                    continue;
                }
            };
            let error = (f64::from(check.actual_mm) - f64::from(forecast.printed_mm)).abs();
            let so_far = accuracy.get_or_insert(Accuracy {
                predicted: 0,
                covered: 0,
                nominal_mae_mm: 0.0,
                mae_mm: 0.0,
                max_error_mm: 0.0,
            });
            so_far.predicted += 1;
            so_far.covered += usize::from(forecast.covers(check.actual_mm));
            let n = so_far.predicted as f64;
            so_far.nominal_mae_mm += (residual(check).abs() - so_far.nominal_mae_mm) / n;
            so_far.mae_mm += (error - so_far.mae_mm) / n;
            so_far.max_error_mm = so_far.max_error_mm.max(error);
        }
    }
    Ok(Some(Validation {
        counts,
        accuracy,
        unpredicted,
    }))
}
