//! Runs Cargo and the checker in the copy

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use color_eyre::Section;
use color_eyre::eyre::{Context, Result, ensure, eyre};

use crate::contract::Contract;
use crate::expected::{SHIPPED, Unit};
use crate::report::{self, Root};
use crate::stage::Stage;
use crate::{COMMIT, HOST, RUST, VERSION};

/// Where the checker comes from
#[derive(Debug, Clone)]
pub enum Checker {
    /// An installed `cargo-bloodlust`
    Installed(PathBuf),
    /// A clone of its repository. The release is taken from its history, so it does not matter what is checked out
    Repository(PathBuf),
}

/// How everything is run
#[derive(Debug, Clone)]
pub struct Settings {
    /// Programs that each command is handed to, the outermost first
    pub wrap: Vec<PathBuf>,
    /// Most compilers at once
    pub jobs: u32,
    /// Seconds that one run of the checker may take
    pub timeout: u32,
    /// Folder that keeps the files of the checker
    pub out: Option<PathBuf>,
}

/// Runs programs for one [`Stage`]
pub struct Tools<'a> {
    stage: &'a Stage,
    settings: &'a Settings,
}

/// A checker whose version is known to be the right one
pub struct Ready<'a> {
    tools: &'a Tools<'a>,
    command: PathBuf,
}

/// Variables that would put something between Cargo and the compiler of the checker
const WRAPPERS: [&str; 4] = [
    "RUSTC_WRAPPER",
    "RUSTC_WORKSPACE_WRAPPER",
    "CARGO_BUILD_RUSTC_WRAPPER",
    "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER",
];

fn is_flags(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    matches!(
        &*name,
        "RUSTFLAGS" | "CARGO_ENCODED_RUSTFLAGS" | "CARGO_BUILD_RUSTFLAGS"
    ) || (name.starts_with("CARGO_TARGET_") && name.ends_with("_RUSTFLAGS"))
}

fn text(command: &mut Command) -> Result<String> {
    let output = finished(command)?;
    ensure_success(command, &output)?;
    Ok(String::from_utf8(output.stdout)?)
}

fn finished(command: &mut Command) -> Result<Output> {
    command
        .output()
        .with_context(|| format!("cannot start {command:?}"))
}

fn ensure_success(command: &Command, output: &Output) -> Result<()> {
    if output.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    Err(eyre!("{command:?} ended with {}", output.status)).section(said)
}

impl<'a> Tools<'a> {
    /// Runs programs in the folder of `stage`
    pub const fn new(stage: &'a Stage, settings: &'a Settings) -> Self {
        Self { stage, settings }
    }

    fn command(&self, program: impl AsRef<OsStr>) -> Command {
        let mut programs = self.settings.wrap.iter().map(|w| w.as_os_str());
        let mut command = match programs.next() {
            Some(outermost) => {
                let mut command = Command::new(outermost);
                command.args(programs).arg(program);
                command
            }
            None => Command::new(program),
        };
        for (name, _) in std::env::vars_os().filter(|(name, _)| is_flags(name)) {
            command.env_remove(name);
        }
        // an empty one also overrules the configuration of the user
        for name in WRAPPERS {
            command.env(name, "");
        }
        command
            .current_dir(self.stage.workspace())
            .env("RUSTUP_TOOLCHAIN", RUST)
            .env("CARGO_BUILD_JOBS", self.settings.jobs.to_string())
            .env("CARGO_INCREMENTAL", "0")
            .env("CARGO_TERM_COLOR", "never")
            // nothing may stay behind in a folder that the user shares between builds
            .env("CARGO_TARGET_DIR", self.stage.folder("target"))
            .env("CARGO_BUILD_BUILD_DIR", self.stage.folder("build"))
            .env("BLOODLUST_CACHE_DIR", self.stage.folder("cache"))
            .env("TMPDIR", self.stage.folder("tmp"));
        command
    }

