//! The links of a loft

use eyre::{OptionExt, Result, ensure};
use feruscad_files::parametric::Boolean;
use feruscad_kernel::Tolerance;

use super::super::super::{
    build::pairs,
    recipe::{CurveId, SketchId, Step},
    structure::{
        design::{Design, SKETCH, Sketch, loft::Stated},
        tables::{Table, Timeline},
    },
    write::joining,
};
use super::Scope;

impl Scope<'_> {
    /// A solid loft with free ends between the regions of two sketches, each of whose walls joins the
    /// same two curves as in the engine
    pub(super) fn loft(&self, sections: [SketchId; 2], op: Boolean) -> Result<()> {
        let found = Stated::of(self.segment, self.feature)?;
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
            let item = self.segment.get(self.item_of(id)?)?;
            ensure!(
                item.names(region.container),
                "a loft goes through the region of another sketch"
            );
            let sketch = Design::sketch(self.segment, item)?;
            let wanted = pairs.iter().map(|pair| number(&sketch, pair[end]));
            let wanted: Vec<u64> = wanted.collect::<Result<_>>()?;
            ensure!(
                region.around == wanted && found.walls.iter().map(|wall| wall[end]).eq(wanted),
                "the walls of a loft join other curves"
            );
        }
        Ok(())
    }

    /// The item of a sketch, which has its place among the sketches of the timeline
    fn item_of(&self, sketch: SketchId) -> Result<u64> {
        let (_, mut timeline): (u64, Timeline) = Table::of(self.segment)?;
        let mut items = Vec::new();
        for &id in timeline.items().iter() {
            if self.segment.type_of(self.segment.get(id)?).guid == SKETCH {
                items.push(id);
            }
        }
        let drawn = self.recipe.steps().filter_map(|step| match step {
            Step::Sketch(id) => Some(*id),
            _ => None,
        });
        let mut found = drawn.zip(items).filter(|(id, _)| *id == sketch);
        Ok(found.next().ok_or_eyre("the file lacks a sketch")?.1)
    }
}

/// The lasting number of a curve
fn number(sketch: &Sketch, curve: CurveId) -> Result<u64> {
    let found = sketch.curves.get(curve.index());
    Ok(found.ok_or_eyre("the file lacks a curve")?.id)
}
