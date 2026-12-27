use std::{f64::consts::PI, path::Path, process::Command};

use color_eyre::{
    Result,
    eyre::{WrapErr, ensure},
};
use feruscad_files::FcstdForm;

use crate::{
    cases::Case,
    export::{Export, Format},
    score::{Brep, Oracle},
};

fn driver() -> Command {
    let mut cmd = Command::new("python3");
    cmd.arg(concat!(env!("CARGO_MANIFEST_DIR"), "/oracle.py"));
    cmd
}

pub(crate) fn preflight() -> Result<()> {
    ensure!(
        driver().status()?.success(),
        "python3 with OCP 7.9.3.1 is required"
    );
    Ok(())
}

pub(crate) fn eligible(format: Format, file: &Export) -> bool {
    match format {
        Format::Ap214 | Format::Ap242 | Format::Iges | Format::Fixed => true,
        Format::History => {
            !file.bodies.is_empty() && file.bodies.iter().all(|b| b.form() == FcstdForm::Fixed)
        }
        _ => false,
    }
}

pub(crate) fn run(
    path: &Path,
    case: &Case,
    format: Format,
    issues: &mut Vec<String>,
) -> Result<Oracle> {
    let output = driver().arg(path).arg(case.id).output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
            .lines()
            .last()
            .unwrap_or("OCP stopped")
    );
    let import: Brep =
        serde_json::from_slice(&output.stdout).wrap_err("incomplete oracle response")?;
    ensure!(
        import.solids > 0
            && import.faces > 0
            && import.bounds.len() == import.solids
            && import.edits.len() == import.solids
            && import.valid == import.volume.is_some(),
        "partial oracle result"
    );
    let fixed = matches!(format, Format::Fixed | Format::History);
    let mesh = case.shape.solid().volume() * case.places.len() as f64;
    let analytic = case.analytic.filter(|_| !fixed);
    let reference = analytic.unwrap_or(mesh);
    let relative_error = import.volume.map(|v| (v / reference - 1.).abs());
    let tolerance = if fixed || analytic.is_some() {
        1e-6
    } else {
        0.02
    };
    if relative_error.is_some_and(|error| error > tolerance) {
        issues.push("OCP volume".into());
    }
    if !import.valid {
        issues.push("OCP invalid".into());
    }
    if import.solids != case.places.len()
        || import.shells != case.places.len() + usize::from(matches!(case.id, "void" | "cavity"))
        || import.open_shells != 0
        || import.loose_faces != 0
    {
        issues.push("OCP topology".into());
    }
    if import.edge_mm > 1e-4 || import.vertex_mm > 1e-4 {
        issues.push("OCP tolerance".into());
    }
    let mut bounds_mm: f64 = 0.;
    for (part, observed) in case.occurrences()?.iter().zip(&import.bounds) {
        // embedded surfaces are local, the enclosing document places them
        let b = if fixed {
            case.shape.solid()
        } else {
            part.solid()
        }
        .bounds();
        for (a, b) in [b.low.x, b.low.y, b.low.z, b.high.x, b.high.y, b.high.z]
            .into_iter()
            .zip(observed)
        {
            bounds_mm = bounds_mm.max((a - b).abs());
        }
    }
    if bounds_mm > if fixed { 1e-5 } else { 0.05 } {
        issues.push("OCP placement".into());
    }
    for (i, result) in import.edits.iter().enumerate() {
        let Some(edit) = result else {
            issues.push(format!("OCP cut {}", i + 1));
            continue;
        };
        if edit.common <= 0. || edit.removed <= 0. || (edit.removed / edit.common - 1.).abs() > 1e-6
        {
            issues.push(format!("OCP cut balance {}", i + 1));
        }
        // revolve the square outside a quarter circle around the bore axis
        let r: f64 = 0.05;
        let added = 2. * PI * ((0.25 - r) * r * r * (1. - PI / 4.) + r * r * r / 6.);
        if edit
            .fillet_delta
            .is_none_or(|v| (v / added - 1.).abs() > 1e-4)
        {
            issues.push(format!("OCP fillet {}", i + 1));
        }
    }
    Ok(Oracle {
        import,
        reference,
        relative_error,
        bounds_mm,
    })
}
