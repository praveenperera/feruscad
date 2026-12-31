//! Which designed gap gives which fit in the hand, at one size and never between sizes that disagree

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::{DesignedGap, Length};

use super::calibrate::Evidence;
use super::{
    DesiredFit, FitGeometry, KnownSetup, Label, MeasuredRange, ObservedFit, PrintLog, PrintRun,
    Reading, RunCounts, Size,
};

/// How far a tried size may be from the one that somebody asks about and still count as the same, in mm
///
/// It covers a size that was drawn a little off, such as 4.05 mm for a pin of 4 mm. Whether fits change
/// over larger steps is for the evidence to tell
pub const SIZE_TOLERANCE_MM: f64 = 0.05;

/// Differences that come from arithmetic alone
const ROUNDOFF_MM: f64 = 1e-9;

/// The finest step that a coupon can print a number for, in hundredths of a millimeter
const HUNDREDTHS: f64 = 100.0;

/// A trial of the log, with the print that it is from
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SeenTrial {
    /// Print that has the trial
    pub run: Label,
    /// Feature in that print
    pub feature: Label,
    /// Drawn size of the mate
    pub nominal_mm: Size,
    /// How the two went together
    pub observed_fit: ObservedFit,
    /// How deep the mate goes in, if recorded
    pub engagement_mm: Option<Size>,
    /// Caliper reading of the opening, if somebody took one
    pub actual_mm: Option<Reading>,
}

/// All trials of one designed gap, at one size or at two sizes that agree
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GapEvidence {
    /// The gap that all of them were drawn with
    #[serde(with = "crate::fit::sheet")]
    pub gap: DesignedGap,
    /// At least one, in the order of the log
    pub trials: Vec<SeenTrial>,
}

impl GapEvidence {
    /// How many prints have a trial of it. Two pins on one plate are one print
    pub fn runs(&self) -> usize {
        let runs: BTreeSet<_> = self.trials.iter().map(|own| &own.run).collect();
        runs.len()
    }

    /// Every fit that somebody felt with it, from the tightest to the loosest
    pub fn observed(&self) -> BTreeSet<ObservedFit> {
        self.trials.iter().map(|own| own.observed_fit).collect()
    }

    /// The fit that all trials agree on. None if they do not
    pub fn agreed(&self) -> Option<ObservedFit> {
        let all = self.observed();
        all.first().copied().filter(|_| all.len() == 1)
    }

    fn all_are(&self, holds: impl Fn(ObservedFit) -> bool) -> bool {
        self.trials.iter().all(|own| holds(own.observed_fit))
    }
}

/// All trials near one nominal size
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SizeEvidence {
    /// The tried size that is nearest to the one that was asked about
    pub nominal_mm: Size,
    /// From the tightest to the loosest
    pub gaps: Vec<GapEvidence>,
}

/// Which trials an answer rests on
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeBasis {
    /// Trials within [`SIZE_TOLERANCE_MM`] of the size
    Tried {
        /// The size that was tried
        nominal_mm: Size,
    },
    /// Trials of the next smaller and the next larger size, which gave the same fits at every gap that
    /// both have
    Between {
        /// The next smaller size
        lower_mm: Size,
        /// The next larger size
        upper_mm: Size,
    },
}

/// A designed gap that gave the desired fit
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SupportedGap {
    /// The one to design with. Of all that worked, it has the most prints, then the most room to the
    /// nearest gap that gave another fit, and then the least gap or overlap
    #[serde(with = "crate::fit::sheet")]
    pub recommended: DesignedGap,
    /// Trials behind it
    pub sizes: SizeBasis,
    /// Every gap that gave the desired fit, from the tightest to the loosest
    pub evidence: Vec<GapEvidence>,
    /// The next tighter gap, which gave a tighter fit. None if nobody tried one
    pub tighter: Option<GapEvidence>,
    /// The next looser gap, which gave a looser fit. None if nobody tried one
    pub looser: Option<GapEvidence>,
}

