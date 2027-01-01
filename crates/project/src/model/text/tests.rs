//! The forms that stored projects rely on
//!
//! `F` stands for a formula, and `L` for one that is written on a single line. Each line break of
//! the project with its indent is a space here, so the forms show what stays on a single line.

use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::requirements::CheckText;
use super::sketches::DetailedPlaneText;
use super::text_inputs::DrawnRuleText;
use super::*;
use crate::json::written;

const FORMS: &str = include_str!("../../../tests/fixtures/model_forms.txt");
/// The reason for a refusal, and the form in the line after it
const REFUSALS: &str = include_str!("../../../tests/fixtures/model_refusals.txt");
const FORMULA: &str = r#"[ { "parameter": "a" } ]"#;
const FORMULA_ON_A_LINE: &str = r#"[{"parameter":"a"}]"#;

fn part() -> Key {
    "part".parse().unwrap()
}

fn read<T: DeserializeOwned>(form: &str) -> Read<T> {
    serde_json::from_str(form).map_err(|why| ModelReadError::Text(why.to_string()))
}

/// A form as the project writes it, with each line break and its indent as a space
fn laid_out(form: &impl Serialize) -> String {
    let text = String::from_utf8(written(form).unwrap()).unwrap();
    text.lines()
        .map(str::trim_start)
        .collect::<Vec<_>>()
        .join(" ")
}

fn same<T: Text + Serialize + DeserializeOwned>(form: &str) -> Read<String> {
    let own = read::<T>(form)?.own(Room::ALL)?;
    Ok(laid_out(&T::of(&own, Room::ALL).unwrap()))
}

fn same_recipe(form: &str) -> Read<String> {
    let (body, own) = read::<RecipeText>(form)?.recipe(&part(), &BTreeMap::new())?;
    let form = RecipeText::of(&part(), (&body, &own), &mut BTreeMap::new());
    Ok(laid_out(&form.unwrap()))
}

/// Without the model behind the form, which would need files and names that go together
fn same_text<T: Serialize + DeserializeOwned>(form: &str) -> Read<String> {
    Ok(laid_out(&read::<T>(form)?))
}

/// Reads a line with a type and a form, and writes the form again. An error has no place in the text
fn again(line: &str) -> Result<String, String> {
    let (kind, form) = line.split_once(' ').unwrap();
    let form = form.replace('F', FORMULA).replace('L', FORMULA_ON_A_LINE);
    let written = match kind {
        "BodyText" => same::<BodyText>(&form),
        "CheckText" => same::<CheckText>(&form),
        "CouplingText" => same::<CouplingText>(&form),
        "DefinitionText" => same::<DefinitionText>(&form),
        "DetailedPlaneText" => same::<DetailedPlaneText>(&form),
        "DrawnRuleText" => same::<DrawnRuleText>(&form),
        "FormulaText" => same_text::<FormulaText>(&form),
        "ManufacturingText" => same::<ManufacturingText>(&form),
        "MateText" => same::<MateText>(&form),
        "ModelText" => same_text::<ModelText>(&form),
        "NestedText" => same::<NestedText>(&form),
        "OccurrenceText" => same::<OccurrenceText>(&form),
        "OutputText" => same::<OutputText>(&form),
        "PrintText" => same::<PrintText>(&form),
        "RecipeText" => same_recipe(&form),
        "SplitText" => same::<SplitText>(&form),
        "StepText" => same::<StepText>(&form),
        "TransformText" => same::<TransformText>(&form),
        _ => panic!("no such type: {kind}"),
    };
    match written {
        Ok(text) => {
            let text = text.replace(FORMULA, "F").replace(FORMULA_ON_A_LINE, "L");
            Ok(format!("{kind} {text}"))
        }
        Err(why) => Err(why.to_string().split(" at line ").next().unwrap().into()),
    }
}

#[test]
fn every_form_comes_back_byte_for_byte() {
    for line in FORMS.lines() {
        assert_eq!(again(line).as_deref(), Ok(line));
    }
}

/// Tries a form with each of its names replaced by one that no type has, and with one more field
fn misname(form: &mut Value, at: &str, refused: &mut impl FnMut(&Value, &[&str])) {
    let here = form.pointer(at).unwrap().clone();
    let mut put = |own: Value, used: &[&str]| {
        *form.pointer_mut(at).unwrap() = own;
        refused(form, used);
    };
    let mut inside = Vec::new();
    match &here {
        Value::String(word) => put("zz".into(), &[word]),
        Value::Array(all) => inside.extend((0..all.len()).map(|n| n.to_string())),
        Value::Object(all) => {
            let used = all
                .iter()
                .filter(|(_, own)| !own.is_null() && **own != json!([]));
            let used: Vec<&str> = used.map(|(name, _)| &**name).collect();
            let mut more = all.clone();
            more.insert("zz".into(), Value::Null);
            put(more.into(), &used);
            if all.len() == 1 {
                for (name, own) in all {
                    put(json!({ "zz": own }), &[name]);
                }
            }
            inside.extend(all.keys().cloned());
        }
        _ => {}
    }
    *form.pointer_mut(at).unwrap() = here;
    for name in inside {
        misname(form, &format!("{at}/{name}"), refused);
    }
}

