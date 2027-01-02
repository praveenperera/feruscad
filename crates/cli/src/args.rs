//! What a caller writes

use std::path::PathBuf;

use clap::error::ErrorKind;
use clap::{Args as ClapArgs, CommandFactory, Parser, Subcommand, ValueEnum, value_parser};
use feruscad::slicer::{FilamentPick, SettingOverride};
use feruscad::{BedMargin, LayoutPolicy, Length, StepSchema};
use feruscad_lang::Limits;

use crate::cad_export::{CadFormat, CadOutput};
use crate::fit::args::FitCommand;
use crate::model::StepWanted;

/// Checked models for a 3D printer, from text files that end in .fcad
#[derive(Parser)]
#[command(name = "feruscad", version = env!("FERUSCAD_VERSION"))]
pub struct Args {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// List the supported file conversions
    Formats {
        #[arg(long)]
        json: bool,
    },
    /// List available and missing parts or layers
    Inspect(SourceArgs),
    /// Convert a CAD solid or assembly, mesh or flat drawing
    Convert(ConvertArgs),
    /// Check a model, build it, and look at everything that it has to hold
    #[command(group(clap::ArgGroup::new("range_mode").args(["ends", "all_sizes"])))]
    Check(CheckArgs),
    /// Certify a JSON clearance path or stationary contact and print its proof as JSON
    CertifyMotion {
        file: PathBuf,
        /// Print JSON (already the default for this command)
        #[arg(long)]
        json: bool,
    },
    /// Run the tests declared beside a model
    Test(TestArgs),
    /// The same, and write files for a slicer if all of it holds
    #[command(group(clap::ArgGroup::new("flat").args(["dxf", "svg"]).multiple(true)))]
    #[command(group(clap::ArgGroup::new("cad_files").args(["fcstd", "ipt", "sldprt", "f3d"]).multiple(true)))]
    Export(Box<ExportArgs>),
    /// Combine parts from several .3mf or verified .fcad designs onto one print plate
    Plate(PlateArgs),
    /// Run all checks, declared model tests, range ends and offline OrcaSlicer before writing files
    Ready(ReadyArgs),
    /// Estimate one verified build with local OrcaSlicer profiles or a 3MF project
    Slice(SliceArgs),
    /// Check bores, walls, gaps or support access in sliced G-code
    CheckToolpath(ToolpathArgs),
    /// Draw a picture of a model, from any side, cut open or with its parts apart. It looks at nothing that `check` does
    Look(LookArgs),
    /// Search declared input ranges for the best design found that passes verification
    Optimize(OptimizeArgs),
    /// Say what a model takes: each size with its default, its range and what it is for
    List(ListArgs),
    /// Format models in place
    Fmt {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Only tell which ones would change
        #[arg(long)]
        check: bool,
        #[arg(long)]
        json: bool,
    },
    /// Say what a code in an error means, with an example. Without a code, list all of them
    Explain {
        code: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Say what is in a STEP file, such as one of a motor: bodies with their sizes, holes and shafts
    Listing {
        file: PathBuf,
        /// More about the body with this name
        body: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Measure the parts of an STL, 3MF, OBJ, GLB or STEP file: size, volume, thinnest wall and narrowest gap, and between two parts how far
    /// apart they are
    Measure(MeasureArgs),
    /// Look something up: a task in a few words, a call, an error, or a section of the guide. Without a topic, say what there is
    Guide(GuideArgs),
    /// Set a folder up for a printer: its profile, and a first model if there is none yet
    Init(InitArgs),
    /// Write a clamp for a tube, check it, export it and open its viewer, to see what comes out
    Demo(DemoArgs),
    /// Start a model from a box with a lid
    New(NewArgs),
    /// Write the files of a plate that measures a printer. What it shows goes into printer.json
    Calibrate(CalibrateArgs),
    /// Find the gap for a fit by trying it: print a coupon, record how each mate went in, and ask for the size that you need
    #[command(subcommand)]
    Fit(FitCommand),
    /// Print the notices of others whose work is in this program, as their licences want
    Notices {
        #[arg(long)]
        json: bool,
    },
    /// List what a model can call: all of it, what works on a type such as Solid, or what has a word in it
    Calls {
        word: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

impl Command {
    /// The files that it works on, by the names of the caller
    pub fn files(&self) -> Vec<PathBuf> {
        match self {
            Self::Formats { .. } => Vec::new(),
            Self::Inspect(source) | Self::Convert(ConvertArgs { source, .. }) => {
                vec![source.file.clone()]
            }
            Self::Check(own) => vec![own.model.file.clone()],
            Self::CheckToolpath(own) => std::iter::once(&own.gcode)
                .chain(&own.expect)
                .cloned()
                .collect(),
            Self::Test(own) => vec![own.file.clone()],
            Self::Export(own) => vec![own.model.file.clone()],
            Self::Plate(own) => own.inputs.iter().map(|i| i.path.clone()).collect(),
            Self::Ready(ReadyArgs { model: own, .. })
            | Self::Slice(SliceArgs { model: own, .. }) => vec![own.file.clone()],
            Self::Look(own) => vec![own.file.clone()],
            Self::Optimize(own) => vec![own.file.clone()],
            Self::List(own) => vec![own.file.clone()],
            Self::Fmt { files, .. } => files.clone(),
            Self::CertifyMotion { file, .. } | Self::Listing { file, .. } => vec![file.clone()],
            Self::Measure(own) => own.files.clone(),
            Self::New(_)
            | Self::Init(_)
            | Self::Demo(_)
            | Self::Calibrate(_)
            | Self::Fit(_)
            | Self::Guide(_)
            | Self::Notices { .. }
            | Self::Explain { .. }
            | Self::Calls { .. } => Vec::new(),
        }
    }

    pub fn is_json(&self) -> bool {
        match self {
            Self::Formats { json } => *json,
            Self::Inspect(source) | Self::Convert(ConvertArgs { source, .. }) => source.json,
            Self::CertifyMotion { .. } => true,
            Self::Check(own) => own.model.json,
            Self::CheckToolpath(own) => own.json,
            Self::Test(own) => own.json,
            Self::Export(own) => own.model.json,
            Self::Plate(own) => own.json,
            Self::Ready(ReadyArgs { model: own, .. })
            | Self::Slice(SliceArgs { model: own, .. }) => own.json,
            Self::Look(own) => own.json,
            Self::Optimize(own) => own.json,
            Self::List(own) => own.json,
            Self::Measure(own) => own.json,
            Self::Guide(own) => own.json,
            Self::New(own) => own.json,
            Self::Init(own) => own.json,
            Self::Demo(own) => own.json,
            Self::Calibrate(own) => own.json,
            Self::Fit(own) => own.is_json(),
            Self::Fmt { json, .. }
            | Self::Explain { json, .. }
            | Self::Notices { json }
            | Self::Listing { json, .. }
            | Self::Calls { json, .. } => *json,
        }
    }
}

#[derive(ClapArgs)]
pub struct SourceArgs {
    pub file: PathBuf,
    /// Required for STL and OBJ. Overrides the scale in a drawing
    #[arg(long)]
    pub unit: Option<SourceUnit>,
    /// Print one JSON object
    #[arg(long)]
    pub json: bool,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum SourceUnit {
    Um,
    Mm,
    Cm,
    M,
    In,
    Ft,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum OutputFormat {
    #[value(alias = "stp")]
    Step,
    /// Parasolid text
    #[value(alias = "x_t")]
    Xt,
    /// Parasolid neutral binary
    #[value(alias = "x_b")]
    Xb,
    #[value(alias = "igs")]
    Iges,
    /// FreeCAD document with fixed solids
    Fcstd,
    Ipt,
    #[value(name = "3mf")]
    Threemf,
    Obj,
    Glb,
    Stl,
    Dxf,
    Svg,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum SvgStyle {
    Cut,
    Picture,
}

#[derive(ClapArgs)]
pub struct ConvertArgs {
    #[command(flatten)]
    pub source: SourceArgs,
    /// Output format, by default from the extension of --out
    #[arg(long, required_unless_present = "out")]
    pub to: Option<OutputFormat>,
    /// Output path, by default beside the source
    #[arg(short, long)]
    pub out: Option<PathBuf>,
    /// IDs from inspect, for example body-1 or body-1.2
    #[arg(long, value_name="ID", num_args=1..)]
    pub select: Vec<String>,
    /// SVG only, defaults to cut
    #[arg(long)]
    pub svg_look: Option<SvgStyle>,
    /// Accept STEP, Parasolid and SOLIDWORKS boundary repairs
    #[arg(long)]
    pub allow_repairs: bool,
    /// Save the JSON report
    #[arg(long, value_name = "FILE")]
    pub report: Option<PathBuf>,
    /// Check the plan without producing geometry
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(ClapArgs)]
pub struct TestArgs {
    /// The model, a file that ends in .fcad
    pub file: PathBuf,
    /// Only test names containing this text
    #[arg(long, value_name = "TEXT")]
    pub filter: Option<String>,
    /// The profile to use in place of the printer.json that is found: beside the model, or else in the nearest parent folder up to the root of the repository
    #[arg(long, value_name = "FILE")]
    pub printer: Option<PathBuf>,
    /// The time allowed per test, from 1 to 3600 seconds
    #[arg(long, value_name = "N", default_value_t = usual_seconds(), value_parser = value_parser!(u64).range(1..=MOST_SECONDS))]
    pub seconds: u64,
    /// Print one JSON object
    #[arg(long)]
    pub json: bool,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Goal {
    Volume,
    Mass,
    Cost,
    Height,
    PrintTime,
}

#[derive(ClapArgs)]
pub struct ToolpathArgs {
    /// Sliced G-code with the slicer's comments
    pub gcode: PathBuf,
    /// JSON checks in printer coordinates. Required unless you use --support
    #[arg(long, value_name = "FILE")]
    pub expect: Option<PathBuf>,
    /// Check for trapped support, also when the JSON omits this check
    #[arg(long)]
    pub support: bool,
    /// Width when the slicer gives none. Overrides the JSON value (default 0.42 mm)
    #[arg(long, value_name = "MM", allow_negative_numbers = true)]
    pub fallback_width: Option<f64>,
    /// Print one JSON object
    #[arg(long)]
    pub json: bool,
}

/// One build to estimate with OrcaSlicer
#[derive(ClapArgs)]
#[command(mut_arg("out", |own| own
    .help("Keep the sliced .gcode.3mf at this path")
    .value_name("FILE")
    .value_parser(threemf_file)))]
pub struct SliceArgs {
    /// Model and verification settings. Here `out` is a file
    #[command(flatten)]
    pub model: ModelArgs,
    /// Executable and profiles to use for each verified design
    #[command(flatten)]
    pub slicer: SlicerArgs,
}

/// Local slicer flags shared with optimization
#[derive(ClapArgs)]
#[command(group(
    clap::ArgGroup::new("slicer_profiles")
        .args(["printer_profile", "settings_from"])
))]
pub struct SlicerArgs {
    /// Local OrcaSlicer executable, default orca-slicer
    #[arg(long, value_name = "PATH", requires = "slicer_profiles")]
    pub slicer: Option<PathBuf>,
    /// OrcaSlicer machine JSON, separate from the measured --printer
    #[arg(long, value_name = "FILE", requires_all = ["filament_profile", "process_profile"])]
    pub printer_profile: Option<PathBuf>,
    /// OrcaSlicer filament JSON for all slots
    #[arg(long, value_name = "FILE", requires = "printer_profile")]
    pub filament_profile: Option<PathBuf>,
    /// OrcaSlicer print process JSON
    #[arg(long, value_name = "FILE", requires = "printer_profile")]
    pub process_profile: Option<PathBuf>,
    /// Read machine, filament and process presets from a sliced .gcode.3mf or saved OrcaSlicer .3mf project
    #[arg(
        long,
        value_name = "FILE",
        conflicts_with_all = ["printer_profile", "filament_profile", "process_profile"]
    )]
    pub settings_from: Option<PathBuf>,
    /// The filament of the 3MF file to use, by its number there, such as 2. A design with several slots takes one for each, such as 1,3
    #[arg(
        long,
        value_name = "N[,N]",
        value_parser = FilamentPick::parse,
        requires = "settings_from",
        conflicts_with_all = ["printer_profile", "filament_profile", "process_profile"]
    )]
    pub filament: Option<FilamentPick>,
    /// Change a slicer setting for this run, such as brim_type=outer_only. KEY= clears a text. Repeat it for more settings
    #[arg(
        long,
        value_name = "KEY=VALUE",
        value_parser = SettingOverride::parse,
        requires = "slicer_profiles"
    )]
    pub set: Vec<SettingOverride>,
    /// Let OrcaSlicer start the scripts that the 3MF file names, such as in post_process
    #[arg(
        long,
        requires = "settings_from",
        conflicts_with_all = ["printer_profile", "filament_profile", "process_profile"]
    )]
    pub allow_scripts: bool,
}