impl SupportedGap {
    /// Prints with a trial of the recommended gap
    pub fn runs(&self) -> usize {
        let own = |e: &&GapEvidence| key_of(e.gap) == key_of(self.recommended);
        self.evidence.iter().find(own).map_or(0, GapEvidence::runs)
    }

    /// How wide to draw the opening for a mate of this size, such as the diameter of the hole
    pub fn opening(&self, mate: Size) -> Length {
        self.recommended.opening(mate.length())
    }

    /// The tightest and the loosest gap that gave the desired fit
    pub fn range(&self) -> Option<[DesignedGap; 2]> {
        Some([self.evidence.first()?.gap, self.evidence.last()?.gap])
    }
}

/// The fit that a designed gap gave
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SupportedFit {
    /// What every trial of it gave
    pub observed_fit: ObservedFit,
    /// Trials behind it
    pub sizes: SizeBasis,
    /// Those trials
    pub evidence: GapEvidence,
    /// The next tighter gap that somebody tried
    pub tighter: Option<GapEvidence>,
    /// The next looser gap that somebody tried
    pub looser: Option<GapEvidence>,
}

/// What the recorded trials say about one size, for one setup and one geometry
///
/// Only [`Self::Supported`] is an answer to design with. The others say what is missing, and
/// [`Self::next_trials`] which coupon would tell
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum FitAnswer<S> {
    /// The trials agree
    Supported {
        /// What they agree on
        answer: S,
        /// Prints used and left out
        counts: RunCounts,
    },
    /// Nobody tried this size, and the sizes on both sides of it do not support the same answer
    UncertainAcrossSizes {
        /// The next smaller size
        lower: SizeEvidence,
        /// The next larger size
        upper: SizeEvidence,
        /// Prints used and left out
        counts: RunCounts,
    },
    /// Nobody tried a size this small or this large, and fits change with the size
    OutsideMeasuredRange {
        /// Sizes that somebody tried
        measured: MeasuredRange,
        /// The one that is nearest
        nearest: SizeEvidence,
        /// Prints used and left out
        counts: RunCounts,
    },
    /// Trials contradict each other: the same gap gave two fits, or a tighter gap gave a looser one
    ConflictingEvidence {
        /// Everything that was tried at the size, or at the sizes on both sides of it
        sizes: Vec<SizeEvidence>,
        /// Prints used and left out
        counts: RunCounts,
    },
    /// The size was tried, but nothing gave the desired fit, or nobody tried that gap
    InsufficientEvidence {
        /// Everything that was tried at the size, or at the sizes on both sides of it
        sizes: Vec<SizeEvidence>,
        /// Prints used and left out
        counts: RunCounts,
    },
    /// No print that can be used has a trial of this geometry in this setup
    NoMatchingEvidence {
        /// Prints left out
        counts: RunCounts,
    },
}

impl<S> FitAnswer<S> {
    /// The answer, if the trials support one
    pub fn supported(&self) -> Option<&S> {
        match self {
            Self::Supported { answer, .. } => Some(answer),
            _ => None,
        }
    }

    /// Prints used and left out
    pub fn counts(&self) -> RunCounts {
        match self {
            Self::Supported { counts, .. }
            | Self::UncertainAcrossSizes { counts, .. }
            | Self::OutsideMeasuredRange { counts, .. }
            | Self::ConflictingEvidence { counts, .. }
            | Self::InsufficientEvidence { counts, .. }
            | Self::NoMatchingEvidence { counts } => *counts,
        }
    }

    /// The trials that an answer without support has to show
    pub fn observations(&self) -> Vec<&SizeEvidence> {
        match self {
            Self::Supported { .. } | Self::NoMatchingEvidence { .. } => Vec::new(),
            Self::UncertainAcrossSizes { lower, upper, .. } => vec![lower, upper],
            Self::OutsideMeasuredRange { nearest, .. } => vec![nearest],
            Self::ConflictingEvidence { sizes, .. } | Self::InsufficientEvidence { sizes, .. } => {
                sizes.iter().collect()
            }
        }
    }

