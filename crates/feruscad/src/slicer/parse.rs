//! OrcaSlicer result, statistics and G-code headers

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::process::ExitStatus;
use std::time::Duration;

use super::profile::Price;
use super::{Cost, Error, Estimate, Job, PackedPlate, StructuredWarnings, Warning};
use crate::visible::ForeignText;
use feruscad_files::gcode::{Flavor, StatedFlavor};
use serde::Deserialize;
use serde_json::{Value, value::RawValue};

fn invalid(e: impl ToString) -> Error {
    Error::Output(e.to_string())
}

fn checked(n: f64) -> Result<f64, Error> {
    if n.is_finite() && n >= 0.0 {
        Ok(n)
    } else {
        Err(invalid(format!("invalid measurement {n}")))
    }
}

#[derive(Deserialize)]
struct ResultFile {
    return_code: Option<i64>,
    #[serde(default)]
    error_string: String,
    // a new warning format must never invalidate the code or reason
    warnings: Option<Box<RawValue>>,
}

impl ResultFile {
    fn read(dir: &Path, status: ExitStatus) -> Result<Option<Vec<String>>, Error> {
        let path = dir.join("out/result.json");
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound || !status.success() => {
                return Ok(None);
            }
            Err(e) => return Err(e.into()),
        };
        let result: Self = match serde_json::from_slice(&bytes) {
            Ok(result) => result,
            Err(_) if !status.success() => return Ok(None),
            Err(e) => return Err(invalid(e)),
        };
        let code = result.return_code.or_else(|| {
            if status.success() || result.error_string.is_empty() {
                None
            } else {
                status.code().map(i64::from)
            }
        });
        let warnings = result.warnings.as_deref().map(warning_messages);
        match code {
            Some(0) => Ok(warnings),
            Some(code) => Err(Error::Refused {
                code,
                message: result.error_string,
                diagnostics: diagnostics(dir, warnings),
            }),
            None if !status.success() => Ok(warnings),
            None => Err(invalid("missing return_code")),
        }
    }
}

fn warning_messages(raw: &RawValue) -> Vec<String> {
    match serde_json::from_str::<Vec<&RawValue>>(raw.get()) {
        Ok(items) => items.into_iter().map(warning_message).collect(),
        Err(_) => vec![warning_message(raw)],
    }
}

fn warning_message(raw: &RawValue) -> String {
    // keep even JSON numbers outside the range of serde_json::Value
    let Ok(value) = serde_json::from_str(raw.get()) else {
        return raw.get().to_owned();
    };
    let Value::Object(mut fields) = value else {
        return plain_text(value);
    };
    let title = ["text", "message", "class"]
        .into_iter()
        .find(|key| {
            fields
                .get(*key)
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty())
        })
        .and_then(|key| fields.remove(key))
        .map(plain_text);
    fields.sort_keys();
    let details = fields
        .into_iter()
        .map(|(key, value)| format!("{key}={}", plain_text(value)))
        .collect::<Vec<_>>()
        .join(", ");
    match title {
        Some(title) if details.is_empty() => title,
        Some(title) => format!("{title}: {details}"),
        None if details.is_empty() => "{}".into(),
        None => details,
    }
}

fn plain_text(value: Value) -> String {
    match value {
        Value::String(text) => text,
        mut other => {
            other.sort_all_objects();
            other.to_string()
        }
    }
}

#[derive(Deserialize)]
struct Statistics {
    summary: Summary,
}

#[derive(Deserialize)]
struct Summary {
    time: f64,
    weight: f64,
    layer_count: u64,
    features: BTreeMap<String, Feature>,
}

#[derive(Deserialize)]
struct Feature {
    volume: f64,
    weight: Option<f64>,
}

/// Measurements from one OrcaSlicer plate statistics file
#[derive(Debug)]
#[non_exhaustive]
pub struct PlateStatistics {
    /// Loaded filament in grams
    pub grams: f64,
    /// Layer count
    pub layers: u64,
    /// Estimated duration
    pub time: Duration,
    /// Support and raft volume in cubic millimeters
    pub support: f64,
    /// Support mass in grams when measured
    pub support_grams: Option<f64>,
}

impl PlateStatistics {
    /// Parse the summary written by OrcaSlicer's statistics export
    pub fn parse(text: &str) -> Result<Self, Error> {
        let summary = serde_json::from_str::<Statistics>(text)
            .map_err(invalid)?
            .summary;
        let mut volume = 0.0;
        let mut mass = Some(0.0);
        for (name, feature) in summary.features {
            if name.starts_with("Support") || name.starts_with("Raft") {
                volume += checked(feature.volume)?;
                mass = add(mass, feature.weight.map(checked).transpose()?);
            }
        }
        Ok(Self {
            grams: checked(summary.weight)?,
            layers: summary.layer_count,
            time: Duration::try_from_secs_f64(summary.time).map_err(invalid)?,
            support: checked(volume)?,
            support_grams: mass.map(checked).transpose()?,
        })
    }
}

