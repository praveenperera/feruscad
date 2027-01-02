//! Frozen inputs for every evaluation of a search

#[cfg(not(target_arch = "wasm32"))]
use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::fs;
use std::path::{Path, PathBuf};

#[cfg(not(target_arch = "wasm32"))]
use feruscad_files::{MOST_BYTES, read_orca_project_settings};
#[cfg(not(target_arch = "wasm32"))]
use serde::Deserialize;
use serde::Serialize;
#[cfg(not(target_arch = "wasm32"))]
use serde_json::{Map, Value};
#[cfg(not(target_arch = "wasm32"))]
use sha2::{Digest, Sha256};

#[cfg(not(target_arch = "wasm32"))]
use super::archive::{Split, choose, fit, hooks, settle};
#[cfg(not(target_arch = "wasm32"))]
use super::keys::of_today;
#[cfg(not(target_arch = "wasm32"))]
use super::overrides::{Change, Target, apply, length};
#[cfg(not(target_arch = "wasm32"))]
use super::settings::{
    AdaptedSetting, ArchiveSettings, EmbeddedHook, FilamentReason, HookKind, ListedFilament,
    ProfileKind, ScriptPolicy, SettingDiff,
};
#[cfg(not(target_arch = "wasm32"))]
use super::{Error, FilamentProblem, ProfileSource, SlicerOptions, ThreeMfSource};
#[cfg(not(target_arch = "wasm32"))]
use crate::print::Bed;
use crate::visible::ForeignText;

#[cfg(not(target_arch = "wasm32"))]
#[derive(Deserialize)]
enum Origin {
    #[serde(alias = "user")]
    User,
    #[serde(rename = "system")]
    System,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Deserialize)]
struct PresetFile {
    name: String,
    #[serde(rename = "type")]
    kind: ProfileKind,
    #[serde(rename = "from")]
    _origin: Origin,
    #[serde(default)]
    inherits: String,
    #[serde(flatten)]
    settings: Map<String, Value>,
}

/// Where the settings of a preset come from
#[derive(Clone, Debug, Serialize)]
#[non_exhaustive]
pub struct Profile {
    /// Preset name in the JSON
    pub name: ForeignText,
    /// Original path supplied by the caller, serialized as display text
    #[serde(serialize_with = "display_path")]
    pub path: PathBuf,
    /// Lowercase SHA-256 of the file at this path
    pub sha256: String,
    /// Lowercase SHA-256 of the JSON given to OrcaSlicer, when it is not that file
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings_sha256: Option<String>,
}

fn display_path<S: serde::Serializer>(path: &Path, s: S) -> Result<S::Ok, S::Error> {
    s.collect_str(&path.display())
}

/// Resolved presets for one invocation
#[derive(Clone, Debug, Serialize)]
#[non_exhaustive]
pub struct Profiles {
    /// Machine and nozzle
    pub printer: Profile,
    /// Material of the first slot, and with three profiles of all slots
    pub filament: Profile,
    /// Print settings
    pub process: Profile,
}

/// A file that settings come from
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug)]
struct Source {
    path: PathBuf,
    sha256: String,
}

/// A preset before the changes of the caller, under the names of today
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
struct Preset {
    source: Source,
    /// The profile itself, which OrcaSlicer gets as it is when nothing in it changes
    file: Option<Vec<u8>>,
    settings: Map<String, Value>,
}

/// A preset as OrcaSlicer gets it
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
struct Loaded {
    profile: Profile,
    bytes: Vec<u8>,
    settings: Map<String, Value>,
}

/// A filament profile with its price
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
struct Spool {
    preset: Loaded,
    /// For a kilogram
    price: Option<f64>,
    currency: Option<ForeignText>,
}

/// The filaments of a 3MF file, and what says which of them a design gets
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
struct Choice {
    listed: Vec<ListedFilament>,
    asked: Option<Vec<usize>>,
    used: Vec<usize>,
    unknown: Vec<ForeignText>,
}

/// What the caller gave
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
struct Given {
    machine: Preset,
    process: Preset,
    filaments: Vec<Preset>,
    /// Nothing with three profiles, where every slot has the one filament
    choice: Option<Choice>,
    changes: Vec<Change>,
}

