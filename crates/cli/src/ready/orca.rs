//! OrcaSlicer in a container without a network, with settings of its own
//!
//! It gets a copy of the file and gives its results into a folder that goes away. It never sees the projects, the settings or the
//! accounts of the person who runs this

use std::fmt::Write as _;
use std::fs;
use std::io::{self, Cursor, ErrorKind, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use feruscad::{Bed, BlockedArea};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

use super::same::Part;
use crate::presets::PRESETS;

/// The version of OrcaSlicer in the image
const VERSION: &str = "2.5.4";
pub(super) const NOZZLE_MM: f64 = 0.4;
const SOLID_FIRST_WIDTH_MM: f64 = 0.5;
/// What the image is made of. It has no file from here, so no folder goes along
const DOCKERFILE: &str = include_str!("Dockerfile");
/// What a slicing takes at most, as a check does
const MOST_TIME: Duration = Duration::from_secs(120);
/// What the download and the build of the image take at most
const MOST_BUILD_TIME: Duration = Duration::from_secs(1800);
/// What the container takes at most, as a check does
const MOST_MEMORY: &str = "4000000000";
/// How often to look whether a program came to its end
const PAUSE: Duration = Duration::from_millis(20);
/// The most lines of a program that are worth reading
const MOST_LINES: usize = 6;

/// Why there is no sliced file
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// OrcaSlicer did not look at the file, so nothing is known about it
    NotDone(String),
    /// OrcaSlicer does not slice this file
    Refused(String),
}

/// An image with OrcaSlicer that is there
pub struct Orca {
    image: String,
}

/// A baseline for estimating time. Some fast printers (such as the A1) move the bed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeedClass {
    Fast,
    Standard,
}

impl SpeedClass {
    pub fn name(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Standard => "standard",
        }
    }

    pub fn for_name(name: Option<&str>) -> Self {
        // Preset profiles append the nozzle size after a comma.
        let name = name.unwrap_or_default();
        let model = name.split_once(',').map_or(name, |(model, _)| model).trim();
        let fast = [
            "bambu-p1s",
            "bambu-x1c",
            "bambu-h2d",
            "bambu-a1",
            "bambu-a1-mini",
            "prusa-core-one",
            "prusa-mk4",
            "voron-2.4",
        ];
        let mk4_aliases = ["mk4", "mk4s", "prusa-mk4s", "Original Prusa MK4S"];
        if mk4_aliases
            .iter()
            .any(|alias| model.eq_ignore_ascii_case(alias))
            || PRESETS.iter().any(|p| {
                fast.contains(&p.id)
                    && (model.eq_ignore_ascii_case(p.name) || model.eq_ignore_ascii_case(p.id))
            })
        {
            Self::Fast
        } else {
            Self::Standard
        }
    }

    fn profile(self) -> MotionProfile {
        match self {
            Self::Fast => MotionProfile {
                outer: 150,
                inner: 180,
                infill: 200,
                top: 100,
                first: 40,
                first_infill: 70,
                travel: 300,
                acceleration: 5000,
                outer_acceleration: 3000,
                support_interface_speed: 80,
                top_surface_acceleration: 2000,
                max_speed_z: 20,
                max_accel_z: 500,
                flow: 16,
            },
            Self::Standard => MotionProfile {
                outer: 60,
                inner: 80,
                infill: 100,
                top: 50,
                first: 25,
                first_infill: 40,
                travel: 150,
                acceleration: 1500,
                outer_acceleration: 800,
                support_interface_speed: 50,
                top_surface_acceleration: 500,
                max_speed_z: 12,
                max_accel_z: 500,
                flow: 10,
            },
        }
    }
}

/// Speeds in mm/s, accelerations in mm/s² and PLA flow in mm³/s.
struct MotionProfile {
    outer: u16,
    inner: u16,
    infill: u16,
    top: u16,
    first: u16,
    first_infill: u16,
    travel: u16,
    acceleration: u16,
    outer_acceleration: u16,
    support_interface_speed: u16,
    top_surface_acceleration: u16,
    max_speed_z: u16,
    max_accel_z: u16,
    flow: u16,
}

