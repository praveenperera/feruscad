//! Functional checks at specified positions of a drive

use std::collections::HashMap;

use feruscad_kernel::{self as kernel, MayTouch, MotionPart, PartTrack, Placement};
use feruscad_units::{Length, Quantity};

use super::{Asked, Cast, Drive, Motion};
use crate::digest::{Digested, Digester};
use crate::fault::{Fault, FaultCode, Result};
use crate::group::RigidGroup;
use crate::motion::play::{PartPlay, Travel};
use crate::name::Name;
use crate::part::Part;
use crate::place::Move;
use crate::point::Point3;
use crate::report::{Answer, AnswerKey, Basis, Detail, Limits, Subject, Verdict};
use crate::require::{PartFit, Requirement};
use crate::text::tidy;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Station {
    at: Quantity,
    test: Test,
}

#[derive(Clone, Debug, PartialEq)]
enum Test {
    Align(Index),
    Play(PartPlay),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Index {
    part: Name,
    mark: Point3,
    target: Point3,
    tolerance: Length,
}

impl<D: Drive> Motion<D> {
    /// Requires a mark in the part's local coordinates to reach a world point at this drive value
    ///
    /// Each index is a discrete requirement. Use [Self::keeps_clear] for the path between indices
    pub fn aligns_at(
        &self,
        at: D,
        part: &Part,
        mark: Point3,
        target: Point3,
        tolerance: Length,
    ) -> Result<Requirement> {
        if ![mark, target]
            .into_iter()
            .all(|p| kernel::V3::from(p).is_in_reach())
            || !(0.0..=kernel::REACH).contains(&tolerance.in_mm())
        {
            return Err(Fault::new(
                FaultCode::OutOfRange,
                "index",
                "the points and nonnegative tolerance must be within reach",
            ));
        }
        self.station(
            at,
            Test::Align(Index {
                part: part.name().clone(),
                mark,
                target,
                tolerance,
            }),
        )
    }

    /// Checks free travel, a stop or a two-way lock after the drive reaches this position
    ///
    /// The play direction or axis stays in world coordinates. The drive applies no force.
    /// All other parts stay at their driven positions unless the play explicitly removes them
    pub fn play_at(&self, at: D, play: PartPlay) -> Result<Requirement> {
        for (pair, contact) in self.made.touching() {
            if contact == MayTouch::Joined && play.separates(pair) {
                return Err(Fault::new(
                    FaultCode::Torn,
                    pair.join(", "),
                    "play separates joined parts",
                ));
            }
        }
        self.station(at, Test::Play(play))
    }

    fn station(&self, at: D, test: Test) -> Result<Requirement> {
        let [a, b] = self.ends();
        if !(a.min(b)..=a.max(b)).contains(&at.count()) {
            return Err(Fault::new(
                FaultCode::OutOfRange,
                "motion",
                "the drive position is outside this motion",
            ));
        }
        if !self.bent.is_empty() {
            return Err(Fault::new(
                FaultCode::BadOptions,
                "motion",
                "drive position checks require rigid shapes",
            ));
        }
        let check = |name: &Name| {
            if self.made.parts().any(|p| p.name == name.as_str()) {
                Ok(())
            } else {
                Err(Fault::new(
                    FaultCode::UnknownPart,
                    name.as_str(),
                    "the part has no track in this motion",
                ))
            }
        };
        match &test {
            Test::Align(index) => check(&index.part)?,
            Test::Play(play) => play.names().try_for_each(check)?,
        }
        self.asks(Asked::At(Station {
            at: at.into(),
            test,
        }))
    }
}

impl Station {
    pub(super) fn at(&self) -> Quantity {
        self.at
    }

    pub(super) fn check_parts(&self, cast: &Cast<'_>) -> Result<()> {
        match &self.test {
            Test::Align(index) if !cast.ours.iter().any(|p| p.name() == &index.part) => {
                Err(Fault::new(
                    FaultCode::UnknownPart,
                    index.part.as_str(),
                    "the indexed part is absent from the design",
                ))
            }
            Test::Play(_) if !cast.others.is_empty() || !cast.unseen.is_empty() => Err(Fault::new(
                FaultCode::UnknownPart,
                "play at a drive position",
                "include exactly the design parts in the motion so every obstacle has a known position",
            )),
            _ => Ok(()),
        }
    }

    pub(super) fn check_group(&self, group: &RigidGroup) -> Result<()> {
        if let Test::Play(play) = &self.test {
            play.check_bound(group)?;
        }
        Ok(())
    }

    pub(super) fn probes(&self) -> Vec<Probe<'_>> {
        match &self.test {
            Test::Align(index) => vec![Probe::Align(self.at, index)],
            Test::Play(play) => play
                .travels()
                .into_iter()
                .map(|way| Probe::Play(self.at, play, way))
                .collect(),
        }
    }
}

