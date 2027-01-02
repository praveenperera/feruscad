//! The settings of a 3MF file: one machine, one process and a list of filaments, each with its nozzle types

use std::ops::Range;

use serde_json::{Map, Value, json};

use super::keys::{Instead, Key, Setting, Shape, hook_of, hook_texts, instead_of, name_of_today};
use super::overrides::length;
use super::settings::{AdaptedSetting, EmbeddedHook, FilamentReason, ListedFilament, ProfileKind};
use crate::visible::ForeignText;

/// What a preset file says about itself besides its settings
const FILE_KEYS: [&str; 11] = [
    "type",
    "name",
    "from",
    "version",
    "url",
    "includes",
    "instantiation",
    "setting_id",
    "filament_id",
    "description",
    "is_custom_defined",
];

/// `MAXIMUM_EXTRUDER_NUMBER` of OrcaSlicer
const MOST_FILAMENTS: usize = 64;

/// The most bytes in the name of a filament or a version
const MOST_NAME: usize = 1 << 10;

/// The memory for copies of values that count for several filaments or slots. Real projects need a few KiB
const MOST_COPIED: usize = 16 << 20;

/// What is left of the memory for copies. Without it a few KiB of 3MF could ask for more than a computer has
struct Room(usize);

impl Room {
    fn copy(&mut self, value: &Value) -> Option<Value> {
        self.0 = self.0.checked_sub(weight(value))?;
        Some(value.clone())
    }
}

/// About the memory that a value takes
fn weight(value: &Value) -> usize {
    let inner = match value {
        Value::String(text) => text.len(),
        Value::Array(items) => items.iter().map(weight).sum(),
        Value::Object(own) => own.iter().map(|(key, own)| key.len() + weight(own)).sum(),
        Value::Null | Value::Bool(_) | Value::Number(_) => 0,
    };
    size_of::<Value>() + inner
}

/// The flat settings of a project, split into presets
#[derive(Debug)]
pub(super) struct Split {
    pub machine: Map<String, Value>,
    pub process: Map<String, Value>,
    pub filaments: Vec<(ListedFilament, Map<String, Value>)>,
    /// The keys that OrcaSlicer may not know
    pub unknown: Vec<ForeignText>,
}

/// Which filament each value of a list for nozzle types belongs to
struct Owners(Vec<usize>);

impl Owners {
    fn of(raw: &Map<String, Value>, filaments: usize) -> Result<Self, String> {
        let count = length(raw, "filament_extruder_variant").unwrap_or(filaments);
        let said = raw.get("filament_self_index").and_then(Value::as_array);
        let said: Vec<usize> = said
            .into_iter()
            .flatten()
            .filter_map(|own| own.as_str()?.parse::<usize>().ok()?.checked_sub(1))
            .collect();
        let is_whole = said.len() == count
            && said.iter().all(|own| *own < filaments)
            && (0..filaments).all(|own| said.contains(&own));
        if is_whole {
            Ok(Self(said))
        } else if count == filaments || count == 1 {
            // an older file has one nozzle type for each filament, or a default without a meaning
            Ok(Self((0..filaments).collect()))
        } else if filaments == 1 {
            Ok(Self(vec![0; count]))
        } else {
            Err(format!(
                "filament_self_index does not say which of the {count} nozzle types belong to which of the {filaments} filaments"
            ))
        }
    }
}