/// The presets after the changes
#[cfg(not(target_arch = "wasm32"))]
struct Changed {
    machine: Loaded,
    process: Loaded,
    /// By the place of each filament
    spools: BTreeMap<usize, Spool>,
    diffs: Vec<SettingDiff>,
    /// The values of a 3MF file that OrcaSlicer does not take
    settled: Vec<AdaptedSetting>,
}

/// What a kilogram of the filaments costs
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Price {
    PerKilogram(f64),
    /// OrcaSlicer adds up the prices of the slots
    OfSlicer,
    /// Some filaments have no price, or another unit, so no total counts them all
    Unknown,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
pub(super) struct Inputs {
    given: Given,
    bed: Bed,
    /// The price of every filament that a design may get, if it is the same
    pub price: Option<f64>,
    /// Whether the filaments that a design gets have a price
    pub has_price: bool,
}

/// What OrcaSlicer gets for a design with a number of slots
#[cfg(not(target_arch = "wasm32"))]
pub(super) struct Job {
    files: Vec<(String, Vec<u8>)>,
    /// The file of the filament in each slot
    pub spools: Vec<String>,
    pub profiles: Profiles,
    pub price: Price,
    pub currency: Option<ForeignText>,
    pub changed: Vec<SettingDiff>,
    pub archive: Option<ArchiveSettings>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Job {
    pub fn write(&self, dir: &Path) -> std::io::Result<()> {
        for (name, bytes) in &self.files {
            fs::write(dir.join(name), bytes)?;
        }
        Ok(())
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Inputs {
    /// Reads the settings, and refuses at once what no number of slots could make right
    pub fn open(options: SlicerOptions<'_>) -> Result<Self, Error> {
        let mut changes = Vec::new();
        for own in options.overrides {
            changes.extend(Change::of(own)?);
        }
        let (given, scripts) = match options.source {
            ProfileSource::Files {
                printer,
                filament,
                process,
            } => {
                let given = Given {
                    machine: Preset::read(printer)?,
                    process: Preset::read(process)?,
                    filaments: vec![Preset::read(filament)?],
                    choice: None,
                    changes,
                };
                (given, ScriptPolicy::Allow)
            }
            ProfileSource::ThreeMf(source) => (Given::of_archive(source, changes)?, source.scripts),
        };
        let places = given.possible();
        let all = given.change(given.process.settings.clone(), &places, None)?;
        if scripts == ScriptPolicy::Refuse {
            given.refuse_scripts(&places)?;
        }
        let spools = || all.spools.values();
        let mut priced = given.priced().into_iter().map(|own| &all.spools[&own]);
        Ok(Self {
            bed: bed(&all.machine)?,
            price: match price_of(spools()) {
                Price::PerKilogram(own) => Some(own),
                Price::OfSlicer | Price::Unknown => None,
            },
            has_price: price_of(priced.clone()) != Price::Unknown
                && priced.any(|own| own.price.is_some()),
            given,
        })
    }

    /// What OrcaSlicer gets for a design that has slots from 1 to this number. The filaments are picked first, then the
    /// settings follow them into the slots, and the changes of the caller count for the slots
    pub fn for_slots(&self, slots: u32) -> Result<Job, Error> {
        let (given, slots) = (&self.given, slots as usize);
        let mut process = given.process.settings.clone();
        let (places, taken) = match &given.choice {
            None => (vec![0; slots], None),
            Some(own) => {
                let (places, reason) = own.for_slots(slots)?;
                let adapted = fit(&mut process, &places, own.listed.len());
                (places, Some((own, reason, adapted)))
            }
        };
        let all = given.change(process, &places, Some(slots))?;

        let is_one = all.spools.len() == 1;
        let file = |place: usize| {
            if is_one {
                "filament.json".into()
            } else {
                format!("filament-{}.json", place + 1)
            }
        };
        let archive = taken.map(|(own, reason, adapted)| ArchiveSettings {
            filaments: places.iter().map(|i| own.listed[*i].clone()).collect(),
            reason,
            unused_filaments: (0..)
                .zip(&own.listed)
                .filter(|(i, _)| !places.contains(i))
                .map(|(_, own)| own.clone())
                .collect(),
            adapted: adapted.into_iter().chain(all.settled.clone()).collect(),
            hooks: all.hooks(&own.listed),
            unknown_settings: own.unknown.clone(),
        });
        Ok(Job {
            profiles: Profiles {
                printer: all.machine.profile.clone(),
                filament: all.spools[&places[0]].preset.profile.clone(),
                process: all.process.profile.clone(),
            },
            price: price_of(all.spools.values()),
            currency: same(all.spools.values().map(|own| own.currency.clone())),
            spools: places.iter().map(|own| file(*own)).collect(),
            files: [
                ("machine.json".into(), all.machine.bytes),
                ("process.json".into(), all.process.bytes),
            ]
            .into_iter()
            .chain(
                all.spools
                    .into_iter()
                    .map(|(i, own)| (file(i), own.preset.bytes)),
            )
            .collect(),
            changed: all.diffs,
            archive,
        })
    }

    /// Refuses a file whose filaments only some numbers of slots make clear
    pub fn clear_filaments(&self) -> Result<(), Error> {
        match &self.given.choice {
            Some(own) if !own.is_clear() => Err(Error::Filaments {
                why: FilamentProblem::NotClear,
                listed: own.listed.clone(),
            }),
            _ => Ok(()),
        }
    }

    pub fn match_bed(&self, printer: crate::Bed) -> Result<(), Error> {
        let [width, depth] = self.bed.dimensions();
        let [w, d] = [printer.width.in_mm(), printer.depth.in_mm()];
        if [width, depth] != [w, d] {
            return Err(Error::Profile(
                self.given.machine.source.path.clone(),
                format!(
                    "machine printable_area is {width} × {depth} mm, but the printer bed is {w} × {d} mm"
                ),
            ));
        }
        Ok(())
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Choice {
    fn for_slots(&self, slots: usize) -> Result<(Vec<usize>, FilamentReason), Error> {
        let asked = self.asked.as_deref();
        choose(asked, &self.used, self.listed.len(), slots).ok_or_else(|| Error::Filaments {
            why: FilamentProblem::NotClearFor(slots),
            listed: self.listed.clone(),
        })
    }

    /// Whether there are filaments for a design whatever its slots
    fn is_clear(&self) -> bool {
        self.asked.is_some() || self.listed.len() == 1 || self.used.len() == 1
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Given {
    fn of_archive(source: ThreeMfSource<'_>, changes: Vec<Change>) -> Result<Self, Error> {
        let path = source.path;
        let invalid = |why: String| Error::Profile(path.into(), why);
        let is_longer = |own: fs::Metadata| own.len() > MOST_BYTES as u64;
        if fs::metadata(path).is_ok_and(is_longer) {
            let most = MOST_BYTES >> 20;
            return Err(invalid(format!("the file has more than {most} MiB")));
        }
        let bytes = read(path)?;
        let origin = Source::of(path, &bytes);
        let project = read_orca_project_settings(&bytes)
            .map_err(|e| invalid(format!("cannot read OrcaSlicer settings: {e}")))?;
        let split = Split::new(object(path, project.json.as_bytes())?).map_err(invalid)?;

        let count = split.filaments.len();
        let place = |number: u32| {
            usize::try_from(number)
                .ok()?
                .checked_sub(1)
                .filter(|own| *own < count)
        };
        let preset = |settings| Preset {
            source: origin.clone(),
            file: None,
            settings,
        };
        let (listed, filaments): (Vec<_>, Vec<_>) = split
            .filaments
            .into_iter()
            .map(|(listed, own)| (listed, preset(own)))
            .unzip();
        let asked = source.filaments.map(|own| {
            let places = own.numbers().iter().copied().map(place);
            places.collect::<Option<Vec<_>>>()
        });
        if asked == Some(None) {
            return Err(Error::Filaments {
                why: FilamentProblem::NotThere,
                listed,
            });
        }
        let used: Option<Vec<_>> = project.used_filaments.into_iter().map(place).collect();
        Ok(Self {
            machine: preset(split.machine),
            process: preset(split.process),
            filaments,
            choice: Some(Choice {
                listed,
                asked: asked.flatten(),
                used: used.unwrap_or_default(),
                unknown: split.unknown,
            }),
            changes,
        })
    }

    /// The places of the filaments that some design may get
    fn possible(&self) -> Vec<usize> {
        let asked = self.choice.as_ref().and_then(|own| own.asked.clone());
        asked.unwrap_or_else(|| (0..self.filaments.len()).collect())
    }

    /// The places of the filaments that every design needs a price for. One filament that the plates used is enough, as a
    /// design with more of them has no total without its price
    fn priced(&self) -> Vec<usize> {
        match &self.choice {
            Some(own) if own.asked.is_none() && own.used.len() == 1 => own.used.clone(),
            _ => self.possible(),
        }
    }

    /// Applies the changes to the machine, to this process and to the filaments at these places
    fn change(
        &self,
        mut process: Map<String, Value>,
        places: &[usize],
        slots: Option<usize>,
    ) -> Result<Changed, Error> {
        let mut machine = self.machine.settings.clone();
        let mut filaments: BTreeMap<usize, Map<String, Value>> = places
            .iter()
            .map(|own| (*own, self.filaments[*own].settings.clone()))
            .collect();
        let nozzles = length(&machine, "nozzle_diameter").unwrap_or(1);
        let mut targets = vec![
            Target {
                kind: ProfileKind::Machine,
                filament: None,
                nozzles: length(&machine, "printer_extruder_variant").unwrap_or(nozzles),
                filaments: slots,
                settings: &mut machine,
            },
            Target {
                kind: ProfileKind::Process,
                filament: None,
                nozzles: length(&process, "print_extruder_variant").unwrap_or(nozzles),
                filaments: slots,
                settings: &mut process,
            },
        ];
        let listed = self.choice.as_ref().map(|own| &own.listed);
        targets.extend(filaments.iter_mut().map(|(place, settings)| Target {
            kind: ProfileKind::Filament,
            filament: listed.map(|own| own[*place].number),
            nozzles: length(settings, "filament_extruder_variant").unwrap_or(1),
            filaments: Some(1),
            settings,
        }));
        let diffs = apply(&mut targets, &self.changes)?;
        let settled = match self.choice {
            Some(_) => settle(&mut process),
            None => Vec::new(),
        };

        let load = |own: &Preset, kind, settings| {
            let is_changed = diffs.iter().any(|own| own.profile == kind);
            let file = own.file.as_ref().filter(|_| !is_changed);
            let bytes = file.cloned().unwrap_or_else(|| written(&settings));
            own.source.load(kind, bytes)
        };
        let mut spools = BTreeMap::new();
        for (place, settings) in filaments {
            let own = load(&self.filaments[place], ProfileKind::Filament, settings)?;
            spools.insert(place, Spool::new(own)?);
        }
        Ok(Changed {
            machine: load(&self.machine, ProfileKind::Machine, machine)?,
            process: load(&self.process, ProfileKind::Process, process)?,
            spools,
            diffs,
            settled,
        })
    }

    /// Refuses programs that the caller neither allowed nor set
    fn refuse_scripts(&self, places: &[usize]) -> Result<(), Error> {
        let filaments = (1..)
            .zip(&self.filaments)
            .enumerate()
            .filter(|(i, _)| places.contains(i));
        let scripts: Vec<EmbeddedHook> = [
            (ProfileKind::Machine, None, &self.machine),
            (ProfileKind::Process, None, &self.process),
        ]
        .into_iter()
        .chain(filaments.map(|(_, (number, own))| (ProfileKind::Filament, Some(number), own)))
        .flat_map(|(kind, number, own)| hooks(kind, number, &own.settings))
        .filter(|own| {
            own.kind == HookKind::Program && self.changes.iter().all(|set| *set.key != *own.key)
        })
        .collect();
        if scripts.is_empty() {
            Ok(())
        } else {
            Err(Error::ScriptsRefused { scripts })
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Changed {
    fn hooks(&self, listed: &[ListedFilament]) -> Vec<EmbeddedHook> {
        let mut found: Vec<_> = hooks(ProfileKind::Machine, None, &self.machine.settings)
            .chain(hooks(ProfileKind::Process, None, &self.process.settings))
            .collect();
        for (place, own) in &self.spools {
            let (number, settings) = (listed[*place].number, &own.preset.settings);
            found.extend(hooks(ProfileKind::Filament, Some(number), settings));
        }
        found.sort_by(|a, b| {
            (a.kind, a.profile, a.filament, &a.key).cmp(&(b.kind, b.profile, b.filament, &b.key))
        });
        found
    }
}

/// A value that all have
#[cfg(not(target_arch = "wasm32"))]
fn same<T: PartialEq>(mut all: impl Iterator<Item = Option<T>>) -> Option<T> {
    let first = all.next()??;
    all.all(|own| own.as_ref() == Some(&first)).then_some(first)
}

#[cfg(not(target_arch = "wasm32"))]
fn price_of<'a>(spools: impl Iterator<Item = &'a Spool> + Clone) -> Price {
    let mut units = spools.clone().filter_map(|own| own.currency.as_ref());
    let has_one_unit = units
        .next()
        .is_none_or(|first| units.all(|own| own == first));
    let mut prices = spools.map(|own| own.price);
    match same(prices.clone()) {
        _ if !has_one_unit => Price::Unknown,
        Some(own) => Price::PerKilogram(own),
        None if prices.clone().all(|own| own.is_none()) || prices.all(|own| own.is_some()) => {
            Price::OfSlicer
        }
        None => Price::Unknown,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn read(path: &Path) -> Result<Vec<u8>, Error> {
    let failed = |e| Error::ReadProfile(path.into(), e);
    if !fs::metadata(path).map_err(failed)?.is_file() {
        let why = "expected a regular file".into();
        return Err(Error::Profile(path.into(), why));
    }
    fs::read(path).map_err(failed)
}

/// The settings of a preset or a project, under the names of today
#[cfg(not(target_arch = "wasm32"))]
fn object(path: &Path, bytes: &[u8]) -> Result<Map<String, Value>, Error> {
    let settings = serde_json::from_slice(bytes);
    let settings = settings.map_err(|e| Error::Profile(path.into(), e.to_string()))?;
    Ok(of_today(settings))
}

#[cfg(not(target_arch = "wasm32"))]
fn written(preset: &Map<String, Value>) -> Vec<u8> {
    serde_json::to_vec(preset).expect("JSON values can be written")
}

#[cfg(not(target_arch = "wasm32"))]
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[cfg(not(target_arch = "wasm32"))]
fn bed(machine: &Loaded) -> Result<Bed, Error> {
    let area = machine
        .settings
        .get("printable_area")
        .and_then(printable_area);
    area.ok_or_else(|| {
        Error::Profile(
            machine.profile.path.clone(),
            "printable_area must give four corners as an array or a comma-separated string for a rectangular bed with origin (0, 0) and positive width and depth in mm".into(),
        )
    })
}

#[cfg(not(target_arch = "wasm32"))]
impl Spool {
    fn new(preset: Loaded) -> Result<Self, Error> {
        let invalid = |why: String| Error::Profile(preset.profile.path.clone(), why);
        let price = preset
            .settings
            .get("filament_cost")
            .map(|value| {
                number(value).ok_or_else(|| invalid(format!("invalid filament_cost: {value}")))
            })
            .transpose()?
            .filter(|price| *price > 0.0);
        let currency = ["filament_cost_currency", "currency"]
            .into_iter()
            .find_map(|key| preset.settings.get(key).map(|value| (key, value)))
            .map(|(key, value)| {
                plain(value)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ForeignText::from)
                    .ok_or_else(|| invalid(format!("invalid {key}")))
            })
            .transpose()?;
        Ok(Self {
            preset,
            price,
            currency,
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Preset {
    fn read(path: &Path) -> Result<Self, Error> {
        let bytes = read(path)?;
        Ok(Self {
            source: Source::of(path, &bytes),
            settings: object(path, &bytes)?,
            file: Some(bytes),
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Source {
    fn of(path: &Path, bytes: &[u8]) -> Self {
        Self {
            path: path.into(),
            sha256: hash(bytes),
        }
    }

    fn profile(&self, name: String, bytes: &[u8]) -> Profile {
        let given = hash(bytes);
        Profile {
            name: name.into(),
            path: self.path.clone(),
            settings_sha256: (given != self.sha256).then_some(given),
            sha256: self.sha256.clone(),
        }
    }

    /// Checks a preset as OrcaSlicer gets it
    fn load(&self, kind: ProfileKind, bytes: Vec<u8>) -> Result<Loaded, Error> {
        let invalid = |why: String| Error::Profile(self.path.clone(), why);
        let preset: PresetFile =
            serde_json::from_slice(&bytes).map_err(|e| invalid(e.to_string()))?;
        if preset.name.trim().is_empty() {
            return Err(invalid("expected a profile with a name".into()));
        }
        if preset.kind != kind {
            return Err(invalid(format!("expected a {kind:?} profile")));
        }
        if !preset.inherits.is_empty() {
            return Err(invalid(
                "pass a flattened preset with no parent in inherits".into(),
            ));
        }
        if kind == ProfileKind::Process
            && let Some(value) = preset.settings.get("gcode_label_objects")
            && value.as_bool() != Some(true)
            && number(value) != Some(1.0)
        {
            return Err(invalid(
                r#"set "gcode_label_objects" to "1" so each part can be checked"#.into(),
            ));
        }
        for key in [
            "nozzle_diameter",
            "printable_height",
            "filament_diameter",
            "filament_density",
            "layer_height",
            "initial_layer_print_height",
            "wall_loops",
            "sparse_infill_density",
        ] {
            let Some(value) = preset.settings.get(key) else {
                if kind == ProfileKind::Filament && key == "filament_density" {
                    return Err(invalid("missing filament_density".into()));
                }
                continue;
            };
            let valid = |v: &Value| {
                let n = if key == "sparse_infill_density" {
                    v.as_str()
                        .and_then(|s| s.strip_suffix('%'))
                        .and_then(|s| s.parse().ok())
                        .or_else(|| number(v))
                } else {
                    number(v)
                };
                n.is_some_and(|n| match key {
                    "sparse_infill_density" => (0.0..=100.0).contains(&n),
                    "wall_loops" => n >= 0.0 && n.fract() == 0.0,
                    _ => n > 0.0,
                })
            };
            let ok = match (key, value.as_array()) {
                ("nozzle_diameter", Some(values)) => !values.is_empty() && values.iter().all(valid),
                _ => valid(value),
            };
            if !ok {
                return Err(invalid(format!("invalid {key}: {value}")));
            }
        }
        Ok(Loaded {
            profile: self.profile(preset.name, &bytes),
            bytes,
            settings: preset.settings,
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn printable_area(value: &Value) -> Option<Bed> {
    match value {
        Value::Array(points) => rectangular_bed(points.iter().map(Value::as_str)),
        Value::String(points) => rectangular_bed(points.split(',').map(Some)),
        _ => None,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn rectangular_bed<'a>(mut points: impl Iterator<Item = Option<&'a str>>) -> Option<Bed> {
    let mut corners = [[0.0; 2]; 4];
    for corner in &mut corners {
        let (x, y) = points.next()??.trim().split_once('x')?;
        *corner = [x.parse().ok()?, y.parse().ok()?];
    }
    if points.next().is_some() {
        return None;
    }
    // either winding is valid, but a path across a diagonal is not a rectangle
    let origin = corners.iter().position(|p| *p == [0.0, 0.0])?;
    corners.rotate_left(origin);
    let [_, a, [width, depth], b] = corners;
    let sides = [[width, 0.0], [0.0, depth]];
    if [a, b] != sides && [b, a] != sides {
        return None;
    }
    Bed::new(width, depth).ok()
}

// orca stores filament settings as single-element arrays of strings
#[cfg(not(target_arch = "wasm32"))]
fn plain(value: &Value) -> Option<&Value> {
    match value {
        Value::Array(items) => match items.as_slice() {
            [v] => Some(v),
            _ => None,
        },
        other => Some(other),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn number(value: &Value) -> Option<f64> {
    let value = plain(value)?;
    value
        .as_f64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|n| n.is_finite())
}

#[cfg(test)]
mod tests {
    use super::printable_area;
    use serde_json::json;

    #[test]
    fn both_bed_formats_preserve_width_and_depth() {
        for area in [
            json!(" 0x0, 220x0,220x250 ,0x250 "),
            json!([" 0x250", "220x250 ", "220x0", "0x0"]),
        ] {
            assert_eq!(printable_area(&area).unwrap().dimensions(), [220.0, 250.0]);
        }
    }

    #[test]
    fn malformed_beds_are_rejected_in_both_formats() {
        for area in [
            "0x0,220x0,220x250",
            "0x0,220x0,220x250,0x250,",
            "0x0,220x0, ,0x250",
            "0x0,220x0,220x250,0x250,0x0",
            "0x0,220x0,220x250,0x250x1",
            "0x0,220x0,220x249,0x250",
            "0x0,220x250,220x0,0x250",
            "1x0,220x0,220x250,1x250",
            "0x0,0x0,0x250,0x250",
        ] {
            assert!(printable_area(&json!(area)).is_none(), "{area}");
            let points = area.split(',').collect::<Vec<_>>();
            assert!(printable_area(&json!(points)).is_none(), "{area}");
        }
    }
}