pub(super) enum Probe<'a> {
    Align(Quantity, &'a Index),
    Play(Quantity, &'a PartPlay, Travel),
}

fn displacement(part: MotionPart<'_>, at: Quantity) -> Result<Placement> {
    match part.track {
        PartTrack::Moves(moves) => kernel::placement_at(moves, at.value)
            .map_err(|e| Fault::new(FaultCode::BadMove, part.name, e.to_string())),
        PartTrack::Path(path) => Ok(path.placement_at(at.value)),
    }
}

/// A solid in its modeled pose and the displacement to the requested drive position
#[derive(Clone, Copy)]
struct Driven<'a> {
    solid: &'a kernel::Solid,
    by: Placement,
}

impl Driven<'_> {
    fn moves_with(self, other: Self) -> bool {
        // the kernel permits 0.02 mm of slip in a joined pair, including interpolated paths.
        // testing both sets of vertices bounds the relative displacement over every facet
        const JOIN_SLIP: f64 = 0.02;
        self.solid
            .points()
            .iter()
            .chain(other.solid.points().iter())
            .all(|&p| self.by.point(p).distance_to(other.by.point(p)) <= JOIN_SLIP)
    }
}

impl Probe<'_> {
    pub(super) fn key(&self) -> AnswerKey {
        match self {
            Self::Align(at, index) => AnswerKey {
                subject: Subject::Motion,
                parts: vec![index.part.clone()],
                detail: Some(Detail::Alignment {
                    at: *at,
                    mark: index.mark,
                }),
            },
            Self::Play(at, play, way) => play.key(way, Some(*at)),
        }
    }

    pub(super) fn answer(
        self,
        motion: &kernel::Motion,
        cast: &Cast<'_>,
        fits: &[PartFit],
    ) -> Answer {
        self.measure(motion, cast, fits).unwrap_or_else(|fault| {
            Answer::new(Subject::Motion, Verdict::NotClear, fault.to_string())
        })
    }

    fn measure(self, motion: &kernel::Motion, cast: &Cast<'_>, fits: &[PartFit]) -> Result<Answer> {
        match self {
            Self::Align(at, index) => {
                let part = cast
                    .ours
                    .iter()
                    .find(|p| p.name() == &index.part)
                    .expect("the design bound the index");
                let track = motion
                    .parts()
                    .find(|p| p.name == index.part.as_str())
                    .expect("the index belongs to the motion");
                let point = displacement(track, at)?.point(part.place().0.point(index.mark.into()));
                if !point.is_in_reach() {
                    return Err(Fault::new(
                        FaultCode::OutOfRange,
                        "index",
                        "the driven mark is beyond reach",
                    ));
                }
                let actual = Point3::from(point);
                let error = Length::mm(tidy(actual.distance_to(index.target).in_mm()));
                let tolerance = Length::mm(tidy(index.tolerance.in_mm()));
                let verdict = if error <= tolerance {
                    Verdict::Holds(Basis::Exhaustive)
                } else {
                    Verdict::Fails(Basis::Exhaustive)
                };
                Ok(Answer {
                    measured: Some(error.into()),
                    limits: Some(Limits::AtMost(tolerance.into())),
                    place: Some(actual),
                    ..Answer::new(
                        Subject::Motion,
                        verdict,
                        format!(
                            "the mark on {} is at {actual}, target {}",
                            index.part, index.target
                        ),
                    )
                })
            }
            Self::Play(at, play, way) => {
                let moves = motion
                    .parts()
                    .map(|p| {
                        Ok((
                            p.name,
                            Driven {
                                by: displacement(p, at)?,
                                solid: p.solid,
                            },
                        ))
                    })
                    .collect::<Result<HashMap<_, _>>>()?;
                let parts = cast
                    .ours
                    .iter()
                    .map(|p| p.with_place(p.place().then(Move(moves[p.name().as_str()].by.map()))))
                    .collect::<Result<Vec<_>>>()?;
                let held: Vec<_> = fits
                    .iter()
                    .filter(|fit| fit.is_press())
                    .filter(|fit| {
                        let [a, b] = fit.parts().map(|name| moves[name.as_str()]);
                        a.moves_with(b)
                    })
                    .cloned()
                    .collect();
                let allow_touch = |[a, b]: [&Name; 2]| {
                    let mut deep = fits
                        .iter()
                        .filter(|fit| fit.parts() == [a, b] || fit.parts() == [b, a])
                        .map(PartFit::touching_depth)
                        .fold(0.0, f64::max);
                    for ([first, second], may) in motion.touching() {
                        let same = (first == a.as_str() && second == b.as_str())
                            || (first == b.as_str() && second == a.as_str());
                        if same && let MayTouch::UpTo(limit) = may {
                            deep = deep.max(limit);
                        }
                    }
                    deep
                };
                play.check_start(&parts, &held, allow_touch)?;
                let mut answer = play.judge(&parts, &held, way);
                answer.assumptions.clear();
                answer.assumptions.push(
                    "the drive exerts no force and other parts stay fixed during the play check"
                        .into(),
                );
                Ok(answer)
            }
        }
    }
}

impl Digested for Station {
    fn digest_into(&self, d: &mut Digester) {
        let Self { at, test } = self;
        d.number(at.value);
        match test {
            Test::Align(Index {
                part,
                mark,
                target,
                tolerance,
            }) => {
                d.text("index");
                d.all(&[part, mark, target, tolerance]);
            }
            Test::Play(play) => {
                d.text("play");
                play.digest_into(d);
            }
        }
    }
}
