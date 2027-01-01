//! Solid recipes in an archive. The recipe types write themselves, so only their leaves are here.

use feruscad_files::parametric::surface_detail::PlannedHeightMap;
use feruscad_files::parametric::terms::{Measure, Planned, Term, Terms, Translate, WrittenTerms};
use feruscad_files::parametric::{
    MAX_NESTED_SOLIDS, PatternLayout, PlannedArea, PlannedDrawing, PlannedDrillHead,
    PlannedEdgeFilter, PlannedSampling, PlannedSolid, PlannedTransform, SolidEdit, SolidOp,
    SolidRecipe,
};

use super::drawing::{AreaText, DrawingText};
use super::features::{DrillHeadText, LayoutText, OperandText, TransformText};
use super::heights::HeightMapText;
use super::shapes::FilterText;
use super::*;

/// The terms of an archive. Forms that can hold others stay unread until they are translated, so a
/// deep nest cannot run out of stack while it is parsed.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Archived;

impl WrittenTerms for Archived {}

/// Writes leaves down, with this many solids allowed inside of one another.
struct Writing(usize);

/// Reads leaves back.
struct Reading<'a> {
    /// The solid that the archive had for the body
    seed: Option<&'a Arc<Solid>>,
    remaining: usize,
}

/// Stands for the one imported solid of a recipe, whose file the recipe itself names.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SeedText {
    Imported,
}

archived! {
    enum SamplingText for PlannedSampling {
        Cell { size: FormulaText, padding: Option<FormulaText> },
        Across { cells: FormulaText, padding: Option<FormulaText> },
    }
}

macro_rules! leaves {
    ($($Leaf:ident by $leaf:ident: $own:ty as $form:ty;)+) => {
        impl Terms for Archived {
            type Size = FormulaText;
            type Seed = SeedText;
            type Inner = Unread;
            type Recipe = Unread;
            type Face = FaceText;
            type Named = Name;
            $(type $Leaf = Unread;)+
        }

        impl Translate<Planned, Archived> for Writing {
            type Error = NotPortable;

            fn size(&mut self, _: Measure, _: &'static str, size: Formula) -> Written<FormulaText> {
                Text::of(&size, Room::ALL)
            }
            fn seed(&mut self, _: Arc<Solid>) -> Written<SeedText> {
                Ok(SeedText::Imported)
            }
            fn inner(&mut self, solid: Box<PlannedSolid>) -> Written<Unread> {
                let next = self.0.checked_sub(1).ok_or(NotPortable::ToolNesting)?;
                Unread::of(&solid.translate("", &mut Self(next))?)
            }
            fn recipe(&mut self, recipe: Box<SolidRecipe>) -> Written<Unread> {
                let next = self.0.checked_sub(1).ok_or(NotPortable::ToolNesting)?;
                Unread::of(&StepsText::of(*recipe, next)?)
            }
            fn face(&mut self, face: FaceName) -> Written<FaceText> {
                Text::of(&face, Room::ALL)
            }
            fn named(&mut self, name: Key) -> Written<Name> {
                Ok(Name(name))
            }
            $(fn $leaf(&mut self, own: $own) -> Written<Unread> {
                Unread::of(&<$form as Text>::of(&own, Room::ALL)?)
            })+
        }

        impl Translate<Archived, Planned> for Reading<'_> {
            type Error = ModelReadError;

            fn size(&mut self, _: Measure, _: &'static str, size: FormulaText) -> Read<Formula> {
                size.own(Room::ALL)
            }
            fn seed(&mut self, _: SeedText) -> Read<Arc<Solid>> {
                let missing = "the imported solid of a recipe is missing";
                let seed = self.seed.cloned();
                seed.ok_or_else(|| ModelReadError::Text(missing.into()))
            }
            fn inner(&mut self, solid: Unread) -> Read<Box<PlannedSolid>> {
                let mut next = self.deeper()?;
                let solid = solid.read::<SolidOp<Archived>>()?;
                solid.translate("", &mut next).map(Box::new)
            }
            fn recipe(&mut self, recipe: Unread) -> Read<Box<SolidRecipe>> {
                let mut next = self.deeper()?;
                let steps = recipe.read::<StepsText>()?;
                steps.recipe(&mut next).map(Box::new)
            }
            fn face(&mut self, face: FaceText) -> Read<FaceName> {
                face.own(Room::ALL)
            }
            fn named(&mut self, name: Name) -> Read<Key> {
                Ok(name.0)
            }
            $(fn $leaf(&mut self, form: Unread) -> Read<$own> {
                form.read::<$form>()?.own(Room::ALL)
            })+
        }
    };
}

