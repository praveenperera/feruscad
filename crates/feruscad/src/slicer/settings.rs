//! Presets, changes to single settings and what a slice took from a 3MF file

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::visible::ForeignText;

/// The version of OrcaSlicer whose settings FerusCAD knows by name
pub const SETTINGS_VERSION: &str = "2.6.0-dev";

/// Which of OrcaSlicer's three presets a setting belongs to
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum ProfileKind {
    /// Machine and nozzle preset
    Machine,
    /// Material preset
    Filament,
    /// Print process preset
    Process,
}

impl fmt::Display for ProfileKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Machine => "machine",
            Self::Filament => "filament",
            Self::Process => "process",
        })
    }
}

/// Whether the settings of a 3MF file may start programs on this computer
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScriptPolicy {
    /// Refuse a file that names a program, such as in `post_process`
    #[default]
    Refuse,
    /// Let OrcaSlicer start them. They are still reported
    Allow,
}

/// A change of one setting, `KEY=VALUE`. An empty value clears the setting
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingOverride {
    key: String,
    value: String,
}

/// What a profile says about itself
const RESERVED_KEYS: &[&str] = &[
    "name",
    "type",
    "from",
    "inherits",
    "inherits_group",
    "instantiation",
    "version",
];

impl SettingOverride {
    /// Parse a `KEY=VALUE` override from CLI or user input
    pub fn parse(raw: &str) -> Result<Self, String> {
        let Some((key, value)) = raw.split_once('=') else {
            return Err(
                "a slicer setting override is written KEY=VALUE, such as brim_type=outer_only"
                    .into(),
            );
        };
        Self::new(key, value)
    }

    /// Construct a validated setting override
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Result<Self, String> {
        let (key, value) = (key.into(), value.into());
        let is_letter = |own: char| own.is_ascii_alphanumeric() || own == '_';
        if key.is_empty()
            || key.starts_with(|own: char| own.is_ascii_digit())
            || !key.chars().all(is_letter)
        {
            return Err(format!(
                "invalid slicer setting key {key:?}: expected ASCII letters, digits and underscores"
            ));
        }
        if RESERVED_KEYS.contains(&key.as_str()) {
            return Err(format!(
                "cannot override preset metadata field {key:?} with --set"
            ));
        }
        Ok(Self { key, value })
    }

    /// Setting key name
    pub fn key(&self) -> &str {
        &self.key
    }

    /// The value as it was given, empty to clear the setting
    pub fn value(&self) -> &str {
        &self.value
    }
}

impl fmt::Display for SettingOverride {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}={}", self.key, self.value)
    }
}

/// Filaments of a 3MF file by their numbers, which count from 1: one for all slots of the design, or one for each
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilamentPick(Vec<u32>);

impl FilamentPick {
    /// Parse numbers with commas between them, such as `2` or `2,4`
    pub fn parse(raw: &str) -> Result<Self, String> {
        let numbers = raw.split(',').map(|own| own.trim().parse().ok());
        numbers
            .map(|own| own.filter(|number| *number > 0))
            .collect::<Option<_>>()
            .map(Self)
            .ok_or_else(|| {
                "a filament is the number that it has in the file, such as 2, and 2,4 is one for each slot of the design"
                    .into()
            })
    }

    /// The numbers, for all slots or one for each
    pub fn numbers(&self) -> &[u32] {
        &self.0
    }
}

impl fmt::Display for FilamentPick {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let numbers: Vec<_> = self.0.iter().map(u32::to_string).collect();
        f.write_str(&numbers.join(","))
    }
}

/// One difference between a base profile and the effective setting passed to OrcaSlicer
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct SettingDiff {
    /// OrcaSlicer setting key
    pub key: String,
    /// Which profile received the change
    pub profile: ProfileKind,
    /// The number of the filament in a 3MF file
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filament: Option<u32>,
    /// The value before, which counts filaments by the slots of the design, or `null` when absent
    pub from: Value,
    /// Effective value written for OrcaSlicer
    pub to: Value,
}

/// What a text in the settings can start
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HookKind {
    /// A program on this computer, such as in `post_process`
    Program,
    /// G-code that goes to the printer, such as in `machine_start_gcode`
    Gcode,
}

/// A setting of a 3MF file that holds G-code or names a program
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct EmbeddedHook {
    /// What it starts
    pub kind: HookKind,
    /// Which profile contains the hook
    pub profile: ProfileKind,
    /// The number of the filament in the file
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filament: Option<u32>,
    /// Setting key (for example `post_process` or `machine_start_gcode`)
    pub key: ForeignText,
    /// Non-empty entries found under this key
    pub values: Vec<ForeignText>,
}

/// A filament of a 3MF file
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct ListedFilament {
    /// Its number in the file, from 1
    pub number: u32,
    /// The name of its preset
    pub name: ForeignText,
    /// Its material, such as PLA, or empty
    pub material: ForeignText,
}

impl fmt::Display for ListedFilament {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} = {:?}", self.number, self.name)?;
        if !self.material.is_empty() && self.material != self.name {
            write!(f, " ({:?})", self.material)?;
        }
        Ok(())
    }
}

/// Why a slice uses these filaments of a 3MF file
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FilamentReason {
    /// The caller picked them
    Picked,
    /// The file has no other one
    OnlyOne,
    /// The sliced job in the file used no other one
    OnlyOneUsed,
    /// The file has as many as the design has slots, so each slot has the one of its number
    SameCount,
}

/// A setting of the file that is another one in this slice, as it counts filaments or OrcaSlicer does not take its value
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct AdaptedSetting {
    /// OrcaSlicer setting key
    pub key: String,
    /// The value in the file
    pub from: Value,
    /// The value in this slice, or `null` when it is left out
    pub to: Value,
    /// Why it changed
    pub reason: String,
}

/// What a slice took from a 3MF file
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct ArchiveSettings {
    /// The filament in each slot of the design, from slot 1
    pub filaments: Vec<ListedFilament>,
    /// Why these
    pub reason: FilamentReason,
    /// The other filaments of the file
    pub unused_filaments: Vec<ListedFilament>,
    /// Settings that count filaments, for the slots of this design
    pub adapted: Vec<AdaptedSetting>,
    /// Programs and G-code in the settings of the slice
    pub hooks: Vec<EmbeddedHook>,
    /// Settings that OrcaSlicer got although the table of its settings does not have them
    pub unknown_settings: Vec<ForeignText>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_overrides_and_rejects_malformed_or_reserved_ones() {
        for (raw, key, value) in [
            ("brim_type=outer_only", "brim_type", "outer_only"),
            ("post_process=", "post_process", ""),
            ("filename_format=a=b", "filename_format", "a=b"),
        ] {
            let own = SettingOverride::parse(raw).unwrap();
            assert_eq!((own.key(), own.value()), (key, value));
        }
        for bad in [
            "brim_type",
            "=outer_only",
            "bad key=1",
            "1abc=2",
            "name=hacked",
            "type=machine",
            "inherits=other",
        ] {
            assert!(SettingOverride::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_pick_has_numbers_from_one() {
        assert_eq!(FilamentPick::parse("2, 4").unwrap().numbers(), [2, 4]);
        for bad in ["", "0", "1,", "two", "-1"] {
            assert!(FilamentPick::parse(bad).is_err(), "{bad}");
        }
    }
}