impl SlicerArgs {
    /// Whether the caller requested local OrcaSlicer slicing
    pub fn is_configured(&self) -> bool {
        self.printer_profile.is_some() || self.settings_from.is_some()
    }
}

#[derive(ClapArgs)]
pub struct OptimizeArgs {
    /// Executable and profiles to use for each verified design
    #[command(flatten)]
    pub slicer: SlicerArgs,
    /// The model, a file that ends in .fcad
    pub file: PathBuf,
    /// Fix an input during the search, such as width=80mm
    #[arg(value_name = "NAME=VALUE", value_parser = size)]
    pub sizes: Vec<(String, String)>,
    /// Metric to minimize
    #[arg(long, value_enum)]
    pub goal: Goal,
    /// Try six cardinal print orientations as well as the modeled one
    #[arg(long, conflicts_with = "orientation")]
    pub orientations: bool,
    /// Use only this print orientation, for example to replay a candidate
    #[arg(long, value_parser = ["modeled", "x-up", "x-down", "y-up", "y-down", "z-up", "z-down"])]
    pub orientation: Option<String>,
    /// Maximum builds including the baseline
    #[arg(long, default_value = "64", value_parser = value_parser!(u32).range(1..))]
    pub evaluations: u32,
    /// Time limit for the whole search
    #[arg(long, default_value = "30", value_parser = value_parser!(u64).range(0..=MOST_SECONDS))]
    pub seconds: u64,
    /// The printer profile. Without it, printer.json beside the model is used, or else the nearest one in a parent folder up to the root of the repository
    #[arg(long, value_name = "FILE")]
    pub printer: Option<PathBuf>,
    /// Uniform filament density for rough mass and cost
    #[arg(long, value_name = "G_PER_CM3", default_value = "1.24")]
    pub density: f64,
    /// Material price per kilogram, overriding the filament profile for scoring
    #[arg(long, value_name = "PRICE")]
    pub price_per_kg: Option<f64>,
    /// Require evidence of strength for a named constraint. Strength verification is unavailable
    #[arg(long, value_name = "NAME")]
    pub strength: Vec<String>,
    /// Print one JSON object with every attempted candidate
    #[arg(long)]
    pub json: bool,
}