leaves! {
    Plane by plane: PlannedPlane as PlaneText;
    Area by area: PlannedArea as AreaText;
    Outline by outline: PlannedDrawing as DrawingText;
    Way by way: PlannedDirection as DirectionText;
    Motion by motion: PlannedTransform as TransformText;
    Stock by stock: Operand as OperandText;
    Sampling by sampling: PlannedSampling as SamplingText;
    Edges by edges: Vec<PlannedEdgeFilter> as Vec<FilterText>;
    Rest by rest: Support as SupportText;
    Head by head: PlannedDrillHead as Usual<DrillHeadText>;
    Layout by layout: PatternLayout as LayoutText;
    Heights by heights: PlannedHeightMap as HeightMapText;
}

impl Reading<'_> {
    fn deeper(&self) -> Read<Self> {
        let next = self.remaining.checked_sub(1);
        Ok(Reading {
            seed: self.seed,
            remaining: next.ok_or(ModelReadError::ToolNesting)?,
        })
    }
}

/// A solid and its later steps.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StepsText {
    name: Name,
    first: SolidOp<Archived>,
    then: Vec<(Name, SolidEdit<Archived>)>,
}

impl StepsText {
    fn of(own: SolidRecipe, remaining: usize) -> Written<Self> {
        let mut leaves = Writing(remaining);
        let first = own.first.translate("", &mut leaves)?;
        let then = own.then.into_iter();
        let then = then.map(|(name, edit)| Ok((Name(name), edit.translate("", &mut leaves)?)));
        Ok(Self {
            name: Name(own.name),
            first,
            then: then.collect::<Written<_>>()?,
        })
    }

    fn recipe(self, leaves: &mut Reading<'_>) -> Read<SolidRecipe> {
        let first = self.first.translate("", leaves)?;
        let then = self.then.into_iter();
        let then = then.map(|(name, edit)| Ok((name.0, edit.translate("", leaves)?)));
        Ok(SolidRecipe {
            name: self.name.0,
            first,
            then: then.collect::<Read<_>>()?,
        })
    }
}

/// A body that is made from a recipe.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RecipeText {
    body: Name,
    /// The solid from a file that it starts from
    #[serde(default, skip_serializing_if = "Option::is_none")]
    imported: Option<SolidText>,
    steps: StepsText,
}

impl RecipeText {
    /// `solids` has the text of each `(part, body)` that starts from an imported solid
    pub(super) fn of(
        part: &Key,
        (body, recipe): (&Key, &SolidRecipe),
        solids: &mut BTreeMap<(Key, Key), SolidText>,
    ) -> Written<Self> {
        let imported = solids.remove(&(part.clone(), body.clone()));
        if imported.is_none() && recipe.imported().is_some() {
            return Err(NotPortable::Solid { part: part.clone() });
        }
        Ok(Self {
            body: body.into(),
            imported,
            steps: StepsText::of(recipe.clone(), MAX_NESTED_SOLIDS)?,
        })
    }

    pub(super) fn recipe(
        self,
        part: &Key,
        solids: &BTreeMap<(Key, Key), Arc<Solid>>,
    ) -> Read<(Key, SolidRecipe)> {
        let body = self.body.0;
        let seed = solids.get(&(part.clone(), body.clone()));
        let recipe = self.steps.recipe(&mut Reading {
            seed,
            remaining: MAX_NESTED_SOLIDS,
        })?;
        Ok((body, recipe))
    }

    /// The body and the solid from a file that it starts from
    pub(super) fn solid(&self) -> Option<(&Key, &SolidText)> {
        Some((&self.body.0, self.imported.as_ref()?))
    }
}
