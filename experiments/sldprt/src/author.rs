//! Puts a plate into a seed file
//!
//! The seed gives the container signature, the document settings and the streams that nobody can write yet. The feature
//! tree is written new

use eyre::{Result, bail, ensure, eyre};

use crate::archive::{Archive, Numbers};
use crate::container::Container;
use crate::feature::{Ids, Maker, Names, Stamp, Step, Target, boss, cut_through_all, fillet};
use crate::ir::{Fillet, Measure, Plate, Sketch};
use crate::sketch::{self, Place};

const TREE: &str = "Contents/Config-0-ResolvedFeatures";
const CONFIG: &str = "Contents/Config-0";
const HEADERS: [&str; 2] = ["Header2", "Contents/Config-0-ModelHeader"];
const KEYWORDS: &str = "swXmlContents/KeyWords";
const SUMMARY: &str = "swXmlContents/Features";

/// A CC0 part with a boss and a cut, which has the same number of bodies and features as the plate
///
/// The numbers of its objects were read off once with a tracer, because nothing in the file states them
struct Seed {
    file: &'static [u8],
    classes: &'static str,
    /// Where the first feature starts in the tree
    features_at: usize,
    document: &'static str,
    planes: Stamp,
    made: Stamp,
    profile: Maker,
    boss: Maker,
    hole: Maker,
    cut: Maker,
    free_id: u32,
    /// The body after the cut and after the boss: its object, its id and its mark in the kernel's history
    after_cut: (u16, u32, u32),
    after_boss: (u16, u32, u32),
    /// A number that the body has and a fillet on it repeats
    mark: u32,
}

const fn maker(id: u32, stamp: Stamp) -> Maker {
    Maker { id, stamp }
}

fn seed() -> Seed {
    let at = |seconds: u32| Stamp::new(0x6b04_6f59 + seconds);
    Seed {
        file: include_bytes!("../seeds/cut_blind_default.SLDPRT"),
        classes: include_str!("../seeds/cut_blind_default.classes"),
        features_at: 6053,
        document: "Part22",
        planes: Stamp::new(0x6ad2_8b3a),
        made: at(0),
        profile: maker(26, at(1)),
        boss: maker(34, at(2)),
        hole: maker(35, at(3)),
        cut: maker(44, at(3)),
        free_id: 45,
        after_cut: (58, 102, 0x0d),
        after_boss: (59, 101, 0x0a),
        mark: 0x0005_c977,
    }
}

/// Reads the seed without a change
pub fn seed_container() -> Result<Container> {
    Container::read(seed().file)
}

/// Writes `plate` into the seed
///
/// The kernel body, the triangles and the previews are still those of the seed. The file asks for a rebuild instead
pub fn plate(plate: &Plate) -> Result<Container> {
    let seed = seed();
    let mut file = Container::read(seed.file)?;
    let numbers = Numbers::parse(seed.classes)?;
    let step = |(object, body, mark)| {
        numbers
            .object(object)
            .map(|object| Step { object, body, mark })
    };
    let (after_boss, after_cut) = (step(seed.after_boss)?, step(seed.after_cut)?);
    let start = file
        .stream(TREE)?
        .get(..seed.features_at)
        .ok_or_else(|| eyre!("the seed is too short"))?
        .to_vec();
    let mut tree = Archive::new(start, numbers);
    let mut ids = Ids::new(seed.free_id);
    let mut names = Names::new(seed.document, seed.made);

    let draw = |tree: &mut Archive, ids: &mut Ids, sketch: &Sketch, name, maker| {
        sketch::write(
            tree,
            ids,
            sketch,
            Place {
                name,
                maker,
                planes: seed.planes,
            },
        )
    };
    let profile = draw(&mut tree, &mut ids, &plate.profile, "Sketch1", seed.profile)?;
    let on = (&plate.profile, profile);
    boss(
        &mut tree,
        &mut ids,
        &mut names,
        on,
        plate.depth,
        seed.boss,
        after_boss,
    )?;
    let hole = draw(&mut tree, &mut ids, &plate.hole, "Sketch2", seed.hole)?;
    let target = Target {
        before: after_boss,
        after: after_cut,
        boss: seed.boss,
    };
    cut_through_all(
        &mut tree,
        &mut names,
        (&plate.hole, hole),
        plate.depth,
        seed.cut,
        target,
    )?;

    let round = match &plate.fillet {
        None => None,
        Some(round) => {
            let maker = maker(ids.take(), Stamp::new(seed.cut.stamp.unix() + 1));
            let on = (&plate.profile, round);
            let place = (seed.boss, after_cut, seed.mark);
            fillet(
                &mut tree,
                &mut ids,
                &mut names,
                on,
                plate.depth,
                maker,
                place,
            )?;
            Some((maker, round))
        }
    };

    let mut tree = tree.into_bytes();
    if round.is_some() {
        // the tree starts with the number of objects before it, and then the number of its nodes
        let nodes = tree.get(4..6).ok_or_else(|| eyre!("the tree is empty"))?;
        let nodes = u16::from_le_bytes(nodes.try_into()?) + 1;
        tree[4..6].copy_from_slice(&nodes.to_le_bytes());
    }
    file.replace(TREE, tree)?;

    let mut config = around(file.stream(CONFIG)?, plate)?;
    if let Some((maker, _)) = round {
        config = last_change(&config, seed.cut.id, seed.after_cut.1, maker.id)?;
    }
    file.replace(CONFIG, config)?;
    for name in HEADERS {
        let header = header(
            file.stream(name)?,
            &seed,
            round.map(|(maker, _)| maker),
            ids,
            plate,
        )?;
        file.replace(name, header)?;
    }
    let keywords = keywords(file.stream(KEYWORDS)?, &seed, plate, round)?;
    file.replace(KEYWORDS, keywords)?;
    let summary = file.stream(SUMMARY)?;
    let summary = swap(
        summary,
        b"swConfigurationNeedsUpdate=\"NO\"",
        b"swConfigurationNeedsUpdate=\"YES\"",
    )?;
    file.replace(SUMMARY, summary)?;
    Ok(file)
}

