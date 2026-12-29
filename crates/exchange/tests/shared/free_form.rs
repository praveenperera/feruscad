use super::common::key;
use feruscad_exchange::{Format, ParametricExport, ParametricTarget, export_parametric};
use feruscad_files::parametric::{HistoryMode, Rebuilt};
use feruscad_kernel::Surface;

/// Exports the part and allows a fixed solid, or gives nothing after it checked that the Fusion
/// writer refuses a part with a free-form surface, as Fusion cannot open the stored form
pub fn export_fixed(
    built: &Rebuilt,
    (writer, format): (ParametricTarget, Format),
) -> Option<ParametricExport> {
    let topology = built.parts()[0]
        .single_body()
        .unwrap()
        .solid
        .topology()
        .unwrap();
    let is_free_form = topology
        .faces()
        .iter()
        .any(|f| f.spline().is_some() || f.surface() == Surface::Free);
    let result = export_parametric(built, &key("part"), writer, HistoryMode::AllowFixed);
    if format == Format::F3d && is_free_form {
        let Err(error) = result else {
            panic!("wrote a free-form surface that Fusion cannot open");
        };
        let error = error.to_string();
        assert!(error.contains("free-form surface, use STEP"), "{error}");
        return None;
    }
    Some(result.unwrap_or_else(|e| panic!("{writer:?}: {e}")))
}
