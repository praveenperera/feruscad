//! Shows that the copy is built from the same dependencies as FerusCAD
//!
//! The attribute brings packages of its own into the lock file. Everything that was there has to stay as it was

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use thiserror::Error;
use toml_edit::{ArrayOfTables, DocumentMut, Item};

use crate::annotate::LIBRARY;
use crate::expected::CONTROLS;

/// The packages that the copy may add, in the words of a lock file
const PINS: &str = include_str!("../pins.toml");

/// Why the lock file of the copy cannot be used
#[derive(Debug, Error)]
pub enum LockError {
    /// It is no lock file
    #[error("the lock file cannot be read: {0}")]
    Unreadable(#[from] toml_edit::de::Error),
    /// It is no TOML
    #[error("the lock file cannot be read: {0}")]
    Toml(#[from] toml_edit::TomlError),
    /// It has no packages
    #[error("the lock file has no packages")]
    Empty,
    /// It lists a package twice
    #[error("the lock file lists {0} twice")]
    Repeated(String),
    /// A dependency of FerusCAD is gone or another one
    #[error("{0} has changed in the copy")]
    Changed(String),
    /// Cargo chose a package that is not in `pins.toml`
    #[error("{0} is new in the copy and not in pins.toml")]
    Unpinned(String),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
struct Package {
    name: String,
    version: String,
    source: Option<String>,
    checksum: Option<String>,
    #[serde(default)]
    dependencies: BTreeSet<String>,
}

/// The packages of a lock file, each listed once
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lock(BTreeMap<(String, String, Option<String>), Package>);

impl Lock {
    /// Reads a lock file
    pub fn read(text: &str) -> Result<Self, LockError> {
        #[derive(Deserialize)]
        struct File {
            package: Vec<Package>,
        }

        let file: File = toml_edit::de::from_str(text)?;
        let mut all = BTreeMap::new();
        for p in file.package {
            let label = format!("{} {}", p.name, p.version);
            let key = (p.name.clone(), p.version.clone(), p.source.clone());
            if all.insert(key, p).is_some() {
                return Err(LockError::Repeated(label));
            }
        }
        Ok(Self(all))
    }

    /// Fails unless this is `before` with nothing but the pinned packages and the controls added
    ///
    /// Only the packages in `annotated` may have a new dependency, and only on the library with the attribute
    pub fn only_adds_to(&self, before: &Self, annotated: &[&str]) -> Result<(), LockError> {
        for (key, old) in &before.0 {
            let mut expected = old.clone();
            if annotated.contains(&old.name.as_str()) {
                expected.dependencies.insert(LIBRARY.into());
            }
            if self.0.get(key) != Some(&expected) {
                return Err(LockError::Changed(format!("{} {}", old.name, old.version)));
            }
        }
        let pins = Self::read(PINS)?;
        let is_pinned = |p: &Package| {
            pins.0.values().any(|pin| {
                (&pin.name, &pin.version, &pin.checksum) == (&p.name, &p.version, &p.checksum)
            })
        };
        let is_controls = |p: &Package| p.name == CONTROLS && p.source.is_none();
        match self
            .0
            .iter()
            .find(|(key, p)| !before.0.contains_key(key) && !is_pinned(p) && !is_controls(p))
        {
            Some((_, p)) => Err(LockError::Unpinned(format!("{} {}", p.name, p.version))),
            None => Ok(()),
        }
    }
}

/// Adds the pinned packages whose names are not in the lock file yet, so that Cargo takes these versions
pub fn with_pins(lock: &str) -> Result<String, LockError> {
    fn packages(document: &mut DocumentMut) -> Result<&mut ArrayOfTables, LockError> {
        document
            .get_mut("package")
            .and_then(Item::as_array_of_tables_mut)
            .ok_or(LockError::Empty)
    }

    let present: BTreeSet<String> = Lock::read(lock)?.0.into_values().map(|p| p.name).collect();
    let mut document: DocumentMut = lock.parse()?;
    let mut pins: DocumentMut = PINS.parse()?;
    let all = packages(&mut document)?;
    for pin in packages(&mut pins)?.iter() {
        let name = pin.get("name").and_then(Item::as_str);
        if name.is_some_and(|name| !present.contains(name)) {
            let mut pin = pin.clone();
            // its place in the other file would put it in the middle of this one
            pin.set_position(None);
            all.push(pin);
        }
    }
    Ok(document.to_string())
}
