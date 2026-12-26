//! Writes the benchmark part as Fusion files, or lists what is in such files

use std::fs;
use std::path::PathBuf;

use clap::{Parser, Subcommand};
use color_eyre::eyre::{Result, WrapErr};
use fusion_f3d_experiment::archive::{self, Contents, Priority};
use fusion_f3d_experiment::benchmark::Variant;
use fusion_f3d_experiment::lower::lower;
use mimalloc::MiMalloc;

#[global_allocator]
static GLOBAL: MiMalloc = MiMalloc;

#[derive(Parser)]
#[command(about)]
struct Args {
    #[command(subcommand)]
    task: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Write all variants of the benchmark part into a folder
    Write {
        /// The folder, which is made if it is missing
        folder: PathBuf,
    },
    /// List the features, sizes and faces of files
    Inspect {
        /// The files
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
}

fn main() -> Result<()> {
    color_eyre::install()?;
    match Args::parse().task {
        Task::Write { folder } => write_all(&folder),
        Task::Inspect { files } => inspect(&files),
    }
}

fn write_all(folder: &std::path::Path) -> Result<()> {
    fs::create_dir_all(folder)?;
    for variant in Variant::ALL {
        for (priority, ending) in [(Priority::Solid, "solid"), (Priority::Recipe, "recipe")] {
            let path = folder.join(format!("{}.{ending}.f3d", variant.name()));
            println!("== {}", path.display());
            let ir = lower(&variant.recipe()?, &variant.solid()?)?;
            let written = match archive::write(&ir, priority) {
                Ok(written) => written,
                Err(refusal) => {
                    println!("refused: {refusal:#}");
                    continue;
                }
            };
            fs::write(&path, &written.bytes).wrap_err("cannot write the file")?;
            println!(
                "{} bytes, steps {:?}",
                written.bytes.len(),
                written.outcomes
            );
            for loss in &written.losses {
                println!("  {:?} {}: {}", loss.severity, loss.code, loss.message);
            }
            let (ir, contents) = archive::read(&written.bytes)?;
            show(&contents);
            match archive::volume(&ir) {
                Ok(volume) => println!("volume {volume:.4}, by formula {:.4}", variant.volume()),
                Err(e) => println!("no volume: {e:#}"),
            }
        }
    }
    Ok(())
}

fn inspect(files: &[PathBuf]) -> Result<()> {
    for path in files {
        println!("== {}", path.display());
        match archive::read(&fs::read(path)?) {
            Ok((_, contents)) => show(&contents),
            Err(e) => println!("cannot be read: {e:#}"),
        }
    }
    Ok(())
}

fn show(contents: &Contents) {
    let Contents {
        features,
        rules,
        parameters,
        bodies,
        faces,
        cylinders,
        unread,
    } = contents;
    println!("timeline {features:?}, {rules} sketch rules");
    println!("parameters {parameters:?}");
    println!("{bodies} bodies, {faces} faces, cylinders {cylinders:?}");
    println!("not understood by the reader: {unread:?}");
}
