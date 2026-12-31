//! The cells that a solid is sampled in.
use super::*;

/// The size of a grid of cells.
#[derive(Clone, Debug, PartialEq)]
pub enum PlannedSampling {
    /// Cells of one size.
    Cell {
        /// The edge of a cell.
        size: Formula,
        /// Empty cells around the solid.
        padding: Option<Formula>,
    },
    /// A number of cells across the solid.
    Across {
        /// How many.
        cells: Formula,
        /// Empty cells around the solid.
        padding: Option<Formula>,
    },
}

impl PlannedSampling {
    pub(super) fn formulas_mut(&mut self) -> impl Iterator<Item = &mut Formula> {
        match self {
            Self::Cell { size, padding }
            | Self::Across {
                cells: size,
                padding,
            } => std::iter::once(size).chain(padding),
        }
    }

    pub(super) fn resolve(&self, p: &Parameters, name: &Key) -> Result<k::Sampling, ModelError> {
        let formula = |why| formula_error(name.as_str(), why);
        let count = |f| {
            p.integer(f, 1..=k::MOST_SAMPLES as i32)
                .map(|v| v as usize)
                .map_err(formula)
        };
        let bad = |_| ModelError::InvalidShape {
            feature: name.clone(),
            why: "invalid voxel sampling",
        };
        let (detail, padding) = match self {
            Self::Cell { size, padding } => (
                k::Sampling::cell(p.as_kind(size, Dimension::LENGTH).map_err(formula)?),
                padding,
            ),
            Self::Across { cells, padding } => (k::Sampling::across(count(cells)?), padding),
        };
        let sampling = detail.map_err(bad)?;
        match padding {
            Some(n) => sampling.padded(count(n)?).map_err(bad),
            None => Ok(sampling),
        }
    }
}