impl MotionProfile {
    fn apply(&self, machine: &mut Value, process: &mut Value) {
        // OrcaSlicer 2.5.4 stores even the process speeds as vectors, one string per extruder.
        for (key, value) in [
            ("outer_wall_speed", self.outer),
            ("inner_wall_speed", self.inner),
            ("sparse_infill_speed", self.infill),
            ("internal_solid_infill_speed", self.inner),
            ("top_surface_speed", self.top),
            ("initial_layer_speed", self.first),
            ("initial_layer_infill_speed", self.first_infill),
            ("support_speed", self.top),
            ("support_interface_speed", self.support_interface_speed),
            ("travel_speed", self.travel),
            ("default_acceleration", self.acceleration),
            ("outer_wall_acceleration", self.outer_acceleration),
            ("inner_wall_acceleration", self.acceleration),
            ("top_surface_acceleration", self.top_surface_acceleration),
            ("travel_acceleration", self.acceleration),
            ("initial_layer_acceleration", 500),
        ] {
            process[key] = json!([value.to_string()]);
        }
        for (key, value) in [
            ("machine_max_speed_x", self.travel),
            ("machine_max_speed_y", self.travel),
            ("machine_max_speed_z", self.max_speed_z),
            ("machine_max_speed_e", 60),
            ("machine_max_acceleration_x", self.acceleration),
            ("machine_max_acceleration_y", self.acceleration),
            ("machine_max_acceleration_z", self.max_accel_z),
            ("machine_max_acceleration_e", 5000),
            ("machine_max_acceleration_extruding", self.acceleration),
            ("machine_max_acceleration_travel", self.acceleration),
        ] {
            machine[key] = json!([value.to_string()]);
        }
    }
}

/// How a file is sliced
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    /// With so many walls and 15% infill, as most people print
    Usual {
        walls: u8,
        speed: SpeedClass,
        filaments: u32,
    },
    /// Every place of a body gets a line, so what stays empty was left out. "Classic" walls and these widths are what most profiles
    /// for a nozzle of 0.4 mm use
    Solid { filaments: u32 },
}

/// What OrcaSlicer tells about a file that it sliced
pub struct Sliced {
    folder: PathBuf,
    /// One for each plate
    pub plates: Vec<PlateTold>,
    pub warnings: Vec<String>,
}

/// What a plate takes
#[derive(Clone, Debug, PartialEq)]
pub struct PlateTold {
    pub grams: f64,
    pub layers: u64,
    /// OrcaSlicer's estimate for the settings of this pass
    pub time: Duration,
    /// The volume of supports and rafts, in mm3
    pub support: f64,
}

/// The file `result.json`
#[derive(Deserialize)]
struct ResultFile {
    return_code: i64,
    #[serde(default)]
    error_string: String,
    #[serde(default)]
    warnings: Vec<Warning>,
}

#[derive(Deserialize)]
struct Warning {
    text: String,
}

impl Orca {
    /// Finds the image, or builds it. The first time downloads about 500 MB
    pub fn open() -> Result<Self, Trouble> {
        let hash = Sha256::digest(DOCKERFILE);
        let mut short = String::new();
        for byte in &hash[..6] {
            let _ = write!(short, "{byte:02x}");
        }
        // the tag follows the recipe, so a change to it builds a new image
        let image = format!("feruscad-orca:{VERSION}-{short}");
        let server = docker(&["version", "--format", "{{.Server.Version}}"]);
        let server = run(server, None, MOST_TIME).map_err(|own| match own {
            Stopped::NotThere => Trouble::NotDone(
                "OrcaSlicer runs in Docker, which is not here. Install it, or leave this step out with --no-slicer".into(),
            ),
            other => other.not_done("Docker"),
        })?;
        if !server.is_good {
            return Err(Trouble::NotDone(format!(
                "Docker does not answer: {}",
                server.last_words()
            )));
        }
        let known = docker(&["image", "inspect", "--format", "{{.Id}}", &image]);
        let known = run(known, None, MOST_TIME).map_err(|own| own.not_done("Docker"))?;
        if known.is_good {
            return Ok(Self { image });
        }
        eprintln!("building the image with OrcaSlicer, which downloads about 500 MB");
        let built = docker(&["build", "--quiet", "--tag", &image, "-"]);
        let built = run(built, Some(DOCKERFILE), MOST_BUILD_TIME)
            .map_err(|own| own.not_done("the build of the image with OrcaSlicer"))?;
        if built.is_good {
            Ok(Self { image })
        } else {
            Err(Trouble::NotDone(format!(
                "the image with OrcaSlicer could not be built: {}",
                built.last_words()
            )))
        }
    }

