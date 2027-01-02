//! What a design asks of its parts

mod side;

use std::fmt;

use feruscad_kernel::REACH;
use feruscad_units::{Clearance, Density, Length, Mass, Positive, Typed, Volume};

use crate::digest::{Digested, Digester};
use crate::displacement::StillRule;
use crate::fault::{Fault, FaultCode, InStep, Result};
use crate::fit::{AskedFit, DesignedFit, DesignedGap};
use crate::group::RigidGroup;
use crate::hardware::{FastenerInstall, SpringInstall};
use crate::item::PartItem;
use crate::joints::latch::LatchRule;
use crate::measure::MaterialDensity;
use crate::motion::flex::CantileverFlex;
use crate::motion::independent::IndependentParts;
use crate::motion::order::AssemblyOrder;
use crate::motion::play::PartPlay;
use crate::motion::rule::MotionRule;
use crate::name::Name;
use crate::parametric::{Dim, DimPoint3, ScopeTag};
use crate::part::{Body, Part};
use crate::piece::Piece;
use crate::place::Direction;
use crate::point::Point3;
use crate::printer::{Fit, Gap, Printer};
use crate::report::{Answer, AnswerKey, Detail, Subject};
use crate::text::{point_text, tidy, way_id};
use crate::tolerance::ToleranceStack;

pub use side::FitSide;

pub(crate) use feruscad_files::parametric::GAP_WITHIN;

/// A slide is measured to this, in mm
pub(crate) const SLIDE_ERROR: f64 = 0.001;

/// What an answer measures, without the limits for it. A design asks each of them once
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Question {
    subject: Subject,
    parts: Vec<(Name, Option<usize>)>,
    /// What tells two questions of one subject about the same parts apart, as an ID has it
    detail: String,
}

impl From<AnswerKey> for Question {
    fn from(key: AnswerKey) -> Self {
        Self {
            subject: key.subject,
            parts: key.parts.into_iter().map(|name| (name, None)).collect(),
            detail: key.detail.map(|d| d.to_string()).unwrap_or_default(),
        }
    }
}

impl fmt::Display for Question {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parts: Vec<String> = self
            .parts
            .iter()
            .map(|(name, body)| match body {
                Some(row) => format!("{name} body {}", row + 1),
                None => name.to_string(),
            })
            .collect();
        write!(f, "{} of {}", self.subject.as_str(), parts.join(", "))
    }
}

/// Where the gap of a clearance is measured
///
/// The closest place alone cannot tell whether a lid sits in the middle of its box. On a side, the
/// second part slides that way until it meets the first one, so along a slanted wall the way is
/// longer than the gap
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Sides {
    /// Only where the two parts are closest
    #[default]
    Closest,
    /// There, and both ways along a direction
    Along(Direction),
    /// There, and the four ways at right angles to a direction. For a world axis they run along the
    /// other two
    Around(Direction),
}

impl Digested for Sides {
    fn digest_into(&self, d: &mut Digester) {
        match self {
            Self::Closest => d.text("closest"),
            Self::Along(way) => {
                d.text("along");
                way.digest_into(d);
            }
            Self::Around(axis) => {
                d.text("around");
                axis.digest_into(d);
            }
        }
    }
}

/// How a part rests on another one
///
/// ```
/// use feruscad::{Direction, RestOptions};
///
/// // a shelf that hangs on its bracket by a hook leans on it to the side too
/// let aside = RestOptions { down: Direction::X, ..RestOptions::default() };
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RestOptions {
    /// The way its weight pulls it in the finished object. Straight down unless you say otherwise
    pub down: Direction,
    /// How far it may still go that way before it meets the other one, 0 or more. It is measured to
    /// 0.001 mm, and is 0.05 mm unless you say otherwise
    pub within: Length,
}

impl Default for RestOptions {
    fn default() -> Self {
        Self {
            down: -Direction::Z,
            within: Length::mm(0.05),
        }
    }
}

/// How two parts of the finished object meet
///
/// Contact, clearance, [line to line](Self::line_to_line) and press fit are separate, so a gap of zero
/// is never a kind of clearance. A part that nobody prints can have a [seat](Self::seats) of its own size
///
/// A fit is about the walls as they are drawn. How the printed parts feel is another question, which
/// [`feedback`](crate::feedback) keeps the trials for
#[derive(Clone, Debug, PartialEq)]
pub struct PartFit {
    pub(crate) first: FitSide,
    pub(crate) second: FitSide,
    pub(crate) rule: FitRule,
    // Verification uses the resolved rule. Capture also needs the authored formulas.
    pub(crate) dimensions: Option<Box<FitDimensions>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct FitDimensions {
    pub gap: Option<Dim<Length>>,
    pub within: Option<Dim<Length>>,
    pub pull: Option<DimPoint3>,
}

/// What a fit asks for
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum FitRule {
    Clearance {
        gap: Gap,
        within: Clearance,
        pull: Point3,
        in_round_hole: bool,
        sides: Sides,
    },
    /// What a class needs on the printer, which decides whether the parts have a gap, meet line to line or
    /// press
    OfClass {
        class: Fit,
        within: Clearance,
        pull: Point3,
        in_round_hole: bool,
        sides: Sides,
    },
    /// Walls in the same place, with nothing between them
    LineToLine {
        within: Clearance,
        in_round_hole: bool,
        sides: Sides,
    },
    /// The overlap that the printer needs
    Press {
        in_round_hole: bool,
        pull: Point3,
    },
    /// An overlap that the design chose
    PressBy {
        overlap: Positive<Length>,
        within: Clearance,
        in_round_hole: bool,
    },
    RestsOn(RestOptions),
    /// The two touch, also on several sides, as a bearing does in a seat of its own size
    Seats,
}

impl Digested for PartFit {
    fn digest_into(&self, d: &mut Digester) {
        let Self {
            first,
            second,
            rule,
            dimensions,
        } = self;
        d.all(&[first, second, rule]);
        if let Some(sizes) = dimensions {
            d.added("gap", sizes.gap.as_ref());
            d.added("within", sizes.within.as_ref());
            if let Some(by) = &sizes.pull {
                d.text("pulled by");
                d.all(&[&by.x, &by.y, &by.z]);
            }
        }
    }
}

impl Digested for FitRule {
    fn digest_into(&self, d: &mut Digester) {
        match self {
            Self::Clearance {
                gap,
                within,
                pull,
                in_round_hole,
                sides,
            } => {
                // a clearance without sides has the digest that it had before there were any
                let has_sides = *sides != Sides::Closest;
                d.text(if has_sides {
                    "clearance on sides"
                } else {
                    "clearance"
                });
                d.all(&[gap, &within.gap(), pull, in_round_hole]);
                if has_sides {
                    sides.digest_into(d);
                }
            }
            // the digest that it had while it was a kind of clearance. The printer is in the digest of a
            // design too, and it decides between the two
            Self::OfClass {
                class,
                within,
                pull,
                in_round_hole,
                sides,
            } => Self::Clearance {
                gap: Gap::Fit(*class),
                within: *within,
                pull: *pull,
                in_round_hole: *in_round_hole,
                sides: *sides,
            }
            .digest_into(d),
            Self::LineToLine {
                within,
                in_round_hole,
                sides,
            } => {
                d.text("line to line");
                d.all(&[&within.gap(), in_round_hole, sides]);
            }
            // the digest that it had before it could be in a round hole or pulled
            Self::Press {
                in_round_hole,
                pull,
            } => {
                if *in_round_hole {
                    d.text("press in a round hole");
                } else {
                    d.text("press");
                }
                if *pull != Point3::ORIGIN {
                    d.text("pulled");
                    pull.digest_into(d);
                }
            }
            Self::PressBy {
                overlap,
                within,
                in_round_hole,
            } => {
                d.text("press by");
                d.all(&[&overlap.get(), &within.gap(), in_round_hole]);
            }
            // straight down has the digest that it had before there were other ways
            Self::RestsOn(options) if *options == RestOptions::default() => d.text("rests on"),
            Self::RestsOn(RestOptions { down, within }) => {
                d.text("rests on, towards");
                d.all(&[down, within]);
            }
            Self::Seats => d.text("seats"),
        }
    }
}

/// What a fit comes down to on one printer
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Resolved {
    pub(crate) limits: GapLimits,
    /// Moves the second part before the gap is measured. Walls that meet are measured in their place
    pub(crate) pull: Point3,
    pub(crate) meets: Meets,
}

/// What two parts may do in the place where they are measured
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Meets {
    /// They keep a gap
    Apart,
    /// Their walls are in the same place, and may be in each other by what the measure may be off
    LineToLine,
    /// They overlap
    Pressed,
    /// One has the size of its seat in the other one
    Seated,
}

impl Resolved {
    /// How the walls have to be drawn
    pub(crate) fn asked(&self) -> AskedFit {
        AskedFit {
            designed: self.limits.designed(),
            gap: DesignedGap::per_side(self.limits.gap),
        }
    }
}

/// The gap of a fit on one printer, in mm. Parts that touch are never within the limits of a
/// clearance. For a press fit it is zero or below, unless a round hole prints so much smaller that
/// the model has a gap
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GapLimits {
    /// With the allowance
    pub(crate) gap: f64,
    /// What of it is for a round hole that prints too small
    pub(crate) allowance: f64,
    pub(crate) within: f64,
}

impl GapLimits {
    /// Fails for a gap that is not larger than what it may be off, as no gap at all would pass then
    pub(crate) fn new(gap: f64, allowance: f64, within: f64) -> Result<Self> {
        Self::with_bias(gap, allowance, within, 0.0)
    }

