//! What a caller of `feruscad fit` writes

use std::num::NonZeroU16;
use std::path::PathBuf;

use clap::{ArgGroup, Args as ClapArgs, Subcommand, ValueEnum};
use feruscad::feedback::{
    DesiredFit, FailureMode, FailureModes, FitGeometry, Label, ObservedFit, Orientation, Outcome,
    PrintDate, Reading, Size,
};
use feruscad::{DesignedGap, GapBasis};

#[derive(Subcommand)]
pub enum FitCommand {
    /// Write a gauge with openings in steps and the mates to try in them, each with its number on it
    Coupon(CouponArgs),
    /// Add a print to the log: how each mate went into its opening, and how it was printed
    Record(Box<RecordArgs>),
    /// Ask the log which gap gave a fit, or which fit a gap gave, for one size and one way to print
    Query(QueryArgs),
}

impl FitCommand {
    pub fn is_json(&self) -> bool {
        match self {
            Self::Coupon(own) => own.json,
            Self::Record(own) => own.json,
            Self::Query(own) => own.json,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Kind {
    /// A printed pin in a round printed hole
    PinInHole,
    /// A printed tab in a printed slot
    TabInSlot,
    /// A bought pin or rod in a round printed hole
    HoleGauge,
}

#[derive(Clone, Copy, Default, ValueEnum)]
pub enum Lying {
    /// The hole goes up from the bed, or the walls of the slot stand on it
    #[default]
    Upright,
    /// The hole goes along the bed, or the walls of the slot lie along it
    Sideways,
}

impl Kind {
    pub fn geometry(self, lying: Lying) -> FitGeometry {
        let own = match lying {
            Lying::Upright => Orientation::Upright,
            Lying::Sideways => Orientation::Sideways,
        };
        match self {
            Self::PinInHole => FitGeometry::PinInHole(own),
            Self::TabInSlot => FitGeometry::TabInSlot(own),
            Self::HoleGauge => FitGeometry::HoleGauge(own),
        }
    }
}

/// What the numbers of gaps count. There is no default, as the two differ by a factor of two
#[derive(Clone, Copy, ClapArgs)]
pub struct BasisArgs {
    /// Gaps are the room at one wall
    #[arg(long)]
    per_side: bool,
    /// Gaps are the room at both walls together, such as the difference of two diameters
    #[arg(long)]
    total: bool,
}

impl BasisArgs {
    pub fn basis(self) -> Option<GapBasis> {
        match (self.per_side, self.total) {
            (true, false) => Some(GapBasis::PerSide),
            (false, true) => Some(GapBasis::Total),
            _ => None,
        }
    }
}

#[derive(ClapArgs)]
#[command(group(ArgGroup::new("basis").args(["per_side", "total"]).required(true)))]
pub struct CouponArgs {
    /// What goes into what
    #[arg(long, value_enum)]
    pub kind: Kind,
    /// The diameter of the pin or the width of the tab in mm. Give it again for more sizes, as fits change with the size
    #[arg(long = "size", value_name = "MM", required = true, value_parser = size)]
    pub sizes: Vec<Size>,
    /// How deep the openings are, in mm
    #[arg(long, value_name = "MM", default_value = "5", value_parser = size)]
    pub depth: Size,
    /// The gaps to try in mm, in whole hundredths, such as -0.03,0,0.03. Below zero the mate is larger than the opening
    #[arg(
        long,
        value_name = "MM,MM",
        required = true,
        value_delimiter = ',',
        allow_hyphen_values = true
    )]
    pub steps: Vec<f64>,
    #[command(flatten)]
    pub basis: BasisArgs,
    /// How the openings lie on the bed. The mates always print upright
    #[arg(long, value_enum, default_value_t)]
    pub orientation: Lying,
    /// The printer profile. Without it, printer.json in this folder, or else the nearest one above it up to the root of the repository
    #[arg(long, value_name = "FILE")]
    pub printer: Option<PathBuf>,
    /// The folder of its files. Without it, out/fit-coupon
    #[arg(long, value_name = "FOLDER")]
    pub out: Option<PathBuf>,
    /// Lay the parts out as for the first export, and remove the files of parts that are gone
    #[arg(long)]
    pub anew: bool,
    /// Print one JSON object
    #[arg(long)]
    pub json: bool,
}

/// How a print was made. Every one of these can change a fit
#[derive(ClapArgs)]
pub struct SetupArgs {
    /// The name of the machine, such as printer-a. Without it, the name in the profile
    #[arg(long, value_name = "NAME", value_parser = label)]
    pub printer: Option<Label>,
    /// The printer profile that the print was made for. Without it, printer.json in this folder, or else the nearest one above it up to the root of the repository
    #[arg(long, value_name = "FILE", conflicts_with = "profile_digest")]
    pub profile: Option<PathBuf>,
    /// The digest of a profile that is gone or that changed since, as the log has it
    #[arg(long, value_name = "DIGEST", value_parser = label)]
    pub profile_digest: Option<Label>,
    /// Material and brand, such as "PLA Pro"
    #[arg(long, value_name = "NAME", value_parser = label)]
    pub filament: Label,
    /// The slicer with its version and print preset
    #[arg(long, value_name = "NAME", value_parser = label)]
    pub slicer: Label,
    /// The diameter of the nozzle in mm
    #[arg(long, value_name = "MM", value_parser = size)]
    pub nozzle: Size,
    /// The height of a layer in mm
    #[arg(long, value_name = "MM", value_parser = size)]
    pub layer: Size,
    /// The number of wall loops
    #[arg(long, value_name = "N")]
    pub walls: NonZeroU16,
    /// The flow in whole percent. A print without it is kept and never used
    #[arg(long, value_name = "PERCENT")]
    pub flow: Option<NonZeroU16>,
    /// The temperature of the nozzle in whole degrees Celsius. A print without it is kept and never used
    #[arg(long, value_name = "CELSIUS")]
    pub temp: Option<NonZeroU16>,
}

/// How one mate went into its opening
#[derive(Clone, Debug)]
pub struct Tried {
    pub feature: Label,
    pub observed: ObservedFit,
    pub actual: Option<Reading>,
}

#[derive(ClapArgs)]
#[command(group(ArgGroup::new("basis").args(["per_side", "total"])))]
#[command(group(ArgGroup::new("source").args(["manifest", "features"]).required(true)))]
pub struct RecordArgs {
    /// The log. Without it, the nearest fit-log.jsonl from this folder up to the root of the repository, or a new one beside printer.json
    #[arg(long, value_name = "FILE")]
    pub log: Option<PathBuf>,
    /// The coupon.json of `feruscad fit coupon`, which has the size and the gap of every opening
    #[arg(long, value_name = "FILE", conflicts_with_all = ["kind", "size", "depth", "basis"])]
    pub manifest: Option<PathBuf>,
    /// An opening of a part that is no coupon, with its gap in mm, such as latch=0.05
    #[arg(long = "feature", value_name = "NAME=GAP", value_parser = feature, requires_all = ["kind", "size", "basis"])]
    pub features: Vec<(Label, f64)>,
    /// What goes into what, for --feature
    #[arg(long, value_enum)]
    pub kind: Option<Kind>,
    /// The drawn size of the mate in mm, for --feature
    #[arg(long, value_name = "MM", value_parser = size)]
    pub size: Option<Size>,
    /// How the opening lay on the bed, for --feature
    #[arg(long, value_enum, default_value_t, conflicts_with = "manifest")]
    pub orientation: Lying,
    /// How deep the mate goes in, in mm, for --feature
    #[arg(long, value_name = "MM", value_parser = size)]
    pub depth: Option<Size>,
    #[command(flatten)]
    pub basis: BasisArgs,
    /// How a mate went in: loose, sliding, snug, press-required or wont-fit, with what a caliper reads for the opening if you took it, such as 4@-03=snug:3.97
    #[arg(long = "trial", value_name = "FEATURE=FIT[:MM]", value_parser = tried)]
    pub trials: Vec<Tried>,
    /// A name for this print that the log does not have yet
    #[arg(long, value_name = "NAME", value_parser = label)]
    pub id: Label,
    /// The day of the print, as YYYY-MM-DD
    #[arg(long, value_name = "DAY", value_parser = date)]
    pub date: PrintDate,
    /// The name of the design. With --manifest it is fit-coupon unless you say otherwise
    #[arg(long, value_name = "NAME", value_parser = label, required_unless_present = "manifest")]
    pub model: Option<Label>,
    /// The commit or digest of the design. With --manifest it is the digest of that file unless you say otherwise
    #[arg(long, value_name = "NAME", value_parser = label, required_unless_present = "manifest")]
    pub revision: Option<Label>,
    #[command(flatten)]
    pub setup: SetupArgs,
    /// worked, partial, or failed with a reason: failed:warped-or-bed-lift. A print whose mates do not fit has worked
    #[arg(long, value_name = "OUTCOME", value_parser = outcome)]
    pub outcome: Outcome,
    /// Print one JSON object
    #[arg(long)]
    pub json: bool,
}

#[derive(ClapArgs)]
#[command(group(ArgGroup::new("basis").args(["per_side", "total"]).requires("at_gap")))]
pub struct QueryArgs {
    /// The log. Without it, the nearest fit-log.jsonl from this folder up to the root of the repository
    #[arg(long, value_name = "FILE")]
    pub log: Option<PathBuf>,
    /// What goes into what
    #[arg(long, value_enum)]
    pub kind: Kind,
    /// The diameter of the pin or the width of the tab in mm
    #[arg(long, value_name = "MM", value_parser = size)]
    pub size: Size,
    /// How the opening lies on the bed
    #[arg(long, value_enum, default_value_t)]
    pub orientation: Lying,
    /// The fit that you want in the hand: loose, sliding, snug or press. Without it, all four
    #[arg(long, value_name = "FIT", value_parser = wanted)]
    pub want: Option<DesiredFit>,
    /// A gap that you chose, in mm with --per-side or --total. The answer says which fit it gave, with --want whether that is the one you want, and keeps the gap
    #[arg(
        long,
        value_name = "MM",
        allow_hyphen_values = true,
        requires = "basis"
    )]
    pub at_gap: Option<f64>,
    #[command(flatten)]
    pub basis: BasisArgs,
    #[command(flatten)]
    pub setup: SetupArgs,
    /// Print one JSON object
    #[arg(long)]
    pub json: bool,
}

