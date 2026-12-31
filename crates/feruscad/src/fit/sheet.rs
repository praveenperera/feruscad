//! A gap in a file for people, which has both of its numbers and how the walls meet

use serde::{Serialize, Serializer};

use super::{DesignedFit, DesignedGap, GapBasis};

#[derive(Serialize)]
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