    /// The limits for a requested gap on this printer, with any hole allowance and material bias
    pub(crate) fn for_gap(
        printer: &Printer,
        wanted: Gap,
        bias: Length,
        allowance: f64,
        within: f64,
    ) -> Result<Self> {
        let gap = printer.gap_with(wanted, bias).in_mm() + allowance;
        let bias = match wanted {
            Gap::Fit(_) => bias.in_mm(),
            Gap::Exact(_) => 0.0,
        };
        Self::with_bias(gap, allowance, within, bias)
    }

    fn with_bias(gap: f64, allowance: f64, within: f64, bias: f64) -> Result<Self> {
        let limits = Self {
            gap,
            allowance,
            within,
        };
        if limits.least() > 0.0 {
            return Ok(limits);
        }
        Err(limits.too_close(bias))
    }

    /// Why a gap cannot be told from none, with the part of it that is for the filament
    fn too_close(&self, bias: f64) -> Fault {
        let Self {
            gap,
            allowance,
            within,
        } = *self;
        let mm = |x: f64| Length::mm(tidy(x));
        let reason = if gap <= 0.0 && allowance < 0.0 && gap > allowance {
            "the hole allowance of the printer leaves nothing of the gap".into()
        } else if gap <= 0.0 && bias < 0.0 {
            "the clearance bias of the printer for the filament leaves nothing of the gap".into()
        } else {
            format!(
                "the gap of {} may be off by {}, so parts that touch would pass",
                mm(gap),
                mm(within)
            )
        };
        let fault = Fault::new(FaultCode::NoGap, "clearance", reason);
        let minimum = (within - bias - allowance).max(0.0);
        fault.hint(format!("ask for more than {}", mm(minimum)))
    }

    /// How walls with this gap meet, where one that may be zero counts as zero
    pub(crate) fn designed(&self) -> DesignedFit {
        if self.least() > 0.0 {
            DesignedFit::Clearance
        } else if self.most() < 0.0 {
            DesignedFit::Interference
        } else {
            DesignedFit::LineToLine
        }
    }

    /// The least that may be measured, as a report rounds it
    pub(crate) fn least(&self) -> f64 {
        tidy(self.gap - self.within)
    }

    /// The most that may be measured, as a report rounds it
    pub(crate) fn most(&self) -> f64 {
        tidy(self.gap + self.within)
    }
}

impl PartFit {
    fn between(first: FitSide, second: FitSide, rule: FitRule) -> Result<Self> {
        first.differs_from(&second)?;
        Ok(Self {
            first,
            second,
            rule,
            dimensions: None,
        })
    }

    pub(crate) fn tag(&self) -> ScopeTag {
        let Some(d) = &self.dimensions else {
            return ScopeTag::Literal;
        };
        ScopeTag::all([
            d.gap.as_ref().map_or(ScopeTag::Literal, Dim::tag),
            d.within.as_ref().map_or(ScopeTag::Literal, Dim::tag),
            d.pull.as_ref().map_or(ScopeTag::Literal, DimPoint3::tag),
        ])
    }

    /// Measure a named printer gap from [`ParamScope::printer_gap`](crate::ParamScope::printer_gap)
    /// or [`ParamScope::fit_gap_of`](crate::ParamScope::fit_gap_of), including press fits.
    pub fn fit_dim(
        first: impl Into<PartItem>,
        second: impl Into<PartItem>,
        gap: &crate::Param<Length>,
    ) -> Result<Self> {
        let class = gap.fit.ok_or_else(|| {
            Fault::new(
                FaultCode::BadOptions,
                "fit",
                "expected a calibrated printer gap",
            )
        })?;
        let mut fit = Self::of_class(first, second, class, Point3::ORIGIN)?;
        fit.dimensions.get_or_insert_default().gap = Some(gap.dim());
        Ok(fit)
    }

    /// A clearance whose exact gap can be a formula.
    pub fn clearance_dim(
        first: impl Into<FitSide>,
        second: impl Into<FitSide>,
        gap: impl Into<Dim<Length>>,
    ) -> Result<Self> {
        let gap = gap.into();
        gap.tag().unmixed().step("clearance")?;
        let mut fit = Self::clearance(first, second, Clearance::new(gap.value())?)?;
        if !gap.is_literal() {
            fit.dimensions.get_or_insert_default().gap = Some(gap);
        }
        Ok(fit)
    }

    /// A contact check with a direction and a maximum travel that can be a formula.
    pub fn rests_on_dim(
        upper: impl Into<FitSide>,
        lower: impl Into<FitSide>,
        down: Direction,
        within: impl Into<Dim<Length>>,
    ) -> Result<Self> {
        let within = within.into();
        within.tag().unmixed().step("rests on")?;
        let mut fit = Self::rests_on_with(
            upper,
            lower,
            RestOptions {
                down,
                within: within.value(),
            },
        )?;
        if !within.is_literal() {
            fit.dimensions.get_or_insert_default().within = Some(within);
        }
        Ok(fit)
    }

    /// Fails unless both sides are something else in the parts of a design, which may not be those
    /// that the fit was made with. Gives both sides resolved against those parts
    pub(crate) fn is_about(&self, parts: &[Part]) -> Result<[FitSide; 2]> {
        if !self.sides().into_iter().any(FitSide::is_inside_part) {
            return Ok([self.first.clone(), self.second.clone()]);
        }
        let own = |side: &FitSide| {
            let part = parts.iter().find(|p| p.name() == side.part());
            part.map_or(Ok(side.clone()), |part| side.of(part))
        };
        let (first, second) = (own(&self.first)?, own(&self.second)?);
        first.differs_from(&second)?;
        Ok([first, second])
    }