fn add(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    Some(a? + b?)
}

#[derive(Default)]
struct Plate {
    mass: Option<f64>,
    time: Option<Duration>,
    length: Option<f64>,
    cost: Option<f64>,
    support: Option<bool>,
    volume: Option<f64>,
    support_mass: Option<f64>,
}

#[derive(Default)]
struct Metadata {
    warnings: Vec<Warning>,
    version: Option<ForeignText>,
    currency: Option<ForeignText>,
}

impl Metadata {
    fn line(&mut self, source: &str, line: &str) {
        let lower = line.trim_start().to_ascii_lowercase();
        if ["warning:", "warn:", "[warn]", "[warning]"]
            .iter()
            .any(|prefix| lower.starts_with(prefix))
        {
            self.warnings.push(Warning {
                source: source.into(),
                message: line.into(),
            });
        }
        if self.version.is_none()
            && let Some((_, tail)) = line.split_once("OrcaSlicer")
        {
            self.version = tail
                .split_whitespace()
                .next()
                .map(|v| v.trim_start_matches('v'))
                .filter(|v| v.starts_with(|c: char| c.is_ascii_digit()))
                .map(ForeignText::from);
        }
    }
}

fn number(text: &str) -> Result<f64, Error> {
    checked(
        text.trim()
            .parse()
            .map_err(|_| invalid(format!("invalid number {text}")))?,
    )
}

fn duration(value: &str) -> Result<Duration, Error> {
    let mut seconds = 0.0;
    if value.is_empty() {
        return Err(invalid("missing print time"));
    }
    for word in value.split_whitespace() {
        let (value, factor) = match word.strip_suffix('d') {
            Some(v) => (v, 86400.0),
            None if word.ends_with('h') => (&word[..word.len() - 1], 3600.0),
            None if word.ends_with('m') => (&word[..word.len() - 1], 60.0),
            None => (word.strip_suffix('s').unwrap_or(word), 1.0),
        };
        seconds += number(value)? * factor;
    }
    Duration::try_from_secs_f64(seconds).map_err(invalid)
}

fn amounts(value: &str) -> Result<f64, Error> {
    value
        .split(',')
        .try_fold(0.0, |sum, v| checked(sum + number(v)?))
}

/// OrcaSlicer writes the setting behind the last move, so this reads the file once before any move counts
fn flavor(from: impl BufRead, deadline: &super::Deadline) -> Result<Flavor, Error> {
    let mut stated = StatedFlavor::default();
    for line in from.lines() {
        deadline.remaining()?;
        stated.line(&line?);
    }
    Ok(stated.flavor())
}

impl Plate {
    fn read(
        &mut self,
        from: impl BufRead,
        name: &str,
        flavor: Flavor,
        packed: &PackedPlate,
        meta: &mut Metadata,
        deadline: &super::Deadline,
    ) -> Result<(), Error> {
        let mut in_config = false;
        let mut coverage = packed.coverage(flavor);
        for line in from.lines() {
            deadline.remaining()?;
            let line = line?;
            let Some(comment) = line.strip_prefix(';') else {
                if !in_config {
                    coverage.command(&line);
                }
                continue;
            };
            let comment = comment.trim();
            match comment {
                "CONFIG_BLOCK_START" => in_config = true,
                "CONFIG_BLOCK_END" => in_config = false,
                _ if in_config => continue,
                _ => {}
            }
            coverage.comment(comment)?;
            meta.line(name, comment);
            for field in comment.split(';') {
                let Some((key, value)) = field.split_once([':', '=']) else {
                    continue;
                };
                let value = value.trim();
                let key = key.trim().to_ascii_lowercase();
                match key.as_str() {
                    "total filament used [g]" => self.mass = Some(amounts(value)?),
                    "filament used [g]" if self.mass.is_none() => self.mass = Some(amounts(value)?),
                    "total filament used [mm]" | "filament used [mm]" => {
                        self.length = Some(amounts(value)?)
                    }
                    "filament used [m]" => self.length = Some(checked(amounts(value)? * 1000.0)?),
                    "estimated printing time (normal mode)"
                    | "estimated printing time"
                    | "total estimated time" => self.time = Some(duration(value)?),
                    "model printing time" if self.time.is_none() => {
                        self.time = Some(duration(value)?)
                    }
                    "type" | "feature"
                        if value.starts_with("Support") || value.starts_with("Raft") =>
                    {
                        self.support = Some(true)
                    }
                    "support material [g]" | "support filament used [g]" | "support weight [g]" => {
                        self.support_mass = Some(amounts(value)?)
                    }
                    "support volume [mm3]" | "support material [mm3]" => {
                        self.volume = Some(amounts(value)?)
                    }
                    "supports generated" => {
                        self.support = Some(match value {
                            "1" | "true" | "yes" => true,
                            "0" | "false" | "no" => false,
                            _ => return Err(invalid(field)),
                        })
                    }
                    "filament cost"
                    | "total filament cost"
                    | "filament cost [money]"
                    | "total filament cost [money]" => {
                        let (amount, unit) = value
                            .rsplit_once(' ')
                            .filter(|(_, unit)| unit.chars().all(char::is_alphabetic))
                            .map_or((value, None), |(a, b)| (a, Some(b)));
                        self.cost = Some(amounts(amount)?);
                        if let Some(unit) = unit {
                            if meta.currency.as_ref().is_some_and(|c| *c != unit) {
                                return Err(invalid("mixed currencies"));
                            }
                            meta.currency = Some(unit.into());
                        }
                    }
                    _ => {}
                }
            }
        }
        coverage.finish(name)
    }
}

