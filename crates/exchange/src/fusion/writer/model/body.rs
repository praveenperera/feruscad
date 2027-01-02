//! A body of plain features, with the checks that come before its first step is written

use std::borrow::Cow;
use std::collections::BTreeSet;

use eyre::{OptionExt, Result};
use feruscad_files::parametric::{
    Depth, Key, Origin, ParametricModel, PlannedBody, PlannedDrillHead, PlannedSketch, Rebuilt,
    RebuiltBody, Support, Work,
};
use feruscad_kernel::Solid;

use super::super::recipe::Source;
use super::grow::Drawn;
use super::loose::Loose;
use super::relations::{Fate, Kept, Relation};
use super::{Names, contract, preflight};

/// A body of plain features in the forms that its file needs
pub(in super::super) struct Body<'a> {
    /// As it was written, which still asks for lengths above 0
    source: Cow<'a, PlannedBody>,
    /// The plan that all writers share
    cuts: Cow<'a, PlannedBody>,
    /// That plan with the planes and the drills of the source
    plan: Cow<'a, PlannedBody>,
    built: Cow<'a, RebuiltBody>,
}

impl<'a> Body<'a> {
    /// The only body of a part, or nothing for a part of another form
    pub fn of(rebuilt: &'a Rebuilt, part: &Key) -> Option<Self> {
        let source = rebuilt.model().part(part)?.single_body()?;
        let (cuts, built) = rebuilt.extrusions(part)?;
        Some(Self {
            plan: with_through_drills(cuts.clone(), source),
            source: Cow::Borrowed(source),
            cuts,
            built,
        })
    }

    pub fn into_owned(self) -> Body<'static> {
        let owned = |own: Cow<'_, PlannedBody>| Cow::Owned(own.into_owned());
        Body {
            source: owned(self.source),
            cuts: owned(self.cuts),
            plan: owned(self.plan),
            built: Cow::Owned(self.built.into_owned()),
        }
    }

    pub fn plan(&self) -> &PlannedBody {
        &self.plan
    }

    pub fn built(&self) -> &RebuiltBody {
        &self.built
    }

    /// The parameters that its steps can read
    pub(super) fn parameters(&self) -> BTreeSet<Key> {
        &self.source.parameters() | &self.plan.parameters()
    }

    /// The names of a file with nothing but this body
    pub fn names(&self, model: &ParametricModel) -> Names {
        Names::behind(model, self.parameters())
    }

    /// What the source guarantees about the sizes of the body
    pub(super) fn facts(&self, model: &ParametricModel, names: &Names) -> Vec<contract::Fact> {
        contract::of_body(model, names, &self.source)
    }

    /// The steps to write, once it is known that the file can hold what they need. A stored block
    /// replaces the first `prefix` of them
    pub(super) fn chain(
        &self,
        model: &ParametricModel,
        prefix: usize,
        stage: Option<usize>,
    ) -> Result<Chain<'_>> {
        // a stored block already takes the place of every step that the first try refuses
        if prefix == 0 {
            preflight::steps(model, &self.cuts, &self.built)?;
        }
        preflight::sketch_rules(&self.source, prefix)?;
        Ok(Chain {
            plan: &self.plan,
            built: &self.built,
            prefix,
            stage,
        })
    }

    /// What became of the relations in its sketches, with the first `prefix` steps stored as a block
    pub(super) fn relations(&self, kept: &Kept, prefix: usize) -> Vec<Relation> {
        let members = self.plan.members().into_iter();
        let stored = members.filter(|own| own.stage < prefix);
        let stored: BTreeSet<_> = stored.map(|own| own.name).collect();
        let fate = |step, rule| {
            if stored.contains(step) {
                Fate::Stored
            } else {
                kept.fate(step, rule)
            }
        };
        let all = self.plan.constraints();
        all.map(|(step, origin, rule)| Relation {
            step: step.clone(),
            origin,
            fate: fate(step, rule),
        })
        .collect()
    }

    pub fn loose_sketches(&self) -> Vec<Loose> {
        Loose::all(&self.built.sketches)
    }

    /// The relations of a body without any step in the file
    pub fn stored_relations(&self) -> Vec<Relation> {
        self.relations(&Kept::default(), self.built.stage_count())
    }
}

/// Steps of a body with their solved stages, which passed the checks of their [`Body`]
pub(super) struct Chain<'a> {
    plan: &'a PlannedBody,
    built: &'a RebuiltBody,
    /// How many steps are stored as one block
    prefix: usize,
    /// The step of the part that needs the body as a tool, or nothing for the part itself
    stage: Option<usize>,
}

impl<'a> Chain<'a> {
    /// The steps of a tool that a step of this body makes. The checks of the body have seen them
    pub fn tool(&self, step: &Key, index: usize, plan: &'a PlannedBody) -> Result<Self> {
        let built = self.built.tool(step);
        Ok(Self {
            plan,
            built: built.ok_or_eyre("the tool was not rebuilt")?,
            prefix: 0,
            stage: Some(self.stage_of(index + 1)),
        })
    }

    pub fn plan(&self) -> &'a PlannedBody {
        self.plan
    }

    pub fn built(&self) -> &'a RebuiltBody {
        self.built
    }

    pub fn prefix(&self) -> usize {
        self.prefix
    }

    /// The stage of the part that a stage of these steps belongs to
    pub fn stage_of(&self, own: usize) -> usize {
        self.stage.unwrap_or(own)
    }

    pub fn source(&self, origin: Origin, own: usize) -> Source {
        Source {
            origin,
            stage: self.stage_of(own),
        }
    }

    pub fn drawn(&self, step: &'a Key, sketch: &'a PlannedSketch) -> Result<Drawn<'a>> {
        let mut sketches = self.built.sketches.iter();
        let state = sketches.find(|own| own.feature == *step);
        Ok(Drawn {
            source: step,
            step,
            state: state.ok_or_eyre("its sketch was not solved")?,
            sketch,
        })
    }

    pub fn solid(&self, stage: usize) -> Result<&'a Solid> {
        let solid = self.built.stage_solid(stage);
        solid
            .map(AsRef::as_ref)
            .ok_or_eyre("missing intermediate body")
    }
}

/// Preserve the author's plane and the two-sided reach of plain drills.
///
/// Such a drill cuts on both sides of its mouth. The plan that all writers share has a pocket from
/// the mouth instead when the stock lies below it now, but an edit can raise the stock above it
fn with_through_drills<'a>(
    mut plan: Cow<'a, PlannedBody>,
    source: &PlannedBody,
) -> Cow<'a, PlannedBody> {
    for (index, step) in source.then.iter().enumerate() {
        if let Work::Pocket {
            on: on @ Support::Plane(_),
            ..
        } = &step.work
            && matches!(
                plan.then[index].work,
                Work::Pocket {
                    on: Support::Face(_),
                    ..
                }
            )
            && let Work::Pocket { on: target, .. } = &mut plan.to_mut().then[index].work
        {
            *target = on.clone();
        }
        if let Work::Pocket {
            depth:
                drill @ Depth::Drill {
                    depth: None,
                    head: PlannedDrillHead::Plain,
                },
            ..
        } = &step.work
            && matches!(&plan.then[index].work, Work::Pocket { depth, .. } if depth != drill)
            && let Work::Pocket { depth, .. } = &mut plan.to_mut().then[index].work
        {
            *depth = drill.clone();
        }
    }
    plan
}