    /// Opens a file at the places that it gives, slices every plate and leaves the results in a new folder
    pub fn slice(
        &self,
        file: &Path,
        machine: &Value,
        fill: Fill,
        folder: &Path,
    ) -> Result<Sliced, Trouble> {
        let failed = |error: io::Error| {
            Trouble::NotDone(format!("a file for OrcaSlicer cannot be written: {error}"))
        };
        let (given, out) = (folder.join("in"), folder.join("out"));
        fs::create_dir_all(&given).map_err(failed)?;
        fs::create_dir_all(&out).map_err(failed)?;
        let parts = fs::read(file)
            .and_then(|own| fill.project(own))
            .map_err(failed)?;
        fs::write(given.join("parts.3mf"), parts).map_err(failed)?;
        let (printer, process) = fill.settings(machine);
        fs::write(given.join("machine.json"), printer.to_string()).map_err(failed)?;
        fs::write(given.join("process.json"), process.to_string()).map_err(failed)?;
        let mut spools = Vec::new();
        // A single shared spool would let Orca merge the filaments of a painted part.
        let filaments = match fill {
            Fill::Usual { filaments, .. } | Fill::Solid { filaments } => filaments,
        };
        for slot in 1..=filaments {
            let name = format!("filament-{slot}.json");
            spools.push(format!("/in/{name}"));
            let spool = fill.spool(slot);
            fs::write(given.join(name), spool.to_string()).map_err(failed)?;
        }
        // a run that takes too long is ended by this name
        let name = format!("feruscad-{}-{}", std::process::id(), unique(folder));
        let mount = |path: &Path, to: &str| -> Result<String, Trouble> {
            let path = path.canonicalize().map_err(failed)?;
            Ok(format!("type=bind,source={},target={to}", path.display()))
        };
        let given = format!("{},readonly", mount(&given, "/in")?);
        let results = mount(&out, "/out")?;
        // the first process of a container ignores signals that it does not handle, so --init puts one above it that passes them on
        let mut command = docker(&["run", "--rm", "--init", "--name", &name]);
        command.args(["--network", "none", "--cap-drop", "ALL"]);
        command.args(["--security-opt", "no-new-privileges", "--read-only"]);
        command.args(["--tmpfs", "/tmp", "--memory", MOST_MEMORY]);
        if let Some(owner) = owner(&out) {
            command.args(["--user", &owner]);
        }
        command.args(["--mount", &given, "--mount", &results, &self.image]);
        command.args(["/orca/AppRun", "--load-settings"]);
        command.arg("/in/machine.json;/in/process.json");
        if !spools.is_empty() {
            command.args(["--load-filaments", &spools.join(";")]);
        }
        // the command line otherwise lays the parts out anew
        command.args(["--arrange", "0", "--slice", "0", "--outputdir", "/out"]);
        command.args(["--export-statistics", "--export-3mf", "out.3mf"]);
        command.arg("/in/parts.3mf");
        let ran = match run(command, None, MOST_TIME) {
            Ok(ran) => ran,
            Err(stopped) => {
                // the client is gone, and its container is not
                let _ = run(docker(&["kill", &name]), None, MOST_TIME);
                return Err(stopped.not_done("OrcaSlicer"));
            }
        };
        // these are of Docker itself
        if matches!(ran.code, Some(125..=127)) {
            return Err(Trouble::NotDone(format!(
                "OrcaSlicer could not be started: {}",
                ran.last_words()
            )));
        }
        Sliced::read(&out, &ran)
    }
}

impl Fill {
    /// The file as this slices it. What a part asks for beats the settings of the slicing, so a solid one has to drop it
    fn project(self, file: Vec<u8>) -> io::Result<Vec<u8>> {
        match self {
            Self::Usual { .. } => Ok(file),
            Self::Solid { .. } => without_own_fill(file),
        }
    }