/// The values of each filament in a setting of all of them
fn share(
    key: &str,
    value: &Value,
    shape: Option<Shape>,
    owners: &Owners,
    filaments: usize,
    room: &mut Room,
) -> Result<Vec<Value>, String> {
    let mut common = || {
        let copies = (0..filaments).map(|_| room.copy(value));
        copies.collect::<Option<_>>().ok_or_else(|| {
            format!("{key} is too long for a copy in each of the {filaments} filaments")
        })
    };
    let Some(items) = value.as_array() else {
        return common();
    };
    let each =
        |own: &dyn Fn(usize) -> Vec<Value>| (0..filaments).map(own).map(Value::Array).collect();
    if shape == Some(Shape::Nozzles) && items.len() == owners.0.len() {
        return Ok(each(&|filament| {
            let own = items.iter().zip(&owners.0);
            own.filter(|(_, owner)| **owner == filament)
                .map(|(item, _)| item.clone())
                .collect()
        }));
    }
    match items.len() {
        0 | 1 => common(),
        many if many.is_multiple_of(filaments) => Ok(each(&|filament| {
            items[part(filament, many / filaments)].to_vec()
        })),
        many => Err(format!(
            "{key} has {many} values, which fit no list of {filaments} filaments"
        )),
    }
}

fn part(place: usize, size: usize) -> Range<usize> {
    place * size..(place + 1) * size
}

/// The first text that says something at a place of a list, or the only one
fn name_at<'a>(raw: &'a Map<String, Value>, keys: &[&str], place: usize) -> Option<&'a str> {
    let texts = keys.iter().filter_map(|key| match raw.get(*key)? {
        Value::Array(items) => items.get(place)?.as_str(),
        other => other.as_str(),
    });
    texts.map(str::trim).find(|own| !own.is_empty())
}

impl Split {
    pub fn new(raw: Map<String, Value>) -> Result<Self, String> {
        // the one that OrcaSlicer counts by is first
        let count = [
            "filament_colour",
            "filament_settings_id",
            "filament_type",
            "filament_diameter",
            "filament_density",
        ]
        .into_iter()
        .find_map(|key| length(&raw, key))
        .unwrap_or(1);
        if count > MOST_FILAMENTS {
            return Err(format!(
                "the file has {count} filaments, and OrcaSlicer can have {MOST_FILAMENTS}"
            ));
        }
        for key in ["version", "filament_settings_id", "filament_type"] {
            let is_long = |own: &Value| own.as_str().is_some_and(|own| own.len() > MOST_NAME);
            let is_any_long = |own: &Value| match own {
                Value::Array(items) => items.iter().any(is_long),
                other => is_long(other),
            };
            if raw.get(key).is_some_and(is_any_long) {
                return Err(format!("{key} has a text of more than {MOST_NAME} bytes"));
            }
        }
        let owners = Owners::of(&raw, count)?;
        let start = |kind: ProfileKind, name: &str| {
            let mut preset = Map::new();
            preset.insert("type".into(), json!(kind));
            preset.insert("name".into(), name.into());
            preset.insert("from".into(), "User".into());
            preset.insert("instantiation".into(), "true".into());
            if let Some(version) = raw.get("version").filter(|own| own.is_string()) {
                preset.insert("version".into(), version.clone());
            }
            preset
        };
        let machine = name_at(&raw, &["printer_settings_id", "printer_model"], 0);
        let process = name_at(&raw, &["print_settings_id"], 0);
        let filaments = (0..count).zip(1..).map(|(place, number)| {
            let material = name_at(&raw, &["filament_type"], place).unwrap_or_default();
            let name = name_at(&raw, &["filament_settings_id", "filament_type"], place);
            let name = name.unwrap_or("3MF filament");
            let listed = ListedFilament {
                number,
                name: name.into(),
                material: material.into(),
            };
            (listed, start(ProfileKind::Filament, name))
        });
        let mut split = Self {
            machine: start(ProfileKind::Machine, machine.unwrap_or("3MF machine")),
            process: start(ProfileKind::Process, process.unwrap_or("3MF process")),
            filaments: filaments.collect(),
            unknown: Vec::new(),
        };
        let mut room = Room(MOST_COPIED);
        for (key, value) in raw {
            if !FILE_KEYS.contains(&key.as_str()) {
                split.take(key, value, &owners, &mut room)?;
            }
        }
        Ok(split)
    }

