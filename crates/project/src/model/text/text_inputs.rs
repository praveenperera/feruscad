//! Texts, fonts and drawing files, what follows from them, and parts that a choice switches between

use std::fmt::Write;

use feruscad_files::parametric::{
    ContentInput, DrawingInput, DrawnBound, DrawnRule, FontInput, Reference, TextInput,
};

use super::drawing::DrawingText;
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
                drawing: drawing.name().into(),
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
                font: font.name().into(),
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
                drawing: Reference::new(&drawing.0),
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
                font: Reference::new(&font.0),
                height: height.formula()?,
            },
        };
        Ok((self.name.0, rule))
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
    part.imported_solids().next().is_some()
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
