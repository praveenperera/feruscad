//! A copy of the workspace with the contracts in it
//!
//! Everything that a run writes lies in one temporary folder, which goes away with [`Stage`]

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

use color_eyre::eyre::{Context, Result, ensure};
use tempfile::TempDir;

use crate::annotate::{self, Anchor};
use crate::expected::{CONTROLS, SHIPPED};
use crate::lock;

const CONTROLS_MANIFEST: &str = include_str!("../controls/Cargo.toml");
const CONTROLS_SOURCE: &str = include_str!("../controls/src/lib.rs");

/// The temporary folder of one run
pub struct Stage {
    folder: TempDir,
}

fn change(
    path: &Path,
    how: impl FnOnce(&str) -> Result<String, annotate::AnnotateError>,
) -> Result<()> {
    let name = || path.display().to_string();
    let text = fs::read_to_string(path).with_context(name)?;
    fs::write(path, how(&text).with_context(name)?).with_context(name)
}

/// Puts the contracts on the functions that ship, and the library in the manifests of their crates
///
/// Nothing is written unless every function in a file was found
pub fn annotate(workspace: &Path) -> Result<()> {
    for shipped in &SHIPPED {
        let home = workspace.join("crates").join(shipped.folder);
        let mut files: BTreeMap<&str, Vec<Anchor>> = BTreeMap::new();
        for target in shipped.targets {
            files.entry(target.file).or_default().push(target.anchor());
        }
        for (file, anchors) in files {
            change(&home.join(file), |text| annotate::source(text, &anchors))?;
        }
        change(&home.join("Cargo.toml"), |text| {
            annotate::manifest(text, &["contract"])
        })?;
    }
    Ok(())
}

fn add_controls(workspace: &Path) -> Result<()> {
    let home = workspace.join("crates").join(CONTROLS);
    fs::create_dir_all(home.join("src"))?;
    let manifest = annotate::manifest(CONTROLS_MANIFEST, &["contract", "steps"])?;
    fs::write(home.join("Cargo.toml"), manifest)?;
    fs::write(home.join("src/lib.rs"), CONTROLS_SOURCE)?;
    Ok(())
}

fn files_of(root: &Path) -> Result<Vec<PathBuf>> {
    let output = Command::new("git")
        .current_dir(root)
        .args(["ls-files", "-z", "--cached", "--others"])
        .arg("--exclude-standard")
        .output()
        .context("git")?;
    ensure!(
        output.status.success(),
        "git ls-files: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?
        .split_terminator('\0')
        .map(PathBuf::from)
        .collect())
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    let name = || from.display().to_string();
    let kind = match from.symlink_metadata() {
        Ok(found) => found.file_type(),
        // still in the index, but deleted by whoever works here
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error).with_context(name),
    };
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder)?;
    }
    if kind.is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(from)?, to).with_context(name)
    } else {
        fs::copy(from, to).map(|_| ()).with_context(name)
    }
}

impl Stage {
    /// Copies what is in the working tree at `root`, with changes that are not committed and without ignored files
    pub fn copy_of(root: &Path) -> Result<Self> {
        let folder = tempfile::Builder::new()
            .prefix("feruscad-bloodlust-")
            .tempdir()?;
        let stage = Self { folder };
        for file in files_of(root)? {
            copy(&root.join(&file), &stage.workspace().join(&file))?;
        }
        fs::create_dir(stage.folder("tmp"))?;
        Ok(stage)
    }

    /// Puts in the contracts, the controls and the pinned packages
    pub fn prepare(&self) -> Result<()> {
        let workspace = self.workspace();
        annotate(&workspace)?;
        add_controls(&workspace)?;
        let lock = workspace.join("Cargo.lock");
        fs::write(&lock, lock::with_pins(&fs::read_to_string(&lock)?)?)?;
        Ok(())
    }

    /// The copy
    pub fn workspace(&self) -> PathBuf {
        self.folder("workspace")
    }

    /// Any other folder of this run
    pub fn folder(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// Removes the folder, and tells if that fails
    pub fn remove(self) -> Result<()> {
        let path = self.folder.path().display().to_string();
        self.folder.close().context(path)
    }
}