#[derive(ClapArgs)]
pub struct ListArgs {
    /// The model, a file that ends in .fcad
    pub file: PathBuf,
    /// Print one JSON object
    #[arg(long)]
    pub json: bool,
}

#[derive(ClapArgs)]
pub struct MeasureArgs {
    /// One file, or two. Of two parts take the ones that lie where they go, from the folder `assembled`
    #[arg(required = true, num_args = 1..=2, value_name = "FILE")]
    pub files: Vec<PathBuf>,
    /// Also list holes, slots, pockets, bosses, rounds and chamfers
    #[arg(long)]
    pub features: bool,
    /// Also list each face with its place, direction, radius or angle
    #[arg(long)]
    pub faces: bool,
    /// Print one JSON object
    #[arg(long)]
    pub json: bool,
}

#[derive(ClapArgs)]
pub struct GuideArgs {
    /// Such as: round edges, extrude, too_thin or faces.md#names. Loose words are one topic, and each name or quoted text is one of its own
    #[arg(value_name = "WORDS")]
    pub words: Vec<String>,
    /// Print one JSON object
    #[arg(long)]
    pub json: bool,
}

#[derive(ClapArgs)]
pub struct NewArgs {
    /// The name of the part, such as cable-clip. It makes cable-clip.fcad
    pub name: PathBuf,
    /// Print one JSON object
    #[arg(long)]
    pub json: bool,
}

#[derive(ClapArgs)]
pub struct InitArgs {
    /// The folder of your models. It is made if it is not there
    #[arg(value_name = "FOLDER", default_value = ".")]
    pub folder: PathBuf,
    /// The printer, such as bambu-p1s. Without it, the profile has a name and nothing else, and all values are defaults
    #[arg(long, value_name = "PRESET")]
    pub printer: Option<String>,
    /// Write no model
    #[arg(long)]
    pub printer_only: bool,
    /// List the printers and write nothing
    #[arg(long, conflicts_with_all = ["printer", "printer_only", "folder"])]
    pub list: bool,
    /// Print one JSON object
    #[arg(long)]
    pub json: bool,
}

#[derive(ClapArgs)]
pub struct DemoArgs {
    /// The folder of its files, which is made if it is not there. Without it, a new one for temporary files
    #[arg(long, value_name = "FOLDER")]
    pub to: Option<PathBuf>,
    /// Do not open the viewer in a browser. Without a screen or a terminal nothing opens anyway
    #[arg(long)]
    pub no_open: bool,
    /// Print one JSON object, and open nothing
    #[arg(long)]
    pub json: bool,
}

impl ModelArgs {
    /// A model with its own sizes and nothing else chosen
    pub fn of(file: PathBuf, json: bool) -> Self {
        Self {
            file,
            sizes: Vec::new(),
            values: None,
            variant: None,
            printer: None,
            bed_margin: None,
            except: Vec::new(),
            out: None,
            seconds: usual_seconds(),
            json,
        }
    }
}

