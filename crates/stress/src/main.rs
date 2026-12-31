//! `stress`, which runs whole families of hard cases

use std::collections::BTreeMap;
use std::fmt::Arguments;
use std::fs::{create_dir_all, read_to_string, write};
use std::io::{Write as _, stdout};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use eyre::{Result, bail};
use feruscad_kernel::{FileError, Solid};
use feruscad_stress::arrays::{Array, array_judge};
use feruscad_stress::broken::{BrokenVerdict, Damage, broken_judge};
use feruscad_stress::cases::{Case, Family};
use feruscad_stress::chains::{chain_judge, line_judge};
use feruscad_stress::cuts::{
    CutTimes, cut_judge, large_ball, large_lattice, part_of_off, time_cuts,
};
use feruscad_stress::digest::{
    digest_any_shells, digest_array, digest_broken, digest_chain, digest_edges, digest_edited,
    digest_features, digest_file, digest_flat, digest_found, digest_frame, digest_free,
    digest_grip, digest_grown, digest_inlay, digest_laid, digest_machined, digest_made,
    digest_mixed, digest_nozzle, digest_of, digest_pair, digest_parts, digest_picture,
    digest_printing, digest_repeated, digest_shells, digest_sizes, digest_skin, digest_steps,
    digest_stored, digest_stretched, digest_swept, digest_texture, digest_thinned, digest_trimmed,
    digest_walls, digest_wire,
};
use feruscad_stress::drawings::{Flat, flat_judge};
use feruscad_stress::edges::family::Edges;
use feruscad_stress::edges::verdict::EdgeVerdict;
use feruscad_stress::edited::{Edited, EditedVerdict, edited_judge};
use feruscad_stress::exact::{exact_judge, save_exact};
use feruscad_stress::frames::{Framed, frame_judge};
use feruscad_stress::free::{Free, free_judge};
use feruscad_stress::grown::{Grown, grown_judge};
use feruscad_stress::hostile::judge::HostileVerdict;
use feruscad_stress::hostile::recipes::{Hostile, Recipe};
use feruscad_stress::judge::judge;
use feruscad_stress::known::{Known, known_judge};
use feruscad_stress::laid::{LaidPart, laid_judge};
use feruscad_stress::machined::Machined;
use feruscad_stress::mechanisms::Mechanism;
use feruscad_stress::pictures::{Pictured, picture_judge};
use feruscad_stress::repeated::{Repeated, repeat_judge};
use feruscad_stress::shells::family::Shells;
use feruscad_stress::shells::judge::{WallCalls, WallVerdict, shell_judge};
use feruscad_stress::shown::shown_judge;
use feruscad_stress::skins::{Host, SkinRun, SkinVerdict, TextureRun};
use feruscad_stress::stops::{Task as LongTask, stop_early, tasks};
use feruscad_stress::stored::Digits;
use feruscad_stress::stretched::{Stretched, stretch_judge};
use feruscad_stress::swept::Swept;
use feruscad_stress::swept::judge::{SweptVerdict, swept_judge};
use feruscad_stress::swept::made::Made;
use feruscad_stress::thinned::{Thinned, ThinnedVerdict, thinned_judge};
use feruscad_stress::trimmed::{Trimmed, trimmed_judge};
use feruscad_stress::written::{Written, file_judge};
use mimalloc::MiMalloc;
use rayon::prelude::*;

#[global_allocator]
static ALLOCATOR: MiMalloc = MiMalloc;

const USAGE: &str = "usage: stress pairs FAMILY|all FIRST_SEED COUNT           the three Booleans of pairs of solids
       stress chains FAMILY|all FIRST_SEED COUNT          runs of Booleans, each with and without what the kernel leaves out
       stress hostile FAMILY|all FIRST_SEED COUNT         runs of Booleans on hostile shapes, judged with whole numbers of any length
       stress arrays FAMILY|all FIRST_SEED COUNT          parts of many steps with an exact volume, area and number of shells
       stress drawings FAMILY|all FIRST_SEED COUNT        Booleans, offsets and cut corners of flat drawings
       stress edges FAMILY|all FIRST_SEED COUNT           rounds and flats against their exact surfaces
       stress skins FAMILY|all FIRST_SEED COUNT           details on random round walls, drawings that fall onto balls, and lines on faces
       stress textures FAMILY|all FIRST_SEED COUNT        textures on random round walls, whole turned faces and free surfaces
       stress fields FAMILY|all FIRST_SEED COUNT          offsets, lattices, sweeps, repairs and blends from a grid
       stress free FAMILY|all FIRST_SEED COUNT            walls, blocks and filled solids from free surfaces, patches, lofts and sweeps
       stress trimmed FAMILY|all FIRST_SEED COUNT         bodies of exact surfaces that are cut out along edges
       stress repeated FAMILY|all FIRST_SEED COUNT        parts in rows, grids and circles, and with their mirror image
       stress stretched FAMILY|all FIRST_SEED COUNT       parts that get longer or shorter where they run straight
       stress frames FAMILY|all FIRST_SEED COUNT          round bars between random points, some of them trimmed
       stress laid FAMILY|all FIRST_SEED COUNT            parts laid on the bed in every way, and which way prints best
       stress features FAMILY|all FIRST_SEED COUNT        what the finder says about parts with known holes, slots and steps
       stress pictures FAMILY|all FIRST_SEED COUNT        pictures of two solids against rays through all of their triangles
       stress edits FAMILY|all FIRST_SEED COUNT           features and faces of parts that move or get another size, drills, pockets and roofs
       stress shells any|exact FAMILY|all FIRST_SEED COUNT walls and offsets, measured from the faces of the part
       stress sweeps FAMILY|all FIRST_SEED COUNT          sweeps, tubes, lofts, springs and pipes with a known shape and wall
       stress shown FAMILY|all FIRST_SEED COUNT           surfaces found in files against those the part was made with
       stress exact FAMILY|all FIRST_SEED COUNT           STEP files with exact round faces against the surfaces of the part
       stress save exact FAMILY|all FIRST_SEED COUNT FOLDER  those files, and what each has to hold in facts.txt
       stress broken DAMAGE|all FIRST_SEED COUNT          repairs of damaged parts against the sound ones
       stress simplify FAMILY|gaps|all FIRST_SEED COUNT   solids with fewer triangles against what they were
       stress files FORMAT|all FIRST_SEED COUNT           files of other programs, one in four whole and the others damaged
       stress mechanisms FAMILY|all FIRST_SEED COUNT      assemblies, mates, gears and movements against known places and shapes
       stress save FORMAT|all FIRST_SEED COUNT FOLDER     the files of these seeds, for another program to read
       stress cuts PART COUNT                             pits in a large part, each with and without what the kernel leaves out
       stress time cuts PART COUNT RUNS                   how long the same pits take one after the other and at once
       stress stops NAME|all TRIES                        how soon long work ends after another thread asks it to
       stress digest pairs|chains|parts|sizes|features|machined|edits|stored|found|broken|simplify|arrays|drawings|skins|wires|grips|inlays|textures|nozzles|fields|free|trimmed|stretched|repeated|frames|laid|printing|walls|edges|shells|any-shells|sweeps|made|steps|files|mechanisms|pictures FAMILY|all FIRST_SEED COUNT   a line for each seed that changes with any bit
