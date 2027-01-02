//! How far a part should be able to go, as something that a design has to hold

mod group;

use feruscad_kernel::{self as kernel, MotionError, PartMove};
use feruscad_units::{Angle, Length, Quantity};

use super::{Drive, rough};
use crate::digest::{Digested, Digester};
use crate::fault::{Fault, FaultCode, Result};
use crate::name::Name;
use crate::part::Part;
use crate::place::{Axis, Direction};
use crate::report::{
    Answer, AnswerKey, Basis, Detail, Limits, PlayLimit, PlayWay, StopDepth, Subject, Verdict,
};
use crate::require::{PartFit, Requirement};
use crate::text::tidy;

pub use group::{GroupPlay, GroupStop};

/// How far a part should be able to go, in a [`Length`] for a slide and an [`Angle`] for a turn
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reach<D: Drive> {
    /// Something stops it before it has gone farther than this
    AtMost(D),
    /// Nothing stops it before it has gone this far
    AtLeast(D),
    /// Nothing stops it, so a slide takes it out of the object and a turn goes all around
    Free,
    /// It goes no farther than this, neither this way nor back
    Locked(D),
}

/// Asks of a design how far a part can go before another one stops it, and whether that is right
///
/// All other parts of the design are in the way. They start where the finished object has them and
/// stay there, so the part may slide along those that it touches, and does not push them. A part
/// that a [`press`](PartFit::press) fit holds goes nowhere without the other one.
///
/// ```
/// # use feruscad::{Direction, Part, PartPlay, Point3, Reach, Requirement, Solid, mm};
/// # let cube = |x| Solid::block(mm(9.0), mm(9.0), mm(9.0), Point3::new(mm(x), mm(0.0), mm(0.0)));
/// # let (lid, screw) = (Part::new("lid", &cube(0.0)?)?, Part::new("screw", &cube(20.0)?)?);
/// let held = PartPlay::along(&lid, Direction::Z, Reach::AtMost(mm(1.0)))?;
/// let comes_off = PartPlay::along(&lid, Direction::Z, Reach::Free)?.without(&[&screw])?;
/// let rules: Vec<Requirement> = vec![held.into(), comes_off.into()];
/// # assert_eq!(rules[1].part(), Some(lid.name()));
/// # Ok::<(), feruscad::Fault>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct PartPlay {
    /// They go together. The first one is what it is about
    going: Vec<Name>,
    /// They were taken out before
    taken: Vec<Name>,
    way: Way,
    /// What stops them has to reach farther than this into their way
    deeper_than: Option<Length>,
}

/// A way to go, with how far that should be
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Along(Direction, Reach<Length>),
    Around(Axis, Reach<Angle>),
}

pub(super) struct Travel {
    way: PlayWay,
    limit: PlayLimit,
    step: PartMove,
    text: String,
}

/// Which of the two ways of a [`Way`] it is
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sense {
    There,
    Back,
}

/// What stops the parts that go
struct Stopped<'a> {
    who: &'a Name,
    by: &'a Name,
    place: Option<kernel::V3>,
    is_pressed: bool,
}

/// What is known about how deep a stop is
enum Depth {
    /// Nothing stops the part, or a press fit holds it, which has no depth
    Without,
    Searched {
        found: kernel::DepthSearch,
        /// The deepest contact in whole thousandths. None without one that large
        told: Option<StopDepth>,
    },
    /// The search failed for this reason, which says nothing about the stop
    Unknown(String),
}

/// Why a stop is not known to be as deep as it has to be
enum Shallow {
    Fails(String),
    Unclear(String),
}

/// Why nobody knows how far a part goes
enum Missed {
    Motion(MotionError),
    Part(Fault),
}

impl From<MotionError> for Missed {
    fn from(e: MotionError) -> Self {
        Self::Motion(e)
    }
}

