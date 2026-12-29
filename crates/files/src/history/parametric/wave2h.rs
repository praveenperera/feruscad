use super::*;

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

pub(super) fn relief_formulas<'a>(
    heights: &'a mut [Vec<Formula>],
    width: &'a mut Option<Formula>,
    depth: &'a mut Option<Formula>,
    scale_z: &'a mut Formula,
    base: &'a mut Formula,
) -> impl Iterator<Item = &'a mut Formula> {
    heights
        .iter_mut()
        .flatten()
        .chain(width)
        .chain(depth)
        .chain([scale_z, base])
}

pub(super) fn check_relief(
    model: &ModelParts,
    name: &Key,
    heights: &[Vec<Formula>],
    width: &Option<Formula>,
    depth: &Option<Formula>,
    scale_z: &Formula,
    base: &Formula,
) -> Result<(), ModelError> {
    let bad = |why| ModelError::InvalidShape {
        feature: name.clone(),
        why,
    };
    if heights.len() < 2
        || heights[0].len() < 2
        || heights.iter().any(|row| row.len() != heights[0].len())
    {
        return Err(bad(
            "relief needs a rectangular grid of at least two rows and columns",
        ));
    }
    for row in heights {
        model.check_sizes(name.as_str(), lengths("height", row).collect())?;
    }
    for f in width.iter().chain(depth).chain([base]) {
        model.check_sizes(name.as_str(), vec![Sized::positive("relief size", f)])?;
    }
    if model
        .parameters
        .as_kind(scale_z, Dimension::NONE)
        .map_err(|why| formula_error(name.as_str(), why))?
        == 0.
    {
        return Err(bad("zero relief scale"));
    }
    Ok(())
}

impl Build<'_> {
    pub(super) fn sampling(&self, s: &PlannedSampling) -> Result<k::Sampling, RebuildError> {
        s.resolve(self.parameters, self.step.name)
            .map_err(|e| self.failure(e))
    }
    pub(super) fn lattice(
        &self,
        kind: PlannedLattice,
        period: &Formula,
        wall: &Formula,
    ) -> Result<k::Implicit, RebuildError> {
        let bad = |e| self.failure(e);
        let pitch = k::Graded::constant(self.value(period)?).map_err(bad)?;
        let wall = k::LatticeWall::mm(self.value(wall)?).map_err(bad)?;
        k::Implicit::lattice(kind, &pitch, &wall).map_err(bad)
    }
    pub(super) fn relief(
        &self,
        heights: &[Vec<Formula>],
        width: &Option<Formula>,
        depth: &Option<Formula>,
        scale_z: &Formula,
        base: &Formula,
    ) -> Result<Solid, RebuildError> {
        let rows = heights
            .iter()
            .map(|row| row.iter().map(|z| self.value(z)).collect())
            .collect::<Result<Vec<Vec<_>>, _>>()?;
        let options = k::ReliefOptions {
            width: width.as_ref().map(|f| self.value(f)).transpose()?,
            depth: depth.as_ref().map(|f| self.value(f)).transpose()?,
            scale_z: self.value(scale_z)?,
            base: self.value(base)?,
        };
        k::relief(&rows, options).map_err(|e| self.failure(e))
    }
}