A PART is `ball TRIANGLES`, `lattice TRIANGLES` or `file FILE.off`
The exit status is 0 when nothing is wrong, 1 when something is and 2 for a wrong command line";

/// How many faulty seeds of a family get a line of their own
const SHOWN: usize = 12;

/// How many random places a result is compared at
const HOSTILE_PLACES: usize = 400;

/// Cells of a grid along the longest side of a solid that gets fewer triangles
const THINNED_CELLS: u64 = 24;

/// How far a face of a part of many steps moves at least before it counts as moved, in mm. Rounding
/// alone stays far below this
const MOVED: f64 = 1e-7;

/// The seeds of a run
#[derive(Clone, Copy)]
struct Seeds {
    first: u64,
    count: u64,
}

impl Seeds {
    fn parse(first: &str, count: &str) -> Option<Self> {
        Some(Self {
            first: first.parse().ok()?,
            count: count.parse().ok()?,
        })
    }

    /// Does one job for each seed on all threads. The answers are in the order of the seeds
    fn each<T: Send>(self, job: impl Fn(u64) -> T + Sync) -> Vec<(u64, T)> {
        let seeds: Vec<u64> = (self.first..self.first + self.count).collect();
        seeds
            .into_par_iter()
            .with_max_len(1)
            .map(|seed| (seed, job(seed)))
            .collect()
    }
}

/// The families of a name, or nothing for a name that no family has
fn families<F: Copy>(all: &[F], name: &str, name_of: impl Fn(F) -> &'static str) -> Option<Vec<F>> {
    let found: Vec<F> = all
        .iter()
        .copied()
        .filter(|&f| name == "all" || name_of(f) == name)
        .collect();
    (!found.is_empty()).then_some(found)
}

/// Judges the seeds of families that are already chosen. Returns the number of faulty seeds
type Campaign = Box<dyn FnOnce(Seeds) -> Result<usize>>;

/// What to do
enum Command {
    Families(Campaign, Seeds),
    /// Writes the files of seeds into a folder
    Save {
        formats: Vec<Written>,
        seeds: Seeds,
        folder: PathBuf,
    },
    SaveExact {
        families: Vec<Machined>,
        seeds: Seeds,
        folder: PathBuf,
    },
    Cuts {
        part: LargePart,
        count: u32,
    },
    Time {
        part: LargePart,
        count: u32,
        runs: u32,
    },
    /// Of the tasks whose names hold a word
    Stops {
        name: String,
        tries: u32,
    },
}

/// What many small cuts go into
enum LargePart {
    /// With about so many triangles
    Ball(f64),
    /// With about so many triangles
    Lattice(f64),
    /// From an OFF file
    File(PathBuf),
}

impl LargePart {
    fn parse(kind: &str, what: &str) -> Option<Self> {
        let triangles = || what.parse::<u32>().ok().map(f64::from);
        Some(match kind {
            "ball" => Self::Ball(triangles()?),
            "lattice" => Self::Lattice(triangles()?),
            "file" => Self::File(what.into()),
            _ => return None,
        })
    }

    fn name(&self) -> &'static str {
        match self {
            Self::Ball(_) => "ball",
            Self::Lattice(_) => "lattice",
            Self::File(_) => "part from a file",
        }
    }

    fn make(&self) -> Result<Solid> {
        Ok(match self {
            Self::Ball(triangles) => large_ball(*triangles)?,
            Self::Lattice(triangles) => large_lattice(*triangles)?,
            Self::File(path) => part_of_off(&read_to_string(path)?)?,
        })
    }
}

fn parse(args: &[String]) -> Option<Command> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    Some(match *words.as_slice() {
        ["save", "exact", name, first, count, folder] => Command::SaveExact {
            families: families(&Machined::ALL, name, Machined::name)?,
            seeds: Seeds::parse(first, count)?,
            folder: folder.into(),
        },
        ["save", name, first, count, folder] => Command::Save {
            formats: families(&Written::ALL, name, Written::name)?,
            seeds: Seeds::parse(first, count)?,
            folder: folder.into(),
        },
        ["cuts", kind, part, count] => Command::Cuts {
            part: LargePart::parse(kind, part)?,
            count: count.parse().ok()?,
        },
        ["time", "cuts", kind, part, count, runs] => Command::Time {
            part: LargePart::parse(kind, part)?,
            count: count.parse().ok()?,
            runs: runs.parse().ok()?,
        },
        ["stops", name, tries] => Command::Stops {
            name: name.to_owned(),
            tries: tries.parse().ok()?,
        },
        ["digest", what, name, first, count] => {
            Command::Families(digest_named(what, name)?, Seeds::parse(first, count)?)
        }
        ["shells", calls, name, first, count] => {
            let calls = WallCalls::named(calls)?;
            let judge = move |f, seeds| shell_campaign(f, calls, seeds);
            let campaign = judged(name, &Shells::ALL, Shells::name, judge)?;
            Command::Families(campaign, Seeds::parse(first, count)?)
        }
        [what, name, first, count] => {
            Command::Families(campaign_named(what, name)?, Seeds::parse(first, count)?)
        }
        _ => return None,
    })
}

