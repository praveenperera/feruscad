//! Drawings that follow from inputs, sketches and equations.
use feruscad_files::parametric::{
    CurvedOutline, PathStroke, PlannedArea, PlannedDrawing, Reference, Words,
};
use feruscad_kernel::TextAlign;

use super::advanced::local_sketch;
use super::*;

/// A closed outline by its strokes.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OutlineText {
    start: [FormulaText; 2],
    strokes: Vec<PathStroke<FormulaText>>,
}

impl OutlineText {
    fn of(own: &CurvedOutline) -> Written<Self> {
        Ok(Self {
            start: pair(own.start().each_ref(), FormulaText::of)?,
            strokes: each(own.strokes(), |s| s.try_map(FormulaText::of))?,
        })
    }

    fn outline(self) -> Read<CurvedOutline> {
        let start = pair(self.start, |f| f.formula())?;
        let strokes = each(self.strokes, |s| s.try_map(FormulaText::formula))?;
        let made = CurvedOutline::new(start, strokes);
        made.map_err(|why| ModelReadError::Text(why.to_string()))
    }
}

/// A drawing and the plane that it lies on.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AreaText {
    on: PlaneText,
    drawing: DrawingText,
}

impl AreaText {
    pub(super) fn of(own: &PlannedArea) -> Written<Self> {
        Ok(Self {
            on: PlaneText::of(&own.on)?,
            drawing: DrawingText::of(&own.drawing)?,
        })
    }

    pub(super) fn area(self) -> Read<PlannedArea> {
        Ok(PlannedArea {
            on: self.on.plane(None)?,
            drawing: self.drawing.drawing()?,
        })
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum AlignWord {
    Left,
    Center,
    Right,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum LettersText {
    Input(Name),
    Fixed(String),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum DrawingText {
    Text {
        font: Name,
        words: LettersText,
        size: FormulaText,
        align: AlignWord,
    },
    File(Name),
    Named(Name),
    Sketch(Box<SketchText>),
    Strokes(Box<OutlineText>),
    Centered(Box<Self>),
    Moved {
        base: Box<Self>,
        by: [FormulaText; 2],
    },
    Combined {
        base: Box<Self>,
        op: super::super::words::BooleanWord,
        tools: Vec<Self>,
    },
}

impl DrawingText {
    pub(super) fn of(own: &PlannedDrawing) -> Written<Self> {
        let boxed = |own| Self::of(own).map(Box::new);
        Ok(match own {
            PlannedDrawing::Text {
                font,
                words,
                size,
                align,
            } => Self::Text {
                font: font.name().into(),
                words: match words {
                    Words::Input(name) => LettersText::Input(name.name().into()),
                    Words::Fixed(letters) => LettersText::Fixed(letters.clone()),
                },
                size: FormulaText::of(size)?,
                align: match align {
                    TextAlign::Left => AlignWord::Left,
                    TextAlign::Center => AlignWord::Center,
                    TextAlign::Right => AlignWord::Right,
                },
            },
            PlannedDrawing::File(name) => Self::File(name.name().into()),
            PlannedDrawing::Named(name) => Self::Named(name.name().into()),
            PlannedDrawing::Sketch(own) => Self::Sketch(Box::new(SketchText::of(own)?)),
            PlannedDrawing::Strokes(own) => Self::Strokes(Box::new(OutlineText::of(own)?)),
            PlannedDrawing::Centered(base) => Self::Centered(boxed(base)?),
            PlannedDrawing::Moved { base, by } => Self::Moved {
                base: boxed(base)?,
                by: pair(by.each_ref(), FormulaText::of)?,
            },
            PlannedDrawing::Combined { base, op, tools } => Self::Combined {
                base: boxed(base)?,
                op: (*op).into(),
                tools: tools.iter().map(Self::of).collect::<Written<_>>()?,
            },
        })
    }

    pub(super) fn drawing(self) -> Read<PlannedDrawing> {
        let boxed = |own: Box<Self>| own.drawing().map(Box::new);
        Ok(match self {
            Self::Text {
                font,
                words,
                size,
                align,
            } => PlannedDrawing::Text {
                font: Reference::new(&font.0),
                words: match words {
                    LettersText::Input(name) => Words::Input(Reference::new(&name.0)),
                    LettersText::Fixed(letters) => Words::Fixed(letters),
                },
                size: size.formula()?,
                align: match align {
                    AlignWord::Left => TextAlign::Left,
                    AlignWord::Center => TextAlign::Center,
                    AlignWord::Right => TextAlign::Right,
                },
            },
            Self::File(name) => PlannedDrawing::File(Reference::new(&name.0)),
            Self::Named(name) => PlannedDrawing::Named(Reference::new(&name.0)),
            Self::Sketch(own) => local_sketch(*own)?.into(),
            Self::Strokes(own) => own.outline()?.into(),
            Self::Centered(base) => PlannedDrawing::Centered(boxed(base)?),
            Self::Moved { base, by } => PlannedDrawing::Moved {
                base: boxed(base)?,
                by: Box::new(pair(by, |own| own.formula())?),
            },
            Self::Combined { base, op, tools } => PlannedDrawing::Combined {
                base: boxed(base)?,
                op: op.into(),
                tools: tools.into_iter().map(Self::drawing).collect::<Read<_>>()?,
            },
        })
    }
}
