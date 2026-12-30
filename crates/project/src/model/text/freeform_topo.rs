//! Free-form recipes in an archive. The recipe types write themselves, so only their leaves are here.
use super::*;
use feruscad_files::parametric::freeform_topo::{
    FreeformBody, FreeformEdit, Measure, Planned, Term, Terms, Translate, WrittenTerms,
};
use feruscad_files::parametric::{Formula, PlannedSection};
use serde::de::DeserializeOwned;

pub(super) type PlannedSampling = <Planned as Terms>::Sampling;

/// The terms of an archive. Forms that can hold others stay unread until they are translated, so a
/// deep nest cannot run out of stack while it is parsed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Archived;

impl Terms for Archived {
    type Size = FormulaText;
    type Plane = Unread;
    type Section = Unread;
    type Outline = Unread;
    type Way = Unread;
    type Motion = Unread;
    type Stock = Unread;
    type Seed = SolidText;
    type Sampling = Unread;
}
impl WrittenTerms for Archived {}

/// JSON that is parsed later.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct Unread(Box<RawValue>);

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

/// A sketch and the plane that it lies on.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SectionText {
    on: PlaneText,
    sketch: SketchText,
}

/// Writes leaves down. The solid is what the archive keeps of the imported one.
struct Writing(Option<SolidText>);

impl Translate<Planned, Archived> for Writing {
    type Error = NotPortable;

    fn size(&mut self, _: Measure, _: &'static str, size: Formula) -> Written<FormulaText> {
        Ok(FormulaText::of(&size)?)
    }
    fn plane(&mut self, plane: PlannedPlane) -> Written<Unread> {
        Unread::of(&PlaneText::of(&plane)?)
    }
    fn section(&mut self, section: PlannedSection) -> Written<Unread> {
        Unread::of(&SectionText {
            on: PlaneText::of(&section.on)?,
            sketch: SketchText::of(&section.sketch)?,
        })
    }
    fn outline(&mut self, outline: PlannedSketch) -> Written<Unread> {
        Unread::of(&SketchText::of(&outline)?)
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
    fn seed(&mut self, _: Arc<Solid>) -> Written<SolidText> {
        let missing = || NotPortable::Text("the imported solid of a recipe has no file".into());
        self.0.take().ok_or_else(missing)
    }
    fn sampling(&mut self, sampling: PlannedSampling) -> Written<Unread> {
        Unread::of(&wave2e::SamplingText::of(&sampling)?)
    }
}

/// Reads leaves back. The solid is the one that the archive had for the body.
struct Reading<'a>(Option<&'a Arc<Solid>>);

impl Translate<Archived, Planned> for Reading<'_> {
    type Error = ModelReadError;

    fn size(&mut self, _: Measure, _: &'static str, size: FormulaText) -> Read<Formula> {
        Ok(size.formula()?)
    }
    fn plane(&mut self, plane: Unread) -> Read<PlannedPlane> {
        plane.read::<PlaneText>()?.plane(None)
    }
    fn section(&mut self, section: Unread) -> Read<PlannedSection> {
        let SectionText { on, sketch } = section.read()?;
        let (sketch, offset) = sketch.sketch()?;
        Ok(PlannedSection {
            on: on.plane(offset)?,
            sketch,
        })
    }
    fn outline(&mut self, outline: Unread) -> Read<PlannedSketch> {
        advanced::local_sketch(outline.read()?)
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
    fn seed(&mut self, _: SolidText) -> Read<Arc<Solid>> {
        let missing = || ModelReadError::Text("the imported solid of a recipe is missing".into());
        self.0.cloned().ok_or_else(missing)
    }
    fn sampling(&mut self, sampling: Unread) -> Read<PlannedSampling> {
        sampling.read::<wave2e::SamplingText>()?.sampling()
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct BodyText(FreeformBody<Archived>);

impl BodyText {
    pub(super) fn of(body: &FreeformBody<Planned>, solid: Option<SolidText>) -> Written<Self> {
        let text = body.clone().translate("", &mut Writing(solid));
        text.map(Self)
    }
    pub(super) fn body(self, solid: Option<&Arc<Solid>>) -> Read<FreeformBody<Planned>> {
        self.0.translate("", &mut Reading(solid))
    }
    pub(super) fn imported(&self) -> Option<&SolidText> {
        self.0.imported()
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct EditText(FreeformEdit<Archived>);

impl EditText {
    pub(super) fn of(edit: &FreeformEdit<Planned>) -> Written<Self> {
        edit.clone().translate("", &mut Writing(None)).map(Self)
    }
    pub(super) fn edit(self) -> Read<FreeformEdit<Planned>> {
        self.0.translate("", &mut Reading(None))
    }
}