fn campaign_named(what: &str, name: &str) -> Option<Campaign> {
    match what {
        "pairs" => judged(name, &Family::ALL, Family::name, pair_campaign),
        "hostile" => judged(name, &Hostile::ALL, Hostile::name, hostile_campaign),
        "chains" => judged(name, &Family::ALL, Family::name, chain_campaign),
        "arrays" => judged(name, &Array::ALL, Array::name, array_campaign),
        "drawings" => judged(name, &Flat::ALL, Flat::name, drawing_campaign),
        "edges" => judged(name, &Edges::ALL, Edges::name, edge_campaign),
        "skins" => judged(name, &SkinRun::ALL, SkinRun::name, |f, seeds| {
            skin_campaign(f.name(), |seed| f.judge(seed), seeds)
        }),
        "textures" => judged(name, &TextureRun::ALL, TextureRun::name, |f, seeds| {
            skin_campaign(f.name(), |seed| f.judge(seed), seeds)
        }),
        "fields" => judged(name, &Grown::ALL, Grown::name, field_campaign),
        "free" => judged(name, &Free::ALL, Free::name, free_campaign),
        "pictures" => judged(name, &Pictured::ALL, Pictured::name, picture_campaign),
        "trimmed" => judged(name, &Trimmed::ALL, Trimmed::name, trimmed_campaign),
        "stretched" => judged(name, &Stretched::ALL, Stretched::name, stretch_campaign),
        "repeated" => judged(name, &Repeated::ALL, Repeated::name, repeat_campaign),
        "frames" => judged(name, &Framed::ALL, Framed::name, frame_campaign),
        "laid" => judged(name, &LaidPart::ALL, LaidPart::name, laid_campaign),
        "features" => judged(name, &Known::ALL, Known::name, feature_campaign),
        "sweeps" => judged(name, &Swept::ALL, Swept::name, swept_campaign),
        "edits" => judged(name, &Edited::ALL, Edited::name, edit_campaign),
        "shown" => judged(name, &Machined::ALL, Machined::name, shown_campaign),
        "exact" => judged(name, &Machined::ALL, Machined::name, exact_campaign),
        "broken" => judged(name, &Damage::ALL, Damage::name, broken_campaign),
        "simplify" => judged(name, &Thinned::all(), Thinned::name, thinned_campaign),
        "files" => judged(name, &Written::ALL, Written::name, file_campaign),
        "mechanisms" => judged(name, &Mechanism::ALL, Mechanism::name, mechanism_campaign),
        _ => None,
    }
}

fn digest_named(what: &str, name: &str) -> Option<Campaign> {
    match (what, name) {
        ("inlays", "all") => digests(name, &[()], |()| "inlay", |(), seed| digest_inlay(seed)),
        ("shells", "mixed") => digests(name, &[()], |()| "mixed", |(), seed| digest_mixed(seed)),
        ("pairs", _) => digests(name, &Family::ALL, Family::name, digest_pair),
        ("chains", _) => digests(name, &Family::ALL, Family::name, digest_chain),
        ("parts", _) => digests(name, &Family::ALL, Family::name, digest_parts),
        ("sizes", _) => digests(name, &Family::ALL, Family::name, digest_sizes),
        ("walls", _) => digests(name, &Family::ALL, Family::name, digest_walls),
        ("steps", _) => digests(name, &Family::ALL, Family::name, digest_steps),
        ("features", _) => digests(name, &Family::ALL, Family::name, digest_features),
        ("stored", _) => digests(name, &Family::ALL, Family::name, digest_stored),
        ("printing", _) => digests(name, &Family::ALL, Family::name, digest_printing),
        ("machined", _) => digests(name, &Machined::ALL, Machined::name, digest_machined),
        ("found", _) => digests(name, &Machined::ALL, Machined::name, digest_found),
        ("edits", _) => digests(name, &Edited::ALL, Edited::name, digest_edited),
        ("broken", _) => digests(name, &Damage::ALL, Damage::name, digest_broken),
        ("simplify", _) => digests(name, &Thinned::all(), Thinned::name, digest_thinned),
        ("arrays", _) => digests(name, &Array::ALL, Array::name, digest_array),
        ("drawings", _) => digests(name, &Flat::ALL, Flat::name, digest_flat),
        ("nozzles", _) => digests(name, &Flat::ALL, Flat::name, digest_nozzle),
        ("edges", _) => digests(name, &Edges::ALL, Edges::name, digest_edges),
        ("skins", _) => digests(name, &Host::ALL, Host::name, digest_skin),
        ("grips", _) => digests(name, &Host::ALL, Host::name, digest_grip),
        ("wires", _) => digests(name, &Host::ALL, Host::name, digest_wire),
        ("textures", _) => digests(name, &TextureRun::ALL, TextureRun::name, digest_texture),
        ("fields", _) => digests(name, &Grown::ALL, Grown::name, digest_grown),
        ("shells", _) => digests(name, &Shells::ALL, Shells::name, digest_shells),
        ("any-shells", _) => digests(name, &Shells::ALL, Shells::name, digest_any_shells),
        ("made", _) => digests(name, &Made::ALL, Made::name, digest_made),
        ("sweeps", _) => digests(name, &Swept::ALL, Swept::name, digest_swept),
        ("free", _) => digests(name, &Free::ALL, Free::name, digest_free),
        ("pictures", _) => digests(name, &Pictured::ALL, Pictured::name, digest_picture),
        ("trimmed", _) => digests(name, &Trimmed::ALL, Trimmed::name, digest_trimmed),
        ("stretched", _) => digests(name, &Stretched::ALL, Stretched::name, digest_stretched),
        ("repeated", _) => digests(name, &Repeated::ALL, Repeated::name, digest_repeated),
        ("frames", _) => digests(name, &Framed::ALL, Framed::name, digest_frame),
        ("laid", _) => digests(name, &LaidPart::ALL, LaidPart::name, digest_laid),
        ("files", _) => digests(name, &Written::ALL, Written::name, digest_file),
        ("mechanisms", _) => digests(name, &Mechanism::ALL, Mechanism::name, Mechanism::digest),
        _ => None,
    }
}

