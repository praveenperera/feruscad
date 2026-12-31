//! The units of a file, which each list of shapes names for itself

use std::f64::consts::PI;

use super::book::{Book, Id};
use super::scan::Value;
use crate::error::{
    ImportError,
    ImportErrorKind::{BadUnit, Cycle},
};

/// Units that count in other units, inside each other
const MOST_STEPS: usize = 8;
/// Degrees of the angle whose arc is as long as its radius
const RADIAN: f64 = 180.0 / PI;
/// Allow decimal rounding well below the 2e-6 gap between international and US survey feet.
const SCALE_REL_TOLERANCE: f64 = 1e-8;

/// What turns the numbers of a file into millimeters and degrees
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Units {
    /// Millimeters in one unit of length
    pub(super) scale: f64,
    /// Degrees in one unit of angle
    pub(super) angle: f64,
}

enum Unit {
    /// In millimeters
    Length(f64),
    /// In degrees
    Angle(f64),
    Other,
}

#[derive(Clone, Copy)]
enum Quantity {
    Length,
    Angle,
}

impl Book<'_> {
    pub(super) fn no_unit(&self, id: Id) -> ImportError {
        self.fault(id, BadUnit)
    }

    /// Millimeters and degrees in the units of a context, or `None` when it has no length
    ///
    /// The format has no angle without a unit, and radians are what programs mean that name none
    pub(super) fn units(&self, context: Id) -> Result<Option<Units>, ImportError> {
        let (mut length, mut angle) = (None, None);
        for r in self.records(context)? {
            if r.word() != "GLOBAL_UNIT_ASSIGNED_CONTEXT" {
                continue;
            }
            for id in r.ids(0)? {
                let (declared, size) = match self.unit(id)? {
                    Unit::Length(size) => (&mut length, size),
                    Unit::Angle(size) => (&mut angle, size),
                    Unit::Other => continue,
                };
                // min and max would silently discard a NaN from a conversion chain.
                if size.is_nan() {
                    return Err(self.no_unit(context));
                }
                // Adjacent scales may agree even when the extremes disagree.
                let (low, high) = declared.get_or_insert((size, size));
                *low = low.min(size);
                *high = high.max(size);
                let tolerance = SCALE_REL_TOLERANCE * *high;
                if *low < *high && (!high.is_finite() || *high - *low > tolerance) {
                    return Err(self.no_unit(context));
                }
            }
        }
        // Use the smallest declared scale regardless of order, but check both ends.
        let Some((scale, max_scale)) = length else {
            return Ok(None);
        };
        let (angle, max_angle) = angle.unwrap_or((RADIAN, RADIAN));
        if scale > 1e-9 && max_scale < 1e9 && angle > 0.0 && max_angle < 1e9 {
            Ok(Some(Units { scale, angle }))
        } else {
            Err(self.no_unit(context))
        }
    }

    fn unit(&self, id: Id) -> Result<Unit, ImportError> {
        let words = self.records(id)?;
        let is = |word| words.iter().any(|r| r.word() == word);
        Ok(if is("PLANE_ANGLE_UNIT") {
            Unit::Angle(self.size(id, Quantity::Angle, 0)?)
        } else if is("LENGTH_UNIT") {
            Unit::Length(self.size(id, Quantity::Length, 0)?)
        } else {
            Unit::Other
        })
    }

    /// How large a unit is, in millimeters or degrees
    fn size(&self, id: Id, quantity: Quantity, depth: usize) -> Result<f64, ImportError> {
        if depth > MOST_STEPS {
            return Err(self.fault(id, Cycle));
        }
        for r in self.records(id)? {
            match r.word() {
                // so many of another unit
                "CONVERSION_BASED_UNIT" => {
                    for m in self.records(r.id(1)?)? {
                        if let (2.., Some(x)) = (m.values().len(), m.values()[0].real()) {
                            return Ok(x * self.size(m.id(1)?, quantity, depth + 1)?);
                        }
                    }
                }
                "SI_UNIT" => {
                    let base = match quantity {
                        Quantity::Length => "METRE",
                        Quantity::Angle => "RADIAN",
                    };
                    if !matches!(r.values().get(1), Some(Value::Flag(word)) if *word == base) {
                        return Err(r.fault(BadUnit));
                    }
                    let prefix = match r.values().first() {
                        Some(Value::Flag(prefix)) => prefix,
                        _ => "",
                    };
                    return match (quantity, prefix) {
                        (Quantity::Angle, "") => Ok(RADIAN),
                        (Quantity::Length, "") => Ok(1000.0),
                        (Quantity::Length, "MILLI") => Ok(1.0),
                        (Quantity::Length, "CENTI") => Ok(10.0),
                        (Quantity::Length, "DECI") => Ok(100.0),
                        (Quantity::Length, "MICRO") => Ok(0.001),
                        (Quantity::Length, "NANO") => Ok(0.000_001),
                        (Quantity::Length, "KILO") => Ok(1_000_000.0),
                        _ => Err(r.fault(BadUnit)),
                    };
                }
                _ => {}
            }
        }
        Err(self.no_unit(id))
    }
}