#[derive(ClapArgs)]
pub struct CalibrateArgs {
    /// The diameter of a drill bit or a metal rod, as a caliper reads it, such as rod=4.98mm. Without it, 5 mm
    #[arg(value_name = "NAME=VALUE", value_parser = size)]
    pub sizes: Vec<(String, String)>,
    /// A profile with the bed and the first layer of the printer. No other is used, as the plate is there to find one out
    #[arg(long, value_name = "FILE")]
    pub printer: Option<PathBuf>,
    /// The folder of its files. Without it, out/calibration
    #[arg(long, value_name = "FOLDER")]
    pub out: Option<PathBuf>,
    /// Lay the parts out as for the first export
    #[arg(long)]
    pub anew: bool,
    /// The seconds that the build may take, and after it its checks, from 1 to 3600
    #[arg(long, value_name = "N", default_value_t = usual_seconds(), value_parser = value_parser!(u64).range(1..=MOST_SECONDS))]
    pub seconds: u64,
    /// Print one JSON object
    #[arg(long)]
    pub json: bool,
}

/// The most seconds that a caller can give a build. A hint of the SDK names them too
pub const MOST_SECONDS: u64 = 3600;

fn usual_seconds() -> u64 {
    Limits::default().time.as_secs()
}

/// A model with the sizes to build it in
#[derive(ClapArgs, Clone)]
pub struct ModelArgs {
    /// The model, a file that ends in .fcad
    pub file: PathBuf,
    /// Sizes that differ from the model, such as width=80mm
    #[arg(value_name = "NAME=VALUE", value_parser = size)]
    pub sizes: Vec<(String, String)>,
    /// A JSON file with sizes, as in {"sizes": {"width": "80mm"}}. Those on the command line win
    #[arg(long = "file", value_name = "VALUES.json")]
    pub values: Option<PathBuf>,
    /// Only this one of the variants in VALUES.json. Without it, each of them, in a folder of its own
    #[arg(long, value_name = "NAME", requires = "values")]
    pub variant: Option<String>,
    /// The printer profile. Without it, printer.json beside the model is used, or else the nearest one in a parent folder up to the root of the repository
    #[arg(long, value_name = "FILE")]
    pub printer: Option<PathBuf>,
    /// Keep this many millimeters free along each edge of the bed, such as 15. It takes the place of the margin in the profile
    #[arg(long, value_name = "MM", value_parser = bed_margin)]
    pub bed_margin: Option<BedMargin>,
    /// Go on without the answer of this name, such as printing:lid. The report shows it
    #[arg(long, value_name = "ID")]
    pub except: Vec<String>,
    /// The folder of its files. Without it, out/ and the name of the model. `export` writes there, and `check` says when files there
    /// are older than the model
    #[arg(long, value_name = "FOLDER")]
    pub out: Option<PathBuf>,
    /// The seconds that one build may take, and after it its checks, from 1 to 3600
    #[arg(long, value_name = "N", default_value_t = usual_seconds(), value_parser = value_parser!(u64).range(1..=MOST_SECONDS))]
    pub seconds: u64,
    /// Print one JSON object
    #[arg(long)]
    pub json: bool,
}

#[derive(ClapArgs)]
pub struct CheckArgs {
    #[command(flatten)]
    pub model: ModelArgs,
    /// Require independently verified motion clearance certificates. With --json, include the proofs
    #[arg(long)]
    pub certify_motion: bool,
    /// Also build it with each size at both ends of its range, and then with pairs of them. A size that the model itself refuses there is
    /// no failure
    #[arg(long)]
    pub ends: bool,
    /// Also list the holes, slots, pockets and bosses of each part with their sizes, and its thinnest wall
    #[arg(long)]
    pub features: bool,
    /// Check all declared ranges. The time limit then applies to the whole search
    #[arg(long, visible_alias = "ranges", conflicts_with_all = ["ends", "sizes", "values", "except", "out", "certificate", "certify_motion", "features"])]
    pub all_sizes: bool,
    /// Most builds at the ends (default 40) or across all sizes (default 256)
    #[arg(long, value_name = "N", requires = "range_mode")]
    pub builds: Option<usize>,
    /// Also write a certificate into this JSON file: proofs for the gaps, the contacts and that no parts overlap, which
    /// `feruscad-check certificate` proves again from the files of an export. It replaces a file that is there
    #[arg(long, value_name = "FILE", value_parser = json_file)]
    pub certificate: Option<PathBuf>,
}

#[derive(ClapArgs)]
pub struct ExportArgs {
    /// Override a model input, such as --set width=80mm. Repeat for more inputs
    #[arg(long, value_name = "NAME=VALUE", value_parser = size)]
    pub set: Vec<(String, String)>,
    #[command(flatten)]
    pub model: ModelArgs,
    #[command(flatten)]
    pub layout: LayoutArgs,
    #[command(flatten)]
    pub step: StepArgs,
    /// Write a FreeCAD document with editable parameters and features where possible.
    /// Includes the whole design unless you select one part with --cad-part
    #[arg(long, value_name = "FILE", value_parser = fcstd_file)]
    pub fcstd: Option<PathBuf>,
    #[command(flatten)]
    pub cad: CadArgs,
    /// Also write the steps that made each part into this JSON file, for a program or an agent that goes on working with them: their
    /// sizes, sketches and rules, which step made each face, and what nobody knows, such as the steps of an imported solid. It replaces
    /// a file that is there
    #[arg(long, value_name = "FILE", value_parser = json_file)]
    pub history: Option<PathBuf>,
    /// Also write the finished object into this GLB file, for a web page, a phone or a renderer: every part where it goes, with its
    /// name and color. It replaces a file that is there
    #[arg(long, value_name = "FILE", value_parser = glb_file)]
    pub glb: Option<PathBuf>,
    /// Also write a flat drawing into this DXF file, for a laser cutter or a router: the outline of each printed part as seen from
    /// above, where it goes in the finished object, on a layer with its name. Circles and arcs stay exact. It replaces a file that is
    /// there
    #[arg(long, value_name = "FILE", value_parser = dxf_file)]
    pub dxf: Option<PathBuf>,
    /// The same drawing as an SVG file in its real size
    #[arg(long, value_name = "FILE", value_parser = svg_file)]
    pub svg: Option<PathBuf>,
    /// For --dxf and --svg: draw what a plane cuts instead of the outline, such as z=2 or y=0mm. An x or y cut has z going up
    #[arg(long, value_name = "AXIS=MM", value_parser = cut, requires = "flat", conflicts_with = "view")]
    pub section: Option<CutAt>,
    /// For --dxf and --svg: the side to look from. Without it, `top`
    #[arg(long, value_enum, value_name = "SIDE", requires = "flat")]
    pub view: Option<Side>,
    /// Export only the printed part of this name for the slicer. With --dxf or --svg, it picks the part to draw instead, and the
    /// slicer files have all parts. Repeat for each part
    #[arg(long, value_name = "PART")]
    only: Vec<String>,
    /// What the SVG file is for. Without it, `cut`
    #[arg(long, value_enum, value_name = "LOOK", requires = "svg")]
    pub svg_look: Option<FlatLook>,
    /// Also write a certificate into this JSON file: proofs for the gaps, the contacts and that no parts overlap, which
    /// `feruscad-check certificate` proves again from the files of an export. It replaces a file that is there
    #[arg(long, value_name = "FILE", value_parser = json_file)]
    pub certificate: Option<PathBuf>,
    /// Write only `viewer.html` and `report.json`, for a quick look while a design still changes. There are no files for a slicer and
    /// no pictures, and places in the files of an earlier export do not count
    #[arg(long, conflicts_with_all = ["anew", "layout", "only", "step", "fcstd", "ipt", "sldprt", "f3d", "cad_part", "cad_history", "history", "glb", "dxf", "svg", "certificate"])]
    pub viewer_only: bool,
}

