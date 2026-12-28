//! Fusion encoding of the initial body and sketch records
use cadmpeg_codec_f3d::F3dCodec;
use cadmpeg_ir::codec::write::{EncodeInput, Encoder, MissingStateForm};
use cadmpeg_ir::document::CadIr;
use cadmpeg_ir::report::Severity;
use cadmpeg_ir::report::export::{FeatureLowering, LoweringOutcome};
use eyre::{Result, ensure};

/// Something that did not reach the file as stated
#[derive(Clone, Debug)]
pub struct Loss {
    /// The kind, which stays the same between versions of the library
    pub code: String,
    /// How bad it is
    pub severity: Severity,
    /// The library's explanation
    pub message: String,
}

/// Writes a design as a file with the format library alone, and says what did not reach it as stated
pub(crate) fn library_file(ir: &CadIr) -> Result<(Vec<u8>, Vec<Loss>)> {
    let mut bytes = Vec::new();
    let report = F3dCodec
        .plan(EncodeInput::new(ir, None).with_missing_states(MissingStateForm::GeometryTrue))?
        .write_to(&mut bytes)?;
    // a solid without steps comes without an account of them
    let rows = report.lowering().map_or(&[][..], |l| &l.features);
    let is_kept = |row: &&FeatureLowering| row.outcome == LoweringOutcome::Editable;
    let kept = rows.iter().filter(is_kept).count();
    ensure!(
        kept == ir.design.features.len(),
        "the format library kept {kept} of {} steps",
        ir.design.features.len()
    );
    let losses = report.losses.iter().map(|loss| Loss {
        code: loss.code.to_string(),
        severity: loss.severity,
        message: loss.message.clone(),
    });
    Ok((bytes, losses.collect()))
}
