//! Texts, fonts and drawing files, what follows from them, and parts that a choice switches between

use std::fmt::Write;

use feruscad_files::parametric::{
    ContentInput, DrawingInput, DrawnBound, DrawnRule, DrawnSolid, FaceWork, FontInput, Formula,
    PlannedDrawing, Reference, SurfaceSolid, TextInput, Words,
};
use feruscad_kernel::TextAlign;

use super::advanced::local_sketch;
use super::shapes::{point, point_text};
use super::surfaces::Section;
use super::*;

/// The bytes of a file as pairs of hexadecimal digits
#[derive(Debug, Serialize, Deserialize)]
#[serde(transparent)]
struct FileText(String);

impl FileText {
    fn of(bytes: &[u8]) -> Self {
        let mut digits = String::with_capacity(2 * bytes.len());
        for byte in bytes {
            write!(digits, "{byte:02x}").expect("a string takes all digits");
        }
        Self(digits)
    }

    fn bytes(&self) -> Read<Vec<u8>> {
        let digit = |own: u8| match own {
            b'0'..=b'9' => Ok(own - b'0'),
            b'a'..=b'f' => Ok(own - b'a' + 10),
            _ => Err(ModelReadError::Text(
                "expected the digits 0 to 9 and a to f".into(),
            )),
        };
        let (pairs, []) = self.0.as_bytes().as_chunks::<2>() else {
            return Err(ModelReadError::Text(
                "half a byte at the end of a file".into(),
            ));
        };
        each(pairs, |[high, low]| Ok(digit(*high)? << 4 | digit(*low)?))
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ContentText {
    name: Name,
    value: ContentValue,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum ContentValue {
    Text { text: String, limits: [usize; 2] },
    Font(FileText),
    Svg(FileText),
}

impl ContentText {
    pub(super) fn of((name, input): (&Key, &ContentInput)) -> Self {
        let value = match input {
            ContentInput::Text(own) => ContentValue::Text {
                text: own.as_str().into(),
                limits: [*own.limits().start(), *own.limits().end()],
            },
            ContentInput::Font(own) => ContentValue::Font(FileText::of(own.bytes())),
            ContentInput::Drawing(own) => ContentValue::Svg(FileText::of(own.bytes())),
        };
        let name = name.into();
        Self { name, value }
    }

    pub(super) fn content(self) -> Read<(Key, ContentInput)> {
        let name = self.name.0;
        let made = match self.value {
            ContentValue::Text {
                text,
                limits: [least, most],
            } => TextInput::new(text, least..=most).map(ContentInput::Text),
            ContentValue::Font(own) => FontInput::new(own.bytes()?).map(ContentInput::Font),
            ContentValue::Svg(own) => DrawingInput::svg(own.bytes()?).map(ContentInput::Drawing),
        };
        match made {
            Ok(input) => Ok((name, input)),
            Err(why) => Err(ModelReadError::Text(format!("{name}: {why}"))),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum AlignWord {
    Left,
    Center,
    Right,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum LettersText {
    Input(Name),
    Fixed(String),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum DrawingText {
    Text {
        font: Name,
        words: LettersText,
        size: FormulaText,
        align: AlignWord,
    },
    File(Name),
    Sketch(Box<SketchText>),
    Centered(Box<Self>),
    Moved {
        base: Box<Self>,
        by: [FormulaText; 2],
    },
    Combined {
        base: Box<Self>,
        op: super::super::words::BooleanWord,
        tool: Box<Self>,
    },
}

impl DrawingText {
    fn of(own: &PlannedDrawing) -> Written<Self> {
        let boxed = |own| Self::of(own).map(Box::new);
        Ok(match own {
            PlannedDrawing::Text {
                font,
                words,
                size,
                align,
            } => Self::Text {
                font: font.into(),
                words: match words {
                    Words::Input(name) => LettersText::Input(name.into()),
                    Words::Fixed(letters) => LettersText::Fixed(letters.clone()),
                },
                size: FormulaText::of(size)?,
                align: match align {
                    TextAlign::Left => AlignWord::Left,
                    TextAlign::Center => AlignWord::Center,
                    TextAlign::Right => AlignWord::Right,
                },
            },
            PlannedDrawing::File(name) => Self::File(name.into()),
            PlannedDrawing::Sketch(own) => Self::Sketch(Box::new(SketchText::of(own)?)),
            PlannedDrawing::Centered(base) => Self::Centered(boxed(base)?),
            PlannedDrawing::Moved { base, by } => Self::Moved {
                base: boxed(base)?,
                by: pair(by.each_ref(), FormulaText::of)?,
            },
            PlannedDrawing::Combined { base, op, tool } => Self::Combined {
                base: boxed(base)?,
                op: (*op).into(),
                tool: boxed(tool)?,
            },
        })
    }

    fn drawing(self) -> Read<PlannedDrawing> {
        let boxed = |own: Box<Self>| own.drawing().map(Box::new);
        Ok(match self {
            Self::Text {
                font,
                words,
                size,
                align,
            } => PlannedDrawing::Text {
                font: font.0,
                words: match words {
                    LettersText::Input(name) => Words::Input(name.0),
                    LettersText::Fixed(letters) => Words::Fixed(letters),
                },
                size: size.formula()?,
                align: match align {
                    AlignWord::Left => TextAlign::Left,
                    AlignWord::Center => TextAlign::Center,
                    AlignWord::Right => TextAlign::Right,
                },
            },
            Self::File(name) => PlannedDrawing::File(name.0),
            Self::Sketch(own) => PlannedDrawing::Sketch(Box::new(local_sketch(*own)?)),
            Self::Centered(base) => PlannedDrawing::Centered(boxed(base)?),
            Self::Moved { base, by } => PlannedDrawing::Moved {
                base: boxed(base)?,
                by: Box::new(pair(by, |own| own.formula())?),
            },
            Self::Combined { base, op, tool } => PlannedDrawing::Combined {
                base: boxed(base)?,
                op: op.into(),
                tool: boxed(tool)?,
            },
        })
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum BoundWord {
    Width,
    Height,
    Left,
    Bottom,
    Right,
    Top,
}

/// How a parameter follows from a drawing or a font. Its value stands with the parameters
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DrawnText {
    name: Name,
    rule: DrawnRuleText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum DrawnRuleText {
    Drawing(DrawingText),
    Bound { drawing: Name, bound: BoundWord },
    CapitalSize { font: Name, height: FormulaText },
}

impl DrawnText {
    pub(super) fn of((name, rule): (&Key, &DrawnRule)) -> Written<Self> {
        let rule = match rule {
            DrawnRule::Drawing(own) => DrawnRuleText::Drawing(DrawingText::of(own)?),
            DrawnRule::Bound { drawing, bound } => DrawnRuleText::Bound {
                drawing: drawing.into(),
                bound: match bound {
                    DrawnBound::Width => BoundWord::Width,
                    DrawnBound::Height => BoundWord::Height,
                    DrawnBound::Left => BoundWord::Left,
                    DrawnBound::Bottom => BoundWord::Bottom,
                    DrawnBound::Right => BoundWord::Right,
                    DrawnBound::Top => BoundWord::Top,
                },
            },
            DrawnRule::CapitalSize { font, height } => DrawnRuleText::CapitalSize {
                font: font.into(),
                height: FormulaText::of(height)?,
            },
        };
        let name = name.into();
        Ok(Self { name, rule })
    }

    pub(super) fn rule(self) -> Read<(Key, DrawnRule)> {
        let rule = match self.rule {
            DrawnRuleText::Drawing(own) => DrawnRule::Drawing(own.drawing()?),
            DrawnRuleText::Bound { drawing, bound } => DrawnRule::Bound {
                drawing: drawing.0,
                bound: match bound {
                    BoundWord::Width => DrawnBound::Width,
                    BoundWord::Height => DrawnBound::Height,
                    BoundWord::Left => DrawnBound::Left,
                    BoundWord::Bottom => DrawnBound::Bottom,
                    BoundWord::Right => DrawnBound::Right,
                    BoundWord::Top => DrawnBound::Top,
                },
            },
            DrawnRuleText::CapitalSize { font, height } => DrawnRule::CapitalSize {
                font: font.0,
                height: height.formula()?,
            },
        };
        Ok((self.name.0, rule))
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum FaceWorkText {
    Raised(FormulaText),
    Engraved(FormulaText),
    Pierced,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum DrawnSolidText {
    Extrude {
        drawing: Name,
        on: PlaneText,
        height: FormulaText,
    },
    OnFace {
        base: Box<RawValue>,
        drawing: Name,
        at: [FormulaText; 3],
        up: DirectionText,
        work: FaceWorkText,
    },
    Punch {
        base: Box<RawValue>,
        section: Box<Section>,
        depth: Option<FormulaText>,
    },
    Drill {
        base: Box<RawValue>,
        at: [FormulaText; 3],
        way: DirectionText,
        radius: FormulaText,
        depth: DepthText,
    },
}

impl DrawnSolidText {
    pub(super) fn of(
        own: &DrawnSolid,
        sub: impl Fn(&SurfaceSolid) -> Written<Box<RawValue>>,
    ) -> Written<Self> {
        let optional = |own: &Option<Formula>| own.as_ref().map(FormulaText::of).transpose();
        Ok(match own {
            DrawnSolid::Extrude {
                drawing,
                on,
                height,
            } => Self::Extrude {
                drawing: drawing.name().into(),
                on: PlaneText::of(on)?,
                height: FormulaText::of(height)?,
            },
            DrawnSolid::OnFace {
                base,
                drawing,
                at,
                up,
                work,
            } => Self::OnFace {
                base: sub(base)?,
                drawing: drawing.name().into(),
                at: point_text(at)?,
                up: DirectionText::of(up)?,
                work: match work {
                    FaceWork::Raised(own) => FaceWorkText::Raised(FormulaText::of(own)?),
                    FaceWork::Engraved(own) => FaceWorkText::Engraved(FormulaText::of(own)?),
                    FaceWork::Pierced => FaceWorkText::Pierced,
                },
            },
            DrawnSolid::Punch {
                base,
                section,
                depth,
            } => Self::Punch {
                base: sub(base)?,
                section: Box::new(Section::of(section)?),
                depth: optional(depth)?,
            },
            DrawnSolid::Drill {
                base,
                at,
                way,
                radius,
                depth,
                head,
            } => Self::Drill {
                base: sub(base)?,
                at: point_text(at)?,
                way: DirectionText::of(way)?,
                radius: FormulaText::of(radius)?,
                depth: DepthText::of(&Depth::Drill {
                    depth: depth.clone(),
                    head: head.clone(),
                })?,
            },
        })
    }

    pub(super) fn solid(
        self,
        sub: impl Fn(Box<RawValue>) -> Read<Box<SurfaceSolid>>,
    ) -> Read<DrawnSolid> {
        Ok(match self {
            Self::Extrude {
                drawing,
                on,
                height,
            } => DrawnSolid::Extrude {
                drawing: Reference::new(&drawing.0),
                on: on.plane(None)?,
                height: height.formula()?,
            },
            Self::OnFace {
                base,
                drawing,
                at,
                up,
                work,
            } => DrawnSolid::OnFace {
                base: sub(base)?,
                drawing: Reference::new(&drawing.0),
                at: Box::new(point(at)?),
                up: up.direction()?,
                work: match work {
                    FaceWorkText::Raised(own) => FaceWork::Raised(own.formula()?),
                    FaceWorkText::Engraved(own) => FaceWork::Engraved(own.formula()?),
                    FaceWorkText::Pierced => FaceWork::Pierced,
                },
            },
            Self::Punch {
                base,
                section,
                depth,
            } => DrawnSolid::Punch {
                base: sub(base)?,
                section: Box::new(section.section()?),
                depth: depth.as_ref().map(FormulaText::formula).transpose()?,
            },
            Self::Drill {
                base,
                at,
                way,
                radius,
                depth,
            } => {
                let Depth::Drill { depth, head } = depth.depth()? else {
                    return Err(ModelReadError::Text("expected the depth of a drill".into()));
                };
                DrawnSolid::Drill {
                    base: sub(base)?,
                    at: Box::new(point(at)?),
                    way: way.direction()?,
                    radius: radius.formula()?,
                    depth,
                    head,
                }
            }
        })
    }
}

/// The definitions of a part for the labels of a choice that are not selected
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ArmsText {
    choice: Name,
    selected: String,
    others: Vec<(String, PartText)>,
}

fn starts_imported(part: &PlannedPart) -> bool {
    part.bodies()
        .any(|body| matches!(body.first.work, FirstWork::Imported(_)))
}

impl ArmsText {
    pub(super) fn of(own: &PlannedPart, remaining: usize) -> Written<Option<Box<Self>>> {
        let Some((choice, selected)) = own.chosen_by() else {
            return Ok(None);
        };
        if starts_imported(own) || own.other_arms().any(|(_, part)| starts_imported(part)) {
            return Err(NotPortable::Text(format!(
                "{}: a part that a choice switches cannot start from an imported solid",
                own.name
            )));
        }
        let others = each(own.other_arms(), |(label, part)| {
            let part = PartText::of(part, &mut BTreeMap::new(), remaining)?;
            Ok::<_, NotPortable>((label.into(), part))
        })?;
        Ok(Some(Box::new(Self {
            choice: choice.into(),
            selected: selected.into(),
            others,
        })))
    }

    pub(super) fn part(self, own: PlannedPart, remaining: usize) -> Read<PlannedPart> {
        if starts_imported(&own) {
            return Err(ModelReadError::Text(format!(
                "{}: a part that a choice switches cannot start from an imported solid",
                own.name
            )));
        }
        let mut arms = each(self.others, |(label, part)| {
            Ok::<_, ModelReadError>((label, part.part(&BTreeMap::new(), remaining)?))
        })?;
        arms.push((self.selected.clone(), own));
        Ok(PlannedPart::by_choice(
            &self.choice.0,
            &self.selected,
            arms,
        )?)
    }
}