    /// The crates that go into each checked library, with their versions and features. Macros run in the compiler and are left out
    pub fn crates(&self) -> Result<BTreeMap<&'static str, BTreeSet<String>>> {
        SHIPPED
            .iter()
            .map(|shipped| {
                let list = text(
                    self.command("cargo")
                        .args(["tree", "--locked", "--no-dedupe", "--prefix", "none"])
                        .args(["-e", "normal,no-proc-macro", "--target", HOST])
                        .args(["--format", "{p}|{f}", "-p", shipped.package]),
                )?;
                let crates = list
                    .lines()
                    .filter(|line| !line.is_empty())
                    .map(String::from);
                Ok((shipped.package, crates.collect()))
            })
            .collect()
    }

    /// Lets Cargo write the packages of the attribute into the lock file of the copy
    pub fn lock(&self) -> Result<()> {
        text(
            self.command("cargo")
                .args(["metadata", "--format-version", "1"])
                .args(["--filter-platform", HOST]),
        )
        .map(|_| ())
    }

    fn build(&self, repository: &Path) -> Result<PathBuf> {
        let source = self.stage.folder("bloodlust");
        fs::create_dir(&source)?;
        let archive = self.stage.folder("bloodlust.tar");
        let repository = repository
            .canonicalize()
            .with_context(|| format!("no repository of the checker at {}", repository.display()))?;
        text(
            Command::new("git")
                .current_dir(repository)
                .args(["archive", "--format=tar", "-o"])
                .args([archive.as_os_str(), COMMIT.as_ref(), "checker".as_ref()]),
        )
        .with_context(|| format!("the repository has to know the release {VERSION}"))?;
        text(
            Command::new("tar")
                .current_dir(&source)
                .arg("-xf")
                .arg(archive),
        )?;
        text(
            self.command("cargo")
                .env("RUSTC_BOOTSTRAP", "bloodlust_driver")
                .args(["build", "--release", "--all-features", "--locked"])
                .arg("--manifest-path")
                .arg(source.join("checker/Cargo.toml")),
        )
        .with_note(|| {
            format!("Rust {RUST} needs its components rustc-dev and llvm-tools for this")
        })?;
        Ok(self.stage.folder("target").join("release/cargo-bloodlust"))
    }

    /// Finds or builds the checker, and refuses any other version
    pub fn checker(&'a self, checker: &Checker) -> Result<Ready<'a>> {
        let command = match checker {
            // a path is meant from where the user is, and a name is looked up
            Checker::Installed(path) if path.components().count() > 1 => path
                .canonicalize()
                .with_context(|| format!("no checker at {}", path.display()))?,
            Checker::Installed(name) => name.clone(),
            Checker::Repository(repository) => self.build(repository)?,
        };
        let version = text(self.command(&command).arg("--version")).with_note(|| {
            format!("install bloodlust-checker {VERSION}, or name a clone of its repository with --bloodlust-repo")
        })?;
        let expected = format!("bloodlust-checker {VERSION} ({RUST})");
        ensure!(
            version.trim() == expected,
            "the checker is {:?}, and not {expected:?}",
            version.trim()
        );
        Ok(Ready {
            tools: self,
            command,
        })
    }

    fn keep(&self, file: &Path) -> Result<()> {
        if let (Some(out), Some(name)) = (&self.settings.out, file.file_name()) {
            fs::create_dir_all(out)?;
            fs::copy(file, out.join(name))?;
        }
        Ok(())
    }
}

impl Ready<'_> {
    fn run(&self, what: &str, unit: &Unit) -> Command {
        let mut command = self.tools.command(&self.command);
        command
            .args([what, "--manifest-path", "Cargo.toml", "--lib"])
            .args(["-p", unit.package, "--timeout"])
            .arg(self.tools.settings.timeout.to_string());
        command
    }

    fn file(&self, unit: &Unit, what: &str) -> PathBuf {
        self.tools
            .stage
            .folder(&format!("{}.{what}.json", unit.name))
    }

    /// Asks which contracts are in the source
    pub fn inventory(&self, unit: &Unit) -> Result<BTreeMap<String, Contract>> {
        let file = self.file(unit, "inventory");
        text(self.run("inventory", unit).arg("--out").arg(&file))?;
        self.tools.keep(&file)?;
        Ok(report::inventory(&fs::read_to_string(file)?, unit)?)
    }

    /// Lets the checker judge the contracts of an inventory that was read before
    pub fn judgement(&self, unit: &Unit) -> Result<BTreeMap<String, Root>> {
        let file = self.file(unit, "check");
        let mut command = self.run("check", unit);
        command
            .arg("--expect")
            .arg(self.file(unit, "inventory"))
            .arg("--json")
            .arg(&file);
        let output = finished(&mut command)?;
        let said = || String::from_utf8_lossy(&output.stderr).into_owned();
        let judged = fs::read_to_string(&file)
            .context("the checker wrote no file")
            .with_section(said)?;
        self.tools.keep(&file)?;
        let roots = report::judgement(&judged, unit).with_section(said)?;
        let expected = i32::from(roots.values().any(|r| !r.faults.is_empty()));
        ensure!(
            output.status.code() == Some(expected),
            "the checker ended with {}, but its file says {expected}",
            output.status
        );
        Ok(roots)
    }
}
