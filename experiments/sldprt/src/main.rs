//! Writes the files that a person with SOLIDWORKS can open one after another

use std::path::{Path, PathBuf};

use eyre::{Result, WrapErr, eyre};
use mimalloc::MiMalloc;
use sldprt_trial::author::{plate, seed_container};
use sldprt_trial::container::Padding;
use sldprt_trial::ir::Plate;

#[global_allocator]
static ALLOCATOR: MiMalloc = MiMalloc;

fn main() -> Result<()> {
    let dir = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or_else(|| eyre!("usage: sldprt-trial DIRECTORY"))?;
    std::fs::create_dir_all(&dir).wrap_err_with(|| format!("could not make {}", dir.display()))?;
    let full = Plate::benchmark();
    let hole = Plate {
        fillet: None,
        ..full.clone()
    };
    let seed = seed_container()?;
    save(&dir, "0-seed-repacked.SLDPRT", &seed.write(Padding::Keep)?)?;
    save(
        &dir,
        "1-seed-without-padding.SLDPRT",
        &seed.write(Padding::Drop)?,
    )?;
    save(
        &dir,
        "2-plate-hole.SLDPRT",
        &plate(&hole)?.write(Padding::Keep)?,
    )?;
    save(
        &dir,
        "3-plate-hole-fillet.SLDPRT",
        &plate(&full)?.write(Padding::Keep)?,
    )?;
    save(
        &dir,
        "4-other-sizes.SLDPRT",
        &plate(&Plate::second())?.write(Padding::Keep)?,
    )?;
    Ok(())
}

fn save(dir: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let path = dir.join(name);
    std::fs::write(&path, bytes).wrap_err_with(|| format!("could not write {}", path.display()))?;
    println!("{} {} bytes", path.display(), bytes.len());
    Ok(())
}
