//! Headless slicing of verified designs with explicit OrcaSlicer profiles

#[cfg(not(target_arch = "wasm32"))]
mod archive;
#[cfg(not(target_arch = "wasm32"))]
mod coverage;
#[cfg(not(target_arch = "wasm32"))]
mod keys;
#[cfg(not(target_arch = "wasm32"))]
mod overrides;
#[cfg(not(target_arch = "wasm32"))]
mod parse;
mod profile;
mod settings;

#[cfg(not(target_arch = "wasm32"))]
use std::fs;
#[cfg(not(target_arch = "wasm32"))]
use std::io::Read as _;
use std::path::{Path, PathBuf};
#[cfg(not(target_arch = "wasm32"))]
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use feruscad_kernel::Limit;
#[cfg(not(target_arch = "wasm32"))]
use feruscad_kernel::{Budget, limit_now};
#[cfg(unix)]
use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid};
use serde::Serialize;
#[cfg(not(target_arch = "wasm32"))]
use tempfile::TempDir;
use thiserror::Error;

use crate::Fault;
#[cfg(not(target_arch = "wasm32"))]
use crate::optimize::{Slice, SlicerCheck};
use crate::visible::{ForeignText, Shown};
#[cfg(not(target_arch = "wasm32"))]
use crate::{Basis, Verdict, Verified};
#[cfg(not(target_arch = "wasm32"))]
use coverage::PackedPlate;
#[cfg(not(target_arch = "wasm32"))]
pub use keys::setting_names;
#[cfg(not(target_arch = "wasm32"))]
pub use parse::PlateStatistics;
#[cfg(not(target_arch = "wasm32"))]
use profile::{Inputs, Job};
pub use profile::{Profile, Profiles};
pub use settings::{
    AdaptedSetting, ArchiveSettings, EmbeddedHook, FilamentPick, FilamentReason, HookKind,
    ListedFilament, ProfileKind, SETTINGS_VERSION, ScriptPolicy, SettingDiff, SettingOverride,
};

/// Where OrcaSlicer's three presets come from
#[derive(Clone, Copy, Debug)]
pub enum ProfileSource<'a> {
    /// Three explicit flattened OrcaSlicer JSON preset files
    Files {
        /// Machine profile JSON path
        printer: &'a Path,
        /// Filament profile JSON path
        filament: &'a Path,
        /// Process profile JSON path
        process: &'a Path,
    },
    /// A sliced `.gcode.3mf` or saved OrcaSlicer `.3mf` project archive
    ThreeMf(ThreeMfSource<'a>),
}

/// An OrcaSlicer project whose settings a slice takes
#[derive(Clone, Copy, Debug)]
pub struct ThreeMfSource<'a> {
    /// The path of the file
    pub path: &'a Path,
    /// The filaments to use, when the file has several
    pub filaments: Option<&'a FilamentPick>,
    /// Whether the settings may start programs
    pub scripts: ScriptPolicy,
}

/// Configuration for opening an [`OrcaSlicer`] instance
#[derive(Clone, Copy, Debug)]
pub struct SlicerOptions<'a> {
    /// Source of machine, filament and process settings
    pub source: ProfileSource<'a>,
    /// Changes to single settings, in their order
    pub overrides: &'a [SettingOverride],
}

/// Completed slice estimate paired with the sliced `.gcode.3mf` archive written by OrcaSlicer
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SlicedArchive {
    /// What the slice says
    pub estimate: Estimate,
    /// Raw bytes of the exported sliced `.3mf` archive
    pub archive: Vec<u8>,
}

/// Why no filament of a 3MF file goes into a slot
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilamentProblem {
    /// The caller picked one that the file does not have
    NotThere,
    /// The file has several, and nobody knows the slots of the design yet
    NotClear,
    /// It is not clear which ones a design with this number of slots gets
    NotClearFor(usize),
}

