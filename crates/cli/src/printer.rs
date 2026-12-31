//! Which printer a model is built for

use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use feruscad::{BedMargin, Printer, PrinterSource, PrinterValue};
use feruscad_lang::diagnostic::Code;
use feruscad_lang::json::Json;

use crate::Answer;
use crate::file::read;
use crate::show::{failure, report_value};

pub fn settings_json(printer: &Printer) -> Json {
    Json::List(
        printer
            .settings()
            .into_iter()
            .map(|own| report_value(own.into()))
            .collect(),
    )
}

/// Group supplied settings by source and identify the fallback for the rest
///
/// A profile may call a number a default that is not the built-in one, so that one shows too
pub fn settings_text(printer: &Printer) -> String {
    let usual = Printer::unmeasured().settings();
    // blocked areas have no built-in setting
    let is_built_in = |own: &PrinterValue| {
        own.source == PrinterSource::Default
            && usual
                .iter()
                .any(|usual| usual.name == own.name && usual.value == own.value)
    };
    let (built_in, supplied): (Vec<_>, Vec<_>) =
        printer.settings().into_iter().partition(is_built_in);
    let mut out = String::new();
    for source in [
        PrinterSource::ManufacturerSpec,
        PrinterSource::Estimate,
        PrinterSource::Measured,
        PrinterSource::MeasuredVariation,
        PrinterSource::Default,
    ] {
        let values: Vec<_> = supplied
            .iter()
            .filter(|own| own.source == source)
            .map(|own| format!("{} {}", own.name, own.value))
            .collect();
        if !values.is_empty() {
            let title = match source {
                PrinterSource::Default => "default in this profile".into(),
                other => other.as_str().replace('_', " "),
            };
            out.push_str(&format!("\n  {title}: {}", values.join(", ")));
        }
    }
    if !out.is_empty() && !built_in.is_empty() {
        out.push_str("\n  all other settings use defaults");
    }
    out
}

/// The profile that is used without a word of the caller, if it lies beside the model or in a folder
/// above it in the same repository
pub const FILE: &str = "printer.json";

/// The printer of a run
pub struct Chosen {
    pub printer: Printer,
    from: Origin,
    /// Whether the margin of the bed is from the command line
    is_margin_given: bool,
}

/// What a printer is wanted for
pub enum For<'a> {
    /// A model in this folder
    Model(&'a Path),
    /// The plate that measures it
    Plate,
}

/// Who chose a printer
enum Origin {
    /// The caller names its profile
    Caller(PathBuf),
    /// Its profile lies beside the model
    Beside(PathBuf),
    /// Its profile lies in a folder above the model, in the same repository
    Above(PathBuf),
    /// There is no profile, so all values are defaults
    Defaults,
    /// The part is there to find a profile out, so nobody looked for one and all values are defaults
    ToMeasure,
}

impl Origin {
    /// The profile beside a model, or else the nearest one above it
    ///
    /// The search ends at the root of the repository, and without one it stays in the folder. So no
    /// profile of an unrelated folder is ever taken
    fn of_model(folder: &Path) -> Self {
        match nearest(folder, FILE) {
            Some(path) if path.parent() == Some(folder) => Self::Beside(path),
            Some(path) => Self::Above(path),
            None => Self::Defaults,
        }
    }
}

/// The file of this name in a folder, or else in the nearest one above it up to the root of its
/// repository
pub fn nearest(folder: &Path, name: &str) -> Option<PathBuf> {
    let beside = folder.join(name);
    if is_there(&beside) {
        return Some(beside);
    }
    let mut above = folder.to_path_buf();
    (0..levels_to_root(folder)).find_map(|_| {
        above = parent_of(&above);
        Some(above.join(name)).filter(|path| is_there(path))
    })
}

/// Whether something has this name. Also a link that leads nowhere is meant to be a profile
fn is_there(path: &Path) -> bool {
    !matches!(path.symlink_metadata(), Err(error) if error.kind() == ErrorKind::NotFound)
}

/// How many folders above this one the root of its repository is. None is above a folder that is
/// the root itself or in no repository
fn levels_to_root(folder: &Path) -> usize {
    let here = if folder.as_os_str().is_empty() {
        Path::new(".")
    } else {
        folder
    };
    // a worktree has a file with this name
    let is_root = |own: &Path| own.join(".git").exists();
    let whole = here.canonicalize().ok();
    whole
        .and_then(|own| own.ancestors().position(is_root))
        .unwrap_or(0)
}

/// The folder above, as short as the caller would write it
fn parent_of(folder: &Path) -> PathBuf {
    let is_link = folder
        .symlink_metadata()
        .is_ok_and(|own| own.file_type().is_symlink());
    match folder.components().next_back() {
        None | Some(Component::CurDir) => PathBuf::from(".."),
        Some(Component::Normal(_)) if !is_link => {
            folder.parent().map_or_else(PathBuf::new, Path::to_path_buf)
        }
        _ => folder.join(".."),
    }
}