    fn take(
        &mut self,
        key: String,
        value: Value,
        owners: &Owners,
        room: &mut Room,
    ) -> Result<(), String> {
        let count = self.filaments.len();
        let setting = match Key::find(&key) {
            Some(Key::Setting(own)) => own,
            Some(Key::Note) => return Ok(()),
            None if name_of_today(&key).is_some() => {
                // OrcaSlicer leaves out its value, which a job tells
                self.process.insert(key, value);
                return Ok(());
            }
            None => {
                self.unknown.push(key.as_str().into());
                // a name that OrcaSlicer may have got since. A value for each filament goes to the filaments
                let is_each =
                    key.starts_with("filament_") && value.as_array().map(Vec::len) == Some(count);
                if is_each {
                    let shares = share(&key, &value, None, owners, count, room)?;
                    self.give(&key, shares);
                } else {
                    self.process.insert(key, value);
                }
                return Ok(());
            }
        };
        match setting.preset {
            ProfileKind::Machine => drop(self.machine.insert(key, value)),
            ProfileKind::Process => drop(self.process.insert(key, value)),
            ProfileKind::Filament => {
                let shares = share(&key, &value, Some(setting.shape), owners, count, room)?;
                self.give(&key, shares);
            }
        }
        Ok(())
    }

    fn give(&mut self, key: &str, shares: Vec<Value>) {
        for ((_, preset), share) in self.filaments.iter_mut().zip(shares) {
            preset.insert(key.into(), share);
        }
    }
}

/// Picks a filament for each slot of the design. Places count from 0
pub(super) fn choose(
    asked: Option<&[usize]>,
    used: &[usize],
    filaments: usize,
    slots: usize,
) -> Option<(Vec<usize>, FilamentReason)> {
    let (places, reason) = match (asked, used) {
        (Some([one]), _) => (vec![*one; slots], FilamentReason::Picked),
        (Some(own), _) => (own.to_vec(), FilamentReason::Picked),
        (None, _) if filaments == 1 => (vec![0; slots], FilamentReason::OnlyOne),
        (None, _) if filaments == slots => ((0..slots).collect(), FilamentReason::SameCount),
        (None, [one]) => (vec![*one; slots], FilamentReason::OnlyOneUsed),
        (None, _) => return None,
    };
    (places.len() == slots && places.iter().all(|own| *own < filaments)).then_some((places, reason))
}

/// Puts the settings of the process that count filaments into the order of the slots
pub(super) fn fit(
    process: &mut Map<String, Value>,
    places: &[usize],
    filaments: usize,
) -> Vec<AdaptedSetting> {
    let mut adapted = Vec::new();
    if places.iter().copied().eq(0..filaments) {
        return adapted;
    }
    let counting: Vec<(String, Shape)> = process
        .keys()
        .filter_map(|key| {
            let shape = Setting::find(key)?.shape;
            let counts = matches!(
                shape,
                Shape::Filaments | Shape::Matrix | Shape::Order | Shape::Number
            );
            counts.then(|| (key.clone(), shape))
        })
        .collect();
    let mut room = Room(MOST_COPIED);
    for (key, shape) in counting {
        let from = process[&key].clone();
        let (to, reason) = match shape {
            Shape::Number => number(&from, places),
            Shape::Order if is_blank(&from) => (None, None),
            Shape::Order => (None, Some("it counts all filaments of the file".into())),
            _ => match picked(&from, shape, places, filaments, &mut room) {
                Some(own) => (Some(own), None),
                None => (
                    None,
                    Some("it has too few or too many values for the filaments".into()),
                ),
            },
        };
        match &to {
            Some(own) => process.insert(key.clone(), own.clone()),
            None => process.remove(&key),
        };
        if let Some(reason) = reason {
            adapted.push(AdaptedSetting {
                key,
                from,
                to: to.unwrap_or(Value::Null),
                reason,
            });
        }
    }
    adapted
}