/// Judges every family of a name
fn judged<F: Copy + 'static>(
    name: &str,
    all: &[F],
    name_of: fn(F) -> &'static str,
    judge: impl Fn(F, Seeds) -> Result<usize> + 'static,
) -> Option<Campaign> {
    let found = families(all, name, name_of)?;
    Some(Box::new(move |seeds| {
        found.into_iter().map(|f| judge(f, seeds)).sum()
    }))
}

/// Writes a line for each seed of every family of a name. None of them is faulty
fn digests<F: Copy + Sync + 'static>(
    name: &str,
    all: &[F],
    name_of: fn(F) -> &'static str,
    digest: impl Fn(F, u64) -> String + Sync + 'static,
) -> Option<Campaign> {
    judged(name, all, name_of, move |f, seeds| {
        let mut out = stdout().lock();
        for (seed, line) in seeds.each(|seed| digest(f, seed)) {
            writeln!(out, "{} {seed} {line}", name_of(f))?;
        }
        Ok(0)
    })
}

/// What the judge says about the seeds of one family
struct Verdicts<V> {
    name: &'static str,
    seeds: Seeds,
    /// Without the seeds that no case could be built from
    built: Vec<(u64, V)>,
}

impl<V: Send> Verdicts<V> {
    fn of(name: &'static str, seeds: Seeds, judge: impl Fn(u64) -> Option<V> + Sync) -> Self {
        let built = seeds
            .each(judge)
            .into_iter()
            .filter_map(|(seed, v)| Some((seed, v?)))
            .collect();
        Self { name, seeds, built }
    }

    fn unbuilt(&self) -> u64 {
        self.seeds.count - self.built.len() as u64
    }

    fn each(&self) -> impl Iterator<Item = &V> {
        self.built.iter().map(|(_, v)| v)
    }

    fn sum(&self, of: fn(&V) -> usize) -> usize {
        self.each().map(of).sum()
    }

    fn count(&self, is: fn(&V) -> bool) -> usize {
        self.each().filter(|v| is(v)).count()
    }

    fn most(&self, of: fn(&V) -> f64) -> f64 {
        self.each().map(of).fold(0.0, f64::max)
    }

    /// Writes what there is to say about the first seeds. Returns the number of seeds with something to say
    fn show(&self, say: impl Fn(&V) -> Option<String>) -> Result<usize> {
        let mut out = stdout().lock();
        let mut count = 0;
        for (seed, said) in self.built.iter().filter_map(|(s, v)| Some((s, say(v)?))) {
            if count < SHOWN {
                writeln!(out, "  {} {seed}{said}", self.name)?;
            }
            count += 1;
        }
        Ok(count)
    }

    /// Writes the faults of the first faulty seeds behind a separator. Returns the number of faulty seeds
    fn faulty(&self, separator: &str, faults: fn(&V) -> &[String]) -> Result<usize> {
        self.show(|v| match faults(v) {
            [] => None,
            faults => Some(format!("{separator}{}", faults.join(", "))),
        })
    }

    /// Writes the first lines of all seeds, each behind a separator. Returns the number of lines
    fn lines(&self, most: usize, separator: &str, lines: fn(&V) -> &[String]) -> Result<usize> {
        let mut out = stdout().lock();
        let all = self
            .built
            .iter()
            .flat_map(|(seed, v)| lines(v).iter().map(move |line| (seed, line)));
        for (seed, line) in all.take(most) {
            writeln!(out, "  {} {seed}{separator}{line}", self.name)?;
        }
        Ok(self.each().map(|v| lines(v).len()).sum())
    }

    /// Writes the last line of the family
    fn close(&self, summary: Arguments) -> Result<()> {
        Ok(writeln!(stdout().lock(), "{}: {summary}", self.name)?)
    }
}

fn pair_campaign(family: Family, seeds: Seeds) -> Result<usize> {
    let all = Verdicts::of(family.name(), seeds, |seed| {
        Some(judge(&Case::build(family, seed).ok()?, seed))
    });
    let misnamed = all.show(|v| (v.misnamed > 0).then(|| " wrong face number".to_owned()))?;
    let bad = all.show(|v| {
        let faults = v
            .faults
            .iter()
            .map(|(made, fault)| format!(" {made}:{fault:?}"));
        (!v.faults.is_empty()).then(|| faults.collect())
    })?;
    all.close(format_args!(
        "{} cases, {bad} faulty, {} refused, {} too thin for a file, {} not built, {} points checked, {} results touch themselves, {misnamed} with a wrong face number in {} spots, the others {:.6} mm off at most",
        seeds.count,
        all.count(|v| v.refused > 0),
        all.count(|v| v.too_thin > 0),
        all.unbuilt(),
        all.sum(|v| v.samples),
        all.sum(|v| v.touching),
        all.sum(|v| v.named),
        all.most(|v| v.astray),
    ))?;
    Ok(bad)
}

