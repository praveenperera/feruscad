//! Texts, fonts and drawing files, what follows from them, and parts that a choice switches between

use std::fmt::Write;

use feruscad_files::parametric::{ContentInput, DrawingInput, DrawnRule, FontInput, TextInput};

use super::drawing::{DrawingText, ReferenceText};
use super::*;
use crate::model::words::BoundWord;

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
        let pairs = pairs.iter();
        pairs
            .map(|[high, low]| Ok(digit(*high)? << 4 | digit(*low)?))
            .collect()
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

archived! {
    enum DrawnRuleText for DrawnRule {
        Drawing(own: DrawingText),
        Bound { drawing: ReferenceText, bound: BoundWord },
        CapitalSize { font: ReferenceText, height: FormulaText },
    }
}

/// How a parameter follows from a drawing or a font. Its value stands with the parameters
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DrawnText {
    name: Name,
    rule: DrawnRuleText,
}

impl DrawnText {
    pub(super) fn of((name, rule): (&Key, &DrawnRule)) -> Written<Self> {
        Ok(Self {
            name: name.into(),
            rule: Text::of(rule, Room::ALL)?,
        })
    }

    pub(super) fn rule(self) -> Read<(Key, DrawnRule)> {
        Ok((self.name.0, self.rule.own(Room::ALL)?))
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

/// Why a switched part has no form, if it has none
fn imported(own: &PlannedPart) -> Option<String> {
    own.has_imported_solid().then(|| {
        format!(
            "{}: a part that a choice switches cannot start from an imported solid",
            own.name
        )
    })
}

impl ArmsText {
    pub(super) fn of(own: &PlannedPart) -> Written<Option<Box<Self>>> {
        let Some((choice, selected)) = own.chosen_by() else {
            return Ok(None);
        };
        if let Some(why) = imported(own) {
            return Err(NotPortable::Text(why));
        }
        let others = own.other_arms().map(|(label, part)| {
            let part = PartText::of(part, &mut BTreeMap::new())?;
            Ok((label.into(), part))
        });
        Ok(Some(Box::new(Self {
            choice: choice.into(),
            selected: selected.into(),
            others: others.collect::<Written<_>>()?,
        })))
    }

    pub(super) fn part(self, own: PlannedPart) -> Read<PlannedPart> {
        if let Some(why) = imported(&own) {
            return Err(ModelReadError::Text(why));
        }
        let others = self.others.into_iter();
        let others = others.map(|(label, part)| Ok((label, part.part(&BTreeMap::new())?)));
        let mut arms = others.collect::<Read<Vec<_>>>()?;
        arms.push((self.selected.clone(), own));
        Ok(PlannedPart::by_choice(
            &self.choice.0,
            &self.selected,
            arms,
        )?)
    }
}