/// The only place of `old` in `bytes`
fn find(bytes: &[u8], old: &[u8]) -> Result<usize> {
    let mut places = bytes
        .windows(old.len())
        .enumerate()
        .filter(|(_, window)| *window == old)
        .map(|(at, _)| at);
    match (places.next(), places.next()) {
        (Some(at), None) => Ok(at),
        (None, _) => bail!("the seed has no {}", String::from_utf8_lossy(old)),
        (Some(_), Some(_)) => bail!(
            "the seed has more than one {}",
            String::from_utf8_lossy(old)
        ),
    }
}

fn swap(bytes: &[u8], old: &[u8], new: &[u8]) -> Result<Vec<u8>> {
    let at = find(bytes, old)?;
    Ok([&bytes[..at], new, &bytes[at + old.len()..]].concat())
}

fn words(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

fn text(text: &str) -> Vec<u8> {
    let mut archive = Archive::new(Vec::new(), Numbers::parse("next 1").expect("a fixed table"));
    archive.text(text);
    archive.into_bytes()
}

/// Says that `change` was the last feature that changed the body
fn last_change(config: &[u8], cut: u32, body: u32, change: u32) -> Result<Vec<u8>> {
    swap(
        config,
        &words(&[body, 0, cut, cut]),
        &words(&[body, 0, change, cut]),
    )
}

/// Brings the log of features, the next id and the box of a header up to date
fn header(
    bytes: &[u8],
    seed: &Seed,
    added: Option<Maker>,
    ids: Ids,
    plate: &Plate,
) -> Result<Vec<u8>> {
    let mut bytes = bytes.to_vec();
    let free = |id: u32| words(&[seed.planes.unix(), id]);
    let end = find(&bytes, &[text("Cut-Extrude1"), free(seed.free_id)].concat())?
        + text("Cut-Extrude1").len();
    bytes.splice(end..end + 8, free(ids.free()));

    if let Some(maker) = added {
        let list = find(&bytes, b"suObList")? + b"suObList".len();
        let count = u16::from_le_bytes(bytes[list..list + 2].try_into()?);
        bytes[list..list + 2].copy_from_slice(&(count + 1).to_le_bytes());

        // the class numbers of the log are 8 and 10 in every part, because it comes first
        let mut log = vec![0x08, 0x80, 1, 0, 0x0a, 0x80, 0, 0, 0, 0, 0, 0];
        log.extend(maker.stamp.unix().to_le_bytes());
        log.extend(text("Created"));
        log.extend(maker.id.to_le_bytes());
        log.extend(text("Fillet1"));
        bytes.splice(end..end, log);

        // the log and its entry count as two objects, so the class that is named after them moves by two
        let class =
            find(&bytes, b"moCStringHandle_c")? + b"moCStringHandle_c".len() + text("").len();
        let tag = u16::from_le_bytes(bytes[class..class + 2].try_into()?);
        ensure!(tag & 0x8000 != 0, "the header has another layout");
        bytes[class..class + 2].copy_from_slice(&(tag + 2).to_le_bytes());
    }

    around(&bytes, plate)
}

/// Puts the box of the plate in place of that of the seed: its middle, its far and near corners and its radius
fn around(bytes: &[u8], plate: &Plate) -> Result<Vec<u8>> {
    let metres = |values: &[f64]| {
        values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect::<Vec<u8>>()
    };
    let radius = |[x, y, z]: [f64; 3]| (x * x + y * y + z * z).sqrt() / 2.0;
    let old = metres(&[
        0.02,
        0.02,
        0.0,
        0.04,
        0.04,
        0.01,
        0.0,
        0.0,
        -0.01,
        radius([0.04, 0.04, 0.02]),
    ]);
    let mut far = [0.0, 0.0, plate.depth.metres()];
    for point in &plate.profile.points {
        far = [
            point[0].metres().max(far[0]),
            point[1].metres().max(far[1]),
            far[2],
        ];
    }
    let [x, y, z] = far;
    swap(
        bytes,
        &old,
        &metres(&[
            x / 2.0,
            y / 2.0,
            z / 2.0,
            x,
            y,
            z,
            0.0,
            0.0,
            0.0,
            radius(far),
        ]),
    )
}

/// Writes the features into the list that search tools read
fn keywords(
    bytes: &[u8],
    seed: &Seed,
    plate: &Plate,
    round: Option<(Maker, &Fillet)>,
) -> Result<Vec<u8>> {
    let old = std::str::from_utf8(bytes.get(1..).unwrap_or_default())?;
    let element = |start: &str, end: &str| -> Result<(usize, usize)> {
        let from = old
            .find(start)
            .ok_or_else(|| eyre!("the seed has no {start}"))?;
        let len = old[from..]
            .find(end)
            .ok_or_else(|| eyre!("the seed has no {end}"))?;
        Ok((from, from + len + end.len()))
    };
    let dimension =
        |name: &str, value: f64| format!("<Dimension Name=\"{name}\">{value}</Dimension>");
    let sketch = |maker: Maker, name: &str, sketch: &Sketch| {
        let dimensions = sketch.dimensions.iter().enumerate();
        let dimensions: String = dimensions
            .map(|(at, d)| {
                let sign = if matches!(d.measure, Measure::Diameter(_)) {
                    "&lt;MOD-DIAM&gt;"
                } else {
                    ""
                };
                format!(
                    "<Dimension Name=\"D{}\">{sign}{}</Dimension>",
                    at + 1,
                    d.value.value()
                )
            })
            .collect();
        format!(
            "<Sketch id=\"{}\" Name=\"{name}\" Dissectable=\"true\">{dimensions}</Sketch>",
            maker.id
        )
    };
    let features = format!(
        "<Extrusion id=\"{}\" Name=\"Boss-Extrude1\" Type=\"Boss-Extrude\">{}</Extrusion>\
         <Extrusion id=\"{}\" Name=\"Cut-Extrude1\" Dissectable=\"true\" DissectableChildren=\"{}\" \
         DissectableRoot=\"true\"/>{}",
        seed.boss.id,
        dimension("D1", plate.depth.value()),
        seed.cut.id,
        seed.hole.id,
        round.map_or_else(String::new, |(maker, round)| format!(
            "<Feature id=\"{}\" Name=\"Fillet1\" Type=\"Fillet\">{}</Feature>",
            maker.id,
            dimension("D1", round.radius.value())
        )),
    );
    let sketches = [
        sketch(seed.profile, "Sketch1", &plate.profile),
        sketch(seed.hole, "Sketch2", &plate.hole),
    ]
    .concat();
    let boss = element("<Extrusion id=\"34\"", "</Extrusion>")?;
    let cut = element("<Extrusion id=\"44\"", "</Extrusion>")?;
    let first = element("<Sketch id=\"26\"", "/>")?;
    let second = element("<Sketch id=\"35\"", "/>")?;
    ensure!(
        boss.1 == cut.0 && first.1 == second.0 && cut.1 <= first.0,
        "the seed lists its features another way"
    );
    let new = [
        &old[..boss.0],
        &features,
        &old[cut.1..first.0],
        &sketches,
        &old[second.1..],
    ]
    .concat();
    Ok([&bytes[..1], new.as_bytes()].concat())
}