/// Why no complete estimate is available
#[derive(Debug, Error)]
pub enum Error {
    /// Profile could not be opened or read
    #[error("cannot read slicer profile {path}: {1}", path = shown(.0))]
    ReadProfile(PathBuf, #[source] std::io::Error),
    /// JSON or settings were malformed
    #[error("invalid slicer profile {}: {}", shown(.0), Shown(.1))]
    Profile(PathBuf, String),
    /// A per-job override did not match the profile shape or type
    #[error("invalid slicer setting override: {}", Shown(.0))]
    Override(String),
    /// A change names a setting that neither the profiles nor OrcaSlicer have
    #[error(
        "OrcaSlicer {SETTINGS_VERSION} has no setting {}, and the profiles do not have it either", Shown(.0)
    )]
    UnknownSetting(String),
    /// A 3MF file has several filaments, and it is not clear which ones the design gets
    #[error("{}", tell_filaments(*.why, .listed))]
    Filaments {
        /// What is wrong with the choice
        why: FilamentProblem,
        /// The filaments of the file
        listed: Vec<ListedFilament>,
    },
    /// The settings of a 3MF file start programs, and nobody allowed it
    #[error("refusing to run the scripts in the 3MF file without --allow-scripts: {}", tell_scripts(.scripts))]
    ScriptsRefused {
        /// Every program that the settings name
        scripts: Vec<EmbeddedHook>,
    },
    /// Verified plates could not be packed
    #[error("cannot export slicer project: {0}")]
    Export(#[from] crate::Fault),
    /// Temporary storage or subprocess failure
    #[error("OrcaSlicer I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// The run directory still needs to be removed
    #[error("cannot remove OrcaSlicer run directory {path}: {1}", path = shown(.0))]
    Cleanup(PathBuf, #[source] std::io::Error),
    /// Process failed to start
    #[error("cannot run {path}: {1}", path = shown(.0))]
    Start(PathBuf, #[source] std::io::Error),
    /// Time allowed for this evaluation expired
    #[error("OrcaSlicer timed out")]
    Timeout,
    /// The caller stopped the enclosing budget
    #[error("OrcaSlicer interrupted")]
    Interrupted,
    /// OrcaSlicer reported a refusal in result.json
    #[error("OrcaSlicer refused the project (code {code}): {}{}", Shown(.message), quoted(.diagnostics))]
    Refused {
        /// OrcaSlicer return code before conversion to a process exit status
        code: i64,
        /// Explanation from OrcaSlicer
        message: String,
        /// The end of stdout and stderr, followed by any warnings from result.json
        diagnostics: String,
    },
    /// Unsuccessful process exit with captured diagnostics
    #[error("OrcaSlicer {0}{lines}", lines = quoted(.1))]
    Exit(std::process::ExitStatus, String),
    /// Missing, malformed or incomplete results
    #[error("invalid OrcaSlicer output: {}", Shown(.0))]
    Output(String),
}

impl From<Limit> for Error {
    fn from(limit: Limit) -> Self {
        match limit {
            Limit::Time => Self::Timeout,
            Limit::Stopped => Self::Interrupted,
            Limit::Triangles => Self::Export(Fault::of_shape("export", limit.into())),
        }
    }
}

/// Whether OrcaSlicer supplied its structured warning list
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StructuredWarnings {
    /// The list was read, including when empty
    Checked,
    /// Only process and G-code diagnostics were available
    Unavailable,
}

/// Total material price with a known unit
#[derive(Clone, Debug, Serialize)]
#[non_exhaustive]
pub struct Cost {
    /// Amount for all plates
    pub amount: f64,
    /// Currency or unit reported by the profile or slicer
    pub currency: ForeignText,
}

/// One diagnostic retained with its origin
#[derive(Clone, Debug, Serialize)]
#[non_exhaustive]
pub struct Warning {
    /// Stream or output file
    pub source: ForeignText,
    /// Full diagnostic line or result message
    pub message: ForeignText,
}

/// Measurements for all plates together
#[derive(Clone, Debug, Serialize)]
#[non_exhaustive]
pub struct Estimate {
    /// Slicer name
    pub slicer: &'static str,
    /// Version when identified in the output
    pub version: Option<ForeignText>,
    /// Original inputs and their digests
    pub profiles: Profiles,
    /// Total including supports
    pub mass_grams: f64,
    /// Total loaded filament length when reported for every plate
    pub length_mm: Option<f64>,
    /// Total material price when amount and unit are known
    pub cost: Option<Cost>,
    /// The same amount when its unit is not known either
    #[serde(skip)]
    pub price: Option<f64>,
    /// Time for all plates in seconds
    #[serde(rename = "time_seconds", serialize_with = "seconds")]
    pub time: Duration,
    /// Whether support was generated, absent when the slicer gives no evidence
    pub supports_generated: Option<bool>,
    /// Total support material in cubic millimeters when measured
    pub support_mm3: Option<f64>,
    /// Total support mass when measured
    pub support_grams: Option<f64>,
    /// Coverage of the structured warnings in result.json
    pub structured_warnings: StructuredWarnings,
    /// Diagnostics from the process and its output
    pub warnings: Vec<Warning>,
    /// Settings changed from the base profiles for this run
    pub overrides: Vec<SettingDiff>,
    /// What came from a 3MF file, absent with three profiles
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings_from: Option<ArchiveSettings>,
}

fn shown(path: &Path) -> Shown<std::path::Display<'_>> {
    Shown(path.display())
}

/// Each line that a program wrote behind a mark, so that none of them looks like a line of this one
fn quoted(lines: &str) -> String {
    let lines = lines.lines().map(|own| format!("\n  | {}", Shown(own)));
    lines.collect()
}

fn tell_scripts(scripts: &[EmbeddedHook]) -> String {
    let scripts = scripts
        .iter()
        .map(|own| format!("{} ({}): {:?}", own.key, own.profile, own.values));
    scripts.collect::<Vec<_>>().join("; ")
}

fn tell_filaments(why: FilamentProblem, listed: &[ListedFilament]) -> String {
    let why = match why {
        FilamentProblem::NotClearFor(1) => "the design has one material, and it is not clear which filament of the 3MF file it gets".into(),
        FilamentProblem::NotClearFor(slots) => format!(
            "the design has {slots} slots, and it is not clear which filaments of the 3MF file they get"
        ),
        FilamentProblem::NotThere => "the 3MF file has no such filament".into(),
        FilamentProblem::NotClear => "the 3MF file has several filaments, and it is not clear which ones a design gets".into(),
    };
    let listed: Vec<_> = listed.iter().map(ListedFilament::to_string).collect();
    format!(
        "{why}. It has {}. Pick one for all slots with --filament N, or one for each with --filament N,N",
        listed.join(", ")
    )
}

fn seconds<S: serde::Serializer>(time: &Duration, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_f64(time.as_secs_f64())
}

/// Local OrcaSlicer installation with immutable profile inputs
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
pub struct OrcaSlicer {
    program: PathBuf,
    inputs: Inputs,
}

#[cfg(not(target_arch = "wasm32"))]
impl OrcaSlicer {
    /// Read machine, filament and process presets once for the entire search
    pub fn new(
        program: impl Into<PathBuf>,
        printer: &Path,
        filament: &Path,
        process: &Path,
    ) -> Result<Self, Error> {
        Self::open(
            program,
            SlicerOptions {
                source: ProfileSource::Files {
                    printer,
                    filament,
                    process,
                },
                overrides: &[],
            },
        )
    }

    /// Read the settings once from three profiles or a 3MF file, and change single ones
    pub fn open(program: impl Into<PathBuf>, options: SlicerOptions<'_>) -> Result<Self, Error> {
        let program = program.into();
        let program = if program.components().count() > 1 {
            std::path::absolute(program)?
        } else {
            program
        };
        Ok(Self {
            program,
            inputs: Inputs::open(options)?,
        })
    }

    /// The configured price per kilogram, if every filament that a design may get has the same
    pub fn price_per_kg(&self) -> Option<f64> {
        self.inputs.price
    }

    /// Refuses a 3MF file whose filaments only the slots of a design could make clear
    pub fn clear_filaments(&self) -> Result<(), Error> {
        self.inputs.clear_filaments()
    }

    /// Slice all verified plates. A filament profile applies to every slot
    pub fn slice(&self, design: &Verified, timeout: Duration) -> Result<Estimate, Error> {
        Ok(self.slice_and(design, timeout, |_| Ok(()))?.0)
    }

    /// Slice all verified plates and keep the exported `.gcode.3mf` archive bytes
    pub fn slice_archive(
        &self,
        design: &Verified,
        timeout: Duration,
    ) -> Result<SlicedArchive, Error> {
        let (estimate, archive) = self.slice_and(design, timeout, exported_3mf)?;
        Ok(SlicedArchive { estimate, archive })
    }

    /// Slices and takes something from the folder of the output before it goes
    fn slice_and<T>(
        &self,
        design: &Verified,
        timeout: Duration,
        take: impl FnOnce(&Path) -> Result<T, Error>,
    ) -> Result<(Estimate, T), Error> {
        let deadline = Deadline {
            start: Instant::now(),
            timeout,
        };
        let budget = Budget {
            time: Some(deadline.remaining()?),
            ..Budget::default()
        };
        self.inputs.match_bed(design.design().printer().bed())?;
        let (file, plates, slots) = budget.run(|| {
            let project = design.slice_project()?;
            Ok::<_, Fault>((
                project.project_file()?,
                project
                    .plates()
                    .iter()
                    .map(PackedPlate::from)
                    .collect::<Vec<_>>(),
                project.filaments().last().map_or(1, |m| m.slot()),
            ))
        })??;
        let job = self.inputs.for_slots(slots)?;
        let temp = tempfile::tempdir()?;
        let result = self.run(temp.path(), file.bytes(), job, &plates, &deadline, take);
        cleanup(temp).inspect_err(|error| {
            // an enclosing budget discards the result on cancellation
            if limit_now().is_some() {
                use std::io::Write as _;
                let _ = writeln!(std::io::stderr(), "{error}");
            }
        })?;
        result
    }

    fn run<T>(
        &self,
        dir: &Path,
        project: &[u8],
        job: Job,
        plates: &[PackedPlate],
        deadline: &Deadline,
        take: impl FnOnce(&Path) -> Result<T, Error>,
    ) -> Result<(Estimate, T), Error> {
        let out = dir.join("out");
        fs::create_dir(&out)?;
        let scratch = dir.join("tmp");
        fs::create_dir(&scratch)?;
        job.write(dir)?;
        fs::write(dir.join("parts.3mf"), project)?;
        let mut command = Command::new(&self.program);
        command
            .current_dir(dir)
            .env("LC_ALL", "C")
            .env("TMPDIR", &scratch)
            .env("TEMP", &scratch)
            .env("TMP", &scratch)
            .args([
                "--load-settings",
                "machine.json;process.json",
                "--load-filaments",
            ])
            .arg(job.spools.join(";"))
            .args(["--arrange", "0", "--slice", "0", "--outputdir"])
            .arg(&out)
            .args([
                "--export-statistics",
                "--export-3mf",
                "out.3mf",
                "parts.3mf",
            ])
            .stdin(Stdio::null())
            .stdout(fs::File::create(dir.join("stdout"))?)
            .stderr(fs::File::create(dir.join("stderr"))?);
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        deadline.remaining()?;
        let child = command
            .spawn()
            .map_err(|e| Error::Start(self.program.clone(), e))?;
        let status = deadline.wait(child)?;
        let estimate = parse::read(dir, plates, job, status, deadline)?;
        let taken = take(&out)?;
        deadline.remaining()?;
        Ok((estimate, taken))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn exported_3mf(out: &Path) -> Result<Vec<u8>, Error> {
    let file = match fs::File::open(out.join("out.3mf")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(Error::Output("OrcaSlicer wrote no sliced 3MF file".into()));
        }
        other => other?,
    };
    let most = feruscad_files::MOST_BYTES;
    let mut bytes = Vec::new();
    file.take(most as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > most {
        let most = most >> 20;
        let why = format!("the sliced 3MF file has more than {most} MiB");
        return Err(Error::Output(why));
    }
    Ok(bytes)
}

#[cfg(not(target_arch = "wasm32"))]
fn cleanup(temp: TempDir) -> Result<(), Error> {
    // an AppImage mount under TMPDIR can outlive the slicer while FUSE unmounts it
    let dir = temp.keep();
    let start = Instant::now();
    loop {
        match fs::remove_dir_all(&dir) {
            Ok(()) => return Ok(()),
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound
                    && matches!(dir.try_exists(), Ok(false)) =>
            {
                return Ok(());
            }
            Err(error) if start.elapsed() >= Duration::from_millis(1500) => {
                return Err(Error::Cleanup(dir, error));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct Deadline {
    start: Instant,
    timeout: Duration,
}

#[cfg(not(target_arch = "wasm32"))]
impl Deadline {
    fn wait(&self, mut child: Child) -> Result<ExitStatus, Error> {
        let observed = self.wait_for_exit(&mut child);
        // an unreaped leader holds the group ID until we have stopped its helpers
        #[cfg(unix)]
        let stopped = kill_process_group(Pid::from_child(&child), Signal::KILL);
        if observed.is_err() {
            let _ = child.kill();
        }
        let status = child.wait();
        observed?;
        #[cfg(unix)]
        if let Err(error) = stopped
            && error != rustix::io::Errno::SRCH
            // macOS returns EPERM when only the unreaped zombie leader remains in the group
            && !(cfg!(target_os = "macos") && error == rustix::io::Errno::PERM)
        {
            return Err(std::io::Error::from(error).into());
        }
        Ok(status?)
    }

    fn wait_for_exit(&self, child: &mut Child) -> Result<(), Error> {
        loop {
            let left = self.remaining()?;
            #[cfg(unix)]
            let exited = waitid(
                WaitId::Pid(Pid::from_child(child)),
                WaitIdOptions::NOHANG | WaitIdOptions::EXITED | WaitIdOptions::NOWAIT,
            )
            .map_err(std::io::Error::from)?
            .is_some();
            #[cfg(not(unix))]
            let exited = child.try_wait()?.is_some();
            if exited {
                return Ok(());
            }
            std::thread::sleep(left.min(Duration::from_millis(10)));
        }
    }

    fn remaining(&self) -> Result<Duration, Error> {
        if let Some(limit) = limit_now() {
            return Err(limit.into());
        }
        self.timeout
            .checked_sub(self.start.elapsed())
            .filter(|time| !time.is_zero())
            .ok_or(Error::Timeout)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl SlicerCheck for OrcaSlicer {
    fn has_price(&self) -> bool {
        self.inputs.has_price
    }

    fn check(&self, design: &Verified, remaining: Duration) -> Slice {
        self.check_with_estimate(design, remaining).0
    }

    fn check_with_estimate(
        &self,
        design: &Verified,
        remaining: Duration,
    ) -> (Slice, Option<Estimate>) {
        match self.slice(design, remaining) {
            Ok(estimate) => {
                let profiles = &estimate.profiles;
                let slice = Slice {
                    verdict: Verdict::Holds(Basis::Exhaustive),
                    detail: format!(
                        "OrcaSlicer with {}, {}, {}",
                        profiles.printer.name, profiles.filament.name, profiles.process.name
                    ),
                    mass_grams: Some(estimate.mass_grams),
                    time: Some(estimate.time),
                    warnings: estimate
                        .warnings
                        .iter()
                        .map(|w| w.message.to_string())
                        .collect(),
                };
                (slice, Some(estimate))
            }
            Err(error) => (
                Slice {
                    verdict: Verdict::NotClear,
                    detail: error.to_string(),
                    mass_grams: None,
                    time: None,
                    warnings: vec![],
                },
                None,
            ),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn blocked_run() -> (TempDir, TempDir) {
        let parent = tempfile::tempdir().unwrap();
        let run = tempfile::tempdir_in(&parent).unwrap();
        fs::write(run.path().join("parts.3mf"), b"project").unwrap();
        fs::set_permissions(parent.path(), fs::Permissions::from_mode(0o500)).unwrap();
        (parent, run)
    }

    #[test]
    fn cleanup_retries_until_the_directory_can_be_removed() {
        if rustix::process::getuid().is_root() {
            return;
        }
        let (parent, run) = blocked_run();
        let path = run.path().to_owned();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(200));
                fs::set_permissions(parent.path(), fs::Permissions::from_mode(0o700)).unwrap();
            });
            cleanup(run).unwrap();
            assert!(!path.exists(), "{path:?}");
        });
    }

    #[test]
    fn cleanup_reports_the_remaining_directory() {
        if rustix::process::getuid().is_root() {
            return;
        }
        let (parent, run) = blocked_run();
        let path = run.path().to_owned();
        let result = cleanup(run);
        fs::set_permissions(parent.path(), fs::Permissions::from_mode(0o700)).unwrap();
        assert!(path.exists());
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains(path.to_str().unwrap())
        );
    }
}