impl From<kernel::ShapeError> for Missed {
    fn from(e: kernel::ShapeError) -> Self {
        Self::Motion(e.into())
    }
}

impl From<Fault> for Missed {
    fn from(e: Fault) -> Self {
        Self::Part(e)
    }
}

/// How far they went, in mm or degrees, and what stopped them. None when nothing is there to do so
struct Went<'a> {
    travel: Option<f64>,
    stopped: Option<Stopped<'a>>,
}

impl Digested for PartPlay {
    fn digest_into(&self, d: &mut Digester) {
        let Self {
            going,
            taken,
            way,
            deeper_than,
        } = self;
        d.all(&[going, taken, way]);
        d.added("deeper than", deeper_than.as_ref());
    }
}

impl Digested for Way {
    fn digest_into(&self, d: &mut Digester) {
        match self {
            Self::Along(direction, reach) => {
                d.text("along");
                direction.digest_into(d);
                reach.digest_into(d);
            }
            Self::Around(axis, reach) => {
                d.text("around");
                axis.digest_into(d);
                reach.digest_into(d);
            }
        }
    }
}

impl<D: Drive> Digested for Reach<D> {
    /// In mm or degrees, which the kind of the way tells
    fn digest_into(&self, d: &mut Digester) {
        let (kind, far) = match self {
            Self::AtMost(far) => ("at most", Some(far)),
            Self::AtLeast(far) => ("at least", Some(far)),
            Self::Free => ("free", None),
            Self::Locked(far) => ("locked", Some(far)),
        };
        d.text(kind);
        if let Some(far) = far {
            d.number(far.count());
        }
    }
}

impl<D: Drive> Reach<D> {
    fn limit(self) -> Option<D> {
        match self {
            Self::AtMost(x) | Self::AtLeast(x) | Self::Locked(x) => Some(x),
            Self::Free => None,
        }
    }

    fn has_to_stop(self) -> bool {
        match self {
            Self::AtMost(_) | Self::Locked(_) => true,
            Self::AtLeast(_) | Self::Free => false,
        }
    }

    /// The verdict on a way of so much, and the limits to print with it
    fn judge(self, went: &Went<'_>) -> (Verdict, Option<Limits>) {
        let far = went.travel.unwrap_or(0.0);
        let is_stopped = went.stopped.is_some();
        let (is_right, limits) = match self {
            Self::AtMost(most) | Self::Locked(most) => (
                is_stopped && far <= most.count(),
                Some(Limits::AtMost(most.into())),
            ),
            // a part that is out goes as far as it likes
            Self::AtLeast(least) if is_stopped => {
                (far >= least.count(), Some(Limits::AtLeast(least.into())))
            }
            Self::AtLeast(_) => (true, None),
            Self::Free => (!is_stopped, None),
        };
        let basis = if went.travel.is_none() || went.stopped.as_ref().is_some_and(|s| s.is_pressed)
        {
            Basis::Proof
        } else {
            Basis::Bounded
        };
        let verdict = if is_right {
            Verdict::Holds(basis)
        } else {
            Verdict::Fails(basis)
        };
        (verdict, limits)
    }
}

impl PartPlay {
    fn new(part: &Part, way: Way) -> Self {
        Self {
            going: vec![part.name().clone()],
            taken: Vec::new(),
            way,
            deeper_than: None,
        }
    }

    /// Slides the part one way
    pub fn along(part: &Part, way: Direction, reach: Reach<Length>) -> Result<Self> {
        let is_length = |x: Length| (0.0..=kernel::REACH).contains(&x.in_mm());
        if !reach.limit().is_none_or(is_length) {
            let reason = "a part goes from 0 mm to 1 km";
            return Err(bad(FaultCode::OutOfRange, part.name(), reason));
        }
        Ok(Self::new(part, Way::Along(way, reach)))
    }

