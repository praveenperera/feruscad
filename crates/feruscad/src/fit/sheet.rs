//! A gap in a file for people, which has both of its numbers and how the walls meet

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use super::{DesignedFit, DesignedGap, GapBasis};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sheet {
    per_side_mm: f64,
    total_mm: f64,
    basis: GapBasis,
    designed: DesignedFit,
}

impl From<DesignedGap> for Sheet {
    fn from(gap: DesignedGap) -> Self {
        Self {
            per_side_mm: gap.per_side_mm(),
            total_mm: gap.total_mm(),
            basis: gap.basis(),
            designed: gap.designed(),
        }
    }
}

pub(crate) fn serialize<S: Serializer>(
    gap: &DesignedGap,
    to: S,
) -> std::result::Result<S::Ok, S::Error> {
    Sheet::from(*gap).serialize(to)
}

/// Refuses a sheet whose numbers do not go together, as somebody changed one of them then
pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
    from: D,
) -> std::result::Result<DesignedGap, D::Error> {
    let own = Sheet::deserialize(from)?;
    let value = match own.basis {
        GapBasis::PerSide => own.per_side_mm,
        GapBasis::Total => own.total_mm,
    };
    let gap = DesignedGap::new(value, own.basis).map_err(de::Error::custom)?;
    let is_same = |a: f64, b: f64| (a - b).abs() < 0.25e-6;
    if !is_same(gap.per_side_mm(), own.per_side_mm)
        || !is_same(gap.total_mm(), own.total_mm)
        || gap.designed() != own.designed
    {
        return Err(de::Error::custom(format!(
            "a gap of {gap} does not go with the other numbers beside it"
        )));
    }
    Ok(gap)
}