    /// Asks for a gap between two parts, measured as the shortest distance: a class such as
    /// [`Fit::Sliding`], or a [`Clearance`]
    ///
    /// The measured gap may be off by 0.02 mm, which facets of curves take up. A length has to be
    /// larger than that, or parts that touch would pass. [`Design::new`](crate::Design::new) knows
    /// the printer, and refuses a class whose gap is too small. [`Part::body_at`] gives one body of
    /// a part that prints in place, and [`Part::piece`] and [`Part::pin`] give what a split part
    /// comes apart into
    pub fn clearance(
        first: impl Into<FitSide>,
        second: impl Into<FitSide>,
        gap: impl Into<Gap>,
    ) -> Result<Self> {
        Self::clearance_within(first, second, gap, Clearance::new(Length::mm(GAP_WITHIN))?)
    }

    /// Checks an explicit gap and tolerance together, including gaps below the default tolerance.
    pub fn clearance_within(
        first: impl Into<FitSide>,
        second: impl Into<FitSide>,
        gap: impl Into<Gap>,
        within: Clearance,
    ) -> Result<Self> {
        let (first, second, gap) = (first.into(), second.into(), gap.into());
        if gap == Gap::Fit(Fit::Press) {
            let subject = format!("{}, {}", first.item(), second.item());
            let fault = Fault::new(
                FaultCode::NoGap,
                subject,
                "a press fit has no gap that a clearance could measure",
            );
            return Err(fault.hint(
                "use `press` for a tight fit, `of_class` where the class is an input, or `rests_on` for a part that lies on another one",
            ));
        }
        let fit = Self::between(
            first,
            second,
            FitRule::Clearance {
                gap,
                within,
                pull: Point3::ORIGIN,
                in_round_hole: false,
                sides: Sides::Closest,
            },
        )?;
        fit.leaves_room()
    }

    /// The same, unless its gap is a length that is too small for any printer, or has to be closer
    /// on its sides than they can be measured
    fn leaves_room(self) -> Result<Self> {
        if let FitRule::Clearance { within, sides, .. }
        | FitRule::OfClass { within, sides, .. }
        | FitRule::LineToLine { within, sides, .. } = self.rule
            && sides != Sides::Closest
            && within.gap().in_mm() < SLIDE_ERROR
        {
            let finest = Length::mm(SLIDE_ERROR);
            let reason = format!(
                "the gap on a side is measured to {finest}, so it may not have to be closer than that"
            );
            let fault = Fault::new(FaultCode::OutOfRange, "clearance", reason);
            return Err(self.names(fault.measured(within.gap(), finest)));
        }
        if let FitRule::Clearance {
            gap: Gap::Exact(gap),
            within,
            ..
        } = self.rule
        {
            GapLimits::new(gap.gap().in_mm(), 0.0, within.gap().in_mm())
                .map_err(|e| self.names(e))?;
        }
        Ok(self)
    }

    /// What it asks for on a printer. None for parts that rest on each other. The `bias` is what the
    /// filaments of both parts add to a class of fit
    pub(crate) fn resolved(&self, printer: &Printer, bias: Length) -> Result<Option<Resolved>> {
        let allowance = |in_round_hole| match in_round_hole {
            true => printer.hole(Length::ZERO).in_mm() / 2.0,
            false => 0.0,
        };
        let in_place = |limits, meets| Resolved {
            limits,
            pull: Point3::ORIGIN,
            meets,
        };
        Ok(Some(match self.rule {
            FitRule::Clearance {
                gap,
                within,
                pull,
                in_round_hole,
                ..
            } => {
                let allowance = allowance(in_round_hole);
                let within = within.gap().in_mm();
                let limits = GapLimits::for_gap(printer, gap, bias, allowance, within)
                    .map_err(|e| self.names(e))?;
                Resolved {
                    limits,
                    pull,
                    meets: Meets::Apart,
                }
            }
            FitRule::OfClass {
                class,
                within,
                pull,
                in_round_hole,
                sides,
            } => {
                let allowance = allowance(in_round_hole);
                let limits = GapLimits {
                    gap: printer.gap_with(class.into(), bias).in_mm() + allowance,
                    allowance,
                    within: within.gap().in_mm(),
                };
                match limits.designed() {
                    DesignedFit::Clearance => Resolved {
                        limits,
                        pull,
                        meets: Meets::Apart,
                    },
                    // a wide tolerance turns neither a real gap nor an overlap into walls that meet
                    DesignedFit::LineToLine if tidy(limits.gap.abs()) > GAP_WITHIN => {
                        return Err(self.names(limits.too_close(bias.in_mm())));
                    }
                    DesignedFit::LineToLine => in_place(limits, Meets::LineToLine),
                    DesignedFit::Interference if sides != Sides::Closest => {
                        let reason = format!(
                            "a {class} fit overlaps by {} on this printer, and parts that press have no gap on their sides",
                            Length::mm(tidy(-limits.gap))
                        );
                        return Err(self.names(Fault::new(FaultCode::NoGap, "fit", reason)));
                    }
                    DesignedFit::Interference => in_place(limits, Meets::Pressed),
                }
            }
            FitRule::LineToLine {
                within,
                in_round_hole,
                ..
            } => {
                let allowance = allowance(in_round_hole);
                let limits = GapLimits {
                    gap: allowance,
                    allowance,
                    within: within.gap().in_mm(),
                };
                in_place(limits, Meets::LineToLine)
            }
            FitRule::PressBy {
                overlap,
                within,
                in_round_hole,
            } => {
                let allowance = allowance(in_round_hole);
                let limits = GapLimits {
                    gap: allowance - overlap.get().in_mm(),
                    allowance,
                    within: within.gap().in_mm(),
                };
                in_place(limits, Meets::Pressed)
            }
            FitRule::Press {
                in_round_hole,
                pull,
            } => {
                let allowance = allowance(in_round_hole);
                let limits = GapLimits {
                    gap: printer.gap_with(Fit::Press.into(), bias).in_mm() + allowance,
                    allowance,
                    within: GAP_WITHIN,
                };
                Resolved {
                    limits,
                    pull,
                    meets: match limits.designed() {
                        DesignedFit::LineToLine => Meets::LineToLine,
                        DesignedFit::Interference => Meets::Pressed,
                        DesignedFit::Clearance => Meets::Apart,
                    },
                }
            }
            FitRule::Seats => {
                let limits = GapLimits {
                    gap: 0.0,
                    allowance: 0.0,
                    within: GAP_WITHIN,
                };
                in_place(limits, Meets::Seated)
            }
            FitRule::RestsOn(_) => return Ok(None),
        }))
    }

    /// The fault with both parts in it
    fn names(&self, fault: Fault) -> Fault {
        let [first, second] = self.sides().map(FitSide::item);
        fault.about(format!("{first}, {second}"))
    }

