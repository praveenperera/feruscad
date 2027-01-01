//! The links of a loft

use eyre::{Result, ensure};
use feruscad_files::parametric::Boolean;
use feruscad_kernel::Tolerance;

use super::super::super::{
    build::pairs,
    recipe::{BodyId, CurveId, SketchId},
    structure::design::loft::Stated,
    write::{curve_numbers, joining},
};
use super::Scope;

impl Scope<'_> {
    /// A solid loft with free ends between the regions of two sketches, each of whose walls joins the
    /// same two curves as in the engine
    pub(super) fn loft(&self, body: BodyId, sections: [SketchId; 2], op: Boolean) -> Result<()> {
        let (found, mut rest) = Stated::of(self.segment, self.feature)?;
        self.body(&mut rest, body)?;
        ensure!(
            found.op == joining(op).feature_word(),
            "the loft does something else with its material"
        );
        let pairs = pairs(self.recipe, sections, Tolerance::STANDARD)?;
        ensure!(
            found.walls.len() == pairs.len(),
            "the loft has {} walls for {} curves",
            found.walls.len(),
            pairs.len()
        );
        for (end, (region, id)) in found.regions.iter().zip(sections).enumerate() {
            let drawn = self.drawn(id)?;
            ensure!(
                region.container == drawn.container(),
                "a loft goes through the region of another sketch"
            );
            let wanted: Vec<CurveId> = pairs.iter().map(|pair| pair[end]).collect();
            let wanted = curve_numbers(self.recipe, id, &drawn, &wanted)?;
            ensure!(
                region.around == wanted && found.walls.iter().map(|wall| wall[end]).eq(wanted),
                "the walls of a loft join other curves"
            );
        }
        Ok(())
    }
}
