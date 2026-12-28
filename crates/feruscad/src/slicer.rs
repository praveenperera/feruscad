//! Headless slicing of verified designs with explicit OrcaSlicer profiles

#[cfg(not(target_arch = "wasm32"))]
mod coverage;
#[cfg(not(target_arch = "wasm32"))]
mod parse;
mod profile;

#[cfg(not(target_arch = "wasm32"))]
use std::fs;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::path::PathBuf;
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
#[cfg(not(target_arch = "wasm32"))]
use crate::{Basis, Verdict, Verified};
#[cfg(not(target_arch = "wasm32"))]
use coverage::PackedPlate;
#[cfg(not(target_arch = "wasm32"))]
pub use parse::PlateStatistics;
#[cfg(not(target_arch = "wasm32"))]
use profile::Inputs;
pub use profile::{Profile, Profiles};

/// Why no complete estimate is available
#[derive(Debug, Error)]
pub enum Error {
    /// Profile could not be opened or read
    #[error("cannot read slicer profile {0}: {1}")]
    ReadProfile(PathBuf, #[source] std::io::Error),
    /// JSON or settings were malformed
    #[error("invalid slicer profile {0}: {1}")]
    Profile(PathBuf, String),
    /// Verified plates could not be packed
    #[error("cannot export slicer project: {0}")]
    Export(#[from] crate::Fault),
    /// Temporary storage or subprocess failure
    #[error("OrcaSlicer I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// The run directory still needs to be removed
    #[error("cannot remove OrcaSlicer run directory {0}: {1}")]
    Cleanup(PathBuf, #[source] std::io::Error),
    /// Process failed to start
    #[error("cannot run {0}: {1}")]
    Start(PathBuf, #[source] std::io::Error),
    /// Time allowed for this evaluation expired
    #[error("OrcaSlicer timed out")]
    Timeout,
    /// The caller stopped the enclosing budget
    #[error("OrcaSlicer interrupted")]
    Interrupted,
    /// OrcaSlicer reported a refusal in result.json
    #[error("OrcaSlicer refused the project (code {code}): {message}{separator}{diagnostics}",
        separator = if .diagnostics.is_empty() { "" } else { "\n" })]
    Refused {
        /// OrcaSlicer return code before conversion to a process exit status
        code: i64,
        /// Explanation from OrcaSlicer
        message: String,
        /// The end of stdout and stderr, followed by any warnings from result.json
        diagnostics: String,
    },
    /// Unsuccessful process exit with captured diagnostics
    #[error("OrcaSlicer {0}: {1}")]
    Exit(std::process::ExitStatus, String),
    /// Missing, malformed or incomplete results
    #[error("invalid OrcaSlicer output: {0}")]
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
    pub currency: String,
}

/// One diagnostic retained with its origin
#[derive(Clone, Debug, Serialize)]
#[non_exhaustive]
pub struct Warning {
    /// Stream or output file
    pub source: String,
    /// Full diagnostic line or result message
    pub message: String,
}

/// Measurements for all plates together
#[derive(Clone, Debug, Serialize)]
#[non_exhaustive]
pub struct Estimate {
    /// Slicer name
    pub slicer: &'static str,
    /// Version when identified in the output
    pub version: Option<String>,
    /// Original inputs and their digests
    pub profiles: Profiles,
    /// Total including supports
    pub mass_grams: f64,
    /// Total loaded filament length when reported for every plate
    pub length_mm: Option<f64>,
    /// Total material price when amount and unit are known
    pub cost: Option<Cost>,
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
        let program = program.into();
        let program = if program.components().count() > 1 {
            std::path::absolute(program)?
        } else {
            program
        };
        Ok(Self {
            program,
            inputs: Inputs::read(printer, filament, process)?,
        })
    }

    /// The configured price per kilogram, if any
    pub fn price_per_kg(&self) -> Option<f64> {
        self.inputs.price
    }

    /// Slice all verified plates with one material profile applied to every slot
    pub fn slice(&self, design: &Verified, timeout: Duration) -> Result<Estimate, Error> {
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
        let temp = tempfile::tempdir()?;
        let result = self.run(temp.path(), file.bytes(), slots, &plates, &deadline);
        cleanup(temp).inspect_err(|error| {
            // an enclosing budget discards the result on cancellation
            if limit_now().is_some() {
                use std::io::Write as _;
                let _ = writeln!(std::io::stderr(), "{error}");
            }
        })?;
        result
    }

    fn run(
        &self,
        dir: &Path,
        project: &[u8],
        slots: u32,
        plates: &[PackedPlate],
        deadline: &Deadline,
    ) -> Result<Estimate, Error> {
        let out = dir.join("out");
        fs::create_dir(&out)?;
        let scratch = dir.join("tmp");
        fs::create_dir(&scratch)?;
        self.inputs.write(dir)?;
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
            .arg(vec!["filament.json"; slots as usize].join(";"))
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
        let estimate = parse::read(dir, plates, &self.inputs, status, deadline)?;
        deadline.remaining()?;
        Ok(estimate)
    }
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
                        .map(|w| w.message.clone())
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