    /// What a class of fit asks for, such as one that is an input of a model
    ///
    /// [`Fit::Press`] asks for [`PartFit::press`]. For any other class the gap of the printer decides,
    /// with the bias of the filaments and the allowance of a round hole:
    ///
    /// - Above the allowed error of 0.02 mm it is a [`clearance`](PartFit::clearance), with the second
    ///   part `pulled` before the gap is measured
    /// - Within the allowed error of zero it is [`line_to_line`](PartFit::line_to_line). Such a printer
    ///   needs no gap for the class
    /// - Below that the parts overlap as in a press fit
    ///
    /// Walls that meet or press are measured in their place, and `pulled` makes no difference to them.
    /// A motion holds two parts together only for [`Fit::Press`]
    pub fn of_class(
        first: impl Into<PartItem>,
        second: impl Into<PartItem>,
        class: Fit,
        pulled: impl Into<Point3>,
    ) -> Result<Self> {
        let (first, second) = (first.into(), second.into());
        match class {
            Fit::Press => Self::press(first, second),
            Fit::Snug | Fit::Sliding | Fit::Loose => {
                let rule = FitRule::OfClass {
                    class,
                    within: Clearance::new(Length::mm(GAP_WITHIN))?,
                    pull: pulled.into(),
                    in_round_hole: false,
                    sides: Sides::Closest,
                };
                Self::between(first.into(), second.into(), rule)
            }
        }
    }

    /// Two walls that the design puts in the same place, with 0 mm between them: a pin as wide as its
    /// hole, or a tab as wide as its slot. The parts stay where the finished object has them, so nothing
    /// has to be `pulled` off its floor first
    ///
    /// The two have to come closer than 0.02 mm somewhere, or than what [`PartFit::within`] says, and
    /// may nowhere be deeper than that in each other, which facets of round walls take up. A wider gap
    /// fails, a deeper overlap fails, and what nobody can prove is not clear
    ///
    /// The closest place alone does not tell which walls meet. A pin with room around it that stands on
    /// the floor of its hole meets that floor. [`PartFit::on_sides`] asks for the walls to the sides
    ///
    /// It is about the model and says nothing of how the printed parts feel. The same 0 mm can hold in
    /// one size and rattle in another one, so look for [trials](crate::feedback::query_fit) of that size
    ///
    /// ```
    /// use feruscad::{Direction, Part, PartFit, Point3, Sides, Solid, mm};
    ///
    /// # fn main() -> feruscad::Result<()> {
    /// let block = |w, h, z| Solid::block(mm(w), mm(w), mm(h), Point3::new(mm(0.0), mm(0.0), mm(z)));
    /// let cup = block(12.0, 10.0, 5.0)?.cut(&block(4.0, 10.0, 7.0)?)?;
    /// let (cup, peg) = (Part::new("cup", &cup)?, Part::new("peg", &block(4.0, 12.0, 8.0)?)?);
    /// // the peg stands on the floor of the cup, and all four walls meet it
    /// PartFit::line_to_line(&cup, &peg)?.on_sides(Sides::Around(Direction::Z))?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn line_to_line(first: impl Into<FitSide>, second: impl Into<FitSide>) -> Result<Self> {
        let rule = FitRule::LineToLine {
            within: Clearance::new(Length::mm(GAP_WITHIN))?,
            in_round_hole: false,
            sides: Sides::Closest,
        };
        Self::between(first.into(), second.into(), rule)
    }

    /// Parts that go together with force. They may overlap by what the printer needs, but nowhere
    /// deeper. Only whole parts press, as nobody pushes the bodies of one together
    ///
    /// Depth is the width of the widest ball that fits into what the two share. The answer gives the
    /// deepest place that was found, and it is proven that no other one is deeper than the limit. A
    /// deeper place is never passed over in silence. Three things follow from this:
    ///
    /// - A rib or tooth no wider than the allowed overlap passes, whatever its height. One of 0.3 mm
    ///   that is only 0.05 mm wide counts as 0.05 mm deep. At its foot on a pressed wall it is a
    ///   little deeper, so there it has to be narrower: with 0.12 mm allowed, on a wall that is 0.1 mm
    ///   deep, up to 0.09 mm wide
    /// - Pressed walls leave room for a wider ball in the corner where they meet. When both are as
    ///   deep as the limit and meet at a right angle, that is up to 18 percent more, and up to 28
    ///   percent more for three walls. For two walls at 60 degrees it is up to 34 percent, and up to 40
    ///   percent where a floor meets them. Sharper corners count in full, and so does the point of a
    ///   spike. A corner that is left out passes while each wall on its own is within the limit, and the
    ///   answer names it and how deep it is at most
    /// - The proof has a budget of steps. When it runs out, the answer is not clear and names the place
    ///   that is left
    pub fn press(first: impl Into<PartItem>, second: impl Into<PartItem>) -> Result<Self> {
        let rule = FitRule::Press {
            in_round_hole: false,
            pull: Point3::ORIGIN,
        };
        Self::between(first.into().into(), second.into().into(), rule)
    }

    /// The fit that checks walls drawn with a gap that somebody chose, such as one that
    /// [trials](crate::feedback::query_fit) support. No printer changes it.
    /// For a nonzero target of at most 0.02 mm per wall, the tolerance is
    /// half the target magnitude so contact cannot satisfy the check.
    ///
    /// By [`DesignedGap::checked_as`] it is a [`clearance`](PartFit::clearance) of that much, two parts
    /// that meet [`line_to_line`](PartFit::line_to_line), or a [`press_by`](PartFit::press_by) of that
    /// overlap. A mate that stands on a floor has to be [`pulled`](PartFit::pulled) off it for a clearance
    ///
    /// ```
    /// use feruscad::{DesignedGap, GapBasis, Part, PartFit, Point3, Solid, mm};
    ///
    /// # fn main() -> feruscad::Result<()> {
    /// let block = |x: f64| {
    ///     let center = Point3::new(mm(x), mm(0.0), mm(0.0));
    ///     Solid::block(mm(10.0), mm(10.0), mm(10.0), center)
    /// };
    /// let (left, right) = (Part::new("left", &block(0.0)?)?, Part::new("right", &block(10.0)?)?);
    /// let nothing = DesignedGap::new(0.0, GapBasis::PerSide)?;
    /// assert_eq!(PartFit::of_gap(&left, &right, nothing)?, PartFit::line_to_line(&left, &right)?);
    /// # Ok(())
    /// # }
    /// ```
    pub fn of_gap(
        first: impl Into<PartItem>,
        second: impl Into<PartItem>,
        gap: DesignedGap,
    ) -> Result<Self> {
        let (first, second) = (first.into(), second.into());
        let at_one_wall = Length::mm(gap.per_side_mm().abs());
        let within = || {
            Clearance::new(Length::mm(if at_one_wall.in_mm() <= GAP_WITHIN {
                at_one_wall.in_mm() / 2.
            } else {
                GAP_WITHIN
            }))
        };
        match gap.checked_as() {
            DesignedFit::Clearance => {
                Self::clearance_within(first, second, Clearance::new(at_one_wall)?, within()?)
            }
            DesignedFit::LineToLine => Self::line_to_line(first, second),
            DesignedFit::Interference => {
                Self::press_by_within(first, second, at_one_wall, within()?)
            }
        }
    }