fn hostile_campaign(family: Hostile, seeds: Seeds) -> Result<usize> {
    let all = Verdicts::of(family.name(), seeds, |seed| {
        let recipe = Recipe::build(family, seed).ok()?;
        Some(recipe.judged(seed, HOSTILE_PLACES))
    });
    let show = |what: &str, of: fn(&HostileVerdict) -> f64| -> Result<()> {
        let mut rows: Vec<(f64, u64)> = all
            .built
            .iter()
            .map(|(seed, v)| (of(v), *seed))
            .filter(|r| r.0 > 0.0)
            .collect();
        rows.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut out = stdout().lock();
        write!(out, "  {} {what} in {}:", all.name, rows.len())?;
        for (x, seed) in rows.iter().take(SHOWN) {
            write!(out, " {x:.2e} ({seed})")?;
        }
        Ok(writeln!(out)?)
    };
    show("astray", HostileVerdict::astray_by)?;
    show("crossed", HostileVerdict::crossed_by)?;
    show("crossing known", |v| one_if(v.is_crossing_known))?;
    show("open", |v| one_if(v.open))?;
    show("zero edge", |v| one_if(v.zero_edge))?;
    show("refused", |v| {
        v.refused.map_or(0.0, |(step, _)| 1.0 + step as f64)
    })?;
    show("volume", |v| v.volume_off.map_or(0.0, f64::abs))?;
    show("misnamed", |v| v.misnamed.map_or(0.0, |(off, _)| off))?;
    show("stray corner", |v| v.stray_corner)?;
    show("touches in file", |v| {
        one_if(v.unfiled == Some(FileError::TouchingSurfaces))
    })?;
    show("too thin for a file", |v| one_if(v.is_too_thin()))?;
    show("a STEP file alone", |v| one_if(v.is_step_alone))?;
    show("faults in file", |v| v.faults.len() as f64)?;
    show("file without solid", |v| one_if(v.unsolid.is_some()))?;
    show("folded in file", |v| v.folded_in_file)?;
    show("books", |v| v.books_off)?;
    show("swapped", |v| v.swapped_off)?;
    show("wrong", |v| one_if(v.is_wrong()))?;
    show("unanswered", |v| one_if(v.is_unanswered()))?;
    let bad = all.count(|v| v.is_wrong() || v.is_unanswered());
    all.close(format_args!(
        "{} recipes, {} not built, {bad} wrong or unanswered, {} steps, {} places, {} triangles",
        seeds.count,
        all.unbuilt(),
        all.sum(|v| v.steps),
        all.sum(|v| v.places),
        all.sum(|v| v.named),
    ))?;
    Ok(bad)
}

fn one_if(is_so: bool) -> f64 {
    f64::from(u8::from(is_so))
}

fn chain_campaign(family: Family, seeds: Seeds) -> Result<usize> {
    let all = Verdicts::of(family.name(), seeds, |seed| {
        let mut v = chain_judge(family, seed);
        v.add(line_judge(family, seed));
        Some(v)
    });
    let bad = all.faulty(" ", |v| &v.faults)?;
    all.close(format_args!(
        "{} parts in {} steps, {} kept, {} refused, {bad} different",
        seeds.count,
        all.sum(|v| v.steps),
        all.sum(|v| v.kept),
        all.sum(|v| v.refused),
    ))?;
    Ok(bad)
}

fn array_campaign(family: Array, seeds: Seeds) -> Result<usize> {
    let all = Verdicts::of(family.name(), seeds, |seed| Some(array_judge(family, seed)));
    let refused = all.show(|v| v.refused.then(|| " refused".to_owned()))?;
    let bad = all.faulty(" ", |v| &v.faults)?;
    all.close(format_args!(
        "{} parts in {} steps, {bad} wrong, {refused} refused, shells counted on {}, {} with a face that moved, {:.6} mm at most",
        seeds.count,
        all.sum(|v| v.steps),
        all.count(|v| v.counted),
        all.count(|v| v.moved > MOVED),
        all.most(|v| v.moved),
    ))?;
    Ok(bad)
}

fn drawing_campaign(family: Flat, seeds: Seeds) -> Result<usize> {
    let all = Verdicts::of(family.name(), seeds, |seed| Some(flat_judge(family, seed)));
    let bad = all.lines(30, ": ", |v| &v.faults)?;
    all.close(format_args!(
        "{} cases, {bad} faults, {} results refused, {} points checked, {} solids",
        seeds.count,
        all.sum(|v| v.refused.len()),
        all.sum(|v| v.samples),
        all.sum(|v| v.solids),
    ))?;
    Ok(bad)
}

fn edge_campaign(family: Edges, seeds: Seeds) -> Result<usize> {
    let built = seeds
        .each(|seed| family.judge(seed))
        .into_iter()
        .map(|(seed, v)| Ok((seed, v?)))
        .collect::<Result<_>>()?;
    let all = Verdicts::<EdgeVerdict> {
        name: family.name(),
        seeds,
        built,
    };
    let bad = all.lines(SHOWN, ": ", |v| &v.wrong)?;
    all.close(format_args!(
        "{} right, {bad} wrong, {} refused, of which {} name a size that was tried, {} places looked for, {:.6} mm off at most",
        all.sum(|v| v.right),
        all.sum(|v| v.refused),
        all.sum(|v| v.named),
        all.sum(|v| v.places),
        all.most(|v| v.off),
    ))?;
    Ok(bad)
}

fn skin_campaign(
    name: &'static str,
    judge: impl Fn(u64) -> SkinVerdict + Sync,
    seeds: Seeds,
) -> Result<usize> {
    let all = Verdicts::of(name, seeds, |seed| Some(judge(seed)));
    let bad = all.faulty(": ", |v| &v.faults)?;
    all.close(format_args!(
        "{} cases, {bad} faults, {} refused, {} solids",
        seeds.count,
        all.count(|v| v.refused.is_some()),
        all.count(|v| v.is_built),
    ))?;
    Ok(bad)
}

fn field_campaign(family: Grown, seeds: Seeds) -> Result<usize> {
    let all = Verdicts::of(family.name(), seeds, |seed| grown_judge(family, seed));
    let bad = all.show(|v| (!v.faults.is_empty()).then(|| format!(" {:?}", v.faults)))?;
    all.close(format_args!(
        "{} seeds, {} not built, {} parts, {bad} seeds wrong, {} too thin for the cells, {} with nothing left, {} refused, {} too thin for a file, {} points checked, {:.2} of the error used",
        seeds.count,
        all.unbuilt(),
        all.sum(|v| v.made),
        all.sum(|v| v.too_thin),
        all.sum(|v| v.nothing),
        all.sum(|v| v.refused),
        all.sum(|v| v.no_file),
        all.sum(|v| v.samples),
        all.most(|v| v.worst),
    ))?;
    Ok(bad)
}

