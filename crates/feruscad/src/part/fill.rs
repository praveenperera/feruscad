//! How much plastic the slicer puts into a part

use crate::digest::{Digested, Digester};
use crate::fault::{Fault, FaultCode, Result};

/// How many loops the slicer prints along each wall of a part, from 1 to 100
///
/// A part that bends or carries a load gets most of its strength from them
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WallLoops(u8);

impl WallLoops {
    const MOST: u8 = 100;

    /// Refuses none, and more than 100
    pub fn new(count: usize) -> Result<Self> {
        match u8::try_from(count) {
            Ok(own @ 1..=Self::MOST) => Ok(Self(own)),
            _ => {
                let reason = format!("a part has 1 to {} wall loops, and not {count}", Self::MOST);
                Err(Fault::new(FaultCode::OutOfRange, "walls", reason))
            }
        }
    }

    /// How many there are
    pub fn get(self) -> u8 {
        self.0
    }
}

/// How dense the sparse infill of a part is, in whole percent from 0 to 100
///
/// 0 leaves the inside empty, and 100 fills it
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Infill(u8);

impl Infill {
    const MOST: u8 = 100;

    /// Takes 15 for 15%. Refuses more than 100
    pub fn percent(percent: usize) -> Result<Self> {
        match u8::try_from(percent) {
            Ok(own @ 0..=Self::MOST) => Ok(Self(own)),
            _ => {
                let reason = format!("infill is 0 to {} percent, and not {percent}", Self::MOST);
                Err(Fault::new(FaultCode::OutOfRange, "infill", reason))
            }
        }
    }

    /// The same number, such as 15 for 15%
    pub fn in_percent(self) -> u8 {
        self.0
    }
}

impl Digested for WallLoops {
    fn digest_into(&self, d: &mut Digester) {
        d.count(self.0.into());
    }
}

impl Digested for Infill {
    fn digest_into(&self, d: &mut Digester) {
        d.count(self.0.into());
    }
}
