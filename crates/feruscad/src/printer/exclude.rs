//! Rectangles of a bed that nothing may print on

use std::fmt;

use feruscad_kernel::v2;
use feruscad_units::Length;

use super::{Bed, Patch};
use crate::digest::{Digested, Digester};
use crate::fault::{Fault, FaultCode, Result};
use crate::text::plain;

/// The most blocked areas of a printer
pub(super) const MOST_AREAS: usize = 32;

/// What a fault is about
pub(super) const SUBJECT: &str = "blocked bed area";

/// A rectangle of the bed that nothing may print on, such as where a printer cuts its filament
///
/// It is measured from the front left corner of the bed, as slicers do: x goes to the right and y to
/// the back. The plates keep parts out of it, with the brims and supports that they ask for, and the
/// check of the bed refuses a part that reaches into it.
/// [`Printer::with_blocked_areas`](super::Printer::with_blocked_areas) knows the bed, and refuses an
/// area that is not on it
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockedArea {
    x: [Length; 2],
    y: [Length; 2],
}

impl BlockedArea {
    /// An area from the first to the second distance from the left edge, and from the front edge
    ///
    /// ```
    /// use feruscad::{BlockedArea, mm};
    ///
    /// # fn main() -> feruscad::Result<()> {
    /// let corner = BlockedArea::new([mm(0.0), mm(18.0)], [mm(0.0), mm(28.0)])?;
    /// assert_eq!(corner.y(), [mm(0.0), mm(28.0)]);
    /// assert!(BlockedArea::new([mm(18.0), mm(0.0)], [mm(0.0), mm(28.0)]).is_err());
    /// # Ok(())
    /// # }
    /// ```
    pub fn new(x: [Length; 2], y: [Length; 2]) -> Result<Self> {
        let span = |axis: &str, [low, high]: [Length; 2]| {
            let reason = if !(low.in_mm().is_finite() && high.in_mm().is_finite()) {
                format!("its {axis} is no number")
            } else if low < Length::ZERO {
                format!(
                    "its {axis} begins at {}, before the edge of the bed",
                    told(low)
                )
            } else if low >= high {
                format!(
                    "its {axis} goes from {} to {}, and the second has to be larger",
                    told(low),
                    told(high)
                )
            } else {
                // no value is a zero below zero
                return Ok([low, high].map(|own| Length::mm(own.in_mm() + 0.0)));
            };
            Err(Fault::new(FaultCode::OutOfRange, SUBJECT, reason))
        };
        Ok(Self {
            x: span("x", x)?,
            y: span("y", y)?,
        })
    }

    /// Where it begins and ends, from the left edge of the bed
    pub fn x(self) -> [Length; 2] {
        self.x
    }

    /// Where it begins and ends, from the front edge of the bed
    pub fn y(self) -> [Length; 2] {
        self.y
    }

    /// Each distance by its name in a profile
    pub(super) fn named(self) -> [(&'static str, Length); 4] {
        let Self {
            x: [min_x, max_x],
            y: [min_y, max_y],
        } = self;
        [
            ("min_x", min_x),
            ("max_x", max_x),
            ("min_y", min_y),
            ("max_y", max_y),
        ]
    }

    /// Refuses an area that is not on a bed as a whole
    pub(super) fn check(self, bed: Bed) -> Result<()> {
        for (axis, [_, high], size, along) in [
            ("x", self.x, bed.width, "wide"),
            ("y", self.y, bed.depth, "deep"),
        ] {
            if high > size {
                let reason = format!(
                    "its {axis} ends at {}, on a bed that is {} {along}",
                    told(high),
                    told(size)
                );
                let fault = Fault::new(FaultCode::OutOfRange, SUBJECT, reason);
                return Err(fault.measured(high, size));
            }
        }
        Ok(())
    }

    /// The same rectangle with the middle of the bed at x = y = 0, as the plates have it
    pub(super) fn on(self, bed: Bed) -> Patch {
        let (left, front) = (bed.width.in_mm() / -2.0, bed.depth.in_mm() / -2.0);
        let [x, y] = [self.x, self.y].map(|own| own.map(Length::in_mm));
        Patch {
            low: v2(left + x[0], front + y[0]),
            high: v2(left + x[1], front + y[1]),
        }
    }
}

/// Such as `0 to 18 mm from the left and 0 to 28 mm from the front`
impl fmt::Display for BlockedArea {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [min_x, max_x, min_y, max_y] = self.named().map(|(_, own)| plain(own.in_mm()));
        write!(
            f,
            "{min_x} to {max_x} mm from the left and {min_y} to {max_y} mm from the front"
        )
    }
}

fn told(length: Length) -> String {
    format!("{} mm", plain(length.in_mm()))
}

impl Digested for BlockedArea {
    fn digest_into(&self, d: &mut Digester) {
        let Self { x, y } = self;
        d.all(&[x, y]);
    }
}
