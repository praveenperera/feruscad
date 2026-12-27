//! Moves that keep every angle

use feruscad_kernel::{Affine, V3};

/// How far the three axes of a map may be from square and from one length, for their length
const SLACK: f64 = 1e-9;

/// A move, a turn, a mirror, one factor for all sizes, or several of them
///
/// It takes a circle to a circle, so a hole stays a round hole and a box stays a box
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Similarity {
    map: Affine,
    scale: f64,
}

impl Similarity {
    /// Leaves everything as it is
    pub const NONE: Self = Self {
        map: Affine::IDENTITY,
        scale: 1.0,
    };

    /// Proves that a map keeps all angles. None for one that stretches or shears
    pub fn new(map: Affine) -> Option<Self> {
        let Affine { x, y, z, origin } = map;
        let scale = x.len();
        let is_even = |a: V3| (a.len() - scale).abs() <= SLACK * scale;
        let is_square = |a: V3, b: V3| a.dot(b).abs() <= SLACK * scale * scale;
        let is_known = scale.is_finite() && scale > 0.0 && origin.is_finite();
        let keeps_angles =
            is_even(y) && is_even(z) && is_square(x, y) && is_square(y, z) && is_square(z, x);
        (is_known && keeps_angles).then_some(Self {
            map,
            // a turn has no size, and rounding must not give it one
            scale: if (scale - 1.0).abs() <= SLACK {
                1.0
            } else {
                scale
            },
        })
    }

    /// The map of all points
    pub fn map(self) -> Affine {
        self.map
    }

    /// How many times as large everything gets
    pub fn scale(self) -> f64 {
        self.scale
    }

    /// Whether left and right change places
    pub fn mirrors(self) -> bool {
        self.map.mirrors()
    }

    /// This one first, and then another one
    #[must_use]
    pub fn then(self, next: Self) -> Self {
        Self {
            map: self.map.then(next.map),
            scale: self.scale * next.scale,
        }
    }
}