    /// Gaps on each side to print next at the size that was asked about, which is where the coupon
    /// goes. They only choose what to try, and claim nothing about how it will fit
    pub fn next_trials(&self, desired: DesiredFit) -> Vec<DesignedGap> {
        let wanted = desired.shown_by();
        let seen = || self.observations().into_iter().flat_map(|own| &own.gaps);
        let hundredths = |own: &GapEvidence| own.gap.per_side_mm() * HUNDREDTHS;
        let too_tight = seen()
            .filter(|own| own.all_are(|fit| fit < wanted))
            .map(hundredths)
            .reduce(f64::max);
        let too_loose = seen()
            .filter(|own| own.all_are(|fit| fit > wanted))
            .map(hundredths)
            .reduce(f64::min);
        let steps: Vec<f64> = match (too_tight, too_loose) {
            _ if seen().any(|own| own.observed().contains(&wanted)) => {
                let worked: Vec<_> = seen()
                    .filter(|own| own.observed().contains(&wanted))
                    .map(hundredths)
                    .collect();
                let middle = worked.iter().sum::<f64>() / worked.len() as f64;
                around(middle.round(), 3.0)
            }
            (Some(low), Some(high)) if low + 1.0 < high => {
                let step = ((high - low) / 6.0).max(1.0);
                (1..6).map(|i| low + step * f64::from(i)).collect()
            }
            (Some(at), Some(_)) => around(at, 2.0),
            (None, Some(loose)) => (1..6).map(|i| loose - 3.0 * f64::from(i)).collect(),
            (Some(tight), None) => (1..6).map(|i| tight + 3.0 * f64::from(i)).collect(),
            (None, None) => vec![-5.0, 0.0, 5.0, 10.0, 15.0],
        };
        let mut steps: Vec<i32> = steps.into_iter().map(|own| own.round() as i32).collect();
        steps.sort_unstable();
        steps.dedup();
        steps
            .into_iter()
            .map(|own| DesignedGap::per_side(f64::from(own) / HUNDREDTHS))
            .collect()
    }
}

fn around(middle: f64, step: f64) -> Vec<f64> {
    (-2..=2).map(|i| middle + step * f64::from(i)).collect()
}

/// Which gap to design with for a fit in the hand
///
/// It uses the trials of runs whose whole setup is recorded and equal, with the same geometry and
/// orientation. Failed runs and runs without a recorded flow or temperature are counted and left out
///
/// - Trials within [`SIZE_TOLERANCE_MM`] of the size answer on their own
/// - Without any, the next smaller and the next larger size have to agree: both gave the desired fit at
///   the same gap, and the same fit at every gap that both have. Their numbers are never averaged
/// - Outside of the tried sizes there is no answer
///
/// ```
/// use feruscad::feedback::{DesiredFit, FitAnswer, FitGeometry, KnownSetup, Orientation, PrintLog, Size, query_fit};
/// use feruscad::mm;
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let run = r#"{"id": "plate-1", "date": "2026-01-02", "model": "coupon", "revision": "1",
///     "setup": {"printer": "printer-a", "profile_digest": "p1", "filament": "PLA Pro",
///         "slicer": "slicer 2", "nozzle_mm": 0.4, "layer_mm": 0.2, "walls": 3,
///         "flow_percent": 100, "temperature_c": 215},
///     "outcome": "Worked", "checks": [],
///     "trials": [{"feature": "pin-1", "kind": {"PinInHole": "Upright"}, "nominal_mm": 6.0,
///         "designed_gap": {"value_mm": 0.0, "basis": "per_side"}, "observed_fit": "Snug"}]}"#;
/// let log = PrintLog::from_jsonl(&run.replace('\n', " "))?;
/// let setup = KnownSetup::try_from(log.runs()[0].setup.clone())?;
/// let pin = FitGeometry::PinInHole(Orientation::Upright);
///
/// let mate = Size::try_from(6.0)?;
/// let answer = query_fit(&log, &setup, pin, mate, DesiredFit::Snug);
/// let own = answer.supported().unwrap();
/// assert_eq!((own.recommended.per_side_mm(), own.recommended.total_mm()), (0.0, 0.0));
/// assert_eq!(own.opening(mate), mm(6.0));
///
/// let answer = query_fit(&log, &setup, pin, Size::try_from(12.0)?, DesiredFit::Snug);
/// assert!(matches!(answer, FitAnswer::OutsideMeasuredRange { .. }));
/// # Ok(())
/// # }
/// ```
pub fn query_fit(
    log: &PrintLog,
    setup: &KnownSetup,
    geometry: FitGeometry,
    nominal: Size,
    desired: DesiredFit,
) -> FitAnswer<SupportedGap> {
    answer(log, setup, geometry, nominal, |own| {
        Band::of(&own.gaps, desired.shown_by())
    })
    .map(|(sizes, gaps, band)| band.supported(sizes, &gaps))
}

