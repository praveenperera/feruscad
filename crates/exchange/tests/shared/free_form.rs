use super::common::key;
use feruscad_exchange::{Format, ParametricExport, ParametricTarget, export_parametric};
use feruscad_files::parametric::{HistoryMode, Rebuilt};

/// Exports the part and allows a fixed solid, also with free-form surfaces
pub fn export_fixed(
    built: &Rebuilt,
    (writer, format): (ParametricTarget, Format),
) -> ParametricExport {
    export_parametric(built, &key("part"), writer, HistoryMode::AllowFixed)
        .unwrap_or_else(|e| panic!("{writer:?} as {format:?}: {e}"))
}
