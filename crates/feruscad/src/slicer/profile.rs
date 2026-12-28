//! Frozen inputs for every evaluation of a search

#[cfg(not(target_arch = "wasm32"))]
use serde::Deserialize;
use serde::Serialize;
#[cfg(not(target_arch = "wasm32"))]
use serde_json::{Map, Value};
#[cfg(not(target_arch = "wasm32"))]
use sha2::{Digest, Sha256};
#[cfg(not(target_arch = "wasm32"))]
use std::fs;
use std::path::{Path, PathBuf};

#[cfg(not(target_arch = "wasm32"))]
use super::Error;
#[cfg(not(target_arch = "wasm32"))]
use crate::print::Bed;

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Machine,
    Filament,
    Process,
}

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
struct Preset {
    name: String,
    #[serde(rename = "type")]
    kind: Kind,
    #[serde(rename = "from")]
    _origin: Origin,
    #[serde(default)]
    inherits: String,
    #[serde(flatten)]
    settings: Map<String, Value>,
}

#[cfg(not(target_arch = "wasm32"))]
struct Loaded {
    profile: Profile,
    bytes: Vec<u8>,
    settings: Map<String, Value>,
}

/// Identity of the exact bytes given to OrcaSlicer
#[derive(Clone, Debug, Serialize)]
#[non_exhaustive]
pub struct Profile {
    /// Preset name in the JSON
    pub name: String,
    /// Original path supplied by the caller, serialized as display text
    #[serde(serialize_with = "display_path")]
    pub path: PathBuf,
    /// Lowercase SHA-256 of the file
    pub sha256: String,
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
    /// Material used for all slots
    pub filament: Profile,
    /// Print settings
    pub process: Profile,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
pub(super) struct Inputs {
    pub profiles: Profiles,
    bed: Bed,
    files: [Vec<u8>; 3],
    pub price: Option<f64>,
    pub currency: Option<String>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Inputs {
    pub fn read(printer: &Path, filament: &Path, process: &Path) -> Result<Self, Error> {
        let machine = read(printer, Kind::Machine)?;
        let bed = machine.settings.get("printable_area").and_then(printable_area).ok_or_else(|| {
            Error::Profile(
                printer.into(),
                "printable_area must give four corners as an array or a comma-separated string for a rectangular bed with origin (0, 0) and positive width and depth in mm".into(),
            )
        })?;
        let spool = read(filament, Kind::Filament)?;
        let print = read(process, Kind::Process)?;
        let price = spool
            .settings
            .get("filament_cost")
            .map(|value| {
                number(value).ok_or_else(|| {
                    Error::Profile(filament.into(), format!("invalid filament_cost: {value}"))
                })
            })
            .transpose()?
            .filter(|price| *price > 0.0);
        let currency = ["filament_cost_currency", "currency"]
            .into_iter()
            .find_map(|key| spool.settings.get(key).map(|value| (key, value)))
            .map(|(key, value)| {
                plain(value)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .ok_or_else(|| Error::Profile(filament.into(), format!("invalid {key}")))
            })
            .transpose()?;
        Ok(Self {
            bed,
            profiles: Profiles {
                printer: machine.profile,
                filament: spool.profile,
                process: print.profile,
            },
            files: [machine.bytes, spool.bytes, print.bytes],
            price,
            currency,
        })
    }

    pub fn match_bed(&self, printer: crate::Bed) -> Result<(), Error> {
        let [width, depth] = self.bed.dimensions();
        let [w, d] = [printer.width.in_mm(), printer.depth.in_mm()];
        if [width, depth] != [w, d] {
            return Err(Error::Profile(
                self.profiles.printer.path.clone(),
                format!(
                    "machine printable_area is {width} × {depth} mm, but the printer bed is {w} × {d} mm"
                ),
            ));
        }
        Ok(())
    }

    pub fn write(&self, dir: &Path) -> std::io::Result<()> {
        for (name, bytes) in ["machine.json", "filament.json", "process.json"]
            .into_iter()
            .zip(&self.files)
        {
            fs::write(dir.join(name), bytes)?;
        }
        Ok(())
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

#[cfg(not(target_arch = "wasm32"))]
fn read(path: &Path, kind: Kind) -> Result<Loaded, Error> {
    let invalid = |why: String| Error::Profile(path.into(), why);
    if !fs::metadata(path)
        .map_err(|e| Error::ReadProfile(path.into(), e))?
        .is_file()
    {
        return Err(invalid("expected a regular file".into()));
    }
    let bytes = fs::read(path).map_err(|e| Error::ReadProfile(path.into(), e))?;
    let preset: Preset = serde_json::from_slice(&bytes).map_err(|e| invalid(e.to_string()))?;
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
    if kind == Kind::Process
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
            if kind == Kind::Filament && key == "filament_density" {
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
        profile: Profile {
            name: preset.name,
            path: path.into(),
            sha256: format!("{:x}", Sha256::digest(&bytes)),
        },
        bytes,
        settings: preset.settings,
    })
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