    /// The same with an overlap that no printer changes, such as one that a test print showed to hold
    ///
    /// The measured overlap may be off by 0.02 mm to either side, or by what [`PartFit::within`]
    /// says. It has to be larger than that, or parts that only touch would pass as pressed. The answer
    /// is about the deepest place, and [`PartFit::press`] says what counts as deep
    ///
    /// ```
    /// use feruscad::{Part, PartFit, Point3, Solid, mm};
    ///
    /// # fn main() -> feruscad::Result<()> {
    /// let block = |x: f64| {
    ///     let center = Point3::new(mm(x), mm(0.0), mm(0.0));
    ///     Solid::block(mm(10.0), mm(10.0), mm(10.0), center)
    /// };
    /// let (left, right) = (Part::new("left", &block(0.0)?)?, Part::new("right", &block(9.95)?)?);
    /// PartFit::press_by(&left, &right, mm(0.05))?;
    /// assert!(PartFit::press_by(&left, &right, mm(0.01)).is_err());
    /// # Ok(())
    /// # }
    /// ```
    pub fn press_by(
        first: impl Into<PartItem>,
        second: impl Into<PartItem>,
        overlap: Length,
    ) -> Result<Self> {
        let (first, second) = (first.into(), second.into());
        Self::press_by_within(
            first,
            second,
            overlap,
            Clearance::new(Length::mm(GAP_WITHIN))?,
        )
    }

    /// Checks an explicit interference and tolerance together.
    pub fn press_by_within(
        first: impl Into<PartItem>,
        second: impl Into<PartItem>,
        overlap: Length,
        within: Clearance,
    ) -> Result<Self> {
        let (first, second) = (first.into(), second.into());
        let names = format!("{first}, {second}, overlap");
        let chosen = Positive::new(overlap).map_err(|e| Fault::from(e).about(names.clone()))?;
        if overlap.in_mm() > REACH {
            let fault = Fault::new(FaultCode::OutOfRange, names, "it is out of reach");
            return Err(fault.measured(overlap, Length::mm(REACH)));
        }
        let rule = FitRule::PressBy {
            overlap: chosen,
            within,
            in_round_hole: false,
        };
        Self::between(first.into(), second.into(), rule)?.leaves_overlap()
    }

    /// The same, unless parts that only touch would pass as pressed
    fn leaves_overlap(self) -> Result<Self> {
        if let FitRule::PressBy {
            overlap, within, ..
        } = self.rule
            && tidy(overlap.get().in_mm()) <= tidy(within.gap().in_mm())
        {
            let reason = format!(
                "the overlap of {} may be off by {}, so parts that only touch would pass",
                overlap.get(),
                within.gap()
            );
            let fault = Fault::new(FaultCode::OutOfRange, "press", reason)
                .hint("ask for a larger overlap, or for the one that the printer needs");
            // the next one that a person types, as the same one is refused too
            let works = Length::mm(tidy(within.gap().in_mm() + 0.001));
            return Err(self.names(fault.measured(overlap.get(), works)));
        }
        Ok(self)
    }

    /// The first part lies on the second one, or a body of a part that prints in place on another one
    pub fn rests_on(upper: impl Into<FitSide>, lower: impl Into<FitSide>) -> Result<Self> {
        Self::rests_on_with(upper, lower, RestOptions::default())
    }

    /// The same with another way that its weight pulls it, or another limit for how far it may still
    /// go
    pub fn rests_on_with(
        upper: impl Into<FitSide>,
        lower: impl Into<FitSide>,
        options: RestOptions,
    ) -> Result<Self> {
        // without a negative zero, which would be another digest for the same wish
        let within = Length::mm(options.within.in_mm() + 0.0);
        let rule = FitRule::RestsOn(RestOptions { within, ..options });
        let fit = Self::between(upper.into(), lower.into(), rule)?;
        if (0.0..=REACH).contains(&within.in_mm()) {
            return Ok(fit);
        }
        let reason = "how far it may still go down is 0 or more, and in reach";
        let fault = Fault::new(FaultCode::OutOfRange, "rests on", reason);
        let limit = if within.in_mm() > REACH { REACH } else { 0.0 };
        Err(fit.names(fault.measured(within, Length::mm(limit))))
    }

