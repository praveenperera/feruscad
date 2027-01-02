//! Parts that the source makes from worms, plain shapes, motions and combinations

use eyre::Report;
use feruscad_files::parametric::{ParametricModel, SolidRecipe};
use feruscad_kernel::Solid;

use super::FusionEditability::EditableHistory;
use super::model::{Loose, Names, Relation, SolidSteps, Translated};
use super::recipe::Recipe;
use super::write;
use super::{
    Error, Failure, FusionExport, domain, evidence, finish, name_refusal, parameter, resolved,
};
use crate::{Origin, Outcome, Transfer};

/// A part whose only body is a recipe of solid operations
pub struct Solids<'a> {
    pub model: &'a ParametricModel,
    /// The parameters that the file can have, or nothing for those of the part alone
    pub names: Option<&'a Names>,
    pub source: &'a SolidRecipe,
}

/// Why a part of solid operations does not become a file with its steps
pub enum NoSteps {
    /// The steps ask for something that Fusion or this writer does not have
    Refused(Vec<Transfer>),
    /// The writer broke a promise of its own, which ends the export
    Fault(Error),
}

impl Solids<'_> {
    /// The part with all of its steps, which have to give the solid of the source
    pub fn history(&self, solid: &Solid) -> Result<(FusionExport, Recipe), NoSteps> {
        let steps = SolidSteps::read(self.model, self.source);
        let steps = steps.map_err(|error| NoSteps::Refused(self.refused(&error)))?;
        let loose = steps.loose_sketches();
        let loose = loose.iter().map(Loose::transfer);
        match self.written(&steps, solid) {
            Ok((mut out, recipe)) => {
                out.transfers.extend(loose);
                Ok((out, recipe))
            }
            Err(Failure::Refused(error)) => {
                let reasons = loose.chain(self.refused(&error));
                Err(NoSteps::Refused(reasons.collect()))
            }
            Err(Failure::Fault(error)) => Err(NoSteps::Fault(error)),
        }
    }

    fn written(
        &self,
        steps: &SolidSteps<'_>,
        solid: &Solid,
    ) -> Result<(FusionExport, Recipe), Failure> {
        let names = match self.names {
            Some(names) => names,
            None => &steps.names(),
        };
        let Translated {
            recipe,
            milestones,
            assumptions,
            relations,
        } = steps.translate(names, solid).map_err(Failure::Refused)?;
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

    fn items(&self, recipe: &Recipe, relations: &[Relation]) -> Vec<Transfer> {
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
        items.extend(Relation::transfers(relations));
        for (name, _) in self.model.parameters().formulas() {
            let own = recipe.parameter(name.as_str());
            let own = own.map(|id| recipe.named(id).name());
            parameter(&mut items, name, own, false);
        }
        items
    }

    /// Why no steps of a file make the part
    fn refused(&self, error: &Report) -> Vec<Transfer> {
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