fn gcode(
    folder: &Path,
    packed: &[PackedPlate],
    meta: &mut Metadata,
    deadline: &super::Deadline,
) -> Result<Vec<Plate>, Error> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(folder)? {
        paths.push(entry?.path());
    }
    paths.sort();
    // archive entries need not be in plate order
    let count = packed.len();
    let mut plates = BTreeMap::new();
    let mut read = |from: &mut dyn BufRead, name: &str, flavor: Flavor| -> Result<(), Error> {
        let number = match Path::new(name)
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_prefix("plate_"))
        {
            Some(n) => n.parse::<usize>().map_err(invalid)?,
            None if count == 1 => 1,
            None => return Err(invalid(format!("missing plate number in {name}"))),
        };
        if !(1..=count).contains(&number) || plates.contains_key(&number) {
            return Err(invalid(format!("unexpected G-code file {name}")));
        }
        let mut plate = Plate::default();
        plate.read(from, name, flavor, &packed[number - 1], meta, deadline)?;
        plates.insert(number, plate);
        Ok(())
    };
    let mut loose = false;
    for path in paths
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "gcode"))
    {
        loose = true;
        let open = || fs::File::open(path).map(BufReader::new);
        let flavor = flavor(open()?, deadline)?;
        read(
            &mut open()?,
            &path.file_name().unwrap_or_default().to_string_lossy(),
            flavor,
        )?;
    }
    if !loose {
        for path in paths
            .iter()
            .filter(|p| p.extension().is_some_and(|e| e == "3mf"))
        {
            let mut zip = zip::ZipArchive::new(fs::File::open(path)?).map_err(invalid)?;
            for i in 0..zip.len() {
                let file = zip.by_index(i).map_err(invalid)?;
                let name = file.name().map_err(invalid)?.into_owned();
                if name.ends_with(".gcode") {
                    let flavor = flavor(BufReader::new(file), deadline)?;
                    let file = zip.by_index(i).map_err(invalid)?;
                    read(&mut BufReader::new(file), &name, flavor)?;
                }
            }
        }
    }
    if plates.len() != count {
        return Err(invalid(format!(
            "expected {count} plates, found {} G-code files",
            plates.len()
        )));
    }
    Ok(plates.into_values().collect())
}

fn diagnostic_tail(path: &Path) -> io::Result<String> {
    // a wrapper can write all its progress on a single line
    const MAX_BYTES: u64 = 4096;
    let mut file = fs::File::open(path)?;
    let start = file.metadata()?.len().saturating_sub(MAX_BYTES);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<_> = text
        .lines()
        .rev()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(6)
        .collect();
    lines.reverse();
    Ok(lines.join("\n"))
}

