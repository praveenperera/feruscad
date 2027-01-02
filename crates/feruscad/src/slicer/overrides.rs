//! Changes of single settings, in the shape that the setting has

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::Error;
use super::keys::{Instead, Key, Setting, Shape, instead_of, one_of_today};
use super::settings::{ProfileKind, SettingDiff, SettingOverride};

/// A preset that changes go into
pub(super) struct Target<'a> {
    pub kind: ProfileKind,
    /// The number of the filament in a 3MF file
    pub filament: Option<u32>,
    pub settings: &'a mut Map<String, Value>,
    /// How many values a setting for each nozzle type has
    pub nozzles: usize,
    /// How many filaments the preset counts, once the slots of the design are known
    pub filaments: Option<usize>,
}

/// A change of the caller under the name and with the meaning of today
#[derive(Debug)]
pub(super) struct Change {
    pub key: String,
    value: String,
}

impl Change {
    pub fn of(own: &SettingOverride) -> Result<Vec<Self>, Error> {
        let given = list(own.value().trim()).map_or_else(|_| own.value().into(), Value::Array);
        let why = match instead_of(own.key(), &given) {
            None => None,
            Some(Instead::Value(value)) => Some(format!("would print with {value} for {own}")),
            Some(Instead::Default(name)) if name == own.key() => Some(format!(
                "takes no percentage for {name}. It would leave out {own} and print with its default"
            )),
            Some(Instead::Default(name)) => {
                Some(format!("leaves out {own} now. Today's setting is {name}"))
            }
        };
        if let Some(why) = why {
            return Err(Error::Override(format!("OrcaSlicer {why}")));
        }
        let today = one_of_today(own.key().into(), own.value().into());
        let texts = today.into_iter().filter_map(|(key, value)| match value {
            Value::String(value) => Some(Self { key, value }),
            _ => None,
        });
        Ok(texts.collect())
    }
}

/// The length of a list in a preset
pub(super) fn length(settings: &Map<String, Value>, key: &str) -> Option<usize> {
    let items = settings.get(key)?.as_array()?;
    Some(items.len()).filter(|own| *own > 0)
}

