//! How far a solid can slide before another one stops it, as the play between two parts on a straight way

use std::fmt;

use crate::budget::Limit;
use crate::error::ShapeError;
use crate::motion::{MotionError, PartMove, play_of};
use crate::plane::Direction;
use crate::solid::Solid;
use crate::vector::V3;

/// How far a solid can slide one way
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Slide {
    /// Until the other one stops it
    Stops {
        /// In mm
        travel: f64,
        /// Where the two meet
        place: V3,
    },
    /// The other one never stops it
    Free {
        /// It has left the other one behind after this many mm
        travel: f64,
    },
}

/// Why nobody knows how far a solid can slide
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SlideError {
    /// The search would take too long. Nothing is proven from this travel on, in mm, as the two
    /// stay too close for too long
    Unproven {
        /// In mm
        from: f64,
    },
    /// The way is longer than the space that the kernel works in
    OutOfReach,
    /// A solid could not be moved, or what two solids share could not be found
    Shape(ShapeError),
}

impl fmt::Display for SlideError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unproven { from } => write!(
                f,
                "nothing is known from {from} mm on, as the two stay too close for too long"
            ),
            Self::OutOfReach => f.write_str("it would leave the reach"),
            Self::Shape(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for SlideError {}

impl From<Limit> for SlideError {
    fn from(limit: Limit) -> Self {
        Self::Shape(limit.into())
    }
}

impl From<ShapeError> for SlideError {
    fn from(e: ShapeError) -> Self {
        Self::Shape(e)
    }
}

impl Solid {
    /// How far it can slide before another solid stops it, or whether it comes free
    ///
    /// Until the two touch, nothing in the way is missed. From there on it may slide along the
    /// other one, which stops it when they reach 0.02 mm into each other anywhere. A way that is
    /// free is proven all along, however thin what it passes is, but for the limit that
    /// [`play_of`] tells. Solids that share more than that from the start give a travel of 0
    pub fn slide_to(&self, other: &Self, along: Direction) -> Result<Slide, SlideError> {
        let going = PartMove::Slide { along, ratio: 1.0 };
        let play = play_of(self, &[("other", other)], going).map_err(slide_error)?;
        Ok(match play.stop {
            Some(stop) => Slide::Stops {
                travel: play.travel,
                place: stop.place,
            },
            None => Slide::Free {
                travel: play.travel,
            },
        })
    }
}

/// Why nobody knows the play of a single part that slides at the pace of the drive
fn slide_error(e: MotionError) -> SlideError {
    match e {
        MotionError::Unproven { value, .. } => SlideError::Unproven { from: value },
        MotionError::Shape(e) => SlideError::Shape(e),
        MotionError::BadRange | MotionError::BadPath { .. } => SlideError::OutOfReach,
        MotionError::BadRatio
        | MotionError::SameName { .. }
        | MotionError::NoSuchPart { .. }
        | MotionError::BadSize
        | MotionError::Torn { .. }
        | MotionError::Falls { .. }
        | MotionError::CloseClimb { .. }
        | MotionError::Collision(_)
        | MotionError::TooClose(_) => {
            unreachable!("two parts on a straight way with a ratio of 1 have none of these: {e}")
        }
    }
}