    fn settings(self, base: &Value) -> (Value, Value) {
        let mut machine = base.clone();
        let (walls, infill) = match self {
            Self::Usual { walls, .. } => (walls, "15%"),
            Self::Solid { .. } => (2, "100%"),
        };
        let mut own = json!({
            "type": "process", "name": "check", "from": "User", "instantiation": "true", "version": "2.5.4.0",
            "compatible_printers": ["check printer"], "layer_height": "0.2", "wall_loops": walls.to_string(),
            "sparse_infill_density": infill, "skirt_loops": "0", "brim_type": "no_brim",
        });
        if let Self::Usual { speed, .. } = self {
            speed.profile().apply(&mut machine, &mut own);
        }
        if let Self::Solid { .. } = self {
            for (key, value) in [
                ("sparse_infill_pattern", "zig-zag"),
                ("wall_generator", "classic"),
                ("detect_thin_wall", "0"),
                ("line_width", "0.42"),
                ("outer_wall_line_width", "0.42"),
                ("inner_wall_line_width", "0.45"),
                ("sparse_infill_line_width", "0.45"),
                ("internal_solid_infill_line_width", "0.42"),
                ("top_surface_line_width", "0.42"),
            ] {
                own[key] = value.into();
            }
            own["initial_layer_line_width"] = SOLID_FIRST_WIDTH_MM.to_string().into();
        }
        (machine, own)
    }

    fn spool(self, slot: u32) -> Value {
        let mut own = filament(slot);
        if let Self::Usual { speed, .. } = self {
            // Orca's default of 2 mm³/s caps even long straight lines at about 25 mm/s.
            own["filament_max_volumetric_speed"] = json!([speed.profile().flow.to_string()]);
        }
        own
    }
}

/// The settings of the parts, in a file for OrcaSlicer
const PART_SETTINGS: &str = "Metadata/model_settings.config";
/// What the parts of a file ask for that would leave room in a solid slicing
const OWN_FILL: [&str; 2] = ["key=\"wall_loops\"", "key=\"sparse_infill_density\""];

/// A file for OrcaSlicer whose parts ask for no walls or infill of their own
fn without_own_fill(file: Vec<u8>) -> io::Result<Vec<u8>> {
    let mut archive = ZipArchive::new(Cursor::new(file))?;
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    for at in 0..archive.len() {
        let mut entry = archive.by_index(at)?;
        if entry.name()? != PART_SETTINGS {
            out.raw_copy_file(entry)?;
            continue;
        }
        let mut text = String::new();
        entry.read_to_string(&mut text)?;
        let is_kept = |line: &&str| !OWN_FILL.iter().any(|key| line.contains(key));
        let kept: String = text.split_inclusive('\n').filter(is_kept).collect();
        out.start_file(PART_SETTINGS, SimpleFileOptions::default())?;
        out.write_all(kept.as_bytes())?;
    }
    Ok(out.finish()?.into_inner())
}

/// Orca clips brims by line spacing, but also rejects bodies touching the exclusion polygon.
fn exclude_pad(area: BlockedArea, plates: &[Vec<Part>]) -> f64 {
    const BODY_CLEARANCE_MM: f64 = 0.05;
    let parts = plates.iter().flatten();
    if !parts.clone().any(|part| part.wants_brim) {
        return 0.;
    }
    let [x0, x1] = area.x().map(|v| v.in_mm());
    let [y0, y1] = area.y().map(|v| v.in_mm());
    let gaps = parts.flat_map(|part| &part.bodies).map(|body| {
        let (mut left, mut front) = (f64::INFINITY, f64::INFINITY);
        let (mut right, mut back) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for p in body.triangles.iter().flatten() {
            left = left.min(p.x);
            right = right.max(p.x);
            front = front.min(p.y);
            back = back.max(p.y);
        }
        let dx = (x0 - right).max(left - x1);
        let dy = (y0 - back).max(front - y1);
        dx.max(dy).max(0.)
    });
    let min_gap = gaps.fold(f64::INFINITY, f64::min);
    (min_gap - BODY_CLEARANCE_MM).clamp(0., SOLID_FIRST_WIDTH_MM / 2.)
}