/// What the parts that a caller names with `--only` are for
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickedParts<'a> {
    /// Nobody named any, so everything has all parts
    All,
    /// A drawing shows only these, and the files for a slicer have all parts
    Drawing(Vec<&'a str>),
    /// The files for a slicer have only these
    Slicer(Vec<&'a str>),
}

impl ExportArgs {
    /// An export of a model with no more files than those for a slicer
    pub fn plain(model: ModelArgs, layout: LayoutArgs) -> Self {
        Self {
            set: Vec::new(),
            model,
            layout,
            step: StepArgs::default(),
            fcstd: None,
            cad: CadArgs::default(),
            history: None,
            glb: None,
            dxf: None,
            svg: None,
            section: None,
            view: None,
            only: Vec::new(),
            svg_look: None,
            certificate: None,
            viewer_only: false,
        }
    }

    pub fn picked(&self) -> PickedParts<'_> {
        let names = || self.only.iter().map(String::as_str).collect();
        if self.only.is_empty() {
            PickedParts::All
        } else if self.dxf.is_some() || self.svg.is_some() {
            PickedParts::Drawing(names())
        } else {
            PickedParts::Slicer(names())
        }
    }

    /// The layout policy. Fails with a message when options say different things
    pub fn policy(&self, json: bool) -> Result<LayoutPolicy, crate::Answer> {
        let policy = self.layout.policy("export", json)?;
        if !matches!(self.picked(), PickedParts::Slicer(_)) {
            return Ok(policy);
        }
        let whole = [
            ("--step", self.step.step.is_some()),
            ("--fcstd", self.fcstd.is_some()),
            ("--ipt", self.cad.ipt.is_some()),
            ("--sldprt", self.cad.sldprt.is_some()),
            ("--f3d", self.cad.f3d.is_some()),
            ("--history", self.history.is_some()),
            ("--glb", self.glb.is_some()),
            ("--certificate", self.certificate.is_some()),
        ];
        let message = if let Some((name, _)) = whole.iter().find(|(_, is_there)| *is_there) {
            format!(
                "'--only <PART>' cannot be used with '{name} <FILE>', which is about the whole design, unless '--dxf' or '--svg' draws the part"
            )
        } else if matches!(self.layout.layout, Some(Layout::Preserve | Layout::Repack)) {
            format!(
                "'--only <PART>' cannot be used with '--layout {policy}', as a partial export lays out only the chosen parts"
            )
        } else {
            return Ok(policy);
        };
        Err(conflict("export", message, json))
    }
}

#[derive(ClapArgs, Default)]
pub struct CadArgs {
    /// Write an Autodesk Inventor part (editable where possible)
    #[arg(long, value_name = "FILE", value_parser = |s: &str| CadFormat::Ipt.output(s))]
    pub ipt: Option<CadOutput>,
    /// Write a SOLIDWORKS part (editable where possible)
    #[arg(long, value_name = "FILE", value_parser = |s: &str| CadFormat::Sldprt.output(s))]
    pub sldprt: Option<CadOutput>,
    /// Write an Autodesk Fusion archive (editable where possible).
    /// Includes the whole design, with joints for its mates, unless you select one part with --cad-part
    #[arg(long, value_name = "FILE", value_parser = |s: &str| CadFormat::F3d.output(s))]
    pub f3d: Option<CadOutput>,
    /// Select one part for all CAD files. Required for --ipt and --sldprt with several parts
    #[arg(long, value_name = "PART", requires = "cad_files")]
    pub cad_part: Option<String>,
    /// Allow numeric features and fixed solids or require editable construction in all CAD files
    #[arg(
        long,
        value_enum,
        default_value = "allow-fixed",
        requires = "cad_files"
    )]
    pub cad_history: CadHistoryMode,
}

#[derive(Clone, Copy, Default, ValueEnum)]
pub enum CadHistoryMode {
    #[default]
    AllowFixed,
    Strict,
}

/// The STEP file beside an export
#[derive(ClapArgs, Clone, Default)]
pub struct StepArgs {
    /// Also write the finished object into this STEP file, for a CAD program: every part where it goes, with its name and color. It
    /// replaces a file that is there
    #[arg(long, value_name = "FILE", value_parser = step_file)]
    step: Option<PathBuf>,
    /// The schema of the STEP file. Without it, `ap214`, which old programs read too
    #[arg(long, value_enum, value_name = "SCHEMA", requires = "step")]
    step_schema: Option<Schema>,
}

