//! One more parameter in a part gives all records after it other numbers. The writer of parts and
//! this module have to agree on them

use std::collections::BTreeSet;

use eyre::{OptionExt, Result, ensure};
use feruscad_files::parametric::{
    Depth, FirstFeature, FirstWork, Formula, HistoryMode, Key, ModelParts, Parameters,
    ParametricModel, PlannedDrillHead, PlannedFeature, PlannedGear, PlannedGearKind, PlannedLoop,
    PlannedMechanical, PlannedPart, PlannedPlane, PlannedPoint, PlannedRule, PlannedSketch,
    PlannedTooth, StepOrigin, Support, Work,
};
use feruscad_kernel::{FaceName, Tolerance, v2};

use super::super::super::super::build::states;
use super::super::super::super::recipe::Recipe;
use super::super::super::super::write::encode;
use super::super::super::super::{formula, write_part};
use super::super::super::package::Package;
use super::super::super::{item, parameter};
use super::*;

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn mm(value: f64) -> Formula {
    Formula::mm(value)
}

fn wide() -> Formula {
    Formula::of(&key("wide"))
}

fn sketch(points: &[(&str, f64, f64)], outline: PlannedLoop) -> Result<PlannedSketch> {
    let near = |&(name, x, y): &(&str, f64, f64)| PlannedPoint {
        name: key(name),
        near: v2(x * 40.0, y * 40.0),
    };
    let rule = |&(name, x, y): &(&str, f64, f64)| PlannedRule::At {
        point: key(name),
        x: wide() * x,
        y: wide() * y,
    };
    let rules = points.iter().map(rule).collect();
    let points = points.iter().map(near).collect();
    Ok(PlannedSketch::new(points, rules, outline, vec![])?)
}

fn round(x: f64, y: f64, radius: f64) -> Result<PlannedSketch> {
    let center = key("m");
    let radius = mm(radius);
    sketch(&[("m", x, y)], PlannedLoop::Circle { center, radius })
}

fn square(from: f64, to: f64) -> Result<PlannedSketch> {
    let corners = [
        ("a", from, from),
        ("b", to, from),
        ("c", to, to),
        ("d", from, to),
    ];
    sketch(
        &corners,
        PlannedLoop::Polygon(corners.map(|own| key(own.0)).to_vec()),
    )
}

fn pad(name: &str, on: PlannedPlane, sketch: PlannedSketch) -> FirstFeature {
    FirstFeature {
        name: key(name),
        work: FirstWork::Pad {
            on,
            sketch,
            height: mm(10.0),
            origin: StepOrigin::Authored,
        },
    }
}

/// Parts that together have all kinds of steps that an assembly takes
fn parts() -> Result<Vec<PlannedPart>> {
    let top = || Support::Face(FaceName::feature("stock").end());
    let steps = [
        (
            "drill",
            Work::Pocket {
                on: top(),
                sketch: round(0.25, 0.25, 2.0)?,
                depth: Depth::Drill {
                    depth: None,
                    head: PlannedDrillHead::Plain,
                },
            },
        ),
        (
            "pocket",
            Work::Pocket {
                on: top(),
                sketch: square(0.6, 0.8)?,
                depth: Depth::Blind(mm(3.0)),
            },
        ),
        (
            "boss",
            Work::Pad {
                on: top(),
                sketch: round(0.25, 0.75, 4.0)?,
                height: mm(6.0),
            },
        ),
    ];
    let steps = steps.map(|(name, work)| PlannedFeature {
        name: key(name),
        work,
        origin: StepOrigin::Authored,
    });
    let block = pad("stock", PlannedPlane::xy(), square(0.0, 1.0)?);
    let gear = PlannedMechanical::Gear(Box::new(PlannedGear {
        on: PlannedPlane::xy(),
        thickness: mm(6.0),
        tooth: PlannedTooth::new(wide() / 20.0),
        kind: PlannedGearKind::External {
            teeth: Formula::number(18.0),
            shift: Formula::number(0.0),
        },
    }));
    let teeth = FirstFeature {
        name: key("teeth"),
        work: FirstWork::Mechanical(gear),
    };
    Ok(vec![
        PlannedPart::single(key("plate"), block, steps.to_vec()),
        PlannedPart::single(key("gear"), teeth, vec![]),
    ])
}

