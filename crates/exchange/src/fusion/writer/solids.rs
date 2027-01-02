//! Parts that the source makes from worms, plain shapes, motions and combinations

use eyre::Report;
use feruscad_files::parametric::{ParametricModel, SolidRecipe};
use feruscad_kernel::Solid;

use super::FusionEditability::EditableHistory;
use super::recipe::Recipe;
use super::write;
use super::{
    Failure, FusionExport, domain, evidence, finish, model, name_refusal, parameter, resolved,
};
use crate::{Origin, Outcome, Transfer};

/// A part whose only body is a recipe of solid operations
pub struct Solids<'a> {
    pub model: &'a ParametricModel,
    pub source: &'a SolidRecipe,
}

impl Solids<'_> {
    /// The part with all of its steps, which have to give the solid of the source
    pub fn history(&self, solid: &Solid) -> Result<(FusionExport, Recipe), Failure> {
        let model::Translated {
            recipe,
            milestones,
            assumptions,
            relations,
        } = model::translate_solids(self.model, self.source, solid).map_err(Failure::Refused)?;
        let (written, body) = write::write(&recipe, &milestones)?;
        let mut items = self.items(&recipe, &relations);
        items.extend(assumptions);
        resolved(&recipe, &mut items);
        items.extend(domain::limits(recipe.equations(), &recipe));
        let bodies = std::slice::from_ref(&body);
        let out = finish(written, bodies, Some(&recipe), EditableHistory, items)
            .map_err(Failure::Fault)?;
        Ok((out, recipe))
    }

    fn items(&self, recipe: &Recipe, relations: &[model::Relation]) -> Vec<Transfer> {
        let later = self.source.then.iter().map(|(name, _)| name);
        let steps = std::iter::once(&self.source.name).chain(later);
        let translated = |item: &str, property, origin, reason| {
            evidence(item, property, origin, Outcome::Translated, reason)
        };
        let mut items: Vec<_> = steps
            .map(|name| {
                translated(
                    name.as_str(),
                    "feature",
                    Origin::Authored,
                    "resolved_feature",
                )
            })
            .collect();
        items.extend(model::Relation::transfers(relations));
        for (name, _) in self.model.parameters().formulas() {
            let own = recipe.parameter(name.as_str());
            let own = own.map(|id| recipe.named(id).name());
            parameter(&mut items, name, own, false);
        }
        items
    }

    /// Why no steps of a file make the part
    pub fn refused(&self, error: &Report) -> Vec<Transfer> {
        let own = evidence(
            self.source.name.as_str(),
            "history",
            Origin::Authored,
            Outcome::Unsupported,
            "replay_refused",
        );
        let own = own.detail(format!("{error:#}"));
        std::iter::once(own).chain(name_refusal(error)).collect()
    }
}