/// Which fit in the hand a designed gap gave
///
/// The complement of [`query_fit`], with the same rules. It answers only for a gap that somebody tried
pub fn observed_fit(
    log: &PrintLog,
    setup: &KnownSetup,
    geometry: FitGeometry,
    nominal: Size,
    gap: DesignedGap,
) -> FitAnswer<SupportedFit> {
    answer(log, setup, geometry, nominal, |own| {
        let at = own.gaps.iter().position(|e| key_of(e.gap) == key_of(gap));
        let Some(at) = at else { return Band::Missing };
        match own.gaps[at].agreed() {
            None => Band::Conflicting,
            Some(fit) => match Band::of(&own.gaps, fit) {
                Band::Holds { .. } => Band::Holds {
                    first: at,
                    last: at,
                },
                other => other,
            },
        }
    })
    .map(|(sizes, gaps, band)| band.observed(sizes, &gaps))
}

/// Where the gaps of a size support an answer, from the first to the last of them
#[derive(Clone, Copy, PartialEq)]
enum Band {
    Holds { first: usize, last: usize },
    Missing,
    Conflicting,
}

impl Band {
    /// The gaps with the desired fit, which every tighter gap has to be too tight for and every looser one
    /// too loose
    fn of(gaps: &[GapEvidence], wanted: ObservedFit) -> Self {
        let has = |own: &GapEvidence| own.observed().contains(&wanted);
        let (Some(first), Some(last)) = (gaps.iter().position(has), gaps.iter().rposition(has))
        else {
            return Self::Missing;
        };
        let agrees = gaps.iter().enumerate().all(|(i, own)| {
            own.all_are(|fit| {
                if i < first {
                    fit < wanted
                } else if i > last {
                    fit > wanted
                } else {
                    fit == wanted
                }
            })
        });
        if agrees {
            Self::Holds { first, last }
        } else {
            Self::Conflicting
        }
    }
}

/// A band that holds, with its ends
struct Held {
    first: usize,
    last: usize,
}

impl Held {
    fn neighbors(&self, gaps: &[GapEvidence]) -> [Option<GapEvidence>; 2] {
        let tighter = self.first.checked_sub(1).and_then(|i| gaps.get(i));
        [tighter.cloned(), gaps.get(self.last + 1).cloned()]
    }

    fn supported(&self, sizes: SizeBasis, gaps: &[GapEvidence]) -> SupportedGap {
        let [tighter, looser] = self.neighbors(gaps);
        let evidence = gaps[self.first..=self.last].to_vec();
        let nm = |own: &GapEvidence| key_of(own.gap);
        // beyond the last gap that somebody tried nothing is known, so that end counts as a neighbor
        let low = tighter.as_ref().map_or_else(|| nm(&evidence[0]), nm);
        let high = looser
            .as_ref()
            .map_or_else(|| nm(&evidence[evidence.len() - 1]), nm);
        let room = |own: &GapEvidence| (nm(own) - low).min(high - nm(own));
        let best = evidence
            .iter()
            .max_by_key(|own| (own.runs(), room(own), -key_of(own.gap).abs()));
        SupportedGap {
            recommended: best.map_or(evidence[0].gap, |own| own.gap),
            sizes,
            evidence,
            tighter,
            looser,
        }
    }

    fn observed(&self, sizes: SizeBasis, gaps: &[GapEvidence]) -> SupportedFit {
        let [tighter, looser] = self.neighbors(gaps);
        let evidence = gaps[self.first].clone();
        SupportedFit {
            observed_fit: evidence.trials[0].observed_fit,
            sizes,
            evidence,
            tighter,
            looser,
        }
    }
}

