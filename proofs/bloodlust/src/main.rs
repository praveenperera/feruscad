//! Lets Bloodlust check functions that ship, and shows that it still finds planted faults

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use clap::{Parser, Subcommand};
use color_eyre::eyre::{Result, bail, ensure};
use feruscad_bloodlust::expected::{SHIPPED, Unit, controls};
use feruscad_bloodlust::lock::Lock;
use feruscad_bloodlust::report::{Requests, Root};
use feruscad_bloodlust::stage::Stage;
use feruscad_bloodlust::tool::{Checker, Ready, Settings, Tools};
use feruscad_bloodlust::verdict::{self, Problem};
use feruscad_bloodlust::{VERSION, annotate};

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
    /// Check the contracts and the controls in a copy of the workspace
    Check(Check),
}

#[derive(clap::Args)]
struct Check {
    /// The command that the package bloodlust-checker installs
    #[arg(long, env = "BLOODLUST_CHECKER", default_value = "cargo-bloodlust")]
    checker: PathBuf,
    /// Build the checker from the history of this clone instead
    #[arg(long, env = "BLOODLUST_REPO")]
    bloodlust_repo: Option<PathBuf>,
    /// Hand every command of Cargo and the checker to this program, for example to limit its memory. The first one is the outermost
    #[arg(long)]
    wrap: Vec<PathBuf>,
    /// Most compilers at once
    #[arg(long, default_value_t = 2, value_parser = clap::value_parser!(u32).range(1..))]
    jobs: u32,
    /// Seconds that one run of the checker may take
    #[arg(long, default_value_t = 600, value_parser = clap::value_parser!(u32).range(1..))]
    timeout: u32,
    /// Keep the files of the checker in this folder
    #[arg(long)]
    out: Option<PathBuf>,
}

fn describe(root: &Root) -> String {
    if !root.faults.is_empty() {
        let faults: Vec<_> = root.faults.iter().map(ToString::to_string).collect();
        return format!("fails as planted: {}", faults.join(", "));
    }
    match root.requests {
        Requests::AtMost(n) => format!("no services, at most {n} heap requests"),
        Requests::Open if root.may_allocate => "no services, may allocate".into(),
        Requests::Open => "no services, heap requests not counted".into(),
    }
}

fn check(checker: &Ready<'_>, unit: &Unit) -> Result<Vec<(String, Problem)>> {
    println!("\n{} {}", unit.package, unit.library);
    let found = checker.inventory(unit)?;
    let differences = verdict::of_inventory(unit, &found);
    if !differences.is_empty() {
        return Ok(differences);
    }
    let roots = checker.judgement(unit)?;
    let problems = verdict::of_judgement(unit, &roots);
    let mut by_path: BTreeMap<&str, Vec<&Problem>> = BTreeMap::new();
    for (path, problem) in &problems {
        by_path.entry(path).or_default().push(problem);
    }
    for (path, root) in &roots {
        if !by_path.contains_key(path.as_str()) {
            println!("  ok    {path}: {}", describe(root));
        }
    }
    Ok(problems)
}

/// Shows that nothing but the attribute came to the crates that go into the checked libraries
fn compare_crates(tools: &Tools<'_>, stage: &Stage) -> Result<()> {
    let lock = stage.workspace().join("Cargo.lock");
    let lock = || -> Result<Lock> { Ok(Lock::read(&std::fs::read_to_string(&lock)?)?) };
    let (locked, crates) = (lock()?, tools.crates()?);
    stage.prepare()?;
    tools.lock()?;
    lock()?.only_adds_to(&locked, &SHIPPED.map(|s| s.package))?;
    let added = format!("{} v{VERSION}|contract", annotate::LIBRARY);
    for (package, now) in tools.crates()? {
        let mut expected = crates[package].clone();
        expected.insert(added.clone());
        let differences: Vec<_> = expected.symmetric_difference(&now).collect();
        ensure!(
            differences.is_empty(),
            "the copy of {package} is built from other crates: {differences:?}"
        );
    }
    println!("the copy has the same versions and features of all dependencies");
    Ok(())
}

fn run(arguments: Check) -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let settings = Settings {
        wrap: arguments.wrap,
        jobs: arguments.jobs,
        timeout: arguments.timeout,
        out: arguments.out,
    };
    let checker = match arguments.bloodlust_repo {
        Some(repository) => Checker::Repository(repository),
        None => Checker::Installed(arguments.checker),
    };
    let stage = Stage::copy_of(&root)?;
    let tools = Tools::new(&stage, &settings);
    compare_crates(&tools, &stage)?;
    let checker = tools.checker(&checker)?;
    println!("the checker is Bloodlust {VERSION}");

    let mut failures = 0;
    let units: Vec<Unit> = SHIPPED
        .iter()
        .map(|s| s.unit())
        .chain([controls()])
        .collect();
    for unit in &units {
        for (path, problem) in check(&checker, unit)? {
            println!("  WRONG {path} {problem}");
            failures += 1;
        }
    }
    stage.remove()?;
    if failures > 0 {
        bail!("{failures} results are not as expected");
    }
    let shipped: usize = SHIPPED.iter().map(|s| s.targets.len()).sum();
    let planted = controls().roots.len();
    println!(
        "\nall {shipped} functions keep their contracts, and all {planted} controls came out as expected"
    );
    Ok(())
}

fn main() -> Result<()> {
    color_eyre::install()?;
    let What::Check(arguments) = Arguments::parse().what;
    run(arguments)
}