fn free_campaign(family: Free, seeds: Seeds) -> Result<usize> {
    let all = Verdicts::of(family.name(), seeds, |seed| Some(free_judge(family, seed)));
    let bad = all.faulty(": ", |v| &v.faults)?;
    all.close(format_args!(
        "{} surfaces, {} not built, {bad} wrong, {} solids, {} of them too thin for a file, {} refused, {} places compared, {} without a side",
        seeds.count,
        all.count(|v| v.is_unbuilt),
        all.sum(|v| v.solids),
        all.sum(|v| v.no_file),
        all.sum(|v| v.refused),
        all.sum(|v| v.samples),
        all.sum(|v| v.unclear),
    ))?;
    Ok(bad)
}

fn picture_campaign(family: Pictured, seeds: Seeds) -> Result<usize> {
    let all = Verdicts::of(family.name(), seeds, |seed| {
        Some(picture_judge(family, seed))
    });
    let bad = all.faulty(": ", |v| &v.faults)?;
    all.close(format_args!(
        "{} pictures, {} not built, {} refused, {bad} wrong, {} pixels compared, {} without a solid, {} of a cut, {} at an edge",
        seeds.count,
        all.count(|v| v.is_unbuilt),
        all.count(|v| v.is_refused),
        all.sum(|v| v.pixels),
        all.sum(|v| v.empty),
        all.sum(|v| v.cut),
        all.sum(|v| v.unclear),
    ))?;
    Ok(bad)
}

fn stretch_campaign(family: Stretched, seeds: Seeds) -> Result<usize> {
    let all = Verdicts::of(family.name(), seeds, |seed| {
        Some(stretch_judge(family, seed))
    });
    let bad = all.faulty(": ", |v| &v.faults)?;
    all.close(format_args!(
        "{} parts, {bad} wrong, {} solids, {} refused, {} that no file holds, {} places compared",
        seeds.count,
        all.sum(|v| v.solids),
        all.sum(|v| v.refused),
        all.sum(|v| v.no_file),
        all.sum(|v| v.samples),
    ))?;
    Ok(bad)
}

fn repeat_campaign(family: Repeated, seeds: Seeds) -> Result<usize> {
    let all = Verdicts::of(family.name(), seeds, |seed| {
        Some(repeat_judge(family, seed))
    });
    let bad = all.faulty(": ", |v| &v.faults)?;
    all.close(format_args!(
        "{} parts, {bad} wrong, {} not built, {} refused, {} that no file holds, {} places compared",
        seeds.count,
        all.count(|v| v.is_unbuilt),
        all.count(|v| v.is_refused),
        all.count(|v| v.has_no_file),
        all.sum(|v| v.samples),
    ))?;
    Ok(bad)
}

fn frame_campaign(family: Framed, seeds: Seeds) -> Result<usize> {
    let all = Verdicts::of(family.name(), seeds, |seed| Some(frame_judge(family, seed)));
    let bad = all.faulty(": ", |v| &v.faults)?;
    all.close(format_args!(
        "{} frames, {bad} wrong, {} solids, {} refused, {} that no file holds, {} places compared",
        seeds.count,
        all.count(|v| v.is_solid),
        all.count(|v| v.is_refused),
        all.count(|v| v.has_no_file),
        all.sum(|v| v.samples),
    ))?;
    Ok(bad)
}

fn laid_campaign(family: LaidPart, seeds: Seeds) -> Result<usize> {
    let all = Verdicts::of(family.name(), seeds, |seed| Some(laid_judge(family, seed)));
    let bad = all.faulty(": ", |v| &v.faults)?;
    all.close(format_args!(
        "{} parts, {bad} wrong, {} not made, {} better another way up, {} ways compared",
        seeds.count,
        all.count(|v| v.is_refused),
        all.count(|v| v.gain.is_some()),
        all.sum(|v| v.ways),
    ))?;
    Ok(bad)
}

fn trimmed_campaign(family: Trimmed, seeds: Seeds) -> Result<usize> {
    let all = Verdicts::of(family.name(), seeds, |seed| {
        Some(trimmed_judge(family, seed))
    });
    let bad = all.faulty(": ", |v| &v.faults)?;
    all.close(format_args!(
        "{} bodies, {} not built, {bad} wrong, {} solids, {} refused, {} places compared",
        seeds.count,
        all.count(|v| v.is_unbuilt),
        all.count(|v| v.is_solid),
        all.count(|v| v.is_refused),
        all.sum(|v| v.samples),
    ))?;
    Ok(bad)
}

fn feature_campaign(family: Known, seeds: Seeds) -> Result<usize> {
    let all = Verdicts::of(family.name(), seeds, |seed| {
        known_judge(family, seed)
            .inspect_err(|e| eprintln!("{seed} {e}"))
            .ok()
    });
    let bad = all.faulty(" ", |v| &v.faults)?;
    all.close(format_args!(
        "{} parts, {} not built, {} features, {bad} parts wrong",
        seeds.count,
        all.unbuilt(),
        all.sum(|v| v.features),
    ))?;
    Ok(bad)
}

fn edit_campaign(family: Edited, seeds: Seeds) -> Result<usize> {
    let name = family.name();
    let verdicts = seeds.each(|seed| edited_judge(family, seed));
    let mut out = stdout().lock();
    let (mut unbuilt, mut samples, mut one_way, mut bad) = (0, 0, 0, 0);
    // the reasons without their numbers, the most frequent first
    let mut reasons: BTreeMap<String, (usize, u64)> = BTreeMap::new();
    for (seed, verdict) in &verdicts {
        match verdict {
            EditedVerdict::Unbuilt => unbuilt += 1,
            EditedVerdict::Refused(why) => {
                let said = why.rsplit(": ").next().unwrap_or(why);
                let text = said.split(", near").next().unwrap_or(said).to_owned();
                reasons.entry(text).or_insert((0, *seed)).0 += 1;
            }
            EditedVerdict::Judged(found) => {
                samples += found.samples;
                one_way += usize::from(found.is_one_way);
                if !found.faults.is_empty() {
                    bad += 1;
                    if bad <= SHOWN {
                        writeln!(out, "  {name} {seed} wrong: {}", found.faults.join(", "))?;
                    }
                }
            }
        }
    }
    let refused: usize = reasons.values().map(|(count, _)| count).sum();
    let mut reasons: Vec<_> = reasons.into_iter().collect();
    reasons.sort_by_key(|(_, (count, _))| std::cmp::Reverse(*count));
    for (why, (count, seed)) in reasons.iter().take(SHOWN) {
        writeln!(out, "  {name} {seed} and {} more refused: {why}", count - 1)?;
    }
    writeln!(
        out,
        "{name}: {} edits, {unbuilt} not built, {refused} refused, {bad} wrong, {samples} points compared, {one_way} with no way back",
        seeds.count,
    )?;
    Ok(bad)
}