type Found = (SizeBasis, Vec<GapEvidence>, Held);

impl FitAnswer<Found> {
    fn map<S>(self, with: impl FnOnce((SizeBasis, Vec<GapEvidence>, Held)) -> S) -> FitAnswer<S> {
        match self {
            Self::Supported { answer, counts } => FitAnswer::Supported {
                answer: with(answer),
                counts,
            },
            Self::UncertainAcrossSizes {
                lower,
                upper,
                counts,
            } => FitAnswer::UncertainAcrossSizes {
                lower,
                upper,
                counts,
            },
            Self::OutsideMeasuredRange {
                measured,
                nearest,
                counts,
            } => FitAnswer::OutsideMeasuredRange {
                measured,
                nearest,
                counts,
            },
            Self::ConflictingEvidence { sizes, counts } => {
                FitAnswer::ConflictingEvidence { sizes, counts }
            }
            Self::InsufficientEvidence { sizes, counts } => {
                FitAnswer::InsufficientEvidence { sizes, counts }
            }
            Self::NoMatchingEvidence { counts } => FitAnswer::NoMatchingEvidence { counts },
        }
    }
}

fn answer(
    log: &PrintLog,
    setup: &KnownSetup,
    geometry: FitGeometry,
    nominal: Size,
    band_of: impl Fn(&SizeEvidence) -> Band,
) -> FitAnswer<Found> {
    let trials_of = |run: &PrintRun| {
        let all = run.trials.iter().filter(|own| own.kind == geometry);
        let seen: Vec<_> = all
            .map(|own| {
                let trial = SeenTrial {
                    run: run.id.clone(),
                    feature: own.feature.clone(),
                    nominal_mm: own.nominal_mm,
                    observed_fit: own.observed_fit,
                    engagement_mm: own.engagement_mm,
                    actual_mm: own.actual_mm,
                };
                (own.designed_gap, trial)
            })
            .collect();
        (!seen.is_empty()).then_some(seen)
    };
    let band_of = |size: &SizeEvidence| {
        if size.gaps.iter().any(|g| g.agreed().is_none()) {
            Band::Conflicting
        } else {
            band_of(size)
        }
    };
    let Evidence { samples, counts } = Evidence::gather(log, setup, trials_of);
    let trials = samples.concat();
    let sizes = || trials.iter().map(|(_, own)| own.nominal_mm);
    let Some(measured) = MeasuredRange::over(sizes()) else {
        return FitAnswer::NoMatchingEvidence { counts };
    };

    let asked = f64::from(nominal);
    let off = |own: Size| f64::from(own) - asked;
    let by_distance = |a: &Size, b: &Size| off(*a).abs().total_cmp(&off(*b).abs());
    let near = |size: Size| SizeEvidence::near(size, &trials);
    let same = sizes()
        .filter(|own| is_near(*own, nominal))
        .min_by(by_distance);
    if let Some(size) = same {
        // the size that was asked about is the middle, so that all sizes that are the same count
        let own = SizeEvidence {
            nominal_mm: size,
            ..near(nominal)
        };
        return match band_of(&own) {
            Band::Holds { first, last } => FitAnswer::Supported {
                answer: (
                    SizeBasis::Tried { nominal_mm: size },
                    own.gaps,
                    Held { first, last },
                ),
                counts,
            },
            Band::Missing => FitAnswer::InsufficientEvidence {
                sizes: vec![own],
                counts,
            },
            Band::Conflicting => FitAnswer::ConflictingEvidence {
                sizes: vec![own],
                counts,
            },
        };
    }

    let next = |is_side: fn(f64) -> bool| {
        let side = sizes().filter(|own| is_side(off(*own)));
        side.min_by(by_distance).map(near)
    };
    let (lower, upper) = match (next(|off| off < 0.0), next(|off| off > 0.0)) {
        (Some(lower), Some(upper)) => (lower, upper),
        (Some(nearest), None) | (None, Some(nearest)) => {
            return FitAnswer::OutsideMeasuredRange {
                measured,
                nearest,
                counts,
            };
        }
        (None, None) => return FitAnswer::NoMatchingEvidence { counts },
    };
    match [band_of(&lower), band_of(&upper)] {
        [Band::Conflicting, _] | [_, Band::Conflicting] => FitAnswer::ConflictingEvidence {
            sizes: vec![lower, upper],
            counts,
        },
        [Band::Missing, Band::Missing] if !lower.disagrees_with(&upper) => {
            FitAnswer::InsufficientEvidence {
                sizes: vec![lower, upper],
                counts,
            }
        }
        [Band::Holds { .. }, Band::Holds { .. }] => match agreed(&lower, &upper, band_of) {
            Some((gaps, held)) => FitAnswer::Supported {
                answer: (
                    SizeBasis::Between {
                        lower_mm: lower.nominal_mm,
                        upper_mm: upper.nominal_mm,
                    },
                    gaps,
                    held,
                ),
                counts,
            },
            None => FitAnswer::UncertainAcrossSizes {
                lower,
                upper,
                counts,
            },
        },
        _ => FitAnswer::UncertainAcrossSizes {
            lower,
            upper,
            counts,
        },
    }
}

