//! Checks what can change when a parametric design is edited

mod faults;
mod stamps;

use std::path::Path;
use std::process::{Command, Output};

use clap::{Parser, Subcommand};
use color_eyre::eyre::{Result, ensure};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[derive(Parser)]
#[command(about)]
struct Arguments {
    #[command(subcommand)]
    what: What,
}

#[derive(Subcommand)]
enum What {
    /// Compare the reviewed functions with the current source
    Stamps {
        /// Record the current source after review
        #[arg(long)]
        write: bool,
    },
    /// Check the Lean models and audit their axioms
    Lean,
    /// Check every bounded decision
    Kani,
    /// Make each decision fail in a private copy
    Faults,
}

fn home() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn output(command: &mut Command) -> Result<(bool, String)> {
    let Output {
        status,
        stdout,
        stderr,
    } = command.output()?;
    Ok((
        status.success(),
        format!(
            "{}\n{}",
            String::from_utf8(stdout)?,
            String::from_utf8(stderr)?
        ),
    ))
}

fn kani(root: &Path, names: &[&str]) -> Result<(bool, String)> {
    let mut command = Command::new("cargo");
    command
        .current_dir(home().join("kani"))
        .env("HISTORY_SOURCE", root)
        .args(["kani", "--lib"]);
    for name in names {
        command.args(["--harness", name]);
    }
    output(&mut command)
}

fn check_kani(root: &Path) -> Result<()> {
    let mut names = faults::harnesses();
    let (ok, text) = kani(root, &[])?;
    let mut proven = Vec::new();
    for result in text.split("Checking harness ").skip(1) {
        let name = result.lines().next().unwrap().trim_end_matches('.');
        let passed = result.contains("VERIFICATION:- SUCCESSFUL");
        println!("{name} {}", if passed { "proven" } else { "FAILED" });
        if passed {
            proven.push(name.rsplit("::").next().unwrap());
        }
    }
    names.sort_unstable();
    proven.sort_unstable();
    ensure!(
        ok && proven == names,
        "expected {names:?}, proved {proven:?}\n{text}"
    );
    println!("{} proofs", proven.len());
    Ok(())
}

fn lean() -> Result<()> {
    let done = Command::new("lake")
        .current_dir(home().join("lean"))
        .arg("build")
        .status()?;
    ensure!(done.success(), "Lean build failed");
    Ok(())
}

fn main() -> Result<()> {
    color_eyre::install()?;
    let root = home().join("../../crates/files/src").canonicalize()?;
    let what = Arguments::parse().what;
    if let What::Stamps { write } = what {
        return stamps::run(&root, write);
    }
    stamps::run(&root, false)?;
    match what {
        What::Lean => lean(),
        What::Kani => check_kani(&root),
        What::Faults => {
            lean()?;
            check_kani(&root)?;
            faults::run(&root)
        }
        What::Stamps { .. } => unreachable!(),
    }
}
