//! Designs that the writer of parts makes for tests

use eyre::{OptionExt, Result};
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
use super::super::super::super::write_part;
use super::super::super::package::Package;
use super::super::super::segment::Segment;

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
pub fn design(recipe: &Recipe) -> Result<Segment> {
    let written = encode(recipe, &states(recipe, Tolerance::STANDARD)?)?;
    Ok(Segment::of(&Package::read(&written.bytes)?, "Design")?.1)
}

/// What the writer writes for one of the parts, which are `plate` and `gear`
pub fn recipe(part: &str) -> Result<Recipe> {
    let own = ModelParts {
        parameters: Parameters::new(vec![(key("wide"), mm(40.0))])?,
        parts: parts()?,
        ..Default::default()
    };
    let rebuilt = ParametricModel::new(key("both"), own)?.rebuild()?;
    let (_, recipe) = write_part(&rebuilt, &key(part), None, HistoryMode::Strict)?;
    recipe.ok_or_eyre("the part has no steps")
}