impl StepArgs {
    /// The file that the caller wants, if any
    pub fn wanted(&self) -> Option<StepWanted<'_>> {
        self.step.as_deref().map(|path| StepWanted {
            path,
            schema: self
                .step_schema
                .map_or_else(StepSchema::default, StepSchema::from),
        })
    }
}

/// The words of a caller for a [`StepSchema`]
#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Schema {
    /// ISO 10303-214, `AUTOMOTIVE_DESIGN`
    Ap214,
    /// ISO 10303-242, `AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF`, for a program that asks for it
    Ap242,
}

impl From<Schema> for StepSchema {
    fn from(own: Schema) -> Self {
        match own {
            Schema::Ap214 => Self::Ap214,
            Schema::Ap242 => Self::Ap242,
        }
    }
}

/// How the files go on from those of an export before
#[derive(ClapArgs, Clone, Copy, Default)]
pub struct LayoutArgs {
    /// What happens to the places that the parts have in the files before, by which projects of OrcaSlicer know them. Without it, `preserve`
    #[arg(long, value_enum, value_name = "POLICY")]
    layout: Option<Layout>,
    /// The same as `--layout regenerate`: lay the parts out as for the first export, and remove the files of parts that are gone
    #[arg(long)]
    anew: bool,
}

/// The words of a caller for a [`LayoutPolicy`]
#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Layout {
    /// Every part stays where it is, or at least on its plate
    Preserve,
    /// All parts are laid out again. Each keeps its place in the list and its settings of the slicer
    Repack,
    /// As for the first export, for files that no project of OrcaSlicer uses
    Regenerate,
}

impl LayoutArgs {
    /// The layout of a first export
    pub fn anew(anew: bool) -> Self {
        Self { layout: None, anew }
    }

    /// Fails with a message when the two options say different things
    pub fn policy(self, command: &str, json: bool) -> Result<LayoutPolicy, crate::Answer> {
        let policy = match self.layout {
            None if self.anew => LayoutPolicy::Regenerate,
            None | Some(Layout::Preserve) => LayoutPolicy::Preserve,
            Some(Layout::Repack) => LayoutPolicy::RepackKeepingIdentity,
            Some(Layout::Regenerate) => LayoutPolicy::Regenerate,
        };
        if self.anew && policy != LayoutPolicy::Regenerate {
            let message = format!(
                "'--anew' cannot be used with '--layout {policy}', as it stands for '--layout regenerate'"
            );
            return Err(conflict(command, message, json));
        }
        Ok(policy)
    }
}

/// Tells that options of a command say different things, as the parser does for all others. It ends the
/// program for a caller who reads text
fn conflict(command: &str, message: String, json: bool) -> crate::Answer {
    let mut whole = Args::command();
    whole.build();
    let command = whole
        .find_subcommand_mut(command)
        .expect("a layout command");
    let error = command.error(ErrorKind::ArgumentConflict, message);
    if json {
        return crate::misused(&error);
    }
    error.exit()
}

/// What kind of design source feeds `feruscad plate`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlateSourceKind {
    ThreeMf,
    Fcad,
}

/// One parsed `FILE` or `FILE:PART` input specification for `feruscad plate`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlateInputSpec {
    pub path: PathBuf,
    pub kind: PlateSourceKind,
    pub part: Option<String>,
}

#[derive(ClapArgs)]
pub struct PlateArgs {
    /// Input .3mf or .fcad files, optionally with :PART to pick one part (such as a.3mf:clip)
    #[arg(required = true, value_name = "FILE[:PART]", value_parser = plate_input)]
    pub inputs: Vec<PlateInputSpec>,
    /// Output 3MF file for the combined plate. Without it, out/plate.3mf
    #[arg(short, long, value_name = "FILE.3mf", value_parser = threemf_file)]
    pub out: Option<PathBuf>,
    /// Also write an interactive offline 3D HTML viewer of the combined plate
    #[arg(long, value_name = "FILE.html", value_parser = html_file)]
    pub viewer: Option<PathBuf>,
    /// Also render a PNG picture of the combined plate on the printer bed
    #[arg(long, value_name = "FILE.png", value_parser = png_file)]
    pub picture: Option<PathBuf>,
    /// The printer profile. Without it, printer.json beside the first input is used, or else the nearest one in a parent folder up to the root of the repository
    #[arg(long, value_name = "FILE")]
    pub printer: Option<PathBuf>,
    /// Keep this many millimeters free along each edge of the bed, such as 15. It takes the place of the margin in the profile
    #[arg(long, value_name = "MM", value_parser = bed_margin)]
    pub bed_margin: Option<BedMargin>,
    /// The seconds that loading, verification, and layout may take, from 1 to 3600
    #[arg(long, value_name = "N", default_value_t = usual_seconds(), value_parser = value_parser!(u64).range(1..=MOST_SECONDS))]
    pub seconds: u64,
    /// Print one JSON object
    #[arg(long)]
    pub json: bool,
}

#[derive(ClapArgs)]
pub struct ReadyArgs {
    #[command(flatten)]
    pub model: ModelArgs,
    #[command(flatten)]
    pub layout: LayoutArgs,
    /// The walls that OrcaSlicer prints for the grams and the time, from 1 to 50
    #[arg(long, value_name = "N", default_value_t = 2, value_parser = value_parser!(u8).range(1..=50), conflicts_with = "no_slicer")]
    pub walls: u8,
    /// Do without OrcaSlicer, which runs in Docker. The answer is then never that the part is ready
    #[arg(long)]
    pub no_slicer: bool,
    /// Do not try the sizes at the ends of their ranges
    #[arg(long)]
    pub no_ends: bool,
    /// The most builds of sizes that stand at an end together. Without it, 40
    #[arg(long, value_name = "N", conflicts_with = "no_ends")]
    pub builds: Option<usize>,
}