/// The printer profile shared by both slicings of every plate.
pub(super) fn machine(bed: Bed, blocked: &[BlockedArea], plates: &[Vec<Part>]) -> Value {
    let [width, depth, height] = [bed.width, bed.depth, bed.height].map(|own| own.in_mm());
    let mut own = json!({
        "type": "machine", "name": "check printer", "from": "User", "instantiation": "true", "version": "2.5.4.0",
        "printer_technology": "FFF", "printable_height": height.to_string(), "nozzle_diameter": [NOZZLE_MM.to_string()],
        "printable_area": ["0x0", format!("{width}x0"), format!("{width}x{depth}"), format!("0x{depth}")],
        "use_relative_e_distances": "0",
    });
    // OrcaSlicer parses bed_exclude_area as a single closed polygon; only a single rectangle can be
    // encoded without creating diagonal bridges across the bed. Multiple blocked areas are checked
    // directly against the sliced G-code.
    if let [area] = blocked {
        let pad = exclude_pad(*area, plates);
        let padded = |[lo, hi]: [f64; 2], edge: f64| [(lo - pad).max(0.), (hi + pad).min(edge)];
        let [x0, x1] = padded(area.x().map(|v| v.in_mm()), width);
        let [y0, y1] = padded(area.y().map(|v| v.in_mm()), depth);
        own["bed_exclude_area"] = json!([
            format!("{x0}x{y0}"),
            format!("{x1}x{y0}"),
            format!("{x1}x{y1}"),
            format!("{x0}x{y1}"),
        ]);
    }
    own
}

fn filament(slot: u32) -> Value {
    json!({
        "type": "filament", "name": format!("check {slot}"), "from": "User", "instantiation": "true", "version": "2.5.4.0",
        "filament_type": ["PLA"], "filament_diameter": ["1.75"], "compatible_printers": ["check printer"],
    })
}

impl Sliced {
    /// Reads what a run left. A plate without all of its files is an error
    fn read(folder: &Path, ran: &Ran) -> Result<Self, Trouble> {
        let refused =
            |why: String| Trouble::Refused(format!("OrcaSlicer does not slice it: {why}"));
        let text = |name: &str| {
            fs::read_to_string(folder.join(name)).map_err(|error| format!("{name}: {error}"))
        };
        let result = text("result.json")
            .and_then(|own| serde_json::from_str(&own).map_err(|error| error.to_string()));
        // it writes this for a file that it refuses too. Without it the run was ended from outside, such as for its memory, or broke
        // down, and neither says anything about the file
        let result: ResultFile = result.map_err(|error| {
            let words = ran.last_words();
            Trouble::NotDone(format!(
                "OrcaSlicer came to its end without a result, with {}: {words} ({error})",
                ran.code_text()
            ))
        })?;
        if result.return_code != 0 {
            let why = result.error_string.trim();
            return Err(refused(if why.is_empty() {
                format!("code {}, {}", result.return_code, ran.last_words())
            } else {
                why.into()
            }));
        }
        if !ran.is_good {
            return Err(Trouble::NotDone(format!(
                "OrcaSlicer broke off behind its result, with {}: {}",
                ran.code_text(),
                ran.last_words()
            )));
        }
        let project = Self {
            folder: folder.into(),
            plates: Vec::new(),
            warnings: result.warnings.into_iter().map(|own| own.text).collect(),
        };
        let mut plates = Vec::new();
        while folder.join(gcode_name(plates.len())).exists() {
            let name = format!("plate_{}.statistics.json", plates.len() + 1);
            let own = feruscad::slicer::PlateStatistics::parse(&text(&name).map_err(refused)?)
                .map_err(|error| refused(format!("{name}: {error}")))?;
            plates.push(PlateTold {
                grams: own.grams,
                layers: own.layers,
                time: own.time,
                support: own.support,
            });
        }
        if plates.is_empty() {
            return Err(refused("it gives no G-code".into()));
        }
        Ok(Self { plates, ..project })
    }

    /// The project as OrcaSlicer opened it
    pub fn project(&self) -> PathBuf {
        self.folder.join("out.3mf")
    }

    /// What the printer would do for a plate, by its number from 0
    pub fn gcode(&self, plate: usize) -> Result<String, String> {
        let name = gcode_name(plate);
        fs::read_to_string(self.folder.join(&name)).map_err(|error| format!("{name}: {error}"))
    }
}

fn gcode_name(plate: usize) -> String {
    format!("plate_{}.gcode", plate + 1)
}