/// Puts what OrcaSlicer prints with in the place of values that it does not take
pub(super) fn settle(process: &mut Map<String, Value>) -> Vec<AdaptedSetting> {
    let found: Vec<(String, Instead)> = process
        .iter()
        .filter_map(|(key, value)| Some((key.clone(), instead_of(key, value)?)))
        .collect();
    let settled = found.into_iter().filter_map(|(key, instead)| {
        let from = process.remove(&key)?;
        let (to, reason) = match instead {
            Instead::Value(own) => {
                process.insert(key.clone(), own.into());
                (own.into(), "OrcaSlicer takes this value instead".into())
            }
            Instead::Default(name) => {
                let reason = if name == key {
                    "OrcaSlicer takes no percentage here and uses its default".into()
                } else if process.contains_key(name) {
                    format!("OrcaSlicer leaves it out and takes {name}")
                } else {
                    format!("OrcaSlicer leaves it out and uses its default for {name}")
                };
                (Value::Null, reason)
            }
        };
        Some(AdaptedSetting {
            key,
            from,
            to,
            reason,
        })
    });
    settled.collect()
}

fn is_blank(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.iter().all(is_blank),
        other => other
            .as_str()
            .is_some_and(|own| matches!(own.trim(), "" | "0")),
    }
}

/// The values of the picked filaments
fn picked(
    value: &Value,
    shape: Shape,
    places: &[usize],
    filaments: usize,
    room: &mut Room,
) -> Option<Value> {
    let Some(items) = value.as_array().filter(|own| own.len() > 1) else {
        return Some(value.clone());
    };
    if !items.len().is_multiple_of(filaments) {
        return None;
    }
    let chosen = if shape == Shape::Matrix {
        // one square for each nozzle
        let square = filaments * filaments;
        if !items.len().is_multiple_of(square) {
            return None;
        }
        let squares = items.chunks(square);
        squares
            .flat_map(|own| {
                let rows = places.iter().map(|row| &own[part(*row, filaments)]);
                rows.flat_map(|row| places.iter().map(|column| &row[*column]))
            })
            .map(|own| room.copy(own))
            .collect::<Option<_>>()?
    } else {
        let size = items.len() / filaments;
        let parts = places.iter().map(|own| &items[part(*own, size)]);
        let copies = parts.flatten().map(|own| room.copy(own));
        copies.collect::<Option<_>>()?
    };
    Some(Value::Array(chosen))
}

/// The slot of a filament that a setting names
fn number(from: &Value, places: &[usize]) -> (Option<Value>, Option<String>) {
    let text = from.as_str().map(str::trim);
    let named: Option<usize> = text.and_then(|own| own.parse().ok());
    let Some(place) = named.and_then(|own| own.checked_sub(1)) else {
        return (Some(from.clone()), None);
    };
    let filament = place + 1;
    match places.iter().position(|own| *own == place) {
        Some(slot) if slot == place => (Some(from.clone()), None),
        Some(slot) => {
            let slot = slot + 1;
            let reason = format!("filament {filament} of the file is in slot {slot}");
            (Some(slot.to_string().into()), Some(reason))
        }
        None => {
            let reason = format!("no slot has filament {filament} of the file");
            (None, Some(reason))
        }
    }
}

