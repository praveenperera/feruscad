mod cases;
mod drawing;
mod exchange;
mod export;
mod oracle;
mod read;
mod score;

use cases::Case;
use clap::Parser;
use color_eyre::{Result, eyre::ensure};
use export::{Export, Format};
use score::{Card, Source, Written};
use std::{collections::BTreeMap, fs, path::PathBuf, process::Command};

#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[derive(Parser)]
struct Options {
    #[arg(long, default_value = "_scratch/format-fidelity")]
    out: PathBuf,
    #[arg(long)]
    compare: Option<PathBuf>,
    #[arg(long)]
    ocp: bool,
    #[arg(long)]
    cadmpeg: bool,
}

fn main() -> Result<()> {
    color_eyre::install()?;
    let options = Options::parse();
    if options.ocp {
        oracle::preflight()?;
    }
    let baseline = options
        .compare
        .as_ref()
        .map(|p| -> Result<Card> { Ok(serde_json::from_slice(&fs::read(p)?)?) })
        .transpose()?;
    fs::create_dir_all(options.out.join("files"))?;
    let card = options.run()?;
    let differences = baseline
        .map(|old| card.compare(&old))
        .transpose()?
        .unwrap_or_default();
    fs::write(
        options.out.join("scorecard.json"),
        serde_json::to_vec_pretty(&card)?,
    )?;
    fs::write(options.out.join("scorecard.md"), card.markdown())?;
    println!("{} rows in {}", card.rows.len(), options.out.display());
    ensure!(
        differences.is_empty(),
        "regressions\n{}",
        differences.join("\n")
    );
    Ok(())
}

impl Options {
    fn run(&self) -> Result<Card> {
        let mut card = Card {
            version: 1,
            sources: BTreeMap::new(),
            rows: BTreeMap::new(),
        };
        for case in cases::solids()? {
            let s = case.shape.solid();
            card.sources.insert(
                case.id.into(),
                Source {
                    mesh: s.volume() * case.places.len() as f64,
                    analytic: case.analytic,
                    triangles: s.triangle_count() * case.places.len(),
                    occurrences: case.places.len(),
                    colors: read::Paint::of(&case.shape),
                },
            );
            for format in Format::SOLIDS {
                self.direct(&mut card, Some(&case), format, export::write(&case, format))?;
            }
        }
        for format in [Format::Dxf, Format::Svg] {
            self.direct(
                &mut card,
                None,
                format,
                drawing::write(format).map(|bytes| Export {
                    bytes,
                    ..Default::default()
                }),
            )?;
        }
        Ok(card)
    }

    fn direct(
        &self,
        card: &mut Card,
        case: Option<&Case>,
        format: Format,
        output: Result<Export>,
    ) -> Result<()> {
        let id = format!("{}/{}", case.map_or("panel", |c| c.id), format.id());
        let file = match output {
            Ok(f) => f,
            Err(e) => {
                card.rows.insert(id, Err(e.to_string()));
                return Ok(());
            }
        };
        self.record(card, case, format, &id, &file, None)?;
        let targets: &[Format] = match format {
            Format::Ap214 | Format::Ap242 => &[Format::Glb, Format::Stl],
            Format::Dxf => &[Format::Svg],
            Format::Svg => &[Format::Dxf],
            _ => &[],
        };
        for &target in targets {
            let mut source = &file;
            let mut converted;
            let mut route = id.clone();
            let mut from = format;
            let steps = if case.is_none() {
                vec![target, format]
            } else {
                vec![target]
            };
            for step in steps {
                route.push_str(&format!("-to-{}", step.id()));
                let mut issues = Vec::new();
                let mut evidence = Vec::new();
                let name = format!("source.{}", from.extension());
                match exchange::convert(
                    &name,
                    &source.bytes,
                    step,
                    case.is_some_and(|c| c.shape.color().is_some()),
                    &mut issues,
                    &mut evidence,
                ) {
                    Err(e) => {
                        card.rows.insert(route, Err(e.to_string()));
                        break;
                    }
                    Ok(bytes) => {
                        converted = Export {
                            bytes,
                            ..Default::default()
                        }
                    }
                }
                self.record(
                    card,
                    case,
                    step,
                    &route,
                    &converted,
                    Some((issues, evidence)),
                )?;
                from = step;
                source = &converted;
            }
        }
        Ok(())
    }

    fn record(
        &self,
        card: &mut Card,
        case: Option<&Case>,
        format: Format,
        id: &str,
        file: &Export,
        conversion: Option<(Vec<String>, Vec<exchange::Evidence>)>,
    ) -> Result<()> {
        let path =
            self.out
                .join("files")
                .join(format!("{}.{}", id.replace('/', "_"), format.extension()));
        fs::write(&path, &file.bytes)?;
        let converted = conversion.is_some();
        let (mut issues, transfers) = conversion.unwrap_or_default();
        let readback = match case {
            Some(case) => read::check(case, format, file, converted, &mut issues),
            None => drawing::check(format, &file.bytes, &mut issues),
        }
        .map_err(|e| e.to_string());
        if converted {
            exchange::audit_readback(format, &transfers, &mut issues);
        }
        let cadmpeg = if self.cadmpeg {
            let probe = Command::new("cadmpeg").arg("check").arg(&path).output()?;
            let message = String::from_utf8_lossy(&probe.stderr);
            Some(
                if probe.status.success() {
                    "passed"
                } else if message.contains("unrecognized format for") {
                    "unsupported format"
                } else {
                    "check failed"
                }
                .to_owned(),
            )
        } else {
            None
        };
        let ocp = case
            .filter(|_| self.ocp && oracle::eligible(format, file))
            .map(|case| oracle::run(&path, case, format, &mut issues).map_err(|e| e.to_string()));
        issues.sort();
        issues.dedup();
        let row = Written {
            bytes: file.bytes.len(),
            faces: file.faces,
            faceted_patches: file.facets,
            readback,
            issues,
            transfers,
            ocp,
            cadmpeg,
        };
        ensure!(
            card.rows.insert(id.to_owned(), Ok(row)).is_none(),
            "duplicate case {id}"
        );
        Ok(())
    }
}
