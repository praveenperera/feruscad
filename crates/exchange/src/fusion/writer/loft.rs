//! The step that fills the space between two parallel sketches with straight walls

use eyre::{Result, bail, ensure};
use feruscad_files::parametric::Boolean;

use super::{BodyId, Curve, Recipe, SPECK, Sketch, SketchId, Stated, Step};

/// The form of a region that a loft goes through
#[derive(Debug, PartialEq, Eq)]
enum Form {
    /// A loop of this many lines
    Lines(usize),
    /// One circle
    Circle,
}

impl Form {
    fn of(sketch: &Sketch) -> Result<Self> {
        let curves = sketch.curves().filter(|(id, _)| !sketch.is_guide(*id));
        let curves: Vec<Curve> = curves.map(|(_, curve)| curve).collect();
        if let [Curve::Circle { .. }] = curves[..] {
            return Ok(Self::Circle);
        }
        if !curves
            .iter()
            .all(|curve| matches!(curve, Curve::Line { .. }))
        {
            bail!("a loft goes between loops of straight sides, or between two circles");
        }
        Ok(Self::Lines(curves.len()))
    }
}

impl Recipe {
    /// Fills the space between the regions of two sketches on different levels, and uses that on a
    /// body as the next step
    pub fn lofted(&mut self, body: BodyId, sections: [SketchId; 2], op: Boolean) -> Result<()> {
        self.present(body)?;
        let [low, high] = sections.map(|id| Form::of(self.sketch_of(id)));
        let (low, high) = (low?, high?);
        ensure!(low == high, "a loft goes from {low:?} to {high:?}");
        let [low, high] = sections.map(|id| self.plane_of(id).map_or(0.0, Stated::value));
        ensure!(
            (low - high).abs() > SPECK,
            "a loft goes from a sketch to another one on the same level"
        );
        self.add(Step::Loft { body, sections, op });
        Ok(())
    }
}