    /// Turns the part around an axis, counterclockwise as seen from its tip
    pub fn around(part: &Part, axis: impl Into<Axis>, reach: Reach<Angle>) -> Result<Self> {
        let axis = axis.into();
        let is_angle = |x: Angle| (0.0..360.0).contains(&x.in_degrees());
        if !reach.limit().is_none_or(is_angle) {
            let reason = "a turn has 0 degrees or more, and less than 360";
            return Err(bad(FaultCode::OutOfRange, part.name(), reason)
                .hint("for one that goes all around, ask that it is free"));
        }
        let through = axis.through;
        let is_near = [through.x, through.y, through.z].map(|x| x.in_mm().abs() <= kernel::REACH)
            == [true; 3];
        if !is_near {
            let reason = "the axis that it turns around is more than 1 km away";
            return Err(bad(FaultCode::OutOfRange, part.name(), reason));
        }
        Ok(Self::new(part, Way::Around(axis, reach)))
    }

    /// The same with other parts that go along, such as a knob on its shaft
    pub fn with(mut self, parts: &[&Part]) -> Result<Self> {
        for part in parts {
            self.is_new(part)?;
            self.going.push(part.name().clone());
        }
        Ok(self)
    }

    /// The same without parts that were taken out before, such as the screws of a lid
    pub fn without(mut self, parts: &[&Part]) -> Result<Self> {
        for part in parts {
            self.is_new(part)?;
            self.taken.push(part.name().clone());
        }
        Ok(self)
    }

    /// The same where the stop also has to be deeper than this, for parts that something holds which can
    /// bend, such as the arms around a bead
    ///
    /// `give` is how far the parts can move aside from each other where they meet: the largest way of any
    /// arm plus the play to the side of the part that it holds. You state it, and nothing here measures
    /// it. The part cannot get past as long as they give no more than that. Only a proven depth holds,
    /// which [`Answer::stop_depth`] tells, and a depth of just `give` does not
    ///
    /// It is more than 0 mm and less than 10 mm, and only goes with [`Reach::AtMost`] and
    /// [`Reach::Locked`], where both ways have to be that deep
    ///
    /// ```
    /// # use feruscad::{Direction, Part, PartPlay, Point3, Reach, Solid, mm};
    /// # let cube = Solid::block(mm(9.0), mm(9.0), mm(9.0), Point3::new(mm(0.0), mm(0.0), mm(0.0)))?;
    /// # let plug = Part::new("plug", &cube)?;
    /// let held = PartPlay::along(&plug, Direction::Z, Reach::AtMost(mm(0.5)))?;
    /// // the arms can spread by 0.3 mm until the housing stops them, and the plug has 0.1 mm beside it
    /// let held = held.deeper_than(mm(0.3) + mm(0.1))?;
    /// # Ok::<(), feruscad::Fault>(())
    /// ```
    pub fn deeper_than(self, give: Length) -> Result<Self> {
        let has_to_stop = match self.way {
            Way::Along(_, reach) => reach.has_to_stop(),
            Way::Around(_, reach) => reach.has_to_stop(),
        };
        if !has_to_stop {
            let reason = "only a part that has to stop can ask how deep its stop is";
            return Err(bad(FaultCode::BadOptions, self.part(), reason)
                .hint("ask that it goes at most so far, or that it is locked"));
        }
        let mm = give.in_mm();
        if !(mm > 0.0 && mm < kernel::DEEPEST_STOP) {
            let reason = "a stop is deeper than a length above 0 mm and below 10 mm";
            return Err(bad(FaultCode::OutOfRange, self.part(), reason));
        }
        Ok(Self {
            deeper_than: Some(give),
            ..self
        })
    }

    fn is_new(&self, part: &Part) -> Result<()> {
        if self.names().any(|n| n == part.name()) {
            let reason = "it is named twice in how far a part goes";
            return Err(bad(FaultCode::NameTaken, part.name(), reason));
        }
        Ok(())
    }

    /// The part that it is about
    pub(crate) fn part(&self) -> &Name {
        &self.going[0]
    }

