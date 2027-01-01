//! Drawings that follow from inputs, sketches and equations.

use feruscad_files::parametric::{
    CurvedOutline, PathStroke, PlannedArea, PlannedDrawing, Reference, Words,
};

use super::*;
use crate::model::words::{AlignWord, BooleanWord};

archived! {
    /// A drawing and the plane that it lies on.
    struct AreaText for PlannedArea {
        on: PlaneText,
        drawing: DrawingText,
    }

    enum DrawingText for PlannedDrawing {
        Text { font: ReferenceText, words: LettersText, size: FormulaText, align: AlignWord },
        File(name: ReferenceText),
        Named(name: ReferenceText),
        Sketch(own: Box<SketchText>),
        Strokes(own: Box<OutlineText>),
        Centered(base: Box<Self>),
        Moved { base: Box<Self>, by: Box<[FormulaText; 2]> },
        Combined { base: Box<Self>, op: BooleanWord, tools: Vec<Self> },
    }

    enum LettersText for Words {
        Input(name: ReferenceText),
        Fixed(letters: String),
    }
}

/// The name of an input or a drawing
#[derive(Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct ReferenceText(Name);

impl Text for ReferenceText {
    type Own = Reference;

    fn of(own: &Reference, _: Room) -> Written<Self> {
        Ok(Self(own.name().into()))
    }
    fn own(self, _: Room) -> Read<Reference> {
        Ok(Reference::new(&self.0.0))
    }
}

/// A closed outline by its strokes.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OutlineText {
    start: [FormulaText; 2],
    strokes: Vec<PathStroke<FormulaText>>,
}

impl Text for OutlineText {
    type Own = CurvedOutline;

    fn of(own: &CurvedOutline, room: Room) -> Written<Self> {
        Ok(Self {
            start: Text::of(own.start(), room)?,
            strokes: each(own.strokes(), room)?,
        })
    }
    fn own(self, room: Room) -> Read<CurvedOutline> {
        CurvedOutline::new(self.start.own(room)?, self.strokes.own(room)?)
            .map_err(|why| ModelReadError::Text(why.to_string()))
    }
}

impl Text for PathStroke<FormulaText> {
    type Own = PathStroke<Formula>;

    fn of(own: &Self::Own, _: Room) -> Written<Self> {
        Ok(own.try_map(FormulaText::of)?)
    }
    fn own(self, _: Room) -> Read<Self::Own> {
        Ok(self.try_map(FormulaText::formula)?)
    }
}
