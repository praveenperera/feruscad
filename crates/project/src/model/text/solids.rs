//! Solid recipes in an archive. The recipe types write themselves, so only their leaves are here.
use super::advanced::FilterText;
use super::drawing::{AreaText, DrawingText};
use super::heights::HeightMapText;
use super::*;
use feruscad_files::parametric::surface_detail::PlannedHeightMap;
use feruscad_files::parametric::terms::{Measure, Planned, Term, Terms, Translate, WrittenTerms};
use feruscad_files::parametric::{
    Formula, MAX_NESTED_SOLIDS, PlannedArea, PlannedDrawing, PlannedEdgeFilter, PlannedSampling,
    PlannedSolid, SolidEdit, SolidOp, SolidRecipe,
};
use serde::de::DeserializeOwned;

/// The terms of an archive. Forms that can hold others stay unread until they are translated, so a
/// deep nest cannot run out of stack while it is parsed.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Archived;

impl Terms for Archived {
    type Size = FormulaText;
    type Plane = Unread;
    type Area = Unread;
    type Outline = Unread;
    type Way = Unread;
    type Motion = Unread;
    type Stock = Unread;
    type Seed = SeedText;
    type Sampling = Unread;
    type Inner = Unread;
    type Recipe = Unread;
    type Face = FaceText;
    type Edges = Unread;
    type Rest = Unread;
    type Head = Unread;
    type Layout = Unread;
    type Heights = Unread;
    type Named = Name;
}
impl WrittenTerms for Archived {}

/// JSON that is parsed later.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(transparent)]
struct Unread(Box<RawValue>);

impl PartialEq for Unread {
    fn eq(&self, other: &Self) -> bool {
        self.0.get() == other.0.get()
    }
}

impl Unread {
    fn of(value: &impl Serialize) -> Written<Self> {
        let text = to_raw_value(value).map_err(|e| NotPortable::Text(e.to_string()))?;
        Ok(Self(text))
    }
    fn read<T: DeserializeOwned>(self) -> Read<T> {
        let text = serde_json::from_str(self.0.get());
        text.map_err(|e| ModelReadError::Text(e.to_string()))
    }
}

/// Stands for the one imported solid of a recipe, whose file the recipe itself names.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SeedText {
    Imported,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum SamplingText {
    Cell {
        size: FormulaText,
        padding: Option<FormulaText>,
    },
    Across {
        cells: FormulaText,
        padding: Option<FormulaText>,
    },
}

impl SamplingText {
    fn of(own: &PlannedSampling) -> Written<Self> {
        let optional = |own: &Option<Formula>| own.as_ref().map(FormulaText::of).transpose();
        Ok(match own {
            PlannedSampling::Cell { size, padding } => Self::Cell {
                size: FormulaText::of(size)?,
                padding: optional(padding)?,
            },
            PlannedSampling::Across { cells, padding } => Self::Across {
                cells: FormulaText::of(cells)?,
                padding: optional(padding)?,
            },
        })
    }

    fn sampling(self) -> Read<PlannedSampling> {
        let optional = |own: Option<FormulaText>| own.map(|own| own.formula()).transpose();
        Ok(match self {
            Self::Cell { size, padding } => PlannedSampling::Cell {
                size: size.formula()?,
                padding: optional(padding)?,
            },
            Self::Across { cells, padding } => PlannedSampling::Across {
                cells: cells.formula()?,
                padding: optional(padding)?,
            },
        })
    }
}

/// Writes leaves down, with this many solids allowed inside of one another.
struct Writing(usize);

impl Translate<Planned, Archived> for Writing {
    type Error = NotPortable;