    /// All parts that it names
    pub(crate) fn names(&self) -> impl Iterator<Item = &Name> {
        self.going.iter().chain(&self.taken)
    }

    pub(crate) fn keys(&self) -> Vec<AnswerKey> {
        self.travels()
            .into_iter()
            .map(|travel| self.key(&travel, None))
            .collect()
    }

    pub(super) fn key(&self, travel: &Travel, at: Option<Quantity>) -> AnswerKey {
        let mut without = self.taken.clone();
        without.sort();
        let (way, limit) = (travel.way, travel.limit);
        let detail = match at {
            Some(at) => Detail::DrivenPlay {
                at,
                way,
                without,
                limit,
            },
            None => Detail::Play {
                way,
                without,
                limit,
            },
        };
        AnswerKey {
            subject: Subject::Play,
            parts: self.going.clone(),
            detail: Some(detail),
        }
    }

    pub(super) fn travels(&self) -> Vec<Travel> {
        match self.way {
            Way::Along(way, reach) => self.asked(reach, |sense| {
                let (way, text) = match sense {
                    Sense::There => (way, told(way)),
                    Sense::Back => (-way, told(-way)),
                };
                let slide = PartMove::Slide {
                    along: way.0,
                    ratio: 1.0,
                };
                (slide, PlayWay::Along(way), format!("toward {text}"))
            }),
            Way::Around(axis, reach) => self.asked(reach, |sense| {
                let (ratio, side, is_counterclockwise) = match sense {
                    Sense::There => (1.0, "counterclockwise", true),
                    Sense::Back => (-1.0, "clockwise", false),
                };
                let turn = PartMove::Turn {
                    around: axis.into(),
                    ratio,
                };
                let direction = told(axis.direction);
                (
                    turn,
                    PlayWay::Around {
                        axis,
                        is_counterclockwise,
                    },
                    format!("{side} around {direction} through {}", axis.through),
                )
            }),
        }
    }

    fn asked<D: Drive>(
        &self,
        reach: Reach<D>,
        going: impl Fn(Sense) -> (PartMove, PlayWay, String),
    ) -> Vec<Travel> {
        let senses: &[Sense] = match reach {
            Reach::Locked(_) => &[Sense::There, Sense::Back],
            Reach::AtMost(_) | Reach::AtLeast(_) | Reach::Free => &[Sense::There],
        };
        let limit = match reach {
            Reach::AtMost(_) | Reach::Locked(_) => PlayLimit::AtMost,
            Reach::AtLeast(_) => PlayLimit::AtLeast,
            Reach::Free => PlayLimit::Free,
        };
        senses
            .iter()
            .map(|&sense| {
                let (step, way, text) = going(sense);
                Travel {
                    way,
                    limit,
                    step,
                    text,
                }
            })
            .collect()
    }

    pub(crate) fn answers(&self, parts: &[Part], fits: &[PartFit]) -> Vec<Answer> {
        self.travels()
            .into_iter()
            .map(|travel| {
                self.key(&travel, None)
                    .apply(self.judge(parts, fits, travel))
            })
            .collect()
    }

    pub(super) fn judge(&self, parts: &[Part], fits: &[PartFit], travel: Travel) -> Answer {
        match self.way {
            Way::Along(_, reach) => self.answer(reach, parts, fits, travel),
            Way::Around(_, reach) => self.answer(reach, parts, fits, travel),
        }
    }

    pub(super) fn separates(&self, pair: [&str; 2]) -> bool {
        let state = |name: &str| {
            let named = |n: &Name| n.as_str() == name;
            (self.going.iter().any(named), self.taken.iter().any(named))
        };
        state(pair[0]) != state(pair[1])
    }

