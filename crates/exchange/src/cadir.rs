//! Typed neutral exchange of a rebuilt parametric model.
mod amount;
mod export;
mod import;
mod losses;
mod primitive;
mod readback;
mod size;

use crate::{Transfer, exact};
use cadmpeg_ir::{CadIr, ReadOptions, report::Severity};
use feruscad_files::parametric::{ModelError, ParametricModel, RebuildError, Rebuilt};
use feruscad_kernel::{Placement, Solid};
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
    /// No usable part survived translation.
    #[error("CADIR import recovered no usable part ({} losses)", .losses.len())]
    NoUsableModel {
        /// Reader and translation losses.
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

/// Marks a step that the document states as a feature
const EDITABLE: &str = "editable_primitive";

// a warning is about what this crate wrote, so it is a loss like any other
fn validate(ir: &CadIr) -> Result<Vec<Transfer>> {
    let report = cadmpeg_ir::validate::validate_neutral(ir).map_err(invalid)?;
    if !report.is_ok() {
        return Err(invalid(report.findings));
    }
    let warnings = (report.findings.iter()).filter(|own| own.severity != Severity::Info);
    Ok(warnings
        .map(|own| {
            let item = own.entity.as_deref().unwrap_or("document");
            losses::omit(item, "document", "cadir_validation_warning").detail(format!(
                "{}: {}",
                own.rule.as_str(),
                own.message
            ))
        })
        .collect())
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

// The facets of two equal solids can lie elsewhere, so only the exact surfaces, edges and corners say
// where a solid is. The volume tells which of two solids between the same surfaces it is, and the
// facets of each can lie this far inside
fn same_geometry(a: &Solid, b: &Solid) -> bool {
    const FACETS: f64 = 0.02;
    exact::check_volume(a, b, FACETS).is_ok()
        && a.topology().is_ok_and(|a| {
            b.topology()
                .is_ok_and(|b| exact::matches(&a, &b).is_ok_and(|same| same))
        })
}

/// Whether the document needs an assembly for the places of a model
///
/// A model without occurrences has each part once, under its own name. One free part at its own
/// place says the same, and as a part document its parameters can drive its sizes.
fn is_assembly(model: &ParametricModel) -> bool {
    let is_alone = matches!(
        (model.parts(), model.occurrences()),
        ([part], [own]) if own.name == part.name
            && own.part == part.name
            && own.place == Placement::STILL
            && !own.is_held
    ) && model.mates().is_empty()
        && model.nested_occurrences().is_empty();
    !is_alone && !(model.occurrences().is_empty() && model.nested_occurrences().is_empty())
}

/// Write the supplied rebuild, retaining explicit evidence of each fallback.
///
/// The document is read back before it is returned. What an import does not recover is one of the
/// losses, so a strict export succeeds only if a strict import gives an equal model.
pub fn export_parametric_to_cadir(
    model: &ParametricModel,
    rebuilt: &Rebuilt,
    mode: CadirTranslationMode,
) -> Result<CadirExport> {
    let mut transfers = Vec::new();
    let mut ir = export::translate(model, rebuilt, &mut transfers)?;
    ir.finalize();
    transfers.extend(validate(&ir)?);
    let json = ir.to_canonical_json().map_err(invalid)?;
    read_back(rebuilt, &json, &mut transfers);
    enforce(mode, &transfers)?;
    Ok(CadirExport {
        ir,
        json,
        transfers,
    })
}

fn read_back(source: &Rebuilt, json: &str, ledger: &mut Vec<Transfer>) {
    let read =
        decode(json).and_then(|(ir, notes)| recover(&ir, CadirTranslationMode::AllowLossy, notes));
    match read {
        Ok((read, transfers)) => {
            // the ledger already has each body that is only a mesh
            let losses = partition_losses(&transfers);
            ledger.extend(losses.into_iter().filter(|t| t.reason != import::MESH));
            readback::compare(source, &read, ledger);
        }
        Err(e) => ledger
            .push(losses::omit("document", "readback", "readback_failed").detail(e.to_string())),
    }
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
    let (ir, transfers) = decode(json)?;
    read(&ir, mode, transfers)
}

fn decode(json: &str) -> Result<(CadIr, Vec<Transfer>)> {
    let (ir, notes, _) = CadIr::read(json.as_bytes(), &ReadOptions::default())
        .map_err(|e| Error::Decode(e.to_string()))?
        .without_sidecar();
    let transfers = notes
        .into_iter()
        .map(|note| {
            losses::unsupported("document", "decode", "cadir_reader_loss").detail(note.message)
        })
        .collect();
    Ok((ir, transfers))
}

fn read(ir: &CadIr, mode: CadirTranslationMode, transfers: Vec<Transfer>) -> Result<CadirImport> {
    let (rebuilt, transfers) = recover(ir, mode, transfers)?;
    Ok(CadirImport {
        model: rebuilt.model().clone(),
        transfers,
    })
}

fn recover(
    ir: &CadIr,
    mode: CadirTranslationMode,
    mut transfers: Vec<Transfer>,
) -> Result<(Rebuilt, Vec<Transfer>)> {
    let (name, parts) = import::translate(ir, &mut transfers)?;
    enforce(mode, &transfers)?;
    if parts.parts.is_empty() {
        return Err(Error::NoUsableModel {
            losses: partition_losses(&transfers),
        });
    }
    let rebuilt = ParametricModel::new(name, parts)?.rebuild()?;
    Ok((rebuilt, transfers))
}