/// The programs and the G-code in a preset
pub(super) fn hooks(
    profile: ProfileKind,
    filament: Option<u32>,
    settings: &Map<String, Value>,
) -> impl Iterator<Item = EmbeddedHook> {
    settings.iter().filter_map(move |(key, value)| {
        let kind = hook_of(key, value)?;
        let values = hook_texts(value);
        (!values.is_empty()).then(|| EmbeddedHook {
            kind,
            profile,
            filament,
            key: key.as_str().into(),
            values,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(raw: Value) -> Result<Split, String> {
        Split::new(serde_json::from_value(raw).unwrap())
    }

    #[test]
    fn one_filament_keeps_the_values_of_all_its_nozzle_types() {
        for index in [json!(["1", "1"]), json!(["1"])] {
            let own = split(json!({
                "filament_colour": ["#FFFFFF"],
                "filament_extruder_variant": ["Direct Drive Standard", "Direct Drive High Flow"],
                "filament_self_index": index,
                "nozzle_temperature": ["210", "235"],
                "filament_density": ["1.24"],
            }))
            .unwrap();
            let [(_, filament)] = own.filaments.as_slice() else {
                panic!("{:?}", own.filaments);
            };
            assert_eq!(filament["nozzle_temperature"], json!(["210", "235"]));
            assert_eq!(filament["filament_density"], json!(["1.24"]));
            assert_eq!(length(filament, "filament_extruder_variant"), Some(2));
        }
    }

    #[test]
    fn each_of_several_filaments_gets_its_own_values() {
        let own = split(json!({
            "filament_colour": ["#111111", "#222222"],
            "filament_settings_id": ["Shop PETG", "Shop PLA"],
            "filament_type": ["PETG", "PLA"],
            "filament_extruder_variant": ["a", "b", "a"],
            "filament_self_index": ["1", "1", "2"],
            "nozzle_temperature": ["240", "250", "210"],
            "filament_density": ["1.27", "1.24"],
            "filament_cost": ["25"],
            "currency": "EUR",
            "filament_of_2031": ["x", "y"],
            "speed_of_2031": "4",
            "filament_settings_note": ["1", "2", "3"],
        }))
        .unwrap();
        let [(first, petg), (second, pla)] = own.filaments.as_slice() else {
            panic!("{:?}", own.filaments);
        };
        assert_eq!(first.to_string(), r#"1 = "Shop PETG" ("PETG")"#);
        assert_eq!((second.number, &*second.name), (2, "Shop PLA"));
        for (key, one, two) in [
            ("nozzle_temperature", json!(["240", "250"]), json!(["210"])),
            ("filament_density", json!(["1.27"]), json!(["1.24"])),
            ("filament_cost", json!(["25"]), json!(["25"])),
            ("currency", json!("EUR"), json!("EUR")),
            ("filament_of_2031", json!(["x"]), json!(["y"])),
        ] {
            assert_eq!((&petg[key], &pla[key]), (&one, &two), "{key}");
        }
        assert_eq!(own.process["speed_of_2031"], "4");
        assert_eq!(
            own.process["filament_settings_note"],
            json!(["1", "2", "3"])
        );
        let unknown = [
            "filament_of_2031",
            "filament_settings_note",
            "speed_of_2031",
        ];
        let mut named = own.unknown;
        named.sort();
        assert_eq!(named, unknown);
    }

    #[test]
    fn a_list_without_an_owner_for_each_value_is_refused() {
        let three = ["a", "b", "c"];
        let error =
            split(json!({"filament_colour": ["", ""], "filament_type": three})).unwrap_err();
        assert!(error.contains("filament_type has 3 values"), "{error}");
        let error = split(json!({"filament_colour": ["", ""], "filament_extruder_variant": three}))
            .unwrap_err();
        assert!(error.contains("3 nozzle types"), "{error}");
    }

    #[test]
    fn a_small_file_cannot_ask_for_many_long_copies() {
        let with = |filaments: usize, note: usize| {
            split(json!({
                "filament_colour": vec![""; filaments],
                "filament_notes": ["n".repeat(note)],
            }))
        };
        let error = with(200_000, 20_000).unwrap_err();
        assert!(error.contains("200000 filaments"), "{error}");
        assert!(with(65, 0).is_err());
        let error = with(64, 15 << 20).unwrap_err();
        assert!(
            error.contains("filament_notes is too long for a copy in each of the 64"),
            "{error}"
        );
        let own = with(64, 20_000).unwrap();
        let [(_, first), .., (last, _)] = own.filaments.as_slice() else {
            panic!("{}", own.filaments.len());
        };
        assert_eq!(last.number, 64);
        assert_eq!(
            first["filament_notes"][0].as_str().map(str::len),
            Some(20_000)
        );
        assert!(with(1, 1 << 20).is_ok());

        let error = split(json!({"filament_settings_id": "n".repeat(1025)})).unwrap_err();
        assert!(error.contains("filament_settings_id"), "{error}");

        let long = "9".repeat(1 << 20);
        let raw = json!({"flush_volumes_vector": [long, "1"], "flush_volumes_matrix": ["0", "0"]});
        let mut own = serde_json::from_value(raw).unwrap();
        let adapted = fit(&mut own, &[0; 32], 1);
        assert_eq!(adapted.len(), 1, "{:?}", adapted[0].reason);
        assert_eq!(adapted[0].key, "flush_volumes_vector");
        assert_eq!(length(&own, "flush_volumes_matrix"), Some(2 * 32 * 32));
    }

    #[test]
    fn filaments_are_chosen_only_when_it_is_clear_which() {
        use FilamentReason::{OnlyOne, OnlyOneUsed, Picked, SameCount};
        for (asked, used, filaments, slots, wanted) in [
            (None, &[][..], 1, 2, Some((vec![0, 0], OnlyOne))),
            (None, &[1], 2, 1, Some((vec![1], OnlyOneUsed))),
            (None, &[0, 1], 2, 1, None),
            (None, &[], 2, 1, None),
            (None, &[1], 2, 2, Some((vec![0, 1], SameCount))),
            (None, &[0, 1], 3, 2, None),
            (Some(&[1][..]), &[0], 2, 3, Some((vec![1, 1, 1], Picked))),
            (Some(&[2, 0]), &[], 3, 2, Some((vec![2, 0], Picked))),
            (Some(&[2, 0]), &[], 3, 3, None),
            (Some(&[3]), &[], 3, 1, None),
            (None, &[7], 2, 1, None),
        ] {
            let got = choose(asked, used, filaments, slots);
            assert_eq!(got, wanted, "{asked:?} {used:?} {filaments} {slots}");
        }
    }

    #[test]
    fn settings_that_count_filaments_follow_the_slots() {
        let raw = json!({
            "filament_colour": ["#1", "#2", "#3"],
            "flush_volumes_vector": ["1", "2", "3", "4", "5", "6"],
            "flush_volumes_matrix": ["0", "12", "13", "21", "0", "23", "31", "32", "0"],
            "first_layer_print_sequence": ["3", "1", "2"],
            "other_layers_print_sequence": ["0"],
            "support_filament": "0",
            "support_interface_filament": "3",
            "outer_wall_filament_id": "2",
            "wipe_tower_filament": "1",
            "wipe_tower_x": ["15"],
        });
        let whole: Map<String, Value> = serde_json::from_value(raw).unwrap();
        let mut same = whole.clone();
        assert!(fit(&mut same, &[0, 1, 2], 3).is_empty());
        assert_eq!(same, whole);

        let mut own = whole;
        let adapted = fit(&mut own, &[2, 0], 3);
        assert_eq!(
            Value::Object(own),
            json!({
                "filament_colour": ["#3", "#1"],
                "flush_volumes_vector": ["5", "6", "1", "2"],
                "flush_volumes_matrix": ["0", "31", "13", "0"],
                "support_filament": "0",
                "support_interface_filament": "1",
                "wipe_tower_filament": "2",
                "wipe_tower_x": ["15"],
            })
        );
        let adapted: Vec<_> = adapted
            .iter()
            .map(|own| (own.key.as_str(), &own.to, own.reason.as_str()))
            .collect();
        assert_eq!(
            adapted,
            [
                (
                    "first_layer_print_sequence",
                    &Value::Null,
                    "it counts all filaments of the file"
                ),
                (
                    "outer_wall_filament_id",
                    &Value::Null,
                    "no slot has filament 2 of the file"
                ),
                (
                    "support_interface_filament",
                    &json!("1"),
                    "filament 3 of the file is in slot 1"
                ),
                (
                    "wipe_tower_filament",
                    &json!("2"),
                    "filament 1 of the file is in slot 2"
                ),
            ]
        );
    }
}
