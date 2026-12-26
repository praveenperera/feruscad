//! Command of the trial: survey real files, and write synthetic ones

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use clap::{Parser, Subcommand};
use color_eyre::eyre::{Result, eyre};
use inventor_ipt::{
    assembly,
    bytes::{Id, hex},
    document::Container,
    edit,
    graph::Plate,
    links::Target,
    package::Identity,
    part, sab,
    solid::Prism,
    survey,
    tables::Tables,
};

const CARRIER: Id = Id::hex("5c5945f6d5113313100060a6bba647b5");

#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[derive(Parser)]
#[command(about = "Feasibility trial for native Autodesk Inventor files")]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Take each file apart to its records, build it again, and count what is known of its design records
    Survey { files: Vec<PathBuf> },
    /// Write the test plate as a part, with other sizes if asked for
    Write {
        output: PathBuf,
        /// Also write an assembly of two such plates next to it
        #[arg(long)]
        assembly: Option<PathBuf>,
        #[arg(long, default_value_t = 60.0)]
        width: f64,
        #[arg(long, default_value_t = 40.0)]
        depth: f64,
        #[arg(long, default_value_t = 12.0)]
        thickness: f64,
        #[arg(long, default_value_t = 10.0)]
        diameter: f64,
        #[arg(long, default_value_t = 3.0)]
        round: f64,
    },
    /// Change one length in a file that Inventor saved, and keep all else. The solid stays as it was
    Set {
        input: PathBuf,
        output: PathBuf,
        parameter: String,
        mm: f64,
    },
    /// Compare the unexplained bytes of the type tables of several files
    Tables { files: Vec<PathBuf> },
    /// Print the solid of a part, one record of the kernel in each line
    Kernel { file: PathBuf },
    /// Print one stream of the container in hex
    Stream { file: PathBuf, path: String },
    /// Print the records of one family of segments
    Dump {
        file: PathBuf,
        /// Such as `PmDcSegmentType`
        kind: String,
        /// Only records whose class starts with these hex digits
        #[arg(long, default_value = "")]
        class: String,
    },
}

fn main() -> Result<()> {
    color_eyre::install()?;
    match Args::parse().command {
        Command::Survey { files } => {
            for file in files {
                println!("{}", file.file_name().unwrap_or_default().to_string_lossy());
                match survey::survey(&std::fs::read(&file)?) {
                    Ok(report) => print!("{report}"),
                    Err(error) => println!("  refused: {error:#}"),
                }
            }
        }
        Command::Write {
            output,
            assembly,
            width,
            depth,
            thickness,
            diameter,
            round,
        } => {
            let hole = [width / 2.0, depth / 2.0];
            let plate = Plate {
                width,
                depth,
                thickness,
                hole,
                diameter,
                round,
            };
            let graph = plate.graph()?;
            let name = stem(&output);
            let identity = Identity::named(&name);
            std::fs::write(&output, part::write(&graph, identity, &name)?)?;
            let volume = Prism::of(&graph)?.volume();
            println!("wrote {}, volume {volume:.4} mm3", output.display());
            if let Some(file) = assembly {
                let path = output
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let stack = assembly::stack(&plate, Target { path, identity })?;
                let name = stem(&file);
                std::fs::write(&file, stack.write(Identity::named(&name), &name)?)?;
                println!("wrote {}, two of them", file.display());
            }
            println!(
                "no program of Autodesk has opened it, and these parts of a real file are missing:"
            );
            part::MISSING
                .iter()
                .for_each(|missing| println!("  {missing}"));
        }
        Command::Set {
            input,
            output,
            parameter,
            mm,
        } => std::fs::write(
            output,
            edit::set_length(&std::fs::read(input)?, &parameter, mm)?,
        )?,
        Command::Tables { files } => {
            let mut tables = Tables::default();
            for file in files {
                tables.add(&std::fs::read(file)?)?;
            }
            tables.print();
        }
        Command::Kernel { file } => kernel(&std::fs::read(file)?)?,
        Command::Stream { file, path } => {
            let container = Container::read(&std::fs::read(file)?)?;
            println!(
                "{}",
                hex(container
                    .stream(&path)
                    .ok_or_else(|| eyre!("there is no {path}"))?)
            );
        }
        Command::Dump { file, kind, class } => dump(&std::fs::read(file)?, &kind, &class)?,
    }
    Ok(())
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn kernel(file: &[u8]) -> Result<()> {
    for segment in Container::read(file)?
        .segments()?
        .iter()
        .filter(|segment| segment.kind == "PmBrepSegmentType")
    {
        for record in segment
            .bulk
            .records
            .iter()
            .filter(|record| record.id == CARRIER)
        {
            let (head, tail) = (14, record.payload.len() - 18);
            println!(
                "head {} foot {}",
                hex(&record.payload[..head + sab::FIXED_HEAD]),
                hex(&record.payload[tail..])
            );
            let tokens = sab::read(&record.payload[head + sab::FIXED_HEAD..tail])?;
            for (index, record) in tokens.split(|token| *token == sab::Token::End).enumerate() {
                println!("{index} {record:?}");
            }
        }
    }
    Ok(())
}

fn dump(file: &[u8], kind: &str, class: &str) -> Result<()> {
    for segment in Container::read(file)?
        .segments()?
        .iter()
        .filter(|segment| segment.kind == kind)
    {
        let mut classes: BTreeMap<Id, usize> = BTreeMap::new();
        for (index, record) in segment.bulk.records.iter().enumerate() {
            *classes.entry(record.id).or_default() += 1;
            if hex(&record.id.0).starts_with(class) {
                println!("{} {:?} {}", index + 1, record.id, hex(&record.payload));
            }
        }
        eprintln!(
            "{} records of {} classes",
            segment.bulk.records.len(),
            classes.len()
        );
    }
    Ok(())
}