impl QueryArgs {
    /// The gap that it asks about, if it is one
    pub fn gap(&self) -> Option<feruscad::Result<DesignedGap>> {
        let (at, basis) = (self.at_gap?, self.basis.basis()?);
        Some(DesignedGap::new(at, basis))
    }
}

fn number(text: &str) -> Result<f64, String> {
    let own = text.strip_suffix("mm").unwrap_or(text).trim();
    own.parse()
        .map_err(|_| format!("{text:?} is no number of millimeters"))
}

fn size(text: &str) -> Result<Size, String> {
    Size::try_from(number(text)?).map_err(|fault| fault.reason.clone())
}

fn label(text: &str) -> Result<Label, String> {
    Label::try_from(text.to_owned()).map_err(|fault| fault.reason.clone())
}

fn date(text: &str) -> Result<PrintDate, String> {
    PrintDate::try_from(text.to_owned()).map_err(|fault| fault.reason.clone())
}

fn observed(text: &str) -> Result<ObservedFit, String> {
    text.parse()
        .map_err(|fault: feruscad::Fault| fault.reason.clone())
}

fn wanted(text: &str) -> Result<DesiredFit, String> {
    text.parse()
        .map_err(|fault: feruscad::Fault| fault.reason.clone())
}

fn feature(text: &str) -> Result<(Label, f64), String> {
    let (name, gap) = text
        .rsplit_once('=')
        .ok_or_else(|| format!("{text:?} has no gap, as in latch=0.05"))?;
    Ok((label(name)?, number(gap)?))
}