/// A refusal of a name tells all names that there are, and the forms must have each of them
#[test]
fn every_case_and_field_is_in_a_form() {
    let mut missing: BTreeMap<BTreeSet<String>, BTreeSet<String>> = BTreeMap::new();
    for line in FORMS.lines() {
        let (kind, form) = line.split_once(' ').unwrap();
        let form = form.replace('F', r#""F""#).replace('L', r#""L""#);
        let mut form = serde_json::from_str(&form).unwrap();
        misname(&mut form, "", &mut |form, used| {
            let form = form
                .to_string()
                .replace(r#""F""#, "F")
                .replace(r#""L""#, "L");
            let Err(why) = again(&format!("{kind} {form}")) else {
                return;
            };
            if let Some((_, known)) = why.split_once("`zz`, expected ") {
                let known = known.split('`').skip(1).step_by(2).map(String::from);
                let known: BTreeSet<_> = known.collect();
                let missing = missing.entry(known.clone()).or_insert(known);
                missing.retain(|name| !used.contains(&&**name));
            }
        });
    }
    assert!(!missing.is_empty());
    missing.retain(|_, names| !names.is_empty());
    assert_eq!(missing, BTreeMap::new());
}

#[test]
fn damaged_forms_are_refused_for_their_reason() {
    let lines: Vec<&str> = REFUSALS.lines().collect();
    for [why, line] in lines.as_chunks::<2>().0 {
        assert_eq!(again(line), Err((*why).into()), "{line}");
    }
}

#[test]
fn older_forms_keep_their_meaning() {
    let sketch = |offset: &str| {
        format!(
            r#"{{{offset}"points":[{{"name":"m","near":[0.0,0.0]}}],"rules":[],"outline":{{"circle":{{"center":"m","radius":F}}}},"holes":[]}}"#
        )
    };
    let pad = |on: &str, offset: &str| {
        let sketch = sketch(offset);
        format!(
            r#"StepText {{"name":"s","origin":"authored","work":{{"pad":{{"on":{on},"sketch":{sketch},"height":F}}}}}}"#
        )
    };
    let seat = |rest: &str| {
        format!(
            r#"CheckText {{"motion":{{"assembly":{{"line_to_line":{{{rest}"between":["a","b"],"within":F}}}}}}}}"#
        )
    };
    let old = r#""offset":F,"#;
    let raised = r#"{"plane":{"canonical":{"plane":"xy","offset":F}}}"#;
    let face = r#"{"feature":"base","part":"end"}"#;
    let all = [
        (pad(r#"{"plane":"xy"}"#, old), pad(raised, "")),
        (
            pad(r#"{"plane":{"canonical":{"plane":"xy"}}}"#, ""),
            pad(r#"{"plane":"xy"}"#, ""),
        ),
        (
            pad(&format!(r#"{{"face":{face}}}"#), old),
            pad(
                &format!(r#"{{"face_offset":{{"face":{face},"offset":F}}}}"#),
                "",
            ),
        ),
        (
            seat(r#""measure":"closest","targets":["whole","whole"],"#),
            seat(""),
        ),
    ];
    for (old, new) in all {
        let new = again(&new);
        assert!(new.is_ok());
        assert_eq!(again(&old), new);
    }
}

#[test]
fn tools_stand_in_one_another_only_so_deep() {
    let first = r#""first":{"name":"f","work":{"shape":{"sphere":{"center":[F,F,F],"radius":F}}}}"#;
    let nest = |deep: usize| {
        let inner = format!(r#"{{"name":"b",{first},"then":[]}}"#);
        let body = (0..deep).fold(inner, |own, _| {
            let cut = format!(r#"{{"cut":{{"construction":{own}}}}}"#);
            format!(
                r#"{{"name":"b",{first},"then":[{{"name":"s","origin":"authored","work":{cut}}}]}}"#
            )
        });
        format!("BodyText {body}")
    };
    let deepest = nest(MAX_TOOL_DEPTH);
    assert!(again(&deepest).is_ok());
    let why = ModelReadError::ToolNesting.to_string();
    assert_eq!(again(&nest(MAX_TOOL_DEPTH + 1)), Err(why));
}