    /// A bought part and the seat that has its size: a bearing in its bore, a rail in its groove, a motor on
    /// its flange. The two touch, on one side or on many
    ///
    /// They have to come closer than 0.02 mm somewhere, and may nowhere be deeper than that in each
    /// other. The facets of two round walls of one size are a little in each other, and without this that
    /// is an overlap already. Any deeper place still is one.
    /// [`Design::new`](crate::Design::new) refuses it for two parts that both print, which meet
    /// [`line to line`](Self::line_to_line) instead
    ///
    /// It says nothing about force, so a motion does not take one of them along with the other
    ///
    /// ```
    /// use feruscad::{Part, PartFit, Point3, Solid, mm};
    ///
    /// # fn main() -> feruscad::Result<()> {
    /// let round = |radius: f64| Solid::cylinder(mm(radius), mm(7.0), Point3::ORIGIN);
    /// let bearing = Part::reference("bearing", &round(11.0)?)?;
    /// let ring = Part::new("ring", &round(15.0)?.cut(&round(11.0)?)?)?;
    /// PartFit::seats(&bearing, &ring)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn seats(first: impl Into<PartItem>, second: impl Into<PartItem>) -> Result<Self> {
        Self::between(first.into().into(), second.into().into(), FitRule::Seats)
    }

    /// Fails for a seat between two parts that both print
    pub(crate) fn check_seat(&self, parts: &[Part]) -> Result<()> {
        let is_bought = |name: &Name| parts.iter().any(|p| p.name() == name && p.is_reference());
        if self.rule != FitRule::Seats || self.parts().into_iter().any(is_bought) {
            return Ok(());
        }
        let reason = "both parts print, and a seat is for a bought part";
        let fault = self.names(Fault::new(FaultCode::BadOptions, "seats", reason));
        Err(fault.hint(
            "ask for `line_to_line`, a `clearance`, a `press` or `rests_on`, or make the bought one a `reference`",
        ))
    }

    /// The same, with the second part moved before the gap is measured
    ///
    /// The gap between parts that rest on each other is zero. Give the way the part comes off, far
    /// enough to clear its seat and short enough to stay in the gap. A calibrated press fit
    /// can also measure interference after this displacement.
    pub fn pulled(mut self, by: impl Into<Point3>) -> Result<Self> {
        let (FitRule::Clearance { pull, .. }
        | FitRule::OfClass { pull, .. }
        | FitRule::Press { pull, .. }) = &mut self.rule
        else {
            if matches!(self.rule, FitRule::LineToLine { .. }) {
                let reason = "walls that meet line to line are measured in their place";
                let fault = Fault::new(FaultCode::BadOptions, "pulled", reason);
                return Err(self.names(fault.hint(
                    "leave out `pulled`, or ask for a `clearance` that is measured after a move",
                )));
            }
            return Err(self.only_for_clearance("pulled"));
        };
        *pull = by.into();
        if let Some(d) = &mut self.dimensions {
            d.pull = None;
        }
        Ok(self)
    }

    /// Moves the second part by a vector whose coordinates can be formulas.
    pub fn pulled_dim(self, by: impl Into<DimPoint3>) -> Result<Self> {
        let by = by.into();
        let mut fit = self.pulled(by.value())?;
        if by.tag() != ScopeTag::Literal {
            fit.dimensions.get_or_insert_default().pull = Some(by);
            fit.tag().unmixed().step("pulled")?;
        }
        Ok(fit)
    }

    /// The allowed error of a clearance as a formula.
    pub fn within_dim(self, most: impl Into<Dim<Length>>) -> Result<Self> {
        let most = most.into();
        let mut fit = self.within(Clearance::new(most.value())?)?;
        if !most.is_literal() {
            fit.dimensions.get_or_insert_default().within = Some(most);
            fit.tag().unmixed().step("within")?;
        }
        Ok(fit)
    }

    /// The same, with another limit for how far the measured gap may be off, which has to be
    /// smaller than the gap, or than the overlap that a press fit says. Walls that meet line to line may
    /// be this far apart or this deep in each other. On a side it is 0.001 mm or more, as closer is not
    /// measured there
    pub fn within(mut self, most: Clearance) -> Result<Self> {
        match &mut self.rule {
            FitRule::Clearance { within, .. }
            | FitRule::OfClass { within, .. }
            | FitRule::LineToLine { within, .. }
            | FitRule::PressBy { within, .. } => *within = most,
            FitRule::Press { .. } | FitRule::RestsOn(_) | FitRule::Seats => {
                return Err(self.only_with_number("within"));
            }
        }
        if let Some(d) = &mut self.dimensions {
            d.within = None;
        }
        self.leaves_room()?.leaves_overlap()
    }

    /// The same for a gap in a round hole with a diameter from
    /// [`Printer::hole`](crate::Printer::hole), which adds half of the allowance to it
    ///
    /// An overlap is the one after printing. In the model it is smaller by that half, down to a gap
    pub fn in_round_hole(mut self) -> Result<Self> {
        match &mut self.rule {
            FitRule::Clearance { in_round_hole, .. }
            | FitRule::OfClass { in_round_hole, .. }
            | FitRule::LineToLine { in_round_hole, .. }
            | FitRule::Press { in_round_hole, .. }
            | FitRule::PressBy { in_round_hole, .. } => {
                *in_round_hole = true;
                Ok(self)
            }
            FitRule::RestsOn(_) | FitRule::Seats => {
                let reason =
                    "`in_round_hole` is only for a clearance, a line-to-line fit or a press fit";
                Err(self.names(Fault::new(FaultCode::BadOptions, "fit", reason)))
            }
        }
    }

    /// The same, with the gap measured on these sides too. Each has to keep the same limits as the
    /// closest place, and one where the parts never meet has no gap and fails
    ///
    /// ```
    /// use feruscad::{Direction, Fit, Part, PartFit, Point3, Sides, Solid, mm};
    ///
    /// # fn main() -> feruscad::Result<()> {
    /// let size = Point3::new(mm(9.0), mm(9.0), mm(9.0));
    /// let part = |name| Part::new(name, &Solid::block(size.x, size.y, size.z, Point3::ORIGIN)?);
    /// let (cup, lid) = (part("cup")?, part("lid")?);
    /// // the lid rests on the rim, and its lip has the same gap to the left, right, front and back
    /// let up = Point3::new(mm(0.0), mm(0.0), mm(1.0));
    /// let fit = PartFit::clearance(&cup, &lid, Fit::Sliding)?.pulled(up)?;
    /// fit.on_sides(Sides::Around(Direction::Z))?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn on_sides(mut self, measured: Sides) -> Result<Self> {
        let (FitRule::Clearance { sides, .. }
        | FitRule::OfClass { sides, .. }
        | FitRule::LineToLine { sides, .. }) = &mut self.rule
        else {
            let is_press = matches!(self.rule, FitRule::Press { .. } | FitRule::PressBy { .. });
            if is_press && measured != Sides::Closest {
                let reason = "parts of a press fit have no gap on their sides";
                return Err(self.names(Fault::new(FaultCode::NoGap, "press", reason)));
            }
            return Err(self.only_for_clearance("on_sides"));
        };
        *sides = measured;
        self.leaves_room()
    }

    /// The class whose gap the printer decides. None for a fit with a number of its own
    pub fn class(&self) -> Option<Fit> {
        match self.rule {
            FitRule::Clearance {
                gap: Gap::Fit(class),
                ..
            }
            | FitRule::OfClass { class, .. } => Some(class),
            FitRule::Press { .. } => Some(Fit::Press),
            FitRule::Clearance { .. }
            | FitRule::LineToLine { .. }
            | FitRule::PressBy { .. }
            | FitRule::RestsOn(_)
            | FitRule::Seats => None,
        }
    }

    fn only_for_clearance(&self, what: &str) -> Fault {
        let reason = format!("`{what}` is only for a clearance");
        self.names(Fault::new(FaultCode::BadOptions, "fit", reason))
    }

    fn only_with_number(&self, what: &str) -> Fault {
        let reason = format!(
            "`{what}` is only for a clearance, a line-to-line fit, or a press fit that says how far it overlaps"
        );
        self.names(Fault::new(FaultCode::BadOptions, "fit", reason))
    }

    /// Whether the two hold each other by force
    pub(crate) fn is_press(&self) -> bool {
        matches!(self.rule, FitRule::Press { .. } | FitRule::PressBy { .. })
    }

    /// How deep the two may be in each other as parts that only touch, in mm
    pub(crate) fn touching_depth(&self) -> f64 {
        match self.rule {
            FitRule::Seats => GAP_WITHIN,
            FitRule::LineToLine {
                within,
                in_round_hole: false,
                ..
            } => within.gap().in_mm(),
            _ => 0.0,
        }
    }

    /// What it asks for in a word
    pub(crate) fn kind(&self) -> &'static str {
        match self.rule {
            FitRule::Clearance { .. } | FitRule::OfClass { .. } => "clearance",
            FitRule::LineToLine { .. } => "line to line fit",
            FitRule::Press { .. } => "press fit",
            FitRule::PressBy { .. } => "chosen overlap",
            FitRule::RestsOn(_) => "contact",
            FitRule::Seats => "seat",
        }
    }

    /// What the answer to it is about
    pub(crate) fn subject(&self) -> Subject {
        match self.rule {
            FitRule::RestsOn(_) => Subject::RestsOn,
            FitRule::Clearance { .. }
            | FitRule::OfClass { .. }
            | FitRule::LineToLine { .. }
            | FitRule::Press { .. }
            | FitRule::PressBy { .. }
            | FitRule::Seats => Subject::Clearance,
        }
    }

    /// What tells its answer from those of other fits between the same parts
    pub(crate) fn detail(&self) -> Option<Detail> {
        self.detail_with_way(None)
    }

    /// The same with a side direction that the check measures
    pub(crate) fn detail_with_way(&self, way: Option<Direction>) -> Option<Detail> {
        let sides = [self.first.inside(), self.second.inside()];
        let (pull, way) = match self.rule {
            FitRule::Clearance { pull, .. }
            | FitRule::OfClass { pull, .. }
            | FitRule::Press { pull, .. } => ((pull != Point3::ORIGIN).then_some(pull), way),
            FitRule::LineToLine { .. } | FitRule::PressBy { .. } | FitRule::Seats => (None, way),
            FitRule::RestsOn(options) => (
                None,
                way.or_else(|| (way_id(options.down.0) != "-z").then_some(options.down)),
            ),
        };
        Detail::fit(sides, pull, way)
    }

    /// What it measures, with `sides` resolved against the design's parts. The gap between two
    /// parts or bodies is the same from both sides
    pub(crate) fn question(&self, sides: &[FitSide; 2]) -> Question {
        let subject = self.subject();
        let (pull, down) = match self.rule {
            FitRule::Clearance { pull, .. }
            | FitRule::OfClass { pull, .. }
            | FitRule::Press { pull, .. } => (pull, None),
            FitRule::LineToLine { .. } | FitRule::PressBy { .. } | FitRule::Seats => {
                (Point3::ORIGIN, None)
            }
            FitRule::RestsOn(options) => (Point3::ORIGIN, Some(options.down)),
        };
        let first = (sides[0].item().name(), sides[0].row());
        let second = (sides[1].item().name(), sides[1].row());
        let (first, second, pull) = if subject == Subject::Clearance && second < first {
            (second, first, -pull)
        } else {
            (first, second, pull)
        };
        Question {
            subject,
            parts: vec![first, second],
            detail: match down {
                Some(down) => way_id(down.0),
                None => point_text(pull.into()),
            },
        }
    }
    /// The names of both parts, which are the same for two bodies of one part
    pub fn parts(&self) -> [&Name; 2] {
        [self.first.part(), self.second.part()]
    }

    /// The largest adjustment for the filaments on both sides
    pub(crate) fn bias<'a>(
        &self,
        printer: &Printer,
        pieces: impl Iterator<Item = &'a Piece>,
    ) -> Length {
        let sides = self.sides();
        let bodies = pieces
            .filter(|piece| sides.iter().any(|side| *side.item() == piece.item))
            .flat_map(|piece| &piece.bodies);
        printer.bias_for(bodies.map(Body::filament))
    }

    /// Both parts, or the bodies of them that it is about
    pub fn sides(&self) -> [&FitSide; 2] {
        [&self.first, &self.second]
    }
}