/// The gaps of both sizes, where only one that both tried can give the answer. None if the sizes differ
/// anywhere, also where a gap that only one of them has goes against the other
fn agreed(
    lower: &SizeEvidence,
    upper: &SizeEvidence,
    band_of: impl Fn(&SizeEvidence) -> Band,
) -> Option<(Vec<GapEvidence>, Held)> {
    let mut all: BTreeMap<i64, GapEvidence> = BTreeMap::new();
    let mut shared = Vec::new();
    for own in lower.gaps.iter().chain(&upper.gaps) {
        let key = key_of(own.gap);
        match all.get_mut(&key) {
            Some(first) => {
                first.agreed().filter(|fit| own.agreed() == Some(*fit))?;
                first.trials.extend(own.trials.iter().cloned());
                shared.push(key);
            }
            None => {
                all.insert(key, own.clone());
            }
        }
    }
    let both = SizeEvidence {
        nominal_mm: lower.nominal_mm,
        gaps: all.into_values().collect(),
    };
    let Band::Holds { first, last } = band_of(&both) else {
        return None;
    };
    let kept = SizeEvidence {
        gaps: both
            .gaps
            .into_iter()
            .enumerate()
            .filter(|(i, own)| !(first..=last).contains(i) || shared.contains(&key_of(own.gap)))
            .map(|(_, own)| own)
            .collect(),
        ..both
    };
    match band_of(&kept) {
        Band::Holds { first, last } => Some((kept.gaps, Held { first, last })),
        Band::Missing | Band::Conflicting => None,
    }
}

impl SizeEvidence {
    fn disagrees_with(&self, other: &Self) -> bool {
        self.gaps.iter().any(|a| {
            let key = key_of(a.gap);
            other
                .gaps
                .binary_search_by_key(&key, |b| key_of(b.gap))
                .is_ok_and(|i| a.agreed() != other.gaps[i].agreed())
        })
    }

    fn near(size: Size, trials: &[(DesignedGap, SeenTrial)]) -> Self {
        let mut gaps: BTreeMap<i64, GapEvidence> = BTreeMap::new();
        for (gap, trial) in trials
            .iter()
            .filter(|(_, own)| is_near(own.nominal_mm, size))
        {
            let own = gaps.entry(key_of(*gap)).or_insert_with(|| GapEvidence {
                gap: *gap,
                trials: Vec::new(),
            });
            own.trials.push(trial.clone());
        }
        Self {
            nominal_mm: size,
            gaps: gaps.into_values().collect(),
        }
    }
}

fn is_near(a: Size, b: Size) -> bool {
    (f64::from(a) - f64::from(b)).abs() <= SIZE_TOLERANCE_MM + ROUNDOFF_MM
}

/// Equal for gaps that are the same on each side, whatever their numbers count
fn key_of(gap: DesignedGap) -> i64 {
    gap.total_nm()
}
