//! Height maps of textures.

use feruscad_files::parametric::surface_detail::{HeightRows, HeightScale, PlannedHeightMap};

use super::*;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum HeightMapText {
    /// Rows of plain numbers, all on one line as a picture has very many
    Fixed(Unread),
    Driven {
        rows: Vec<Vec<FormulaText>>,
        scale: HeightScale,
    },
}

impl Text for HeightMapText {
    type Own = PlannedHeightMap;

    fn of(own: &PlannedHeightMap, room: Room) -> Written<Self> {
        Ok(match own.rows() {
            HeightRows::Fixed(map) => {
                let rows: Vec<_> = (0..map.rows()).map(|row| map.row(row)).collect();
                Self::Fixed(Unread::of(&rows)?)
            }
            HeightRows::Driven(rows, scale) => Self::Driven {
                rows: each(rows, room)?,
                scale,
            },
        })
    }
    fn own(self, room: Room) -> Read<PlannedHeightMap> {
        match self {
            Self::Fixed(rows) => {
                PlannedHeightMap::fixed(&rows.read::<Vec<Vec<f64>>>()?, HeightScale::Unit)
            }
            Self::Driven { rows, scale } => PlannedHeightMap::driven(rows.own(room)?, scale),
        }
        .map_err(|e| ModelReadError::Text(e.to_string()))
    }
}