    fn size(&mut self, _: Measure, _: &'static str, size: Formula) -> Written<FormulaText> {
        Ok(FormulaText::of(&size)?)
    }
    fn plane(&mut self, plane: PlannedPlane) -> Written<Unread> {
        Unread::of(&PlaneText::of(&plane)?)
    }
    fn area(&mut self, area: PlannedArea) -> Written<Unread> {
        Unread::of(&AreaText::of(&area)?)
    }
    fn outline(&mut self, outline: PlannedDrawing) -> Written<Unread> {
        Unread::of(&DrawingText::of(&outline)?)
    }
    fn way(&mut self, way: PlannedDirection) -> Written<Unread> {
        Unread::of(&DirectionText::of(&way)?)
    }
    fn motion(&mut self, motion: PlannedTransform) -> Written<Unread> {
        Unread::of(&TransformText::of(&motion)?)
    }
    fn stock(&mut self, stock: Operand) -> Written<Unread> {
        Unread::of(&OperandText::of(&stock, MAX_TOOL_DEPTH)?)
    }
    fn seed(&mut self, _: Arc<Solid>) -> Written<SeedText> {
        Ok(SeedText::Imported)
    }
    fn sampling(&mut self, sampling: PlannedSampling) -> Written<Unread> {
        Unread::of(&SamplingText::of(&sampling)?)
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
        FaceText::of(&face)
    }
    fn edges(&mut self, edges: Vec<PlannedEdgeFilter>) -> Written<Unread> {
        Unread::of(&each(&edges, FilterText::of)?)
    }
    fn rest(&mut self, rest: Support) -> Written<Unread> {
        Unread::of(&SupportText::of(&rest)?)
    }
    fn head(&mut self, head: PlannedDrillHead) -> Written<Unread> {
        Unread::of(&DrillHeadText::of(&head)?)
    }
    fn layout(&mut self, layout: PatternLayout) -> Written<Unread> {
        Unread::of(&LayoutText::of(&layout)?)
    }
    fn heights(&mut self, heights: PlannedHeightMap) -> Written<Unread> {
        Unread::of(&HeightMapText::of(&heights)?)
    }
    fn named(&mut self, name: Key) -> Written<Name> {
        Ok(Name(name))
    }
}

/// Reads leaves back.
struct Reading<'a> {
    /// The solid that the archive had for the body
    seed: Option<&'a Arc<Solid>>,
    remaining: usize,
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

impl Translate<Archived, Planned> for Reading<'_> {
    type Error = ModelReadError;

    fn size(&mut self, _: Measure, _: &'static str, size: FormulaText) -> Read<Formula> {
        Ok(size.formula()?)
    }
    fn plane(&mut self, plane: Unread) -> Read<PlannedPlane> {
        plane.read::<PlaneText>()?.plane(None)
    }
    fn area(&mut self, area: Unread) -> Read<PlannedArea> {
        area.read::<AreaText>()?.area()
    }
    fn outline(&mut self, outline: Unread) -> Read<PlannedDrawing> {
        outline.read::<DrawingText>()?.drawing()
    }
    fn way(&mut self, way: Unread) -> Read<PlannedDirection> {
        way.read::<DirectionText>()?.direction()
    }
    fn motion(&mut self, motion: Unread) -> Read<PlannedTransform> {
        motion.read::<TransformText>()?.motion()
    }
    fn stock(&mut self, stock: Unread) -> Read<Operand> {
        stock.read::<OperandText>()?.operand(MAX_TOOL_DEPTH)
    }
    fn seed(&mut self, _: SeedText) -> Read<Arc<Solid>> {
        let missing = || ModelReadError::Text("the imported solid of a recipe is missing".into());
        self.seed.cloned().ok_or_else(missing)
    }
    fn sampling(&mut self, sampling: Unread) -> Read<PlannedSampling> {
        sampling.read::<SamplingText>()?.sampling()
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
        Ok(face.face())
    }
    fn edges(&mut self, edges: Unread) -> Read<Vec<PlannedEdgeFilter>> {
        each(edges.read::<Vec<_>>()?, FilterText::filter)
    }
    fn rest(&mut self, rest: Unread) -> Read<Support> {
        rest.read::<SupportText>()?.support(None)
    }
    fn head(&mut self, head: Unread) -> Read<PlannedDrillHead> {
        let head = head.read::<Option<DrillHeadText>>()?;
        head.map_or(Ok(PlannedDrillHead::Plain), DrillHeadText::head)
    }
    fn layout(&mut self, layout: Unread) -> Read<PatternLayout> {
        layout.read::<LayoutText>()?.layout()
    }
    fn heights(&mut self, heights: Unread) -> Read<PlannedHeightMap> {
        heights.read::<HeightMapText>()?.map()
    }
    fn named(&mut self, name: Name) -> Read<Key> {
        Ok(name.0)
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
        Ok(Self {
            name: Name(own.name),
            first: own.first.translate("", &mut leaves)?,
            then: each(own.then, |(name, edit)| {
                Ok::<_, NotPortable>((Name(name), edit.translate("", &mut Writing(remaining))?))
            })?,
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