fn shell_campaign(family: Shells, calls: WallCalls, seeds: Seeds) -> Result<usize> {
    let all = Verdicts::of(family.name(), seeds, |seed| {
        Some(shell_judge(family, calls, seed))
    });
    let bad = all.lines(SHOWN, " wrong: ", |v| &v.wrong)?;
    let refused = all.lines(SHOWN, " refused: ", |v| &v.refused)?;
    all.close(format_args!(
        "{} right, {bad} wrong, {refused} refused, {} from a grid, {} seeds without a shape, {} places looked at, {:.2} of the error used",
        all.sum(|v| v.right),
        all.sum(|v| v.on_grid),
        all.count(WallVerdict::is_empty),
        all.sum(|v| v.spots),
        all.most(|v| v.share),
    ))?;
    Ok(bad)
}

fn swept_campaign(family: Swept, seeds: Seeds) -> Result<usize> {
    let name = family.name();
    let verdicts = seeds.each(|seed| swept_judge(family, seed));
    let mut out = stdout().lock();
    let (mut right, mut refused, mut bad) = (0, 0, 0);
    for (seed, verdict) in &verdicts {
        let (count, how, why) = match verdict {
            SweptVerdict::Right => {
                right += 1;
                continue;
            }
            SweptVerdict::Refused(why) => (&mut refused, "refused", why),
            SweptVerdict::Wrong(why) => (&mut bad, "wrong", why),
        };
        *count += 1;
        if *count <= SHOWN {
            writeln!(out, "  {name} {seed} {how}: {why}")?;
        }
    }
    writeln!(out, "{name}: {right} right, {bad} wrong, {refused} refused")?;
    Ok(bad)
}

fn shown_campaign(family: Machined, seeds: Seeds) -> Result<usize> {
    let kinds = [
        ("binary", Digits::Binary),
        ("4 decimals", Digits::Decimal(4)),
        ("3 decimals", Digits::Decimal(3)),
    ];
    let judge = |(file, digits)| {
        let name = family.name();
        let all = Verdicts::of(name, seeds, |seed| shown_judge(family, seed, digits).ok());
        let bad = all.faulty(&format!(" {file} "), |v| &v.faults)?;
        all.faulty(&format!(" {file} missed "), |v| &v.missed)?;
        writeln!(
            stdout().lock(),
            "{name}, {file}: {} parts, {} are no solids, {} round faces, {} missed, {} alike, {bad} parts wrong",
            seeds.count,
            all.unbuilt(),
            all.sum(|v| v.faces),
            all.sum(|v| v.missed.len()),
            all.sum(|v| v.alike),
        )?;
        Ok(bad)
    };
    kinds.into_iter().map(judge).sum()
}

fn exact_campaign(family: Machined, seeds: Seeds) -> Result<usize> {
    let all = Verdicts::of(family.name(), seeds, |seed| exact_judge(family, seed).ok());
    let bad = all.faulty(" ", |v| &v.faults)?;
    let plain = all.show(|v| {
        let round = v.facets + v.exact;
        (v.facets > 0).then(|| format!(" {} of {round} round faces are facets", v.facets))
    })?;
    all.close(format_args!(
        "{} parts, {} not built, {} too thin for a file, {} not read again, {} exact round faces, {} as facets in {plain} parts, {} faces over drawn curves, {:.1e} mm off their surface at most, {:.4} mm between the solids at most, {bad} parts wrong",
        seeds.count,
        all.unbuilt(),
        all.count(|v| v.too_thin),
        all.count(|v| v.unread),
        all.sum(|v| v.exact),
        all.sum(|v| v.facets),
        all.sum(|v| v.drawn),
        all.most(|v| v.off),
        all.most(|v| v.away),
    ))?;
    Ok(bad)
}

fn broken_campaign(damage: Damage, seeds: Seeds) -> Result<usize> {
    let name = damage.name();
    let mut out = stdout().lock();
    let (mut right, mut doubted, mut untold, mut bad, mut built) = (0, 0, 0, 0, 0);
    let mut refused: BTreeMap<String, usize> = BTreeMap::new();
    for (seed, v) in seeds.each(|seed| broken_judge(damage, seed).ok()) {
        built += usize::from(v.is_some());
        match v {
            None => {}
            Some(BrokenVerdict::Right) => right += 1,
            Some(BrokenVerdict::Doubted) => doubted += 1,
            Some(BrokenVerdict::Untold) => untold += 1,
            Some(BrokenVerdict::Refused(kind)) => {
                let word = format!("{kind:?}");
                let word = word.split([' ', '(']).next().unwrap_or_default();
                *refused.entry(word.into()).or_default() += 1;
            }
            Some(BrokenVerdict::Wrong(fault)) => {
                bad += 1;
                if bad <= SHOWN {
                    writeln!(out, "  {name} {seed} {fault}")?;
                }
            }
        }
    }
    let reasons = refused.iter().map(|(word, n)| format!(" {word} {n}"));
    writeln!(
        out,
        "{name}: {built} parts, {right} right, {doubted} within their doubt, {untold} that nothing tells, {bad} wrong, {} refused{}",
        refused.values().sum::<usize>(),
        reasons.collect::<String>(),
    )?;
    Ok(bad)
}