fn tried(text: &str) -> Result<Tried, String> {
    let (name, told) = text
        .rsplit_once('=')
        .ok_or_else(|| format!("{text:?} has no fit, as in 4@-03=snug"))?;
    let (fit, actual) = match told.split_once(':') {
        Some((fit, mm)) => {
            let mm = Reading::try_from(number(mm)?).map_err(|fault| fault.reason.clone())?;
            (fit, Some(mm))
        }
        None => (told, None),
    };
    Ok(Tried {
        feature: label(name)?,
        observed: observed(fit)?,
        actual,
    })
}

const MODES: [(&str, FailureMode); 8] = [
    ("hole-too-tight", FailureMode::HoleTooTight),
    ("hole-too-loose", FailureMode::HoleTooLoose),
    ("fused-clearance", FailureMode::FusedClearance),
    ("warped-or-bed-lift", FailureMode::WarpedOrBedLift),
    ("broken-feature", FailureMode::BrokenFeature),
    ("missing-thin-wall", FailureMode::MissingThinWall),
    ("trapped-support", FailureMode::TrappedSupport),
    ("interference", FailureMode::Interference),
];

fn outcome(text: &str) -> Result<Outcome, String> {
    let mode = match text.split_once(':') {
        None if text == "worked" => return Ok(Outcome::Worked),
        None if text == "partial" => return Ok(Outcome::Partial),
        Some(("failed", mode)) => mode,
        _ => return Err("it is worked, partial or failed:REASON".into()),
    };
    let known = MODES.into_iter().find(|(name, _)| *name == mode);
    let own = match (known, mode.strip_prefix("other:")) {
        (Some((_, own)), _) => own,
        (None, Some(other)) => FailureMode::Other(label(other)?),
        (None, None) => {
            let names = MODES.map(|(name, _)| name).join(", ");
            return Err(format!(
                "{mode:?} is no reason. There are {names}, and other:YOUR-WORDS"
            ));
        }
    };
    let modes = FailureModes::try_from(vec![own]).map_err(|fault| fault.reason.clone())?;
    Ok(Outcome::Failed { modes })
}