/// Something that has to hold for a part or for parts that move, beside what every part needs to
/// print
///
/// [`Motion::keeps_clear`](crate::Motion::keeps_clear) and
/// [`Motion::stays_down`](crate::Motion::stays_down) make those for parts that move,
/// [`Motion::keeps_clear_with_play`](crate::Motion::keeps_clear_with_play) and
/// [`Requirement::clearance_with_play`] for parts that are off by play or a load,
/// [`PartPlay`](crate::PartPlay) for how far a part can go,
/// [`AssemblyOrder`](crate::AssemblyOrder) for how the parts go together,
/// [`Requirement::independent_parts`] for parts that never do, and
/// [`SnapLatch::in_part`](crate::SnapLatch::in_part) for the force that opens a latch.
/// [`FastenerInstall`](crate::FastenerInstall) is one for a screw and
/// [`SpringInstall`](crate::SpringInstall) for a spring
#[derive(Clone, Debug, PartialEq)]
pub struct Requirement(Asked);

#[derive(Clone, Debug, PartialEq)]
enum Asked {
    Part(PartRule),
    Motion(Box<MotionRule>),
    Play(PartPlay),
    Order(AssemblyOrder),
    /// Parts that never go together, in place of an order
    Independent(IndependentParts),
    Latch(LatchRule),
    /// Parts that stand still, each with its play
    Still(Box<StillRule>),
    Fastener(Box<FastenerInstall>),
    Spring(Box<SpringInstall>),
    Stack(Box<ToleranceStack>),
    CantileverFlex(Box<CantileverFlex>),
}

/// What has to hold for one part
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PartRule {
    pub(crate) part: Name,
    pub(crate) rule: Rule,
}

/// What a requirement asks for
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Rule {
    VolumeAtMost(Positive<Volume>),
    VolumeAtLeast(Positive<Volume>),
    MassAtMost {
        limit: Positive<Mass>,
        density: MaterialDensity,
    },
    /// Along x, y and z
    FitsIn([Positive<Length>; 3]),
}

impl Digested for Requirement {
    fn digest_into(&self, d: &mut Digester) {
        let Self(asked) = self;
        match asked {
            // this has no name of its own, as it was the only kind once
            Asked::Part(PartRule { part, rule }) => d.all(&[part, rule]),
            Asked::Motion(motion) => {
                d.text("motion");
                motion.digest_into(d);
            }
            Asked::Play(play) => {
                d.text("play");
                play.digest_into(d);
            }
            Asked::Order(order) => {
                d.text("assembly order");
                order.digest_into(d);
            }
            Asked::Independent(own) => {
                d.text("independent parts");
                own.digest_into(d);
            }
            Asked::Latch(rule) => {
                d.text("latch");
                rule.digest_into(d);
            }
            Asked::Still(rule) => {
                d.text("clearance with play");
                rule.digest_into(d);
            }
            Asked::Fastener(install) => {
                d.text("fastener");
                install.digest_into(d);
            }
            Asked::Spring(install) => {
                d.text("spring");
                install.digest_into(d);
            }
            Asked::Stack(stack) => {
                d.text("tolerance stack");
                stack.digest_into(d);
            }
            Asked::CantileverFlex(flex) => {
                d.text("cantilever flex");
                flex.digest_into(d);
            }
        }
    }
}

impl Digested for Rule {
    fn digest_into(&self, d: &mut Digester) {
        match self {
            Self::VolumeAtMost(most) => {
                d.text("volume at most");
                most.digest_into(d);
            }
            Self::VolumeAtLeast(least) => {
                d.text("volume at least");
                least.digest_into(d);
            }
            Self::MassAtMost { limit, density } => {
                d.text("mass at most");
                d.all(&[limit, &density.get()]);
            }
            Self::FitsIn(room) => {
                d.text("fits in");
                room.digest_into(d);
            }
        }
    }
}

/// A limit of a requirement. Nothing can be told of a part from one that is no number, and none holds
/// at zero or below
fn limit<Q: Typed>(part: &Part, what: &str, value: Q) -> Result<Positive<Q>> {
    Positive::new(value).map_err(|e| Fault::from(e).about(format!("part {}, {what}", part.name())))
}

impl PartRule {
    pub(crate) fn key(&self) -> AnswerKey {
        AnswerKey {
            subject: self.subject(),
            parts: vec![self.part.clone()],
            detail: None,
        }
    }

    /// What the answer to it is about
    pub(crate) fn subject(&self) -> Subject {
        match self.rule {
            Rule::VolumeAtMost(_) => Subject::VolumeAtMost,
            Rule::VolumeAtLeast(_) => Subject::VolumeAtLeast,
            Rule::MassAtMost { .. } => Subject::MassAtMost,
            Rule::FitsIn(_) => Subject::Size,
        }
    }
}

/// Every limit has to be a finite number above zero
impl Requirement {
    fn of(part: &Part, rule: Rule) -> Self {
        Self(Asked::Part(PartRule {
            part: part.name().clone(),
            rule,
        }))
    }

    pub(crate) fn of_motion(rule: MotionRule) -> Self {
        Self(Asked::Motion(Box::new(rule)))
    }

    pub(crate) fn of_play(play: PartPlay) -> Self {
        Self(Asked::Play(play))
    }

    pub(crate) fn of_order(order: AssemblyOrder) -> Self {
        Self(Asked::Order(order))
    }

    pub(crate) fn of_independent(own: IndependentParts) -> Self {
        Self(Asked::Independent(own))
    }

    pub(crate) fn of_latch(rule: LatchRule) -> Self {
        Self(Asked::Latch(rule))
    }

    pub(crate) fn of_still(rule: StillRule) -> Self {
        Self(Asked::Still(Box::new(rule)))
    }

    pub(crate) fn of_fastener(install: FastenerInstall) -> Self {
        Self(Asked::Fastener(Box::new(install)))
    }

    pub(crate) fn of_spring(install: SpringInstall) -> Self {
        Self(Asked::Spring(Box::new(install)))
    }

    pub(crate) fn of_cantilever_flex(flex: CantileverFlex) -> Self {
        Self(Asked::CantileverFlex(Box::new(flex)))
    }

