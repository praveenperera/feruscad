//! What OrcaSlicer knows about its settings: the preset of each, the shape of its value and what it can start

use std::collections::HashMap;
use std::sync::LazyLock;

use serde_json::{Map, Value};

use super::settings::{HookKind, ProfileKind};
use crate::visible::ForeignText;

const TABLE: &str = include_str!("orca-keys.txt");

/// What FerusCAD reads from a filament profile besides the settings of OrcaSlicer
const OWN: [&str; 2] = ["currency", "filament_cost_currency"];

/// The settings that were percentages in early versions. OrcaSlicer leaves out all of a list for one percentage in it
const NO_PERCENTAGE: [&str; 7] = [
    "initial_layer_print_height",
    "initial_layer_speed",
    "internal_solid_infill_speed",
    "outer_wall_speed",
    "support_interface_speed",
    "support_object_xy_distance",
    "top_surface_speed",
];

/// How many values a setting has, and what they count
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shape {
    One,
    List,
    Nozzles,
    Filaments,
    Matrix,
    Order,
    Number,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Setting {
    pub preset: ProfileKind,
    pub shape: Shape,
    pub is_text: bool,
    pub hook: Option<HookKind>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Key {
    Setting(Setting),
    /// What OrcaSlicer keeps about its presets
    Note,
}

/// The name that a setting of an earlier version has today
#[derive(Clone, Copy)]
struct Renamed {
    name: &'static str,
    /// Whether 1 meant any filament, which is 0 today
    has_one_for_any: bool,
}

struct Table {
    keys: HashMap<&'static str, Key>,
    renamed: HashMap<&'static str, Renamed>,
}

static KEYS: LazyLock<Table> = LazyLock::new(|| {
    let mut table = Table {
        keys: HashMap::new(),
        renamed: HashMap::new(),
    };
    let mut heading = "";
    for line in TABLE.lines().filter(|line| !line.starts_with('#')) {
        if let Some(own) = line.strip_prefix('[').and_then(|own| own.strip_suffix(']')) {
            heading = own;
        } else if let Some(what) = heading.strip_prefix("renamed") {
            let pairs = line
                .split_whitespace()
                .filter_map(|own| own.split_once('='));
            table.renamed.extend(pairs.map(|(old, name)| {
                let has_one_for_any = what == " number";
                let today = Renamed {
                    name,
                    has_one_for_any,
                };
                (old, today)
            }));
        } else {
            let key = key_of(heading);
            let names = line.split_whitespace();
            table.keys.extend(names.map(|name| (name, key)));
        }
    }
    let own = Key::Setting(Setting {
        preset: ProfileKind::Filament,
        shape: Shape::One,
        is_text: true,
        hook: None,
    });
    table.keys.extend(OWN.map(|name| (name, own)));
    table
});

fn key_of(heading: &str) -> Key {
    let words: Vec<&str> = heading.split(' ').collect();
    let preset = match words[0] {
        "machine" => ProfileKind::Machine,
        "filament" => ProfileKind::Filament,
        "process" => ProfileKind::Process,
        _ => return Key::Note,
    };
    let shape = match words[1] {
        "one" => Shape::One,
        "list" => Shape::List,
        "nozzles" => Shape::Nozzles,
        "filaments" => Shape::Filaments,
        "matrix" => Shape::Matrix,
        "order" => Shape::Order,
        "number" => Shape::Number,
        other => unreachable!("the table has no shape {other}"),
    };
    let what = words.get(2).copied();
    Key::Setting(Setting {
        preset,
        shape,
        is_text: what.is_some(),
        hook: match what {
            Some("gcode") => Some(HookKind::Gcode),
            Some("program") => Some(HookKind::Program),
            _ => None,
        },
    })
}

impl Key {
    /// Looks for a key by its name of today
    pub fn find(name: &str) -> Option<Self> {
        KEYS.keys.get(name).copied()
    }
}

impl Setting {
    /// Looks for a setting by its name of today
    pub fn find(name: &str) -> Option<Self> {
        match Key::find(name)? {
            Key::Setting(own) => Some(own),
            Key::Note => None,
        }
    }
}

/// The settings of a file under the names and with the meanings of today
///
/// OrcaSlicer reads them in the order of their names, so the last one counts when two names lead to one setting
pub(super) fn of_today(settings: Map<String, Value>) -> Map<String, Value> {
    let mut all: Vec<_> = settings.into_iter().collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all.into_iter()
        .flat_map(|(key, value)| one_of_today(key, value))
        .collect()
}

/// What OrcaSlicer prints with instead of a value that it does not take
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Instead {
    Value(&'static str),
    /// It leaves the value out, and has its own for the setting of this name
    Default(&'static str),
}

/// What OrcaSlicer takes instead of a value, or nothing if it takes the value
pub(super) fn instead_of(key: &str, value: &Value) -> Option<Instead> {
    if let Some(key) = NO_PERCENTAGE.into_iter().find(|own| *own == key) {
        return has_percentage(value).then_some(Instead::Default(key));
    }
    let only = match value.as_array().map(Vec::as_slice) {
        Some([one]) => one.as_str(),
        _ => value.as_str(),
    };
    match (key, only) {
        ("prime_tower_rib_wall", _) if value != "1" => {
            Some(Instead::Default("wipe_tower_wall_type"))
        }
        ("top_one_wall_type", _) if value == "none" => Some(Instead::Default("only_one_wall_top")),
        ("draft_shield", Some("limited")) => Some(Instead::Value("disabled")),
        ("ironing_angle" | "ironing_direction", Some(own)) if own.starts_with('-') => {
            Some(Instead::Value("0"))
        }
        ("overhang_fan_threshold", Some("5%")) => Some(Instead::Value("10%")),
        ("wall_direction", Some("auto")) => Some(Instead::Value("ccw")),
        _ => None,
    }
}

fn has_percentage(value: &Value) -> bool {
    match value {
        Value::String(text) => text.contains('%'),
        Value::Array(items) => items.iter().any(has_percentage),
        _ => false,
    }
}

/// What one setting is today. It is two when it was split, and keeps its name when OrcaSlicer leaves it out
pub(super) fn one_of_today(key: String, value: Value) -> Vec<(String, Value)> {
    let today = KEYS.renamed.get(key.as_str());
    let Some(today) = today.filter(|_| instead_of(&key, &value).is_none()) else {
        return vec![(key, value)];
    };
    let name = today.name.to_owned();
    // OrcaSlicer gives only single values another meaning
    let changed = match (key.as_str(), value.as_str()) {
        (_, Some("1")) if today.has_one_for_any => "0",
        ("rotate_solid_infill_direction", Some("1")) => "0,90",
        ("prime_tower_rib_wall", Some("1")) => "rib",
        ("top_one_wall_type", Some(_)) => "1",
        ("wall_infill_order", Some(order)) => {
            let sequence = match order {
                "inner wall/outer wall/infill" | "infill/inner wall/outer wall" => {
                    "inner wall/outer wall"
                }
                "outer wall/inner wall/infill" | "infill/outer wall/inner wall" => {
                    "outer wall/inner wall"
                }
                "inner-outer-inner wall/infill" => "inner-outer-inner wall",
                other => other,
            };
            let mut both = vec![(name, sequence.into())];
            if order.starts_with("infill/") {
                both.push(("is_infill_first".into(), "1".into()));
            }
            return both;
        }
        _ => return vec![(name, value)],
    };
    vec![(name, changed.into())]
}

/// The name of today for one of an earlier version
pub(super) fn name_of_today(name: &str) -> Option<&'static str> {
    KEYS.renamed.get(name).map(|own| own.name)
}

/// The names of all settings that `--set` can give without one in the profiles
pub fn setting_names() -> impl Iterator<Item = &'static str> {
    let keys = KEYS.keys.iter();
    keys.filter(|(_, key)| matches!(key, Key::Setting(_)))
        .map(|(name, _)| *name)
}

/// What a value starts when OrcaSlicer uses it
///
/// A name that the table does not have counts by its words, unless the value is a mere switch or number
pub(super) fn hook_of(name: &str, value: &Value) -> Option<HookKind> {
    if let Some(known) = Key::find(name) {
        return match known {
            Key::Setting(own) => own.hook,
            Key::Note => None,
        };
    }
    let low = name.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| low.contains(word));
    let kind = if has(&[
        "post_process",
        "script",
        "plugin",
        "command",
        "program",
        "exec",
    ]) {
        HookKind::Program
    } else if has(&["gcode", "g_code"]) {
        HookKind::Gcode
    } else {
        return None;
    };
    hook_texts(value)
        .iter()
        .any(|own| !is_plain(own))
        .then_some(kind)
}

fn is_plain(text: &str) -> bool {
    let text = text.trim();
    matches!(text, "true" | "false" | "nil") || text.trim_end_matches('%').parse::<f64>().is_ok()
}

/// The values of a hook that are not blank
pub(super) fn hook_texts(value: &Value) -> Vec<ForeignText> {
    match value {
        Value::Null => Vec::new(),
        Value::String(text) if text.trim().is_empty() => Vec::new(),
        Value::String(text) => vec![text.as_str().into()],
        Value::Array(items) => items.iter().flat_map(hook_texts).collect(),
        other => vec![other.to_string().into()],
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::SETTINGS_VERSION;
    use super::*;

    #[test]
    fn each_name_has_one_place_and_each_earlier_name_leads_to_it() {
        let names = TABLE
            .lines()
            .take_while(|line| *line != "[renamed]")
            .filter(|line| !line.starts_with(['#', '[']))
            .flat_map(str::split_whitespace);
        assert_eq!(names.count() + OWN.len(), KEYS.keys.len());
        assert!(KEYS.keys.len() > 800);
        for (old, today) in &KEYS.renamed {
            assert!(
                KEYS.keys.contains_key(today.name) && !KEYS.keys.contains_key(old),
                "{old}"
            );
        }
        assert!(TABLE.contains(SETTINGS_VERSION));
    }

    #[test]
    fn keys_go_to_the_preset_of_orcaslicer() {
        use ProfileKind::{Filament, Machine, Process};
        for (name, preset, shape) in [
            ("initial_layer_fan_speed", Filament, Shape::Filaments),
            ("ironing_fan_speed", Filament, Shape::Filaments),
            ("pellet_flow_coefficient", Filament, Shape::Filaments),
            ("nozzle_temperature", Filament, Shape::Nozzles),
            ("nozzle_diameter", Machine, Shape::Nozzles),
            ("bed_mesh_min", Machine, Shape::One),
            ("initial_layer_speed", Process, Shape::Nozzles),
            ("support_interface_filament", Process, Shape::Number),
            ("outer_wall_filament_id", Process, Shape::Number),
            ("post_process", Process, Shape::List),
        ] {
            let own = Setting::find(name).unwrap();
            assert_eq!((own.preset, own.shape), (preset, shape), "{name}");
        }
        assert_eq!(Key::find("initial_layer_sped"), None);
        assert_eq!(Key::find("filament_self_index"), Some(Key::Note));
    }

    #[test]
    fn earlier_names_become_those_of_today_with_their_meaning() {
        for (old, today) in [
            (
                json!({"wall_filament": "1"}),
                json!({"outer_wall_filament_id": "0"}),
            ),
            (
                json!({"wall_filament": "2"}),
                json!({"outer_wall_filament_id": "2"}),
            ),
            (
                json!({"support_material_extruder": "1"}),
                json!({"support_filament": "1"}),
            ),
            (
                json!({"tool_change_gcode": "T1"}),
                json!({"change_filament_gcode": "T1"}),
            ),
            (
                json!({"ixex_mode_gcodes": ["T0"]}),
                json!({"imex_mode_gcodes": ["T0"]}),
            ),
            (
                json!({"prime_tower_rib_wall": "1"}),
                json!({"wipe_tower_wall_type": "rib"}),
            ),
            (
                json!({"prime_tower_rib_wall": "0", "top_one_wall_type": "none"}),
                json!({"prime_tower_rib_wall": "0", "top_one_wall_type": "none"}),
            ),
            (
                json!({"wall_infill_order": "infill/outer wall/inner wall", "is_infill_first": "0"}),
                json!({"wall_sequence": "outer wall/inner wall", "is_infill_first": "1"}),
            ),
            // the later one of two names in the order of the alphabet
            (
                json!({"wall_filament": "2", "outer_wall_filament_id": "3"}),
                json!({"outer_wall_filament_id": "2"}),
            ),
            (
                json!({"infill_extruder": "2", "sparse_infill_filament_id": "3"}),
                json!({"sparse_infill_filament_id": "3"}),
            ),
            (json!({"speed_of_2031": "1"}), json!({"speed_of_2031": "1"})),
        ] {
            let own = of_today(serde_json::from_value(old).unwrap());
            assert_eq!(Value::Object(own), today);
        }
    }

    #[test]
    fn values_that_orcaslicer_does_not_take_are_known() {
        use Instead::{Default, Value};
        for (key, value, wanted) in [
            (
                "outer_wall_speed",
                json!("50%"),
                Some(Default("outer_wall_speed")),
            ),
            (
                "initial_layer_speed",
                json!(["30", "50%"]),
                Some(Default("initial_layer_speed")),
            ),
            ("outer_wall_speed", json!(["60", "60"]), None),
            ("small_perimeter_speed", json!(["50%"]), None),
            (
                "prime_tower_rib_wall",
                json!("0"),
                Some(Default("wipe_tower_wall_type")),
            ),
            ("prime_tower_rib_wall", json!("1"), None),
            (
                "top_one_wall_type",
                json!("none"),
                Some(Default("only_one_wall_top")),
            ),
            ("top_one_wall_type", json!("all top"), None),
            ("ironing_angle", json!("-45"), Some(Value("0"))),
            ("ironing_angle", json!("45"), None),
            ("draft_shield", json!("limited"), Some(Value("disabled"))),
            ("wall_direction", json!("auto"), Some(Value("ccw"))),
            ("overhang_fan_threshold", json!(["5%"]), Some(Value("10%"))),
        ] {
            assert_eq!(instead_of(key, &value), wanted, "{key} {value}");
        }
        for key in NO_PERCENTAGE {
            assert!(Setting::find(key).is_some(), "{key}");
        }
    }

    #[test]
    fn hooks_are_those_of_orcaslicer_and_new_names_count_by_their_words() {
        use HookKind::{Gcode, Program};
        for (name, value, wanted) in [
            ("imex_mode_gcodes", json!(["M605 S2"]), Some(Gcode)),
            ("tool_change_gcode", json!("T1"), Some(Gcode)),
            ("slicing_pipeline_plugin", json!(["a;b;c"]), Some(Program)),
            ("post_process", json!(["/bin/x"]), Some(Program)),
            ("high_precision_gcode", json!("1"), None),
            ("emit_machine_limits_to_gcode", json!("1"), None),
            ("gcode_flavor", json!("klipper"), None),
            ("wipe_gcodes_of_2031", json!(["", "G1"]), Some(Gcode)),
            ("quiet_gcode_of_2031", json!("1"), None),
            ("finish_script_of_2031", json!("/bin/x"), Some(Program)),
            ("color_of_2031", json!("red"), None),
        ] {
            assert_eq!(hook_of(name, &value), wanted, "{name}");
        }
    }
}