fn diagnostics(dir: &Path, warnings: Option<Vec<String>>) -> String {
    // an unreadable stream must not hide a refusal or the other stream
    ["stdout", "stderr"]
        .into_iter()
        .filter_map(|name| diagnostic_tail(&dir.join(name)).ok())
        .filter(|tail| !tail.is_empty())
        .chain(warnings.into_iter().flatten())
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn read(
    dir: &Path,
    packed: &[PackedPlate],
    job: Job,
    status: ExitStatus,
    deadline: &super::Deadline,
) -> Result<Estimate, Error> {
    let folder = dir.join("out");
    let warnings = ResultFile::read(dir, status)?;
    if !status.success() {
        return Err(Error::Exit(status, diagnostics(dir, warnings)));
    }
    let mut meta = Metadata::default();
    for name in ["stdout", "stderr"] {
        let bytes = fs::read(dir.join(name))?;
        for line in String::from_utf8_lossy(&bytes).lines() {
            meta.line(name, line)
        }
    }
    let structured_warnings = if let Some(warnings) = warnings {
        for message in warnings {
            meta.warnings.push(Warning {
                source: "result.json".into(),
                message: message.into(),
            });
        }
        StructuredWarnings::Checked
    } else {
        StructuredWarnings::Unavailable
    };
    let mut plates = gcode(&folder, packed, &mut meta, deadline)?;
    let mut mass_grams = 0.0;
    let mut time = Duration::ZERO;
    let mut supports_generated = Some(false);
    for (index, plate) in plates.iter_mut().enumerate() {
        let path = folder.join(format!("plate_{}.statistics.json", index + 1));
        if path.try_exists()? {
            let stats = PlateStatistics::parse(&fs::read_to_string(path)?)?;
            plate.mass = Some(stats.grams);
            plate.time = Some(stats.time);
            plate.volume = Some(stats.support);
            plate.support_mass = stats.support_grams.or(plate.support_mass);
        }
        let grams = plate.mass.ok_or_else(|| invalid("missing filament mass"))?;
        if grams <= 0.0 {
            return Err(invalid(format!(
                "plate {} needs a positive filament mass",
                index + 1
            )));
        }
        mass_grams = checked(mass_grams + grams)?;
        let duration = plate.time.ok_or_else(|| invalid("missing print time"))?;
        time = time
            .checked_add(duration)
            .ok_or_else(|| invalid("print time overflow"))?;
        let generated = if plate.volume.is_some_and(|v| v > 0.0)
            || plate.support_mass.is_some_and(|v| v > 0.0)
        {
            Some(true)
        } else {
            plate
                .support
                .or(plate.volume.or(plate.support_mass).map(|_| false))
        };
        supports_generated = match (supports_generated, generated) {
            (Some(true), _) | (_, Some(true)) => Some(true),
            (Some(false), Some(false)) => Some(false),
            _ => None,
        };
    }
    // a missing measurement on any plate makes the total unknown
    let total = |field: fn(&Plate) -> Option<f64>| {
        plates
            .iter()
            .map(field)
            .sum::<Option<f64>>()
            .map(checked)
            .transpose()
    };
    let reported = total(|p| p.cost)?.filter(|amount| *amount > 0.0);
    let amount = match job.price {
        Price::PerKilogram(price) => Some(mass_grams / 1000.0 * price),
        Price::OfSlicer => reported,
        Price::Unknown => None,
    };
    let amount = amount.map(checked).transpose()?;
    let currency = match (&job.currency, meta.currency) {
        (Some(unit), Some(other)) if *unit != other => {
            return Err(invalid("profile and output currencies differ"));
        }
        (Some(unit), _) => Some(unit.clone()),
        (_, unit) => unit,
    };
    let cost = amount
        .zip(currency)
        .map(|(amount, currency)| Cost { amount, currency });
    Ok(Estimate {
        slicer: "OrcaSlicer",
        version: meta.version,
        profiles: job.profiles,
        mass_grams,
        length_mm: total(|p| p.length)?,
        cost,
        price: amount,
        time,
        supports_generated,
        support_mm3: total(|p| p.volume)?,
        support_grams: total(|p| p.support_mass)?,
        structured_warnings,
        warnings: meta.warnings,
        overrides: job.changed,
        settings_from: job.archive,
    })
}

#[cfg(test)]
mod tests {
    use super::{Error, ResultFile, warning_messages};
    use std::fs;
    use std::process::ExitStatus;

    #[test]
    fn mixed_warnings_keep_each_message_and_its_details() {
        let raw = r#"["plain",{"text":"thin"},{"message":"hot","part":4},
            {"b":2,"a":{"y":1,"x":0}},null,{},[1,2],1e999,false]"#;
        assert_eq!(
            warning_messages(serde_json::from_str(raw).unwrap()),
            [
                "plain",
                "thin",
                "hot: part=4",
                r#"a={"x":0,"y":1}, b=2"#,
                "null",
                "{}",
                "[1,2]",
                "1e999",
                "false"
            ]
        );
    }

    #[test]
    fn refusal_survives_unexpected_warning_formats() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("out")).unwrap();
        for warnings in [r#"{"code":7}"#, "[1e999]", "false"] {
            let body = format!(
                r#"{{"return_code":-51,"error_string":"Layer too high","warnings":{warnings}}}"#
            );
            fs::write(dir.path().join("out/result.json"), body).unwrap();
            let result = ResultFile::read(dir.path(), ExitStatus::default());
            assert!(
                matches!(result, Err(Error::Refused { code: -51, message, .. }) if message == "Layer too high"),
                "{warnings}"
            );
        }
    }
}
