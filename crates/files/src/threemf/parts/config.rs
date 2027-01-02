//! What a slicer of the Orca and Bambu family keeps about objects beside their names and filaments

use std::collections::{BTreeMap, HashSet};

use crate::error::{ImportError, ImportErrorKind};
use crate::xml::{Step, Walk};

use super::super::fate::{At, Fate, PrintSetting, fate};
use super::super::model::MOST_PLACED;
use super::super::name_in;
use super::{Losses, judge, quoted};

/// Longest text of a setting, which each placed copy of an object has
const LONGEST_VALUE: usize = 100;

#[derive(Default)]
pub(super) struct Config {
    pub(super) losses: Losses,
    /// By the number of the object
    pub(super) objects: BTreeMap<usize, ObjectConfig>,
    pub(super) plates: Vec<PlateConfig>,
}

#[derive(Default)]
pub(super) struct ObjectConfig {
    pub(super) settings: BTreeMap<PrintSetting, String>,
    /// With those of its parts
    pub(super) losses: Losses,
    has_slot: bool,
    /// The parts that name a filament
    pub(super) slots: Vec<usize>,
    parts: HashSet<usize>,
}

impl ObjectConfig {
    pub(super) fn says_something(&self) -> bool {
        self.has_slot
            || !self.slots.is_empty()
            || !self.settings.is_empty()
            || !self.losses.is_empty()
    }
}

#[derive(Default)]
pub(super) struct PlateConfig {
    /// The objects on it. Without any it is about all
    pub(super) objects: HashSet<usize>,
    pub(super) losses: Losses,
}

/// A part whose element is still open
struct OpenPart {
    number: usize,
    name: String,
    kind: String,
    has_slot: bool,
}

impl Config {
    pub(super) fn read(text: &str) -> Result<Self, ImportError> {
        let mut out = Self::default();
        let mut walk = Walk::new(text);
        // the element in which nothing counts
        let mut hidden: Option<usize> = None;
        let mut object = ObjectConfig::default();
        let mut number = None;
        let mut part: Option<OpenPart> = None;
        let mut count = 0;
        loop {
            let e = match walk.next()? {
                Step::Open(e) => e,
                Step::Close { .. } => {
                    hidden.take_if(|depth| *depth > walk.depth());
                    if walk.depth() == 2
                        && let Some(part) = part.take()
                    {
                        if part.kind != "normal_part" {
                            object.losses.add(format!(
                                "the part {}, which is a {} and no material",
                                quoted(&part.name),
                                part.kind
                            ));
                        }
                        object.slots.extend(part.has_slot.then_some(part.number));
                    }
                    if walk.depth() == 1
                        && let Some(number) = number.take()
                        && let Some(_) = out.objects.insert(number, std::mem::take(&mut object))
                    {
                        out.losses
                            .add(format!("one of two entries for object {number}"));
                    }
                    continue;
                }
                Step::End => return Ok(out),
            };
            if hidden.is_some() {
                continue;
            }
            let [around, name] = walk.innermost();
            if matches!(name, "object" | "part" | "plate" | "model_instance") {
                count += 1;
                if count > MOST_PLACED {
                    return Err(e.fault(ImportErrorKind::TooMany { most: MOST_PLACED }));
                }
            }
            match (around, name) {
                ("config", "object") => number = Some(e.index("id")?),
                ("config", "plate") => out.plates.push(PlateConfig::default()),
                ("object", "part") => {
                    let own = e.index("id")?;
                    if !object.parts.insert(own) {
                        object
                            .losses
                            .add(format!("one of two entries for part {own}"));
                    }
                    let kind = e.text("subtype")?;
                    part = Some(OpenPart {
                        number: own,
                        name: String::new(),
                        kind: kind.map_or_else(|| "normal_part".into(), |k| k.into_owned()),
                        has_slot: false,
                    });
                }
                _ => {}
            }
            let losses = match (number, around, name) {
                (Some(_), ..) => &mut object.losses,
                (None, "config", "plate") | (None, "plate" | "model_instance", _) => out
                    .plates
                    .last_mut()
                    .map_or(&mut out.losses, |p| &mut p.losses),
                _ => &mut out.losses,
            };
            let counts = judge(&e, At::Config(around), At::ConfigKey(name), |t| {
                losses.add(t)
            })?;
            if !counts {
                hidden = Some(walk.depth());
                continue;
            }
            if name != "metadata" {
                continue;
            }
            let Some(key) = e.text("key")? else {
                if !e.has_any(&["face_count"]) {
                    losses.add("an entry without a key".into());
                }
                continue;
            };
            let value = e.text("value")?.unwrap_or_default();
            let told = || {
                let of = match &part {
                    Some(part) if part.name.is_empty() => format!(" of part {}", part.number),
                    Some(part) => format!(" of part {}", quoted(&part.name)),
                    None => String::new(),
                };
                format!(
                    "{} = {}{of}",
                    quoted(&key).trim_matches('"'),
                    quoted(&value)
                )
            };
            match fate(At::Entry(around), &key) {
                None => losses.add(told()),
                Some(Fate::Checked(is_fine)) if !is_fine(&value) => losses.add(told()),
                Some(Fate::Setting(_)) if value.len() > LONGEST_VALUE => losses.add(told()),
                Some(Fate::Setting(setting)) => {
                    if let Some(other) = object.settings.insert(setting, value.to_string())
                        && *other != *value
                    {
                        losses.add(format!("{} = {}", setting.key(), quoted(&other)));
                    }
                }
                Some(Fate::Carried) => match (&*key, &mut part) {
                    ("name", Some(part)) => part.name = name_in(&e, "value")?,
                    ("extruder", own) => {
                        let has_slot = match own {
                            Some(part) => &mut part.has_slot,
                            None => &mut object.has_slot,
                        };
                        if std::mem::replace(has_slot, true) {
                            losses.add("one of two filament slots for the same thing".into());
                        }
                    }
                    ("object_id", _) => {
                        if let Some(plate) = out.plates.last_mut() {
                            plate.objects.extend(e.count("value")?);
                        }
                    }
                    _ => {}
                },
                Some(Fate::Checked(_) | Fate::Harmless) => {}
            }
        }
    }
}