fn thinned_campaign(kind: Thinned, seeds: Seeds) -> Result<usize> {
    let name = kind.name();
    let mut out = stdout().lock();
    let (mut solids, mut before, mut gone, mut refused, mut bad) = (0, 0, 0, 0, 0);
    let judged = seeds.each(|seed| {
        let parts = kind.solids(seed, THINNED_CELLS);
        let judged = parts.iter().map(|p| {
            let heading = format!("{} within {}", p.label, p.within);
            (heading, p.solid.triangle_count(), thinned_judge(p))
        });
        judged.collect::<Vec<_>>()
    });
    for (seed, parts) in &judged {
        for (heading, triangles, verdict) in parts {
            solids += 1;
            before += triangles;
            let fault = match verdict {
                ThinnedVerdict::Right { gone: n } => {
                    gone += n;
                    continue;
                }
                ThinnedVerdict::Refused(kind) => {
                    refused += 1;
                    format!("refused: {kind}")
                }
                ThinnedVerdict::Wrong(fault) => {
                    bad += 1;
                    fault.clone()
                }
            };
            if bad + refused <= SHOWN {
                writeln!(out, "  {name} {seed} {heading}: {fault}")?;
            }
        }
    }
    writeln!(
        out,
        "{name}: {solids} solids, {gone} of {before} triangles gone, {bad} wrong, {refused} refused",
    )?;
    Ok(bad)
}

fn file_campaign(format: Written, seeds: Seeds) -> Result<usize> {
    let all = Verdicts::of(format.name(), seeds, |seed| Some(file_judge(format, seed)));
    let bad = all.show(|v| v.fault.as_ref().map(|fault| format!(" {fault}")))?;
    all.close(format_args!(
        "{} files, {bad} wrong, {} refused",
        seeds.count,
        all.count(|v| v.is_refused),
    ))?;
    Ok(bad)
}

fn mechanism_campaign(family: Mechanism, seeds: Seeds) -> Result<usize> {
    let all = Verdicts::of(family.name(), seeds, |seed| Some(family.judge(seed)));
    let bad = all.faulty(": ", |v| &v.faults)?;
    all.close(format_args!(
        "{} cases, {bad} wrong, {} refused, {} things compared",
        seeds.count,
        all.count(|v| v.refused.is_some()),
        all.sum(|v| v.compared),
    ))?;
    Ok(bad)
}

fn save(formats: &[Written], seeds: Seeds, folder: &Path) -> Result<()> {
    create_dir_all(folder)?;
    for &format in formats {
        for (seed, bytes) in seeds.each(|seed| format.sample(seed).bytes) {
            write(folder.join(format!("{}-{seed}", format.name())), bytes)?;
        }
    }
    Ok(())
}

fn save_exact_files(families: &[Machined], seeds: Seeds, folder: &Path) -> Result<()> {
    create_dir_all(folder)?;
    let mut facts = String::new();
    for &family in families {
        for (_, line) in seeds.each(|seed| save_exact(family, seed, folder)) {
            if let Some(line) = line? {
                facts.push_str(&line);
                facts.push('\n');
            }
        }
    }
    Ok(write(folder.join("facts.txt"), facts)?)
}

fn cut_campaign(part: &LargePart, count: u32) -> Result<usize> {
    let whole = part.make()?;
    let v = cut_judge(&whole, count)?;
    let mut out = stdout().lock();
    for f in &v.faults {
        writeln!(out, "  {f}")?;
    }
    writeln!(
        out,
        "{} of {} triangles: {} cuts, {} refused, {} different",
        part.name(),
        whole.triangle_count(),
        v.steps,
        v.refused,
        v.faults.len(),
    )?;
    Ok(v.faults.len())
}

fn time_campaign(part: &LargePart, count: u32, runs: u32) -> Result<()> {
    let whole = part.make()?;
    let mut out = stdout().lock();
    for _ in 0..runs {
        let CutTimes { steps, at_once } = time_cuts(&whole, count)?;
        writeln!(
            out,
            "{} triangles, {count} cuts: {} us in steps, {} us at once, {} {}",
            whole.triangle_count(),
            steps.0.as_micros(),
            at_once.0.as_micros(),
            digest_of(&steps.1),
            digest_of(&at_once.1),
        )?;
    }
    Ok(())
}

/// Tells for every task how long it takes, and how long it goes on at most after a question to stop
fn stop_campaign(name: &str, tries: u32) -> Result<()> {
    let is_wanted = |t: &&LongTask| name == "all" || t.name.contains(name);
    for task in tasks().filter(is_wanted) {
        let stops = stop_early(task, tries)?;
        println!(
            "{}: {} ms, stopped {} times of {tries}, at most {:.1} ms late, after {:.0} % of the work",
            task.name,
            stops.whole.as_millis(),
            stops.met,
            stops.latest.as_secs_f64() * 1e3,
            stops.asked * 100.0,
        );
    }
    Ok(())
}

fn main() -> Result<ExitCode> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let bad = match parse(&args) {
        None => {
            eprintln!("{USAGE}");
            return Ok(ExitCode::from(2));
        }
        Some(Command::Cuts { part, count }) => cut_campaign(&part, count)?,
        Some(Command::Time { part, count, runs }) => {
            time_campaign(&part, count, runs)?;
            0
        }
        Some(Command::SaveExact {
            families,
            seeds,
            folder,
        }) => {
            save_exact_files(&families, seeds, &folder)?;
            0
        }
        Some(Command::Stops { name, tries }) => {
            stop_campaign(&name, tries)?;
            0
        }
        Some(Command::Save {
            formats,
            seeds,
            folder,
        }) => {
            save(&formats, seeds, &folder)?;
            0
        }
        Some(Command::Families(campaign, seeds)) => {
            if seeds.first.checked_add(seeds.count).is_none() {
                bail!("the last seed is beyond 64 bits");
            }
            campaign(seeds)?
        }
    };
    Ok(ExitCode::from(u8::from(bad > 0)))
}
