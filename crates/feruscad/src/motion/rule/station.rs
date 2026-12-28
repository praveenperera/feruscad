//! Functional checks at specified positions of a drive

use feruscad_kernel::{self as kernel, MayTouch, PartTrack};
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
                .map(|way| Probe::Play(self.at, play, Box::new(way)))
                .collect(),
        }
    }
}

pub(super) enum Probe<'a> {
    Align(Quantity, &'a Index),
    Play(Quantity, &'a PartPlay, Box<Travel>),
}

impl Probe<'_> {
    pub(super) fn key(&self) -> AnswerKey {
        let (at, subject, parts, detail) = match self {
            Self::Align(at, index) => (
                at,
                Subject::Motion,
                vec![index.part.clone()],
                "index".into(),
            ),
            Self::Play(at, _, way) => (
                at,
                Subject::Play,
                way.key.parts.clone(),
                way.key
                    .detail
                    .as_ref()
                    .expect("play has a direction")
                    .to_string(),
            ),
        };
        let id = format!("at-{}{}/{detail}", at.value, at.dimension.stored_unit());
        AnswerKey {
            subject,
            parts,
            detail: Some(Detail::Way(id)),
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
        let pose = |part: &Part, at: Quantity| -> Result<Move> {
            let name = part.name().as_str();
            let track = motion
                .parts()
                .find(|p| p.name == name)
                .expect("the design bound the station")
                .track;
            let place = match track {
                PartTrack::Moves(moves) => kernel::placement_at(moves, at.value)
                    .map_err(|e| Fault::new(FaultCode::BadMove, name, e.to_string()))?,
                PartTrack::Path(path) => path.placement_at(at.value),
            };
            Ok(part.place().then(Move(place.map())))
        };
        match self {
            Self::Align(at, index) => {
                let part = cast
                    .ours
                    .iter()
                    .find(|p| p.name() == &index.part)
                    .expect("the design bound the index");
                let point = pose(part, at)?.0.point(index.mark.into());
                if !point.is_in_reach() {
                    return Err(Fault::new(
                        FaultCode::OutOfRange,
                        "index",
                        "the driven mark is beyond reach",
                    ));
                }
                let actual = Point3::from(point);
                let error = actual.distance_to(index.target);
                let verdict = if error <= index.tolerance {
                    Verdict::Holds(Basis::Exhaustive)
                } else {
                    Verdict::Fails(Basis::Exhaustive)
                };
                Ok(Answer {
                    measured: Some(error.into()),
                    limits: Some(Limits::AtMost(index.tolerance.into())),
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
                let parts = cast
                    .ours
                    .iter()
                    .map(|p| p.with_place(pose(p, at)?))
                    .collect::<Result<Vec<_>>>()?;
                play.check_start(&parts, fits)?;
                let mut answer = play.judge(&parts, fits, *way);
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