/// The last name of a folder, which nobody else has at the same time
fn unique(folder: &Path) -> String {
    let name = folder.as_os_str().to_string_lossy();
    let hash = Sha256::digest(name.as_bytes());
    let mut out = String::new();
    for byte in &hash[..6] {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Who owns a folder, so that the container writes files that this program can take away again
#[cfg(unix)]
fn owner(folder: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt as _;
    let own = folder.metadata().ok()?;
    Some(format!("{}:{}", own.uid(), own.gid()))
}

/// Docker maps the owner by itself here
#[cfg(not(unix))]
fn owner(_folder: &Path) -> Option<String> {
    None
}

fn docker(arguments: &[&str]) -> Command {
    let mut command = Command::new("docker");
    command.args(arguments);
    command
}

/// What a program that came to its end leaves
struct Ran {
    is_good: bool,
    code: Option<i32>,
    said: String,
}

/// Why a program did not come to its end
enum Stopped {
    NotThere,
    TooLong(Duration),
    Failed(std::io::Error),
}

impl Stopped {
    fn not_done(self, what: &str) -> Trouble {
        Trouble::NotDone(match self {
            Self::NotThere => format!("{what} is not here"),
            Self::TooLong(time) => {
                format!("{what} came to no end in {} s", time.as_secs())
            }
            Self::Failed(error) => format!("{what} could not be run: {error}"),
        })
    }
}

impl Ran {
    fn code_text(&self) -> String {
        match self.code {
            // a container that takes more memory than it may is ended with this one
            Some(137) => "exit code 137, as when it needs more than 4 GB".into(),
            Some(code) => format!("exit code {code}"),
            None => "no exit code".into(),
        }
    }

    /// The end of what it said, as a cause stands there
    fn last_words(&self) -> String {
        let lines = self.said.lines().map(str::trim);
        // each run says this, as there is no desktop in the container
        let lines = lines.filter(|own| !own.is_empty() && !own.contains("XDG_RUNTIME_DIR"));
        let lines: Vec<&str> = lines.collect();
        let first = lines.len().saturating_sub(MOST_LINES);
        if lines.is_empty() {
            "it says no reason".into()
        } else {
            lines[first..].join("; ")
        }
    }
}

/// Runs a program to its end, or ends it when it takes too long
fn run(mut command: Command, input: Option<&str>, most: Duration) -> Result<Ran, Stopped> {
    let started = command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child: Child = started.map_err(|error| match error.kind() {
        ErrorKind::NotFound => Stopped::NotThere,
        _ => Stopped::Failed(error),
    })?;
    if let (Some(text), Some(mut to)) = (input, child.stdin.take()) {
        // a program that does not want all of it says so by its exit code
        let _ = to.write_all(text.as_bytes());
    }
    // both are read while the program runs, as it would wait for ever behind a full pipe
    let [out, errors] = [
        child.stdout.take().map(|own| read_all(Box::new(own))),
        child.stderr.take().map(|own| read_all(Box::new(own))),
    ];
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < most => thread::sleep(PAUSE),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Stopped::TooLong(most));
            }
            Err(error) => return Err(Stopped::Failed(error)),
        }
    };
    let said = [out, errors].into_iter().flatten();
    let said: Vec<String> = said.map(|own| own.join().unwrap_or_default()).collect();
    Ok(Ran {
        is_good: status.success(),
        code: status.code(),
        said: said.join("\n"),
    })
}