impl Chosen {
    /// The printer of [`Self::of`], with the margin of the caller in place of its own
    pub fn new(
        named: Option<&Path>,
        margin: Option<BedMargin>,
        wanted: &For<'_>,
        json: bool,
    ) -> Result<Self, Answer> {
        let found = Self::of(named, wanted, json)?;
        let Some(margin) = margin else {
            return Ok(found);
        };
        let printer = found.printer.with_bed_margin(margin).map_err(|fault| {
            let hint = "give a smaller --bed-margin, or leave it out";
            failure(Code::BadProfile, &fault.reason, hint, json)
        })?;
        Ok(Self {
            printer,
            is_margin_given: true,
            ..found
        })
    }

    /// The printer that the caller names, or that of the folder of the model, or one that nobody has measured
    ///
    /// A profile that is there and cannot be used is an error. With the defaults in its place, parts would fit another printer
    fn of(named: Option<&Path>, wanted: &For<'_>, json: bool) -> Result<Self, Answer> {
        let from = match (named, wanted) {
            (Some(path), _) => Origin::Caller(path.into()),
            (None, For::Plate) => Origin::ToMeasure,
            (None, For::Model(folder)) => Origin::of_model(folder),
        };
        let (path, hint) = match &from {
            Origin::Defaults | Origin::ToMeasure => {
                return Ok(Self {
                    printer: Printer::unmeasured(),
                    from,
                    is_margin_given: false,
                });
            }
            Origin::Caller(path) => (
                path,
                "name the JSON file of a printer, or leave out --printer",
            ),
            Origin::Above(path) => (
                path,
                "it lies in a folder above the model, so it is used by itself. Put it right, put another one beside the model, or name one with --printer",
            ),
            Origin::Beside(path) => (
                path,
                "it lies beside the model, so it is used by itself. Put it right, or name another one with --printer",
            ),
        };
        let printer =
            profile(path).map_err(|message| failure(Code::BadProfile, &message, hint, json))?;
        Ok(Self {
            printer,
            from,
            is_margin_given: false,
        })
    }

    /// The file with its profile, if there is one
    pub fn file(&self) -> Option<&Path> {
        match &self.from {
            Origin::Caller(path) | Origin::Beside(path) | Origin::Above(path) => Some(path),
            Origin::Defaults | Origin::ToMeasure => None,
        }
    }

    /// The selected profile and the sources of its settings
    pub fn text(&self) -> String {
        let name = self
            .printer
            .name()
            .map(|own| format!(" {own:?}"))
            .unwrap_or_default();
        let mut from = match &self.from {
            Origin::Caller(path) => format!("printer{name} from {}", path.display()),
            Origin::Beside(path) => {
                format!(
                    "printer{name} from {}, which lies beside the model",
                    path.display()
                )
            }
            Origin::Above(path) => {
                format!(
                    "printer{name} from {}, which lies in a folder above the model",
                    path.display()
                )
            }
            Origin::Defaults => {
                format!("printer with defaults, as no {FILE} lies beside the model")
            }
            Origin::ToMeasure => {
                "printer with defaults, as this plate is there to measure it".into()
            }
        };
        let margin = self.printer.bed_margin();
        if !margin.is_zero() || self.is_margin_given {
            let by = if self.is_margin_given {
                " by --bed-margin"
            } else {
                ""
            };
            from.push_str(&format!(". The bed keeps {margin} free{by}"));
        }
        for (i, area) in self.printer.blocked_areas().enumerate() {
            let before = if i == 0 {
                ". Blocked on the bed: "
            } else {
                ", and "
            };
            from.push_str(&format!("{before}{area}"));
        }
        from.push_str(&settings_text(&self.printer));
        from
    }

    fn margin_json(&self) -> Json {
        let margin = self.printer.bed_margin();
        let from = if self.is_margin_given {
            "by_caller"
        } else if self.printer.has_own_bed_margin() {
            "profile"
        } else {
            "none"
        };
        Json::Object(vec![
            ("chosen", from.into()),
            ("left_mm", Json::Number(margin.left().in_mm())),
            ("right_mm", Json::Number(margin.right().in_mm())),
            ("front_mm", Json::Number(margin.front().in_mm())),
            ("back_mm", Json::Number(margin.back().in_mm())),
        ])
    }

    pub fn json(&self) -> Json {
        let (chosen, path) = match &self.from {
            Origin::Caller(path) => ("by_caller", Some(path)),
            Origin::Beside(path) => ("beside_model", Some(path)),
            Origin::Above(path) => ("above_model", Some(path)),
            Origin::Defaults | Origin::ToMeasure => ("defaults", None),
        };
        Json::Object(vec![
            ("chosen", chosen.into()),
            (
                "file",
                Json::text_or_null(path.map(|own| own.display().to_string())),
            ),
            ("name", Json::text_or_null(self.printer.name())),
            ("bed_margin", self.margin_json()),
            ("values", settings_json(&self.printer)),
        ])
    }
}

/// Reads a profile, or says what is wrong with it
pub fn profile(path: &Path) -> Result<Printer, String> {
    let name = path.display();
    let bytes = read(path).map_err(|error| format!("{name} cannot be read: {error}"))?;
    let text = String::from_utf8(bytes).map_err(|_| format!("{name} is no text in UTF-8"))?;
    Printer::parse(&text).map_err(|fault| format!("{name}: {}: {}", fault.subject, fault.reason))
}