    /// A part driven into an obstacle cannot use that overlap as a zero-travel stop
    pub(super) fn check_start(
        &self,
        parts: &[Part],
        held: &[PartFit],
        allow_touch: impl Fn([&Name; 2]) -> f64,
    ) -> Result<()> {
        // matches kernel::play_of's DEEP = 0.02 mm sliding-skin contact threshold
        const PLAY_DEEP: f64 = 0.02;
        for part in parts.iter().filter(|p| self.going.contains(p.name())) {
            let solid = part.placed_whole()?;
            for other in parts {
                let name = other.name();
                if self.going.contains(name)
                    || self.taken.contains(name)
                    || is_pressed(held, [part.name(), name].map(Name::as_str))
                {
                    continue;
                }
                let obstacle = other.placed_whole()?;
                let within_touch = |limit: f64| {
                    let limit = limit.min(PLAY_DEEP);
                    if limit <= 0.0 {
                        return false;
                    }
                    match solid.intersect(&obstacle) {
                        Err(e) if e.kind == kernel::ShapeErrorKind::Nothing => true,
                        Ok(shared) => matches!(
                            shared.ball_over(limit / 2.0, kernel::PressedCorners::Count),
                            Ok(kernel::BallOver::Nowhere { .. })
                        ),
                        Err(_) => false,
                    }
                };
                match solid.interference(&obstacle, 0.0) {
                    Ok(
                        kernel::Interference::Clear(_)
                        | kernel::Interference::Tight(_)
                        | kernel::Interference::Touching(_),
                    ) => {}
                    Ok(kernel::Interference::Overlapping(_))
                        if within_touch(allow_touch([part.name(), name])) => {}
                    _ => {
                        return Err(Fault::new(
                            FaultCode::Unclear,
                            format!("{}, {name}", part.name()),
                            "the driven parts may already overlap before the play check",
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    fn answer<D: Drive>(
        &self,
        reach: Reach<D>,
        parts: &[Part],
        fits: &[PartFit],
        travel: Travel,
    ) -> Answer {
        let Travel { step, text, .. } = travel;
        let found = self.went(step, parts, fits).and_then(|went| {
            let depth = self.depth(step, parts, &went)?;
            Ok((went, depth))
        });
        let mut answer = match found {
            Ok((went, depth)) => self.judged(reach, &went, &depth),
            Err(Missed::Motion(MotionError::Unproven { second, value, .. })) => unclear(format!(
                "nothing is known from {} on, as it stays too close to {second} for too long. Leave a wider gap between them",
                D::of_count(rough(value))
            )),
            Err(Missed::Motion(e)) => unclear(Fault::of_motion::<D>(e, Length::ZERO).to_string()),
            Err(Missed::Part(e)) => unclear(e.to_string()),
        };
        answer.text = format!("{text}, {}", answer.text);
        answer.assumptions.push(
                "it starts as modeled, goes straight or in a circle, and all others stay where they are".into(),
            );
        answer
    }

    /// How deep the contact is that stopped them. A search that fails ends the answer only if another
    /// thread asked to stop, since how far they went is known without it
    fn depth(
        &self,
        step: PartMove,
        parts: &[Part],
        went: &Went<'_>,
    ) -> std::result::Result<Depth, Missed> {
        let (Some(travel), Some(stopped)) = (went.travel, &went.stopped) else {
            return Ok(Depth::Without);
        };
        if stopped.is_pressed {
            return Ok(Depth::Without);
        }
        let solids = |is_going: bool| {
            let is_there = |p: &&Part| !self.taken.contains(p.name());
            parts
                .iter()
                .filter(is_there)
                .filter(|p| self.going.contains(p.name()) == is_going)
                .map(|p| Ok((p.name(), p.placed_whole()?)))
                .collect::<Result<Vec<_>>>()
        };
        let (going, others) = match (solids(true), solids(false)) {
            (Ok(going), Ok(others)) => (going, others),
            (Err(e), _) | (_, Err(e)) => return Ok(Depth::Unknown(e.to_string())),
        };
        let going: Vec<&kernel::Solid> = going.iter().map(|(_, s)| &**s).collect();
        let in_the_way: Vec<(&str, &kernel::Solid)> =
            others.iter().map(|(n, s)| (n.as_str(), &**s)).collect();
        match kernel::stop_depth(&going, &in_the_way, step, travel) {
            Ok(found) => {
                let told = found.deepest.as_ref().and_then(|own| {
                    let at_least = rounded_down(own.depth);
                    let (by, _) = others.iter().find(|(name, _)| name.as_str() == own.part)?;
                    (at_least > 0.0).then(|| StopDepth {
                        part: (*by).clone(),
                        at_least: Length::mm(at_least),
                    })
                });
                Ok(Depth::Searched { found, told })
            }
            Err(kernel::DepthError::Stopped) => {
                Err(kernel::ShapeError::from(kernel::Limit::Stopped).into())
            }
            Err(e @ (kernel::DepthError::NoTime | kernel::DepthError::Shape(_))) => {
                Ok(Depth::Unknown(e.to_string()))
            }
        }
    }

    /// The one that is stopped first stops all that go along, and without a stop all come out
    fn went<'a>(
        &'a self,
        step: PartMove,
        parts: &'a [Part],
        fits: &[PartFit],
    ) -> std::result::Result<Went<'a>, Missed> {
        let is_going = |p: &&Part| self.going.contains(p.name());
        let is_in_the_way = |p: &&Part| !is_going(p) && !self.taken.contains(p.name());
        let others: Vec<&Part> = parts.iter().filter(is_in_the_way).collect();
        let mut went = Went {
            travel: None,
            stopped: None,
        };
        if others.is_empty() {
            return Ok(went);
        }
        // a press fit holds however little the two overlap
        let pressed = self.going.iter().find_map(|who| {
            let by = others
                .iter()
                .find(|o| is_pressed(fits, [who, o.name()].map(Name::as_str)))?;
            Some((who, by.name()))
        });
        if let Some((who, by)) = pressed {
            return Ok(Went {
                travel: Some(0.0),
                stopped: Some(Stopped {
                    who,
                    by,
                    place: None,
                    is_pressed: true,
                }),
            });
        }
        let solids = others
            .iter()
            .map(|p| p.placed_whole())
            .collect::<Result<Vec<_>>>()?;
        let in_the_way: Vec<(&str, &kernel::Solid)> = others
            .iter()
            .zip(&solids)
            .map(|(p, s)| (p.name().as_str(), &**s))
            .collect();
        for part in parts.iter().filter(is_going) {
            let found = kernel::play_of(&*part.placed_whole()?, &in_the_way, step)?;
            let far = went.travel;
            if let Some(stop) = found.stop {
                if went.stopped.is_none() || far.is_none_or(|far| found.travel < far) {
                    let by = others.iter().find(|o| o.name().as_str() == stop.part);
                    went = Went {
                        travel: Some(found.travel),
                        stopped: Some(Stopped {
                            who: part.name(),
                            by: by.expect("a stop is one of the others").name(),
                            place: Some(stop.place),
                            is_pressed: false,
                        }),
                    };
                }
            } else if went.stopped.is_none() {
                went.travel = Some(far.unwrap_or(0.0).max(found.travel));
            }
        }
        Ok(went)
    }

    fn judged<D: Drive>(&self, reach: Reach<D>, went: &Went<'_>, depth: &Depth) -> Answer {
        // a contact is found just before it happens, and nothing should fail over that
        let travel = went.travel.map(|x| tidy(rough(x)));
        let went = Went {
            travel,
            stopped: went.stopped.as_ref().map(|s| Stopped { ..*s }),
        };
        let (mut verdict, limits) = reach.judge(&went);
        let is_right = verdict.is_holds();
        let stop_depth = match depth {
            Depth::Searched { told, .. } => told.clone(),
            Depth::Without | Depth::Unknown(_) => None,
        };
        let text = match (&went.stopped, travel) {
            (Some(s), _) => {
                let are_several = self.going.len() > 1;
                let who = if are_several { s.who.as_str() } else { "it" };
                let mut text = format!("until {who} meets {}", s.by);
                if let Some(StopDepth { part, at_least }) = &stop_depth {
                    text += &if part == s.by {
                        format!(", which reaches at least {at_least} into its way")
                    } else {
                        format!(", and {part} reaches at least {at_least} into its way")
                    };
                }
                if !is_right && reach == Reach::Free {
                    text += ". It should come free";
                }
                if !is_right && s.is_pressed {
                    text += ". The two are pressed together, so name the other one too if it goes along";
                }
                match self.deeper_than.and_then(|give| depth.shallower_than(give)) {
                    Some(Shallow::Fails(why)) => {
                        text += &format!(". {why}");
                        if let Verdict::Holds(basis) = verdict {
                            verdict = Verdict::Fails(basis);
                        }
                    }
                    Some(Shallow::Unclear(why)) => {
                        text += &format!(". {why}");
                        if verdict.is_holds() {
                            verdict = Verdict::NotClear;
                        }
                    }
                    None => {}
                }
                text
            }
            (None, None) => "where no other part could stop it".into(),
            (None, Some(_)) => "and then it is free".into(),
        };
        Answer {
            measured: travel.map(|x| -> Quantity { D::of_count(x).into() }),
            limits,
            place: went.stopped.and_then(|s| s.place).map(Into::into),
            stop_depth,
            ..Answer::new(Subject::Play, verdict, text)
        }
    }
}

impl Depth {
    /// Why a stop is not known to be deeper than the parts can give. None if it is
    fn shallower_than(&self, give: Length) -> Option<Shallow> {
        let wanted =
            format!("The stop should reach more than {give}, which is how far the parts can give");
        match self {
            Self::Without => Some(Shallow::Fails(format!(
                "{wanted}, but a press fit holds it, which has no depth"
            ))),
            Self::Searched { found, .. } => match found.prove_deeper_than(give.in_mm()) {
                Ok(()) => None,
                Err(kernel::TooShallow::Measured) => Some(Shallow::Fails(wanted)),
                Err(why) => Some(Shallow::Fails(format!("{wanted}, but {why}"))),
            },
            Self::Unknown(why) => Some(Shallow::Unclear(format!("{wanted}, but {why}"))),
        }
    }
}

/// Whether a press fit of the design holds two parts together
pub(super) fn is_pressed(fits: &[PartFit], [a, b]: [&str; 2]) -> bool {
    fits.iter().any(|fit| {
        let parts = fit.parts().map(Name::as_str);
        fit.is_press() && (parts == [a, b] || parts == [b, a])
    })
}

/// A size in whole thousandths, and no more than it is but for the rounding of its calculation
fn rounded_down(size: f64) -> f64 {
    const ROUNDING: f64 = 5e-6;
    tidy(((size + ROUNDING) * 1000.0).floor() / 1000.0)
}

fn unclear(text: String) -> Answer {
    Answer::new(Subject::Play, Verdict::NotClear, text)
}

fn bad(code: FaultCode, part: &Name, reason: &str) -> Fault {
    Fault::new(code, format!("part {part}"), reason)
}

/// A direction for a person to read, such as `+x`
fn told(way: Direction) -> String {
    let axes = [
        ("+x", Direction::X),
        ("+y", Direction::Y),
        ("+z", Direction::Z),
        ("-x", -Direction::X),
        ("-y", -Direction::Y),
        ("-z", -Direction::Z),
    ];
    let named = axes.iter().find(|(_, axis)| *axis == way);
    named.map_or_else(|| way.to_string(), |(name, _)| (*name).to_owned())
}

impl From<PartPlay> for Requirement {
    fn from(play: PartPlay) -> Self {
        Self::of_play(play)
    }
}
