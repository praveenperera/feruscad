//! Compares the writer with the bytes that SOLIDWORKS wrote for the same sketch and boss

use eyre::{Result, eyre};
use sldprt_trial::archive::{Archive, Numbers};
use sldprt_trial::author::plate;
use sldprt_trial::container::Container;
use sldprt_trial::feature::{Ids, Maker, Names, Stamp, Step, boss};
use sldprt_trial::ir::{
    Curve, CurveId, Dimension, Measure, Millimetres, Plate, PointId, Relation, Sketch,
};
use sldprt_trial::sketch::{self, Place};

const TREE: &str = "Contents/Config-0-ResolvedFeatures";

/// Where three of the point records start in the native sketch, and where the last one ends
const ORIGIN: usize = 6339;
const SECOND_SEAM: usize = 6796;
const SECOND_SEAM_END: usize = 6948;

/// Runs of different bytes, as places in the native stream
fn differences(native: &[u8], ours: &[u8], start: usize) -> Vec<(usize, Vec<u8>, Vec<u8>)> {
    let mut runs: Vec<(usize, Vec<u8>, Vec<u8>)> = Vec::new();
    for (at, (a, b)) in native
        .iter()
        .zip(ours)
        .enumerate()
        .filter(|(_, (a, b))| a != b)
    {
        match runs
            .last_mut()
            .filter(|run| run.0 + run.1.len() == start + at)
        {
            Some(run) => {
                run.1.push(*a);
                run.2.push(*b);
            }
            None => runs.push((start + at, vec![*a], vec![*b])),
        }
    }
    runs
}

fn mm(value: f64) -> Result<Millimetres> {
    Millimetres::new(value)
}

#[test]
fn a_sketch_of_two_circles_has_the_native_bytes() -> Result<()> {
    let file = Container::read(include_bytes!("../seeds/sketch_concentric_ring.SLDPRT"))?;
    let native = file.stream(TREE)?;
    let range = 5823..11429;
    let numbers = Numbers::parse(include_str!("../seeds/sketch_concentric_ring.classes"))?;
    let metres = |at: usize| -> Result<Millimetres> {
        let bytes = native
            .get(at..at + 8)
            .ok_or_else(|| eyre!("the seed is too short"))?;
        mm(f64::from_le_bytes(bytes.try_into()?) * 1000.0)
    };
    let zero = mm(0.0)?;
    let centre = PointId(0);
    let circle = |start| Curve::Circle {
        centre,
        start: PointId(start),
    };
    let diameter = |curve, value| Dimension {
        measure: Measure::Diameter(CurveId(curve)),
        value,
    };
    let sketch = Sketch {
        points: vec![
            [zero, zero],
            [metres(6248)?, metres(6256)?],
            [metres(6872)?, metres(6880)?],
        ],
        curves: vec![circle(1), circle(2)],
        relations: vec![Relation::AtOrigin(centre)],
        dimensions: vec![diameter(0, mm(10.0)?), diameter(1, mm(20.0)?)],
    };
    let mut archive = Archive::new(native[..range.start].to_vec(), numbers);
    let maker = Maker {
        id: 26,
        stamp: Stamp::new(0x6b00_78bb),
    };
    let place = Place {
        name: "Sketch1",
        maker,
        planes: Stamp::new(0x6ad2_8b3a),
    };
    sketch::write(&mut archive, &mut Ids::new(27), &sketch, place)?;
    let ours = archive.into_bytes();

    // SOLIDWORKS made the origin's record before the second seam, and this writer puts it last
    let mut same_order = native[range.clone()].to_vec();
    let (origin, seam, end) = (
        ORIGIN - range.start,
        SECOND_SEAM - range.start,
        SECOND_SEAM_END - range.start,
    );
    same_order[origin..end].rotate_left(seam - origin);
    let runs = differences(&same_order, &ours[range.start..], range.start);
    assert_eq!(ours.len(), range.end);
    // counts and clocks of the session that made the seed
    let session = [5907, 5996, 6716, 11413];
    // the order of the points: records 1 to 4, then the handles to the second seam and to the origin
    let order = [6036, 6178, 6345, 6497, 7150, 7152, 7615];
    // where the person who made the seed dragged the two labels
    let first = [8143, 8151, 8159, 8453, 8461, 8477, 8485, 8647, 8655];
    let second = [9719, 9727, 9735, 10004, 10012, 10028, 10036, 10198, 10206];
    // SOLIDWORKS left four letters of old memory here
    let memory = [9129, 10658];
    let mut expected: Vec<usize> = [&session[..], &order, &first, &second, &memory].concat();
    expected.sort_unstable();
    assert_eq!(runs.iter().map(|run| run.0).collect::<Vec<_>>(), expected);
    Ok(())
}

#[test]
fn a_boss_has_the_native_bytes() -> Result<()> {
    let file = Container::read(include_bytes!("../seeds/plane_front_blind.SLDPRT"))?;
    let native = file.stream(TREE)?;
    let start = 12407;
    let numbers = Numbers::parse(include_str!("../seeds/plane_front_blind.boss.classes"))?;
    let step = Step {
        object: numbers.object(58)?,
        body: 101,
        mark: 5,
    };
    let drawn = numbers.object(183)?;
    let mut archive = Archive::new(native[..start].to_vec(), numbers);
    let mut names = Names::new("Part1", Stamp::new(0x6b00_7518));
    let maker = Maker {
        id: 36,
        stamp: Stamp::new(0x6b00_76eb),
    };
    let sketch = Sketch::rectangle(mm(20.0)?, mm(10.0)?);
    boss(
        &mut archive,
        &mut Ids::new(31),
        &mut names,
        (&sketch, drawn),
        mm(10.0)?,
        maker,
        step,
    )?;
    let ours = archive.into_bytes();
    let runs = differences(&native[start..], &ours[start..], start);
    assert_eq!(ours.len(), native.len());
    // the revision, the part of a second in the clock, and the number of the display
    assert_eq!(
        runs.iter()
            .map(|run| (run.0, run.1.len()))
            .collect::<Vec<_>>(),
        [(12500, 1), (12589, 3), (13594, 1)]
    );
    Ok(())
}

/// How long a feature is from its class to the class of the next one, or to the end
fn length(tree: &[u8], class: &str, next: &str) -> Result<usize> {
    let find = |class: &str| {
        let name = class.as_bytes();
        tree.windows(name.len())
            .position(|window| window == name)
            .ok_or_else(|| eyre!("the tree has no {class}"))
    };
    Ok(find(next)? - find(class)?)
}

#[test]
fn a_through_cut_has_the_native_length() -> Result<()> {
    let file = plate(&Plate::benchmark())?;
    // six cubes with one round hole, made with SOLIDWORKS 2022, all have a cut of this length. Their licence doesn't
    // allow a copy here, and a box or a face name of the wrong form changes the length
    assert_eq!(length(file.stream(TREE)?, "moICE_c", "Fillet_c")?, 1177);
    Ok(())
}
