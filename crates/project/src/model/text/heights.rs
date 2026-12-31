//! Height maps of textures.
use super::*;
use feruscad_files::parametric::surface_detail::{HeightRows, HeightScale, PlannedHeightMap};

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum HeightMapText {
    /// Rows of plain numbers, all on one line as a picture has very many
    Fixed(Box<RawValue>),
    Driven {
        rows: Vec<Vec<FormulaText>>,
        scale: HeightScale,
    },
}

fn packed(value: &impl Serialize) -> Written<Box<RawValue>> {
    to_raw_value(value).map_err(|e| NotPortable::Text(e.to_string()))
}

fn unpacked<T: serde::de::DeserializeOwned>(raw: &RawValue) -> Read<T> {
    serde_json::from_str(raw.get()).map_err(|e| ModelReadError::Text(e.to_string()))
}

impl HeightMapText {
    pub(super) fn of(own: &PlannedHeightMap) -> Written<Self> {
        Ok(match own.rows() {
            HeightRows::Fixed(map) => {
                let rows: Vec<_> = (0..map.rows()).map(|row| map.row(row)).collect();
                Self::Fixed(packed(&rows)?)
            }
            HeightRows::Driven(rows, scale) => Self::Driven {
                rows: each(rows, |row| each(row, FormulaText::of))?,
                scale,
            },
        })
    }

    pub(super) fn map(self) -> Read<PlannedHeightMap> {
        match self {
            Self::Fixed(raw) => {
                let rows: Vec<Vec<f64>> = unpacked(&raw)?;
                PlannedHeightMap::fixed(&rows, HeightScale::Unit)
            }
            Self::Driven { rows, scale } => {
                let rows = each(rows, |row| each(row, |f| f.formula()))?;
                PlannedHeightMap::driven(rows, scale)
            }
        }
        .map_err(|e| ModelReadError::Text(e.to_string()))
    }
}