#[derive(ClapArgs)]
pub struct LookArgs {
    /// The model, a file that ends in .fcad
    pub file: PathBuf,
    /// Sizes that differ from the model, such as width=80mm
    #[arg(value_name = "NAME=VALUE", value_parser = size)]
    pub sizes: Vec<(String, String)>,
    /// Where to look from. A sheet has six views
    #[arg(long, value_enum, default_value_t = Seen::Sheet)]
    pub view: Seen,
    /// Cut all parts open at a place on an axis, such as z=12 or z=12mm. The half before the viewer goes away
    #[arg(long, value_name = "AXIS=MM", value_parser = cut)]
    pub cut: Option<CutAt>,
    /// Move the parts away from each other: 0 leaves them in place, and 1 is as far as they go
    #[arg(long, value_name = "RATIO", default_value_t = 0.0, value_parser = ratio)]
    pub explode: f64,
    /// Leave out the part of this name. Write it again for each part
    #[arg(long, value_name = "PART")]
    pub hide: Vec<String>,
    /// The picture, a file that ends in .png. Without it, out/ and the name of the model with -look.png. It replaces a file that is
    /// there
    #[arg(long, value_name = "FILE", value_parser = png_file)]
    pub out: Option<PathBuf>,
    /// A JSON file with sizes, as in {"sizes": {"width": "80mm"}}. Those on the command line win
    #[arg(long = "file", value_name = "VALUES.json")]
    pub values: Option<PathBuf>,
    /// The one of the variants in VALUES.json to draw
    #[arg(long, value_name = "NAME", requires = "values")]
    pub variant: Option<String>,
    /// The printer profile. Without it, printer.json beside the model is used, or else the nearest one in a parent folder up to the root of the repository
    #[arg(long, value_name = "FILE")]
    pub printer: Option<PathBuf>,
    /// The seconds that the build may take, and after it the picture, from 1 to 3600
    #[arg(long, value_name = "N", default_value_t = usual_seconds(), value_parser = value_parser!(u64).range(1..=MOST_SECONDS))]
    pub seconds: u64,
    /// Print one JSON object
    #[arg(long)]
    pub json: bool,
}

/// Where a picture looks from
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Seen {
    /// From -y
    Front,
    /// From +y
    Back,
    /// From -x
    Left,
    /// From +x
    Right,
    /// From +z
    Top,
    /// From -z
    Bottom,
    /// From above, over the corner between the front and the right side
    Iso,
    /// Six views on one picture
    Sheet,
}

/// A side of the finished object
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum Side {
    /// From +z, with x to the right and y up
    #[default]
    Top,
    /// From -z, with x to the right and y down
    Bottom,
    /// From -y, with x to the right and z up
    Front,
    /// From +y, with x to the left and z up
    Back,
    /// From -x, with y to the left and z up
    Left,
    /// From +x, with y to the right and z up
    Right,
}

/// What an SVG file of a flat drawing is for
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum FlatLook {
    /// Hairlines without a fill, with the outlines in red and the holes in blue
    #[default]
    Cut,
    /// Filled areas with black edges, to look at
    Picture,
}

/// Where a picture or a flat drawing cuts the parts open
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CutAt {
    pub axis: Axis,
    pub mm: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}

fn cut(text: &str) -> Result<CutAt, String> {
    let wrong = || "a cut is written AXIS=MM, such as x=0, y=-3.5 or z=12mm".to_string();
    let text = text.to_ascii_lowercase();
    let (axis, place) = text.split_once('=').ok_or_else(wrong)?;
    let axis = match axis {
        "x" => Axis::X,
        "y" => Axis::Y,
        "z" => Axis::Z,
        _ => return Err(wrong()),
    };
    let place = place.strip_suffix("mm").unwrap_or(place);
    // nothing is farther out than a kilometer
    let mm = place.parse().ok().filter(|own: &f64| own.abs() <= 1e6);
    Ok(CutAt {
        axis,
        mm: mm.ok_or_else(wrong)?,
    })
}

fn ratio(text: &str) -> Result<f64, String> {
    let ratio = text.parse().ok();
    let ratio = ratio.filter(|own| (0.0..=1.0).contains(own));
    ratio.ok_or_else(|| "it is a number from 0 to 1, such as 0.5".into())
}

/// A file for a picture. Any other ending may be a slip, and the file of that name would be lost
fn png_file(text: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(text);
    if path
        .extension()
        .is_some_and(|own| own.eq_ignore_ascii_case("png"))
    {
        Ok(path)
    } else {
        Err("a picture ends in .png".into())
    }
}

/// A file for a STEP export. Any other ending may be a slip, and the file of that name would be lost
fn step_file(text: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(text);
    let ending = path.extension().unwrap_or_default().to_ascii_lowercase();
    if ending == "step" || ending == "stp" {
        Ok(path)
    } else {
        Err("a STEP file ends in .step or .stp".into())
    }
}

/// A file for a FreeCAD document, with the same care
fn fcstd_file(text: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(text);
    let ending = path.extension().unwrap_or_default().to_ascii_lowercase();
    if ending == "fcstd" {
        Ok(path)
    } else {
        Err("a FreeCAD document ends in .FCStd".into())
    }
}

/// A file for a GLB export, with the same care
fn glb_file(text: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(text);
    if path
        .extension()
        .is_some_and(|own| own.eq_ignore_ascii_case("glb"))
    {
        Ok(path)
    } else {
        Err("a GLB file ends in .glb".into())
    }
}

/// A file for a flat drawing, with the same care
fn dxf_file(text: &str) -> Result<PathBuf, String> {
    flat_file(text, "dxf")
}

fn svg_file(text: &str) -> Result<PathBuf, String> {
    flat_file(text, "svg")
}

fn flat_file(text: &str, ending: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(text);
    let is_right = path
        .extension()
        .is_some_and(|own| own.eq_ignore_ascii_case(ending));
    is_right
        .then_some(path)
        .ok_or_else(|| format!("a file for this ends in .{ending}"))
}

/// A file for a certificate or for the steps of a design, with the same care
fn json_file(text: &str) -> Result<PathBuf, String> {
    flat_file(text, "json")
}

fn threemf_file(text: &str) -> Result<PathBuf, String> {
    flat_file(text, "3mf")
}