fn read_all(mut from: Box<dyn io::Read + Send>) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = from.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use feruscad::{Bed, BlockedArea, mm};
    use feruscad_check::{Point, Settings};
    use serde_json::json;

    use super::super::cover::Placed;
    use super::{Fill, Part, Ran, Sliced, SpeedClass, Trouble, exclude_pad, filament, machine};
    use crate::presets::PRESETS;

    #[test]
    fn speed_class_recognizes_preset_names_and_ids() {
        for preset in &PRESETS {
            let expected = match preset.id {
                "ender-3" | "prusa-mini" => SpeedClass::Standard,
                _ => SpeedClass::Fast,
            };
            let printer = feruscad::Printer::parse(&preset.profile()).unwrap();
            let class = SpeedClass::for_name(printer.name());
            assert_eq!(class, expected, "{}", preset.id);
            assert_eq!(SpeedClass::for_name(Some(preset.id)), expected);
        }
        for name in [
            "mk4",
            "MK4S",
            "prusa-mk4s",
            "Original Prusa MK4S, 0.4 mm nozzle",
        ] {
            assert_eq!(SpeedClass::for_name(Some(name)), SpeedClass::Fast);
        }
        for name in [None, Some("generic"), Some("Bambu Lab P1S clone")] {
            assert_eq!(SpeedClass::for_name(name), SpeedClass::Standard);
        }
    }

    #[test]
    fn only_the_usual_pass_sets_motion_and_flow_limits() {
        let bed = feruscad::Printer::unmeasured().bed();
        let base = machine(bed, &[cutter()], &[]);
        for (speed, outer, acceleration, flow, z, top_accel, interface) in [
            (SpeedClass::Fast, "150", "5000", "16", "20", "2000", "80"),
            (SpeedClass::Standard, "60", "1500", "10", "12", "500", "50"),
        ] {
            let usual = Fill::Usual {
                walls: 3,
                speed,
                filaments: 2,
            };
            let (printer, process) = usual.settings(&base);
            assert_eq!(printer["machine_max_speed_z"], json!([z]));
            assert_eq!(printer["machine_max_acceleration_z"], json!(["500"]));
            assert_eq!(process["top_surface_acceleration"], json!([top_accel]));
            assert_eq!(process["support_interface_speed"], json!([interface]));
            assert_eq!(printer["bed_exclude_area"], base["bed_exclude_area"]);
            assert_eq!(process["wall_loops"], "3");
            assert_eq!(process["sparse_infill_density"], "15%");
            assert_eq!(process["outer_wall_speed"], json!([outer]));
            assert_eq!(process["default_acceleration"], json!([acceleration]));
            assert_eq!(printer["machine_max_acceleration_x"], json!([acceleration]));
            for key in [
                "outer_wall_speed",
                "inner_wall_speed",
                "sparse_infill_speed",
                "internal_solid_infill_speed",
                "top_surface_speed",
                "initial_layer_speed",
                "initial_layer_infill_speed",
                "support_speed",
                "travel_speed",
                "default_acceleration",
                "outer_wall_acceleration",
                "inner_wall_acceleration",
                "travel_acceleration",
                "initial_layer_acceleration",
            ] {
                positive_limit(&process[key]);
            }
            for axis in ["x", "y", "z", "e"] {
                positive_limit(&printer[format!("machine_max_speed_{axis}")]);
                positive_limit(&printer[format!("machine_max_acceleration_{axis}")]);
            }
            positive_limit(&printer["machine_max_acceleration_extruding"]);
            positive_limit(&printer["machine_max_acceleration_travel"]);
            for slot in 1..=2 {
                let spool = usual.spool(slot);
                assert_eq!(spool["filament_max_volumetric_speed"], json!([flow]));
            }
        }

        let solid = Fill::Solid { filaments: 2 };
        let (printer, process) = solid.settings(&base);
        assert_eq!(printer, base);
        assert_eq!(solid.spool(2), filament(2));
        assert_eq!(
            process,
            json!({
                "type": "process", "name": "check", "from": "User", "instantiation": "true",
                "version": "2.5.4.0", "compatible_printers": ["check printer"],
                "layer_height": "0.2", "wall_loops": "2", "sparse_infill_density": "100%",
                "skirt_loops": "0", "brim_type": "no_brim", "sparse_infill_pattern": "zig-zag",
                "wall_generator": "classic", "detect_thin_wall": "0", "line_width": "0.42",
                "outer_wall_line_width": "0.42", "inner_wall_line_width": "0.45",
                "sparse_infill_line_width": "0.45", "internal_solid_infill_line_width": "0.42",
                "top_surface_line_width": "0.42", "initial_layer_line_width": "0.5",
            })
        );
    }

    fn positive_limit(value: &serde_json::Value) {
        let values = value.as_array().expect("a vector of limits");
        assert_eq!(values.len(), 1);
        assert!(values[0].as_str().unwrap().parse::<u16>().unwrap() > 0);
    }

    fn ran(code: i32) -> Ran {
        Ran {
            is_good: code == 0,
            code: Some(code),
            said: "starting\nreading the file".into(),
        }
    }

    /// What a run is taken for that left this result and ended with this code
    fn trouble(result: Option<&str>, code: i32) -> Trouble {
        let folder = tempfile::tempdir().expect("a folder");
        if let Some(text) = result {
            fs::write(folder.path().join("result.json"), text).expect("a file");
        }
        match Sliced::read(folder.path(), &ran(code)) {
            Ok(_) => panic!("{result:?} with {code} is a sliced file"),
            Err(own) => own,
        }
    }

    #[test]
    fn only_a_result_of_the_slicer_speaks_against_the_file() {
        // killed for its memory, broken down, and gone without a word
        for (result, code) in [
            (None, 137),
            (None, 139),
            (None, 0),
            (Some("{\"return_"), 137),
            (Some(r#"{"return_code": 0}"#), 143),
        ] {
            let own = trouble(result, code);
            assert!(
                matches!(&own, Trouble::NotDone(why) if why.contains("reading the file")),
                "{result:?} {code}: {own:?}"
            );
        }
        // its own codes are below zero, so a system tells -100 as 156
        let own = trouble(
            Some(r#"{"return_code": -100, "error_string": "Some objects are outside"}"#),
            156,
        );
        let why = "OrcaSlicer does not slice it: Some objects are outside";
        assert_eq!(own, Trouble::Refused(why.into()));
        let own = trouble(Some(r#"{"return_code": -100}"#), 156);
        let why = "OrcaSlicer does not slice it: code -100, starting; reading the file";
        assert_eq!(own, Trouble::Refused(why.into()));
        // it slices, and there is no plate
        let own = trouble(Some(r#"{"return_code": 0}"#), 0);
        assert!(matches!(own, Trouble::Refused(_)), "{own:?}");
    }

    fn cutter() -> BlockedArea {
        BlockedArea::new([mm(0.), mm(18.)], [mm(0.), mm(28.)]).unwrap()
    }

    fn part(x: f64, y: f64, brim: Option<&str>) -> Part {
        let mut settings = Settings::new();
        if let Some(kind) = brim {
            settings.insert("brim_type".into(), kind.into());
        }
        let body = Placed {
            name: "block".into(),
            slot: 1,
            paint: Vec::new(),
            triangles: vec![[
                Point::new(x + 10., y, 0.),
                Point::new(x, y + 10., 0.),
                Point::new(x, y, 0.),
            ]],
        };
        Part::new("block".into(), &settings, vec![body])
    }

    #[test]
    fn brim_padding_stops_short_of_the_body() {
        for (brim, x, expected) in [
            (None, 20., 0.),
            (Some("no_brim"), 20., 0.),
            (Some("auto_brim"), 20., 0.25),
            (Some("outer_only"), 18.3, 0.25),
            (Some("outer_only"), 18.1, 0.05),
            (Some("outer_only"), 18., 0.),
        ] {
            let pad = exclude_pad(cutter(), &[vec![part(x, 5., brim)]]);
            assert!((pad - expected).abs() < 1e-9, "{brim:?} at {x}: {pad}");
        }
    }

    #[test]
    fn even_a_part_without_a_brim_on_another_plate_limits_the_padding() {
        let plates = [
            vec![part(20., 5., Some("outer_only"))],
            vec![part(50., 50., None), part(18.1, 28.2, None)],
        ];
        let pad = exclude_pad(cutter(), &plates);
        assert!((pad - 0.15).abs() < 1e-9, "{pad}");
    }

    #[test]
    fn machine_profile_includes_single_blocked_area_and_omits_multiple() {
        let bed = Bed {
            width: mm(256.0),
            depth: mm(256.0),
            height: mm(256.0),
        };
        let cutter = cutter();
        let rear = BlockedArea::new([mm(200.0), mm(256.0)], [mm(240.0), mm(256.0)]).unwrap();

        let plates = [vec![part(20., 5., Some("outer_only"))]];
        assert!(machine(bed, &[], &plates).get("bed_exclude_area").is_none());
        let one = machine(bed, &[cutter], &plates);
        assert_eq!(
            one["bed_exclude_area"],
            serde_json::json!(["0x0", "18.25x0", "18.25x28.25", "0x28.25"])
        );
        assert!(
            machine(bed, &[cutter, rear], &plates)
                .get("bed_exclude_area")
                .is_none()
        );
    }
}