/// The design of a file with one part
fn design(recipe: &Recipe) -> Result<Segment> {
    let written = encode(recipe, &states(recipe, Tolerance::STANDARD)?)?;
    Ok(Segment::of(&Package::read(&written.bytes)?, "Design")?.1)
}

/// How many parameters the second file has more
const MORE: u64 = 3;

/// A number that is too high to be anything else in a record
const FAR: u64 = 0x5a5a_0000;

/// The records from `first` on with numbers that grew by `by`. The numbers below `low` are 0, as they
/// do not follow the parameters. A size also has a place in the list of all sizes, which is 0 too
fn changed(of: &Segment, first: u64, by: u64, low: u64) -> Result<Vec<(String, Vec<u8>)>> {
    let links = Links::read()?;
    let by = Shift {
        records: by,
        steps: 0,
    };
    let own = of.records().iter().filter(|own| own.id >= first);
    own.map(|own| {
        let mut body = moved(&links, of, own, by)?.body;
        for at in 0..body.len().saturating_sub(7) {
            let number = Reader::at(&body, at).u64()?;
            if (FAR..low).contains(&number) {
                body[at..at + 8].fill(0);
            }
        }
        let kind = of.type_of(own).guid.as_str();
        let place = [
            (&item::OWNER, item::OWNED_SIZE),
            (&item::COUNT_OWNER, item::COUNTED_SIZE),
        ];
        if let Some(&(_, at)) = place.iter().find(|(owner, _)| owner.guid() == kind) {
            body[at + REFERENCE..at + REFERENCE + 4].fill(0);
        }
        Ok((kind.to_owned(), body))
    })
    .collect()
}

/// Compares the records of a part with those of the part with more parameters. Returns their kinds
fn compare(recipe: &Recipe) -> Result<BTreeSet<String>> {
    let first = design(recipe)?;
    let mut larger = recipe.clone();
    for number in 0..MORE {
        let one = formula::Formula::amount(1.0, formula::Kind::Length)?;
        larger.add_size(&format!("further_{number}"), one)?;
    }
    let second = design(&larger)?;
    ensure!(first.next() + MORE == second.next());

    let kind = |of: &Segment, own: &Record| of.type_of(own).guid.clone();
    let pairs = first.records().iter().zip(second.records());
    let mut others = pairs.filter(|(a, b)| kind(&first, a) != kind(&second, b));
    let start = others.next().ok_or_eyre("no number changes")?.0.id;
    let low = FAR + start + MORE;
    let own = changed(&first, start, FAR + MORE, low)?;
    let wanted = changed(&second, start + MORE, FAR, low)?;
    ensure!(own.len() == wanted.len());
    for ((kind, own), (other, wanted)) in own.iter().zip(&wanted) {
        // the next module names the sizes of a part anew
        let is_size = kind == parameter::PARAMETER;
        ensure!(kind == other && (is_size || own == wanted), "{kind}");
    }
    Ok(own
        .into_iter()
        .map(|own| group(&own.0).to_owned())
        .collect())
}

#[test]
fn numbers_change_as_the_writer_of_parts_changes_them() -> Result<()> {
    let own = ModelParts {
        parameters: Parameters::new(vec![(key("wide"), mm(40.0))])?,
        parts: parts()?,
        ..Default::default()
    };
    let rebuilt = ParametricModel::new(key("both"), own)?.rebuild()?;
    let mut seen = BTreeSet::new();
    for part in ["plate", "gear"] {
        let (_, recipe) = write_part(&rebuilt, &key(part), HistoryMode::Strict)?;
        seen.append(&mut compare(&recipe.ok_or_eyre("the part has no steps")?)?);
    }
    for kind in [
        kind::GROUP,
        kind::REGION,
        kind::HOLE,
        kind::COMBINE,
        kind::SPREAD,
        kind::POINT,
    ] {
        ensure!(seen.contains(kind), "no record of kind {kind}");
    }
    Ok(())
}