fn html_file(text: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(text);
    let ending = path.extension().unwrap_or_default().to_ascii_lowercase();
    if ending == "html" || ending == "htm" {
        Ok(path)
    } else {
        Err("a viewer file ends in .html or .htm".into())
    }
}

/// Takes the first `.3mf` or `.fcad` with a colon behind it as the end of the path, and all that
/// follows as the name of a part. Without one the whole text is the path
fn plate_input(text: &str) -> Result<PlateInputSpec, String> {
    const KINDS: [(&str, PlateSourceKind); 2] = [
        (".3mf", PlateSourceKind::ThreeMf),
        (".fcad", PlateSourceKind::Fcad),
    ];
    let small = text.to_ascii_lowercase();
    let colon = KINDS.iter().filter_map(|(ending, _)| {
        let start = small.find(&format!("{ending}:"))?;
        Some(start + ending.len())
    });
    let (path, part) = match colon.min() {
        Some(colon) => (&text[..colon], Some(&text[colon + 1..])),
        None => (text, None),
    };
    if part == Some("") {
        return Err(format!("{text:?} has no name of a part behind the colon"));
    }
    let end = &small[..path.len()];
    let kind = KINDS.iter().find(|(ending, _)| end.ends_with(ending));
    let Some(&(_, kind)) = kind else {
        return Err(format!(
            "{text:?} is no .3mf or .fcad file, with or without :PART behind it"
        ));
    };
    Ok(PlateInputSpec {
        path: path.into(),
        kind,
        part: part.map(str::to_owned),
    })
}

/// A margin for all four edges, in millimeters
fn bed_margin(text: &str) -> Result<BedMargin, String> {
    let number = text.strip_suffix("mm").unwrap_or(text).trim_end();
    let by: f64 = number
        .parse()
        .map_err(|_| "a margin is a number of millimeters, such as 15")?;
    BedMargin::uniform(Length::mm(by)).map_err(|fault| fault.reason.clone())
}

fn size(text: &str) -> Result<(String, String), String> {
    match text.split_once('=') {
        Some((name, value)) if !name.is_empty() => Ok((name.into(), value.into())),
        _ => Err("a size is written NAME=VALUE, such as width=80mm".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolpath_inputs_and_output_mode_reach_the_crash_report() {
        let parse = |extra: &[&str]| {
            Args::try_parse_from(
                ["feruscad", "check-toolpath", "plate.gcode"]
                    .into_iter()
                    .chain(extra.iter().copied()),
            )
            .unwrap()
            .command
        };
        let support = parse(&["--support"]);
        assert_eq!(support.files(), [PathBuf::from("plate.gcode")]);
        assert!(!support.is_json());
        let checks = parse(&["--expect", "checks.json", "--json"]);
        assert_eq!(
            checks.files(),
            ["plate.gcode", "checks.json"].map(PathBuf::from)
        );
        assert!(checks.is_json());
    }

    #[test]
    fn slicer_settings_come_in_one_whole_way() {
        let flags = [
            "--printer-profile=m.json",
            "--filament-profile=f.json",
            "--process-profile=p.json",
            "--settings-from=old.3mf",
            "--filament=2",
            "--allow-scripts",
            "--slicer=orca",
            "--set=brim_type=outer_only",
        ];
        let goals = [
            &["feruscad", "slice", "part.fcad"][..],
            &["feruscad", "optimize", "part.fcad", "--goal=mass"],
        ];
        for bits in 0..1_usize << flags.len() {
            let has = |i: usize| bits >> i & 1 == 1;
            let given: Vec<_> = (0..flags.len())
                .filter(|i| has(*i))
                .map(|i| flags[i])
                .collect();
            let profiles = [0, 1, 2].into_iter().filter(|i| has(*i)).count();
            let is_whole = match (profiles, has(3)) {
                (3, false) => !has(4) && !has(5),
                (0, true) => true,
                (0, false) => given.is_empty(),
                _ => false,
            };
            for goal in goals {
                let parsed = Args::try_parse_from(goal.iter().chain(&given));
                assert_eq!(parsed.is_ok(), is_whole, "{goal:?} {given:?}");
            }
        }
    }

    #[test]
    fn command_overview_lists_every_subcommand() {
        let overview = include_str!("../docs/command.md")
            .split("```")
            .nth(1)
            .unwrap();
        let examples: Vec<_> = overview
            .lines()
            .filter_map(|line| line.strip_prefix("feruscad ")?.split_whitespace().next())
            .collect();
        assert!(examples.contains(&"slice"));
        for command in Args::command().get_subcommands() {
            assert!(
                examples.contains(&command.get_name()),
                "missing {}",
                command.get_name()
            );
        }
    }

    #[test]
    fn plate_input_parser_handles_colons_and_selectors() {
        use PlateSourceKind::{Fcad, ThreeMf};
        let cases = [
            ("parts/a.3mf", "parts/a.3mf", ThreeMf, None),
            ("parts/A.3MF:clip", "parts/A.3MF", ThreeMf, Some("clip")),
            (r"C:\designs\box.3mf", r"C:\designs\box.3mf", ThreeMf, None),
            (r"C:\box.3mf:lid", r"C:\box.3mf", ThreeMf, Some("lid")),
            (
                "2026:01/v2:b.fcad:cap",
                "2026:01/v2:b.fcad",
                Fcad,
                Some("cap"),
            ),
            // the name is free text, also when it looks like a path or a file
            ("a.3mf:Clip: big", "a.3mf", ThreeMf, Some("Clip: big")),
            ("a.3mf:clip.3mf", "a.3mf", ThreeMf, Some("clip.3mf")),
            ("a.fcad:b.3mf:c", "a.fcad", Fcad, Some("b.3mf:c")),
            ("a.3mf:M3/M4 clip", "a.3mf", ThreeMf, Some("M3/M4 clip")),
        ];
        for (text, path, kind, part) in cases {
            let wanted = PlateInputSpec {
                path: path.into(),
                kind,
                part: part.map(str::to_owned),
            };
            assert_eq!(plate_input(text), Ok(wanted));
        }
        for text in ["a.3mf:", "a.stl", "a.stl:clip", ":clip"] {
            assert!(plate_input(text).is_err(), "{text}");
        }
    }
}