    /// Bind each question to the design before any findings can be combined
    pub(crate) fn bind(
        &self,
        parts: &[Part],
        fits: &[PartFit],
        groups: &[RigidGroup],
    ) -> Result<Vec<AnswerKey>> {
        let key = match &self.0 {
            Asked::Part(rule) => rule.key(),
            Asked::Motion(motion) => {
                motion.check_parts(parts)?;
                for group in groups {
                    motion.check_bound(group)?;
                }
                motion.check_loose(parts, fits, groups)?;
                return Ok(motion.keys(parts));
            }
            Asked::Play(play) => {
                for group in groups {
                    play.check_bound(group)?;
                }
                return Ok(play.keys());
            }
            Asked::Order(order) => {
                for group in groups {
                    order.check_bound(group)?;
                }
                order.key()
            }
            Asked::Independent(_) => return Ok(Vec::new()),
            Asked::Still(rule) => {
                rule.check_fits(fits)?;
                rule.key()
            }
            Asked::Stack(stack) => {
                stack.check()?;
                stack.key()
            }
            Asked::Latch(rule) => rule.key(),
            Asked::Fastener(install) => return Ok(install.keys()),
            Asked::Spring(install) => install.key(),
            Asked::CantileverFlex(flex) => flex.key(),
        };
        Ok(vec![key])
    }

    /// A length stays within its limits over all of its tolerances. A design has one stack of a name
    /// about the same parts
    pub fn tolerance_stack(stack: impl Into<ToleranceStack>) -> Self {
        Self(Asked::Stack(Box::new(stack.into())))
    }

    /// The part has at most this much material
    ///
    /// Volumes and masses are those of the facets that print. The facets of a round hole leave a
    /// little more material than its circle, and those of a ball a little less than the ball
    ///
    /// Bodies of a [reference](crate::Part::reference) part may be in each other, and what they share counts
    /// once
    pub fn volume_at_most(part: &Part, most: Volume) -> Result<Self> {
        let most = limit(part, "most volume", most)?;
        Ok(Self::of(part, Rule::VolumeAtMost(most)))
    }

    /// The part has at least this much material, counted as in [`volume_at_most`](Self::volume_at_most)
    pub fn volume_at_least(part: &Part, least: Volume) -> Result<Self> {
        let least = limit(part, "least volume", least)?;
        Ok(Self::of(part, Rule::VolumeAtLeast(least)))
    }

    /// The part weighs at most this much, printed without hollows. A [reference](crate::Part::reference) part
    /// counts as solid as its model
    ///
    /// The density is above 0 and at most 100 g/cm³
    pub fn mass_at_most(part: &Part, most: Mass, density: Density) -> Result<Self> {
        let rule = Rule::MassAtMost {
            limit: limit(part, "most mass", most)?,
            density: MaterialDensity::new(format!("part {}, density", part.name()), density)?,
        };
        Ok(Self::of(part, rule))
    }

    /// The part as modeled is no larger than this along x, y and z
    pub fn fits_in(part: &Part, size: impl Into<Point3>) -> Result<Self> {
        let Point3 { x, y, z } = size.into();
        let room = [
            limit(part, "room along x", x)?,
            limit(part, "room along y", y)?,
            limit(part, "room along z", z)?,
        ];
        Ok(Self::of(part, Rule::FitsIn(room)))
    }

    /// The name of the part, or none for a motion, an assembly order, independent parts, a screw, a tolerance stack, or a clearance with play, which are about several
    pub fn part(&self) -> Option<&Name> {
        match &self.0 {
            Asked::Part(rule) => Some(&rule.part),
            Asked::Play(play) => Some(play.part()),
            Asked::Latch(rule) => Some(&rule.part),
            Asked::Spring(install) => Some(install.on()),
            Asked::CantileverFlex(flex) => Some(flex.part()),
            Asked::Motion(_)
            | Asked::Stack(_)
            | Asked::Order(_)
            | Asked::Independent(_)
            | Asked::Still(_)
            | Asked::Fastener(_) => None,
        }
    }

    /// All parts that a design needs for it
    pub(crate) fn names(&self) -> Vec<&Name> {
        match &self.0 {
            Asked::Play(play) => play.names().collect(),
            Asked::Still(rule) => rule.names().iter().collect(),
            Asked::Order(order) => order.names().collect(),
            Asked::Fastener(install) => install.names().collect(),
            Asked::Spring(install) => install.names().collect(),
            Asked::Stack(stack) => stack.parts(),
            _ => self.part().into_iter().collect(),
        }
    }

    /// The answers that need more than one part at rest, such as those about parts that move
    pub(crate) fn moving_answers(
        &self,
        parts: &[Part],
        fits: &[PartFit],
        groups: &[RigidGroup],
        printer: &Printer,
    ) -> Vec<Answer> {
        match &self.0 {
            Asked::Part(_) | Asked::Independent(_) => Vec::new(),
            Asked::Motion(motion) => motion.answers(parts, fits, groups),
            Asked::Play(play) => play.answers(parts, fits),
            Asked::Order(order) => vec![order.answer(parts, fits)],
            Asked::Latch(rule) => vec![rule.answer()],
            Asked::Still(rule) => vec![rule.answer(parts, fits)],
            Asked::Fastener(install) => install.answers(parts),
            Asked::Spring(install) => vec![install.answer(parts)],
            Asked::Stack(stack) => vec![
                stack
                    .key()
                    .apply(stack.report(parts, printer).into_answer()),
            ],
            Asked::CantileverFlex(flex) => vec![flex.answer()],
        }
    }

    /// The tolerance stack that it asks for, if it is one
    pub fn stack(&self) -> Option<&ToleranceStack> {
        match &self.0 {
            Asked::Stack(stack) => Some(stack),
            _ => None,
        }
    }

    /// The cantilever flex-arm screening requirement, if it is one
    pub fn cantilever_flex(&self) -> Option<&CantileverFlex> {
        match &self.0 {
            Asked::CantileverFlex(flex) => Some(flex),
            _ => None,
        }
    }

    /// What it asks for in a word or two
    pub(crate) fn kind(&self) -> &'static str {
        match &self.0 {
            Asked::Part(_) => "limit",
            Asked::Motion(_) => "motion",
            Asked::Play(_) => "play",
            Asked::Order(_) => "assembly order",
            Asked::Independent(_) => "independent parts",
            Asked::Latch(_) => "latch",
            Asked::Still(_) => "clearance with play",
            Asked::Fastener(_) => "fastener",
            Asked::Spring(_) => "spring",
            Asked::Stack(_) => "tolerance stack",
            Asked::CantileverFlex(_) => "cantilever flex",
        }
    }

    pub(crate) fn rule(&self) -> Option<&PartRule> {
        match &self.0 {
            Asked::Part(rule) => Some(rule),
            _ => None,
        }
    }

    pub(crate) fn motion(&self) -> Option<&MotionRule> {
        match &self.0 {
            Asked::Motion(motion) => Some(motion),
            _ => None,
        }
    }

    /// The assembly procedure when this requirement specifies one.
    pub fn order(&self) -> Option<&AssemblyOrder> {
        match &self.0 {
            Asked::Order(order) => Some(order),
            _ => None,
        }
    }

    pub(crate) fn fastener(&self) -> Option<&FastenerInstall> {
        match &self.0 {
            Asked::Fastener(install) => Some(install),
            _ => None,
        }
    }

    pub(crate) fn independent(&self) -> Option<&IndependentParts> {
        match &self.0 {
            Asked::Independent(own) => Some(own),
            _ => None,
        }
    }
}
