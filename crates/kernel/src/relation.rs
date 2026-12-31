//! How two parts sit in relation to each other, and how deep pressed ones are in each other

use crate::affine::Affine;
use crate::ball::InnerBall;
use crate::ball::over::{BallOver, PressedCorners};
use crate::budget::check_budget;
use crate::error::{ShapeError, ShapeErrorKind};
use crate::plane::Direction;
use crate::solid::Solid;
use crate::vector::{V3, v3};

/// An overlap less deep than this counts as contact, in mm
pub const TOUCH: f64 = 0.001;

/// How two parts sit in relation to each other
pub enum Relation {
    /// Proven apart. Zero means that they rest on each other
    Apart {
        /// How far, in mm
        gap: f64,
    },
    /// They have this in common
    Share(Shared),
    /// They share nothing thicker than a speck, and moving one by [`TOUCH`] in no direction frees it,
    /// as for a plug of the size of its hole
    Touch,
    /// They are not apart, and the kernel could not compute what they share. They may be in each other
    /// by any depth
    Unknown(ShapeError),
}

/// The material that two parts have in common
pub struct Shared(Solid);

impl Shared {
    /// The material itself
    pub fn solid(&self) -> &Solid {
        &self.0
    }

    /// Whether it is proven that no ball of this width fits into it, corners included
    pub fn is_thinner_than(&self, wide: f64) -> Result<bool, ShapeError> {
        let found = self.0.ball_over(wide / 2.0, PressedCorners::Count)?;
        Ok(matches!(found, BallOver::Nowhere { .. }))
    }

    /// How deep the two parts reach into each other there, against the least and the most that they
    /// should
    ///
    /// What is found is a lower end. That it is no more than the most is proven on its own, and so is
    /// that it is less than the least
    pub fn depth(
        &self,
        least: f64,
        most: f64,
        corners: PressedCorners,
    ) -> Result<Depth, ShapeError> {
        let wide = |ball: Option<InnerBall>| ball.map_or(0.0, |b| 2.0 * b.radius);
        // in a hole that prints much smaller, a press fit may have no overlap at all
        let most = most.max(0.0);
        let over = |deep: f64| self.0.ball_over(deep / 2.0, corners);
        // this comes first, as only the proof can tell whether a ball lies in a corner
        let (elsewhere, corner) = match over(most)? {
            BallOver::Nowhere { most } => (most, None),
            BallOver::OnlyInCorners {
                elsewhere,
                most,
                corner,
            } => {
                let most = 2.0 * most;
                (
                    elsewhere,
                    Some(DeepCorner {
                        most,
                        place: corner,
                    }),
                )
            }
            BallOver::Found(ball) => {
                // the proof ends at the first ball that is too wide, and there may be a wider one
                let widest = wide(self.0.widest_ball(ball.radius, f64::INFINITY));
                return Ok(Depth::Over {
                    found: widest.max(2.0 * ball.radius),
                });
            }
            BallOver::Unclear(place) => return Ok(Depth::Unclear { place }),
        };
        // the proof rounds up, and the answer does not have to
        let found = wide(self.0.widest_ball_within(elsewhere)).min(most);
        if tidy(found) >= least {
            return Ok(Depth::Within { found, corner });
        }
        Ok(match over(least)? {
            BallOver::Nowhere { .. } | BallOver::OnlyInCorners { .. } => {
                Depth::Within { found, corner }
            }
            BallOver::Found(ball) => Depth::Within {
                found: (2.0 * ball.radius).min(most),
                corner,
            },
            BallOver::Unclear(place) => Depth::Unclear { place },
        })
    }
}

/// How deep two pressed parts are in each other in mm, against the most that they may
pub enum Depth {
    /// Proven to be no more than that, but for a corner that is told on its own. They are at least
    /// as deep as what was found. When that is less than they should be, no place is deep enough
    Within {
        /// The widest ball found, in mm
        found: f64,
        /// Where walls meet that go deeper
        corner: Option<DeepCorner>,
    },
    /// At least as deep as this, which is more
    Over {
        /// The widest ball found, in mm
        found: f64,
    },
    /// The search ended before it knew, with this place left
    Unclear {
        /// Somewhere in it
        place: V3,
    },
}

