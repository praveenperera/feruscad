//! Record each reviewed item, including the constants that set the limits

use color_eyre::eyre::{Result, ensure};
use std::fmt::Write;
use std::fs;
use std::path::Path;

pub const FILES: &[&str] = &[
    "history.rs",
    "history/graph.rs",
    "history/graph/faces.rs",
    "history/graph/overlap.rs",
    "history/graph/planned.rs",
    "history/graph/recorded.rs",
    "history/ids.rs",
    "history/leaves.rs",
    "history/origin.rs",
    "history/parametric.rs",
    "history/parametric/advanced.rs",
    "history/parametric/assembly.rs",
    "history/parametric/assembly/couplings.rs",
    "history/parametric/assembly/nested.rs",
    "history/parametric/checks_extra.rs",
    "history/parametric/checks_extra/clearance.rs",
    "history/parametric/checks_extra/fastener.rs",
    "history/parametric/checks_extra/fits.rs",
    "history/parametric/checks_extra/look.rs",
    "history/parametric/checks_extra/nozzle.rs",
    "history/parametric/checks_extra/procedure.rs",
    "history/parametric/checks_extra/solids.rs",
    "history/parametric/choices.rs",
    "history/parametric/drawing.rs",
    "history/parametric/feature.rs",
    "history/parametric/fits.rs",
    "history/parametric/formula.rs",
    "history/parametric/frame.rs",
    "history/parametric/identity.rs",
    "history/parametric/incremental.rs",
    "history/parametric/intent.rs",
    "history/parametric/key.rs",
    "history/parametric/mechanical.rs",
    "history/parametric/mechanical/gears.rs",
    "history/parametric/motion.rs",
    "history/parametric/output.rs",
    "history/parametric/pattern.rs",
    "history/parametric/printer.rs",
    "history/parametric/profiles2d.rs",
    "history/parametric/rebuild.rs",
    "history/parametric/rename.rs",
    "history/parametric/shapes.rs",
    "history/parametric/shapes/freeform_topo.rs",
    "history/parametric/shapes/joinery.rs",
    "history/parametric/shapes/sampling.rs",
    "history/parametric/shapes/seams.rs",
    "history/parametric/shapes/solid_op.rs",
    "history/parametric/shapes/surface_detail.rs",
    "history/parametric/shapes/terms.rs",
    "history/parametric/sketch.rs",
    "history/parametric/split.rs",
    "history/parametric/split/outline.rs",
    "history/parametric/split/pins.rs",
    "history/parametric/split/touch.rs",
    "history/parametric/text_inputs.rs",
    "history/parametric/topo_ref.rs",
    "history/parametric/topo_ref/text.rs",
    "history/parametric/topo_ref/vote.rs",
    "history/similarity.rs",
    "history/sketch.rs",
    "history/sketch/freedom.rs",
    "history/sketch/rules.rs",
];

fn stamp(text: &str) -> u64 {
    let words = text.split_whitespace().flat_map(|w| w.bytes().chain(*b" "));
    words.fold(0xcbf2_9ce4_8422_2325, |n, b| {
        (n ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn unlisted(root: &Path, dir: &str) -> Result<Vec<String>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(root.join(dir))? {
        let entry = entry?;
        let name = entry.file_name();
        let path = format!("{dir}/{}", name.to_string_lossy());
        if entry.file_type()?.is_dir() {
            found.extend(unlisted(root, &path)?);
        } else if path.ends_with(".rs") && !FILES.contains(&path.as_str()) {
            found.push(path);
        }
    }
    Ok(found)
}

fn stamps(root: &Path) -> Result<String> {
    let unlisted = unlisted(root, "history")?;
    ensure!(unlisted.is_empty(), "no stamps for {unlisted:?}");
    let mut now = String::new();
    for file in FILES {
        let text = fs::read_to_string(root.join(file))?;
        // also catch changes to the types, constants and macro expansions around a function
        writeln!(now, "{file} module {:016x}", stamp(&text))?;
        let mut rest = text.as_str();
        while let Some((line, tail)) = rest.split_once('\n') {
            rest = tail;
            let Some((head, signature)) = line.split_once("fn ") else {
                continue;
            };
            if !matches!(head.trim(), "" | "pub" | "pub(super)" | "pub(crate)")
                && !head.trim().starts_with("pub(in ")
            {
                continue;
            }
            let name = signature.split(['(', '<']).next().unwrap();
            let end = format!("\n{}}}\n", " ".repeat(line.len() - line.trim_start().len()));
            let start = text.len() - tail.len() - line.len() - 1;
            let body = &text[start..];
            let Some(n) = body.find(&end) else {
                color_eyre::eyre::bail!("no end of {file} {name}")
            };
            writeln!(now, "{file} {name} {:016x}", stamp(&body[..n + end.len()]))?;
        }
    }
    Ok(now)
}

pub fn run(root: &Path, write: bool) -> Result<()> {
    let now = stamps(root)?;
    let path = super::home().join("stamps.txt");
    if write {
        fs::write(path, &now)?
    } else {
        let before = fs::read_to_string(path)?;
        if now != before {
            for line in now
                .lines()
                .filter(|line| !before.lines().any(|old| &old == line))
            {
                println!("out of date: {line}");
            }
            ensure!(now == before, "history changed, compare the proofs again");
        }
    }
    println!(
        "{} functions in {} files",
        now.lines().count() - FILES.len(),
        FILES.len()
    );
    Ok(())
}
