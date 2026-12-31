//! Typed neutral exchange of a rebuilt parametric model.
mod export;
mod import;
mod losses;

use crate::Transfer;
use cadmpeg_ir::{CadIr, ReadOptions, design::units::Quantity};
use feruscad_files::parametric::{ModelError, ParametricModel, RebuildError, Rebuilt};
use thiserror::Error;

pub use losses::partition_losses;

/// Policy applied after collecting the entire ledger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CadirTranslationMode {
    /// Reject lost intent, unavailable records and inexact geometry.
    Strict,
    /// Return the usable representation with its ledger.
    AllowLossy,
}

/// A validated neutral document and its canonical encoding.
#[derive(Debug)]
pub struct CadirExport {
    /// Neutral product and design arenas.
    pub ir: CadIr,
    /// Canonical CADIR text.
    pub json: String,
    /// Per-item exchange outcomes.
    pub transfers: Vec<Transfer>,
}

/// Recovered model and exchange outcomes.
#[derive(Debug)]
pub struct CadirImport {
    /// Authoritative FerusCAD representation.
    pub model: ParametricModel,
    /// Per-item exchange outcomes.
    pub transfers: Vec<Transfer>,
}

/// Failure at the exchange boundary.
#[derive(Debug, Error)]
pub enum CadirTranslationError {
    /// Invalid neutral document.
    #[error("CADIR validation failed: {0}")]
    Validation(String),
    /// Strict mode refused a partial result.
    #[error("strict CADIR translation refused {} losses", .losses.len())]
    StrictLossRefused {
        /// Every refused transfer.
        losses: Vec<Transfer>,
    },
    /// The CADIR reader rejected the input.
    #[error("CADIR decode failed: {0}")]
    Decode(String),
    /// Recovered design violates a model invariant.
    #[error(transparent)]
    Model(#[from] ModelError),
    /// The recovered model could not be built.
    #[error(transparent)]
    Rebuild(#[from] RebuildError),
    /// A solid or its placement could not be converted.
    #[error("CADIR geometry conversion failed: {0}")]
    Geometry(String),
}

use CadirTranslationError as Error;
type Result<T> = std::result::Result<T, Error>;

fn invalid(e: impl std::fmt::Debug) -> Error {
    Error::Validation(format!("{e:?}"))
}
fn geometry_error(e: impl std::fmt::Debug) -> Error {
    Error::Geometry(format!("{e:?}"))
}

fn validate(ir: &CadIr) -> Result<()> {
    let report = cadmpeg_ir::validate::validate_neutral(ir).map_err(invalid)?;
    if !report.is_ok() {
        return Err(invalid(report.findings));
    }
    Ok(())
}

fn enforce(mode: CadirTranslationMode, transfers: &[Transfer]) -> Result<()> {
    if mode == CadirTranslationMode::Strict {
        let losses = partition_losses(transfers);
        if !losses.is_empty() {
            return Err(Error::StrictLossRefused { losses });
        }
    }
    Ok(())
}

// Millimetres, tonnes, degrees, seconds to CADIR canonical quantities.
fn scale(kind: Quantity) -> f64 {
    kind.factor(1., 1e3, std::f64::consts::PI / 180., 1.)
}

fn same_geometry(a: &feruscad_kernel::Solid, b: &feruscad_kernel::Solid) -> bool {
    let first = a.bounds();
    let second = b.bounds();
    let tolerance = 0.02;
    first.low.distance_to(second.low) <= tolerance
        && first.high.distance_to(second.high) <= tolerance
        && crate::exact::check_volume(a, b, tolerance).is_ok()
}

/// Write the supplied rebuild, retaining explicit evidence of each fallback.
pub fn export_parametric_to_cadir(
    model: &ParametricModel,
    rebuilt: &Rebuilt,
    mode: CadirTranslationMode,
) -> Result<CadirExport> {
    let mut transfers = Vec::new();
    let mut ir = export::translate(model, rebuilt, &mut transfers)?;
    ir.finalize();
    validate(&ir)?;
    enforce(mode, &transfers)?;
    let json = ir.to_canonical_json().map_err(invalid)?;
    Ok(CadirExport {
        ir,
        json,
        transfers,
    })
}

/// Read a typed neutral document.
pub fn import_parametric_from_cadir(ir: &CadIr, mode: CadirTranslationMode) -> Result<CadirImport> {
    read(ir, mode, Vec::new())
}

/// Read CADIR text, including reader repairs and omissions in the ledger.
pub fn import_parametric_from_cadir_json(
    json: &str,
    mode: CadirTranslationMode,
) -> Result<CadirImport> {
    let (ir, notes, _) = CadIr::read(json.as_bytes(), &ReadOptions::default())
        .map_err(|e| Error::Decode(e.to_string()))?
        .without_sidecar();
    let transfers = notes
        .into_iter()
        .map(|note| {
            let mut t = losses::unsupported("document", "decode", "cadir_reader_loss");
            t.consequence = Some(note.message);
            t
        })
        .collect();
    read(&ir, mode, transfers)
}

fn read(
    ir: &CadIr,
    mode: CadirTranslationMode,
    mut transfers: Vec<Transfer>,
) -> Result<CadirImport> {
    let parts = import::translate(ir, &mut transfers)?;
    enforce(mode, &transfers)?;
    let model = ParametricModel::new(parts.0, parts.1)?;
    model.rebuild()?;
    Ok(CadirImport { model, transfers })
}