/// A corner where walls meet that are in the other part, each of them within the limit
pub struct DeepCorner {
    /// The parts are no deeper in each other there, in mm
    most: f64,
    /// Where the walls meet
    pub place: V3,
}

impl DeepCorner {
    /// How deep the parts are in each other there at most, in mm, rounded up as a report has it
    pub fn most(&self) -> f64 {
        (self.most * 1e4).ceil() / 1e4
    }
}

impl Relation {
    /// Compares two parts. An overlap less deep than [`TOUCH`] counts as contact
    pub fn of(a: &Solid, b: &Solid) -> Result<Self, ShapeError> {
        if let Some(gap) = a.gap_to(b)? {
            return Ok(Self::Apart { gap });
        }
        Self::of_shared(a, b, a.intersect(b))
    }

    /// The relation of two parts that nobody has proven apart, from their own intersection
    fn of_shared(
        a: &Solid,
        b: &Solid,
        shared: Result<Solid, ShapeError>,
    ) -> Result<Self, ShapeError> {
        let met = match shared {
            Ok(shared) => Self::Share(Shared(shared)),
            Err(e) if e.is_over_budget() => return Err(e),
            Err(e) if e.kind == ShapeErrorKind::Nothing => Self::Touch,
            Err(e) => Self::Unknown(e),
        };
        // a move of [`TOUCH`] frees nothing that is longer than it along the move, and such a shape
        // holds at most [`TOUCH`] times half of its surface. This saves many slow comparisons of
        // round parts
        let is_deep = |s: &Solid| s.volume() > TOUCH * s.area() / 2.0;
        if matches!(&met, Self::Share(Shared(s)) if is_deep(s)) {
            return Ok(met);
        }
        // parts that come free after such a small move cannot overlap by more than that
        Ok(if comes_free(a, b, None)? {
            Self::Apart { gap: 0.0 }
        } else {
            met
        })
    }
}

/// Whether two parts share no material. An overlap less deep than [`TOUCH`] counts as contact
///
/// The way `first` is tried before the others, as it frees a part that rests on the other one
pub fn is_apart(a: &Solid, b: &Solid, first: Direction) -> Result<bool, ShapeError> {
    Ok(a.gap_to(b)?.is_some() || comes_free(a, b, Some(first))?)
}

/// Whether moving `b` by [`TOUCH`] in some way frees it from `a`
fn comes_free(a: &Solid, b: &Solid, first: Option<Direction>) -> Result<bool, ShapeError> {
    let steps = [0.0, 1.0, -1.0];
    let around = [1.0, -1.0, 0.0]
        .into_iter()
        .flat_map(|z| steps.map(|x| (x, z)))
        .flat_map(|(x, z)| steps.map(|y| v3(x, y, z)))
        .filter(|way| way.len() > 0.0)
        .map(V3::unit);
    for way in first.map(Direction::vector).into_iter().chain(around) {
        check_budget()?;
        let aside = b.moved(Affine::shift(way * TOUCH))?;
        if a.gap_to(&aside)?.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Rounds a length in mm to what is worth telling
fn tidy(x: f64) -> f64 {
    (x * 1e6).round() / 1e6 + 0.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ShapeErrorKind::{Nothing, Open, Tangled};
    use crate::{BoxPosition, block};

    fn cube(side: f64, x: f64) -> Solid {
        let middle = BoxPosition::Center(v3(x, 0.0, 0.0));
        block(v3(side, side, side), middle).unwrap()
    }

    #[test]
    fn what_the_kernel_cannot_compute_is_unknown_unless_a_small_move_frees_it() {
        let whole = cube(10.0, 0.0);
        let deep = cube(10.0, 9.0);
        let shared = |kind: ShapeErrorKind| Err(ShapeError::from(kind));
        for kind in [Tangled, Open] {
            let found = Relation::of_shared(&whole, &deep, shared(kind)).unwrap();
            assert!(matches!(found, Relation::Unknown(e) if e.kind == kind));
            let beside = cube(10.0, 10.0);
            let found = Relation::of_shared(&whole, &beside, shared(kind)).unwrap();
            assert!(matches!(found, Relation::Apart { gap: 0.0 }));
        }
        let found = Relation::of_shared(&whole, &deep, shared(Nothing)).unwrap();
        assert!(matches!(found, Relation::Touch));
    }
}