/// Applies the changes in their order and gives every value that is another one in the end
pub(super) fn apply(
    targets: &mut [Target<'_>],
    changes: &[Change],
) -> Result<Vec<SettingDiff>, Error> {
    let mut first: BTreeMap<(ProfileKind, usize, &str), Value> = BTreeMap::new();
    for own in changes {
        let key = own.key.as_str();
        for i in places(targets, key)? {
            let target = &mut targets[i];
            let value = value_for(own, target)?;
            let before = target.settings.insert(key.into(), value);
            first
                .entry((target.kind, i, key))
                .or_insert(before.unwrap_or(Value::Null));
        }
    }
    let diffs = first.into_iter().filter_map(|((profile, i, key), from)| {
        let to = targets[i].settings[key].clone();
        (from != to).then(|| SettingDiff {
            key: key.into(),
            profile,
            filament: targets[i].filament,
            from,
            to,
        })
    });
    Ok(diffs.collect())
}

/// The presets that a setting belongs to, or those that have it when only they know it
fn places(targets: &[Target<'_>], key: &str) -> Result<Vec<usize>, Error> {
    let those = |wanted: &dyn Fn(&Target<'_>) -> bool| -> Vec<usize> {
        let all = targets.iter().enumerate();
        all.filter(|(_, own)| wanted(own)).map(|(i, _)| i).collect()
    };
    match Key::find(key) {
        Some(Key::Setting(setting)) => Ok(those(&|own| own.kind == setting.preset)),
        Some(Key::Note) => Err(Error::Override(format!(
            "{key} is a note of OrcaSlicer about its presets and changes no print"
        ))),
        None => {
            let there = those(&|own| own.settings.contains_key(key));
            if there.is_empty() {
                Err(Error::UnknownSetting(key.into()))
            } else {
                Ok(there)
            }
        }
    }
}

fn value_for(own: &Change, target: &Target<'_>) -> Result<Value, Error> {
    let (key, raw) = (&own.key, own.value.trim());
    let setting = Setting::find(key);
    let base = target.settings.get(key);
    let bad = |why: String| Error::Override(format!("{key} {why}"));
    let is_clear = raw.is_empty();
    if is_clear && setting.is_some_and(|own| !own.is_text) {
        return Err(bad("is no text, so it cannot be empty".into()));
    }
    let shape = setting.map(|own| own.shape);
    let is_list = match (base, shape) {
        (Some(Value::Array(_)), _) => true,
        (_, None | Some(Shape::One | Shape::Number)) => false,
        (Some(_), _) => raw.starts_with('['),
        (None, _) => true,
    };
    let text = || Value::from(own.value.as_str());
    if !is_list {
        return Ok(text());
    }
    let there = base.and_then(Value::as_array).map(Vec::len);
    let there = there.filter(|own| *own > 0);
    let counts_filaments = matches!(shape, Some(Shape::Filaments | Shape::Matrix));
    let usual = match shape {
        Some(Shape::Nozzles) => Some(target.nozzles),
        Some(Shape::Filaments) => target.filaments,
        Some(Shape::Matrix) => target.filaments.map(|own| own * own),
        _ => None,
    };
    let is_free = matches!(shape, Some(Shape::List | Shape::Order));
    if raw.starts_with('[') {
        let items = list(raw).map_err(bad)?;
        let got = items.len();
        // one entry in the file may stand for every nozzle type or filament
        let most = there.filter(|own| *own > 1).or(usual).or(there);
        let fits = match most {
            _ if is_free || (counts_filaments && target.filaments.is_none()) => true,
            None => true,
            // a list of the process may have several values for each filament, such as one for each nozzle
            Some(most) if there.is_none() && target.kind == ProfileKind::Process => {
                got == most || (counts_filaments && got.is_multiple_of(most))
            }
            Some(most) => got == most || there == Some(got),
        };
        return if fits {
            Ok(Value::Array(items))
        } else {
            let most = most.unwrap_or(1);
            Err(bad(format!(
                "takes one value or a list of {most}, and this has {got}"
            )))
        };
    }
    let items = match setting {
        _ if is_free && is_clear => Vec::new(),
        Some(Setting { is_text: true, .. }) if is_free => vec![text()],
        _ => vec![text(); there.or(usual).unwrap_or(1)],
    };
    Ok(Value::Array(items))
}

/// OrcaSlicer reads only texts, so numbers and switches become some
fn list(raw: &str) -> Result<Vec<Value>, String> {
    let items: Vec<Value> =
        serde_json::from_str(raw).map_err(|e| format!("needs a JSON list behind [: {e}"))?;
    if items.is_empty() {
        return Err("has an empty list. An empty value, KEY=, clears a setting".into());
    }
    let text = |own| match own {
        Value::String(_) => Ok(own),
        Value::Number(number) => Ok(Value::String(number.to_string())),
        Value::Bool(is_on) => Ok(Value::String(u8::from(is_on).to_string())),
        other => Err(format!("has a list with {other}, which is no single value")),
    };
    items.into_iter().map(text).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn object(value: Value) -> Map<String, Value> {
        serde_json::from_value(value).unwrap()
    }

    /// Changes a process and a filament for two nozzle types, and gives both with what differs
    fn change(raw: &[&str]) -> Result<(Value, Value, Vec<SettingDiff>), Error> {
        let mut process = object(json!({
            "brim_type": "no_brim",
            "initial_layer_speed": ["30", "35"],
            "wall_loops": 2,
            "post_process": ["/bin/a", "/bin/b"],
            "speed_of_2031": "4",
            "filament_flow_ratio": ["1"],
            "filament_self_index": ["1"],
        }));
        let mut filament = object(json!({
            "nozzle_temperature": ["210", "235"],
            "filament_start_gcode": ["M900 K0.02"],
        }));
        let mut changes = Vec::new();
        for own in raw {
            changes.extend(Change::of(&SettingOverride::parse(own).unwrap())?);
        }
        let mut targets = [
            Target {
                kind: ProfileKind::Process,
                filament: None,
                settings: &mut process,
                nozzles: 2,
                filaments: Some(2),
            },
            Target {
                kind: ProfileKind::Filament,
                filament: Some(1),
                settings: &mut filament,
                nozzles: 2,
                filaments: Some(1),
            },
        ];
        let diffs = apply(&mut targets, &changes)?;
        Ok((process.into(), filament.into(), diffs))
    }

    #[test]
    fn a_change_keeps_the_shape_of_its_setting() {
        for (raw, wanted) in [
            ("brim_type=outer_only", json!("outer_only")),
            ("initial_layer_speed=25", json!(["25", "25"])),
            ("initial_layer_speed=[20, \"22\"]", json!(["20", "22"])),
            ("outer_wall_speed=120", json!(["120", "120"])),
            ("wall_loops=4", json!("4")),
            ("enable_support=1", json!("1")),
            ("post_process=/bin/c", json!(["/bin/c"])),
            ("post_process=[\"/bin/c\"]", json!(["/bin/c"])),
            ("post_process=", json!([])),
            ("notes=", json!("")),
            ("notes=[draft]", json!("[draft]")),
            ("speed_of_2031=5", json!("5")),
            ("outer_wall_filament_id=1", json!("1")),
            ("filament_map=1", json!(["1", "1"])),
            (
                "flush_volumes_vector=[5,6,7,8]",
                json!(["5", "6", "7", "8"]),
            ),
            ("flush_volumes_matrix=9", json!(["9", "9", "9", "9"])),
        ] {
            let (process, _, diffs) = change(&[raw]).unwrap();
            let key = raw.split_once('=').unwrap().0;
            assert_eq!(process[key], wanted, "{raw}");
            assert_eq!((diffs.len(), &diffs[0].to), (1, &wanted), "{raw}");
        }
        for (raw, wanted) in [
            ("nozzle_temperature=215", json!(["215", "215"])),
            ("nozzle_temperature=[215,240]", json!(["215", "240"])),
            ("filament_flow_ratio=[0.98,1]", json!(["0.98", "1"])),
            ("filament_start_gcode=", json!([""])),
            ("initial_layer_fan_speed=20", json!(["20"])),
            ("filament_flow_ratio=0.98", json!(["0.98", "0.98"])),
        ] {
            let (process, filament, diffs) = change(&[raw]).unwrap();
            let key = raw.split_once('=').unwrap().0;
            assert_eq!(filament[key], wanted, "{raw}");
            assert_ne!(process[key], wanted, "{raw}");
            assert_eq!((diffs.len(), diffs[0].filament), (1, Some(1)), "{raw}");
        }
    }

    #[test]
    fn an_earlier_name_writes_the_setting_of_today() {
        for (raw, key, wanted) in [
            ("wall_filament=1", "outer_wall_filament_id", "0"),
            ("wall_filament=2", "outer_wall_filament_id", "2"),
            ("infill_extruder=2", "sparse_infill_filament_id", "2"),
        ] {
            let (process, _, diffs) = change(&[raw]).unwrap();
            assert_eq!(process[key], wanted, "{raw}");
            assert_eq!((diffs.len(), diffs[0].key.as_str()), (1, key), "{raw}");
        }
        let (process, _, diffs) =
            change(&["wall_infill_order=infill/outer wall/inner wall"]).unwrap();
        assert_eq!(process["wall_sequence"], "outer wall/inner wall");
        assert_eq!(process["is_infill_first"], "1");
        assert_eq!(diffs.len(), 2);
    }

    #[test]
    fn the_last_change_counts_and_one_that_changes_nothing_is_no_difference() {
        let (process, _, diffs) = change(&["brim_type=a", "brim_type=b"]).unwrap();
        assert_eq!(process["brim_type"], "b");
        assert_eq!((diffs.len(), &diffs[0].from), (1, &json!("no_brim")));
        assert!(change(&["brim_type=no_brim"]).unwrap().2.is_empty());
    }

    #[test]
    fn a_change_that_orcaslicer_would_drop_is_refused() {
        for (raw, wanted) in [
            ("initial_layer_speed=[25]", "a list of 2, and this has 1"),
            ("initial_layer_speed=[25", "JSON list"),
            ("post_process=[]", "KEY="),
            ("initial_layer_speed=", "cannot be empty"),
            ("filament_map=[1,2,1]", "a list of 2, and this has 3"),
            ("top_one_wall_type=none", "only_one_wall_top"),
            (
                "outer_wall_speed=50%",
                "no percentage for outer_wall_speed. It would leave out outer_wall_speed=50% and print with its default",
            ),
            ("initial_layer_speed=[30,\"50%\"]", "no percentage"),
            ("ironing_angle=-45", "print with 0 for ironing_angle=-45"),
            (
                "ironing_direction=-45",
                "print with 0 for ironing_direction=-45",
            ),
            ("overhang_fan_threshold=[\"5%\"]", "print with 10%"),
            ("filament_self_index=1", "note of OrcaSlicer"),
        ] {
            let message = change(&[raw]).unwrap_err().to_string();
            assert!(message.contains(wanted), "{raw}: {message}");
        }
        for raw in ["brim_typ=outer_only", "bed_temperature=60"] {
            let error = change(&[raw]).unwrap_err();
            let key = raw.split_once('=').unwrap().0;
            assert!(matches!(error, Error::UnknownSetting(own) if own == key));
        }
    }
}
