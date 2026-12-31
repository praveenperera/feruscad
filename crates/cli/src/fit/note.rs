//! What `check` and `ready` say about fits that nobody measured

use feruscad::{Design, Fit, PrinterSource};

use super::LOG;
use crate::printer::{Chosen, nearest};

/// One line for a design whose fits take a gap that is only a default, or that has a log of trials near
/// its printer profile. None for a design without a fit that the printer decides
pub fn note(design: &Design, chosen: &Chosen) -> Option<String> {
    let classes = || design.fits().iter().filter_map(|own| own.class());
    let is_default = |class: Fit| {
        let name = format!("fits_mm.{class}");
        let mut settings = chosen.printer.settings().into_iter();
        settings.any(|own| own.name == name && own.source == PrinterSource::Default)
    };
    let mut unmeasured: Vec<_> = Fit::ALL
        .into_iter()
        .filter(|class| classes().any(|own| own == *class) && is_default(*class))
        .map(Fit::as_str)
        .collect();
    unmeasured.dedup();
    let log = chosen
        .file()
        .and_then(|own| own.parent())
        .and_then(|folder| nearest(folder, LOG));
    match (log, classes().next()) {
        (Some(log), Some(_)) => Some(format!(
            "{} has fits that somebody tried. `feruscad fit query` says which gap they support for your size",
            log.display()
        )),
        (None, _) if !unmeasured.is_empty() => Some(format!(
            "nobody measured the gap for {} on this printer. `feruscad fit coupon` prints one to try, and `feruscad fit query` answers from what you record",
            unmeasured.join(" and ")
        )),
        _ => None,
    }
}
