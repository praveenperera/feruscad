//! The solid with straight walls between two parallel sketches
//!
//! The engine turns each region to where it fits best to the one before, so a wall goes from a curve
//! to the one that the engine gave it and not always to the one with the same number

use eyre::{OptionExt, Result, ensure};
use feruscad_kernel::{
    Drawing, FaceId, FaceName, LoftOptions, Plane, PlaneName, Solid, Tolerance, V3,
};

use super::super::recipe::{Curve, CurveId, Recipe, Sketch, SketchId, Stated};
use super::{END, FIRST_WALL, MadeBy, Numbered, SPECK, START, pocket_loop, profile};

/// The solid between two sketches with a name on each face, and what made it. The walls have the
/// order of the curves around the first sketch
pub(super) fn lofted(
    recipe: &Recipe,
    sections: [SketchId; 2],
    feature: &str,
    facets: Tolerance,
) -> Result<(Solid, Vec<Numbered>)> {
    let tool = between(recipe, sections, facets)?.named(feature)?;
    let own = FaceName::feature(feature);
    let mut parts = vec![
        Numbered {
            name: own.start(),
            by: MadeBy::Own(START),
        },
        Numbered {
            name: own.end(),
            by: MadeBy::Own(END),
        },
    ];
    let topology = tool.topology()?;
    let walls = walls(recipe, sections[0], &tool)?;
    for (place, (_, wall)) in walls.into_iter().enumerate() {
        let names = topology.names_of(&topology.faces()[wall])?;
        let [name] = &names[..] else {
            eyre::bail!("a wall of a loft has {} names", names.len());
        };
        parts.push(Numbered {
            name: name.clone(),
            by: MadeBy::Own(FIRST_WALL + place),
        });
    }
    Ok((tool, parts))
}

/// The curves of two sketches between which each wall goes, in the order around the first one
pub fn pairs(
    recipe: &Recipe,
    sections: [SketchId; 2],
    facets: Tolerance,
) -> Result<Vec<[CurveId; 2]>> {
    let tool = between(recipe, sections, facets)?;
    let [from, to] = sections;
    let from = walls(recipe, from, &tool)?;
    let to = walls(recipe, to, &tool)?;
    let pairs = from.into_iter().map(|(curve, wall)| {
        let other = to.iter().find(|(_, own)| *own == wall);
        let (other, _) = other.ok_or_eyre("a wall of a loft ends at no curve")?;
        Ok([curve, *other])
    });
    pairs.collect()
}

fn between(recipe: &Recipe, sections: [SketchId; 2], facets: Tolerance) -> Result<Solid> {
    let sheet = |id: SketchId| -> Result<_> {
        let plane = Plane::named(PlaneName::Xy, level(recipe, id))?;
        Ok(Drawing::from(profile(recipe.sketch_of(id))?).on(plane))
    };
    let [from, to] = sections.map(sheet);
    let options = LoftOptions {
        tolerance: facets,
        ..LoftOptions::default()
    };
    Ok(from?.loft(&[to?], &options)?)
}

fn level(recipe: &Recipe, sketch: SketchId) -> f64 {
    recipe.plane_of(sketch).map_or(0.0, Stated::value)
}

/// The wall over each curve of a sketch at an end of a loft
fn walls(recipe: &Recipe, id: SketchId, tool: &Solid) -> Result<Vec<(CurveId, FaceId)>> {
    let (sketch, level) = (recipe.sketch_of(id), level(recipe, id));
    let topology = tool.topology()?;
    let is_level = |at: V3| (at.z - level).abs() < SPECK;
    let mut rims = Vec::new();
    for edge in topology.edges().iter() {
        if !edge.points().iter().copied().all(is_level) {
            continue;
        }
        let mut walls = Vec::new();
        for id in edge.face_ids() {
            let face = &topology.faces()[id];
            let is_cap = is_level(face.bounds().low) && is_level(face.bounds().high);
            if !is_cap {
                walls.push(id);
            }
        }
        let [wall] = walls[..] else {
            eyre::bail!("an end of a loft has {} walls at one edge", walls.len());
        };
        rims.push(([edge.start(), edge.end()], wall));
    }
    let around = pocket_loop(sketch)?;
    ensure!(
        rims.len() == around.len(),
        "a loft has {} walls for {} curves",
        rims.len(),
        around.len()
    );
    let walls = around.into_iter().map(|curve| {
        let found = rims.iter().find(|(ends, _)| is_over(sketch, curve, *ends));
        let (_, wall) = found.ok_or_eyre("a curve of a loft makes no wall")?;
        Ok((curve, *wall))
    });
    walls.collect()
}

/// Whether an edge runs over a curve, in either direction
fn is_over(sketch: &Sketch, curve: CurveId, [from, to]: [V3; 2]) -> bool {
    let Some(ends) = sketch.curve_of(curve).ends() else {
        // a circle is a loop of its own
        return matches!(sketch.curve_of(curve), Curve::Circle { .. });
    };
    let [a, b] = ends.map(|point| sketch.place(point));
    let is_at = |at: V3, [x, y]: [f64; 2]| (at.x - x).abs() < SPECK && (at.y - y).abs() < SPECK;
    (is_at(from, a) && is_at(to, b)) || (is_at(from, b) && is_at(to, a))
}
