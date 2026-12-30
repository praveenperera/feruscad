//! What counts as nothing in a design for Fusion, and the units of its files
//!
//! The source and the recipe have mm and degrees. A file has cm and radians

/// What counts as nothing between two values that are worked out in different ways: in mm, in degrees
/// or radians, or as a ratio. It is far above the noise of a computation and far below any size that
/// counts
pub const SPECK: f64 = 1e-6;

/// What counts as nothing between a surface of a file and one of the engine, in mm or as a sine. The
/// format library works some surfaces out again from their borders
pub const FLUSH: f64 = 1e-5;

/// How many mm a cm has
pub const CM: f64 = 10.0;

/// A length that knows its unit
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Length {
    mm: f64,
}

impl Length {
    /// A length of the design
    pub const fn mm(mm: f64) -> Self {
        Self { mm }
    }

    /// A length of the file
    pub const fn cm(cm: f64) -> Self {
        Self { mm: cm * CM }
    }

    /// Its value in the design
    pub const fn in_mm(self) -> f64 {
        self.mm
    }

    /// Its value in the file
    pub const fn in_cm(self) -> f64 {
        self.mm / CM
    }

    /// Whether another one is the same but for the noise of a computation
    pub fn is_same(self, other: Self) -> bool {
        (self.mm - other.mm).abs() < SPECK
    }
}

/// An angle that knows its unit
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Angle {
    degrees: f64,
}

impl Angle {
    /// An angle of the design
    pub const fn degrees(degrees: f64) -> Self {
        Self { degrees }
    }

    /// An angle of the file
    pub const fn radians(radians: f64) -> Self {
        Self {
            degrees: radians.to_degrees(),
        }
    }

    /// Its value in the design
    pub const fn in_degrees(self) -> f64 {
        self.degrees
    }

    /// Its value in the file
    pub const fn in_radians(self) -> f64 {
        self.degrees.to_radians()
    }
}

/// Whether two places of a file, in cm, are one
pub fn is_same_place(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(&a, &b)| Length::cm(a).is_same(Length::cm(b)))
}

#[cfg(test)]
mod tests {
    use super::{Angle, Length, SPECK, is_same_place};

    #[test]
    fn units_change_between_the_design_and_the_file() {
        assert_eq!(Length::cm(2.5), Length::mm(25.0));
        assert_eq!(Length::mm(25.0).in_cm(), 2.5);
        assert_eq!(Angle::radians(std::f64::consts::PI), Angle::degrees(180.0));
        assert!(!Length::mm(1.0).is_same(Length::mm(1.0 + 2.0 * SPECK)));
        // a place in cm has a tenth of the room of one in mm
        assert!(!is_same_place(&[1.0, 2.0], &[1.0, 2.0 + 2e-7]));
        assert!(is_same_place(&[1.0, 2.0], &[1.0, 2.0 + 0.5e-7]));
        assert!(!is_same_place(&[1.0], &[1.0, 2.0]));
        assert!(!Length::mm(f64::NAN).is_same(Length::mm(f64::NAN)));
    }
}
