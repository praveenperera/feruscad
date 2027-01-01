//! A loft, as the format library reads it

use std::collections::BTreeSet;

use cadmpeg_ir::{
    CadIr,
    design::{
        dimension::Dimension,
        ids::{SketchEntityId, SketchId as DecodedId},
        ops::swept::{Loft, Section, SectionForm},
        options::{Boolean, BooleanOp, SectionCondition},
        selection::PickTarget,
    },
};
use feruscad_files::parametric::Boolean as Operation;

use super::super::recipe::{Recipe, SketchId, Stated};
use super::{is_drawn, is_joining, lies_at, picks};

/// A loft through two regions that nothing else shapes
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ReadLoft {
    op: BooleanOp,
    regions: [Region; 2],
}

/// The curves around a region without holes
#[derive(Clone, Debug, PartialEq)]
struct Region {
    sketch: DecodedId,
    around: BTreeSet<SketchEntityId>,
}

impl ReadLoft {
    /// Nothing for a loft with another number of sections, held ends, rails or a spine
    pub(super) fn of(loft: &Loft) -> Option<Self> {
        let Some(Boolean::Apply { op, .. }) = &loft.output.boolean else {
            return None;
        };
        let is_plain = loft.start.is_none()
            && loft.end.is_none()
            && loft.cross.is_empty()
            && loft.guides.is_empty()
            && loft.spine.is_none()
            && loft.shape.closed == Some(Dimension::Literal(false));
        let [from, to] = &loft.sections[..] else {
            return None;
        };
        let regions = [Region::of(from)?, Region::of(to)?];
        let op = op.clone();
        is_plain.then_some(Self { op, regions })
    }

    /// Whether it does the same with its material, and goes between the regions of two sketches at their
    /// levels
    ///
    /// The library sorts the curves of a region by name, so it cannot say which ones a wall joins. The
    /// links of the records do, which [`super::bindings`] follows
    pub(super) fn is_as_stated(
        &self,
        recipe: &Recipe,
        ir: &CadIr,
        sections: [SketchId; 2],
        op: Operation,
    ) -> bool {
        let is_there = |(region, id): (&Region, SketchId)| {
            let level = recipe.plane_of(id).map_or(0.0, Stated::value);
            let mut sketches = ir.design.sketches.iter();
            let found = sketches.find(|own| own.id == region.sketch);
            let sketch = recipe.sketch_of(id);
            let entities = ir.design.sketch_entities.iter();
            let around = entities.filter(|own| region.around.contains(&own.id));
            let around: Vec<_> = around.map(|own| &own.definition).collect();
            let curves = sketch.curves().filter(|(id, _)| !sketch.is_guide(*id));
            let curves: Vec<_> = curves.map(|(id, _)| id).collect();
            found.is_some_and(|own| lies_at(&own.plane, level))
                && around.len() == curves.len()
                && curves
                    .into_iter()
                    .all(|id| around.iter().any(|own| is_drawn(sketch, id, own)))
        };
        is_joining(op, &self.op) && self.regions.iter().zip(sections).all(is_there)
    }
}

impl Region {
    /// The region of a section with a free end
    fn of(section: &Section) -> Option<Self> {
        let is_free = matches!(
            section.condition,
            Some(SectionCondition::Free { support: None })
        );
        let SectionForm::Profile(profile) = &section.form else {
            return None;
        };
        let [one] = picks(&profile.picks)[..] else {
            return None;
        };
        let PickTarget::SketchRegion { sketch, region } = &one.target else {
            return None;
        };
        let around = region.outer.iter().map(|own| own.entity.clone());
        (is_free && region.holes.is_empty()).then(|| Self {
            sketch: sketch.clone(),
            around: around.collect(),
        })
    }
}
