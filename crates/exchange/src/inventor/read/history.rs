//! Stored record numbers are local to one design segment. Do not infer feature order

use super::{Reader, text};
use crate::inventor::{bytes::Id, class};
use eyre::{Result, bail, ensure};
use serde::Serialize;
use std::collections::BTreeMap;

/// Saved design records, independent of the imported B-Rep
#[derive(Debug, Default, Serialize)]
pub struct InventorHistory {
    /// Logical filename of this design
    pub document: String,
    /// Parameters in storage order with their original units
    pub parameters: Vec<InventorParameter>,
    /// Member references by sketch record number
    pub sketches: BTreeMap<usize, Vec<u32>>,
    /// Input slots by feature record number, including empty slots
    pub features: BTreeMap<usize, Vec<u32>>,
}

/// A stored value and its references, without equation evaluation
#[derive(Debug, Serialize)]
pub struct InventorParameter {
    /// Record number in this design
    pub record: usize,
    /// Name from the parameter record
    pub name: String,
    /// Reference to the unit expression
    pub unit_record: u32,
    /// Reference to the equation
    pub formula_record: u32,
    /// Both saved numbers in source units
    pub stored_values: [f64; 2],
}

#[derive(Clone, Copy)]
pub(super) enum DesignLayout {
    V15,
    V23,
    V25,
    V28,
}

impl DesignLayout {
    pub fn for_version(major: u8) -> Result<Self> {
        match major {
            15..=22 => Ok(Self::V15),
            23..=24 => Ok(Self::V23),
            25..=27 => Ok(Self::V25),
            28..=30 => Ok(Self::V28),
            _ => bail!("unknown design segment version {major}"),
        }
    }

    fn parameter_header(self) -> usize {
        match self {
            Self::V15 => 22,
            Self::V23 => 26,
            Self::V25 => 30,
            Self::V28 => 34,
        }
    }

    fn sketch_feature_prefix(self) -> usize {
        match self {
            Self::V15 | Self::V23 | Self::V25 => 30,
            Self::V28 => 34,
        }
    }
}

impl InventorHistory {
    pub(super) fn record(
        &mut self,
        record: usize,
        class: Id,
        data: &[u8],
        layout: DesignLayout,
    ) -> Result<()> {
        match class {
            class::PARAMETER => {
                let mut r = Reader::new(data);
                r.take(layout.parameter_header())?;
                let name = text(&mut r)?;
                ensure!(
                    !name.is_empty() && !name.chars().any(char::is_control),
                    "invalid parameter name"
                );
                r.take(4)?;
                let unit_record = r.u32()? & 0x7fff_ffff;
                let formula_record = r.u32()? & 0x7fff_ffff;
                let stored_values = [
                    f64::from_le_bytes(r.array()?),
                    f64::from_le_bytes(r.array()?),
                ];
                ensure!(
                    stored_values.iter().all(|n| n.is_finite()),
                    "invalid parameter value"
                );
                self.parameters.push(InventorParameter {
                    record,
                    name,
                    unit_record,
                    formula_record,
                    stored_values,
                });
            }
            class::SKETCH | class::FEATURE => {
                let mut r = Reader::new(data);
                r.take(layout.sketch_feature_prefix())?;
                let marker = r.u32()?;
                let n = r.count()?;
                let slots = if class == class::FEATURE {
                    ensure!(
                        marker == 0x3000_0002 && (n == 0 || r.count()? >= n),
                        "invalid feature list"
                    );
                    &mut self.features
                } else {
                    ensure!(marker == 0x3000_0008, "invalid sketch list");
                    &mut self.sketches
                };
                ensure!(n == 0 || r.u32()? == 0, "invalid slot header");
                let bytes = r.take(n.checked_mul(4).ok_or(crate::Refusal::LimitExceeded)?)?;
                slots.insert(
                    record,
                    bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|word| u32::from_le_bytes(*word) & 0x7fff_ffff)
                        .collect(),
                );
            }
            _ => {}
        }
        Ok(())
    }
}
