//! Changes a size of a written recipe and builds its body again, as an edit in Fusion does

use eyre::{OptionExt, Result, ensure};
use feruscad_kernel::{Solid, Tolerance};

use super::super::build::states;
use super::super::formula::Kind;
use super::super::recipe::{Recipe, Stated, Step};
use super::equation::amount;

/// The recipe with another value for one size, and all others computed again
pub(in super::super) fn changed(recipe: &Recipe, name: &str, value: f64) -> Result<Recipe> {
    let mut now = Recipe::replay();
    for (id, size) in recipe.sizes() {
        let formula = if size.name() == name {
            amount(value, size.kind())?
        } else {
            size.formula().clone()
        };
        ensure!(now.add_size(size.name(), formula)? == id, "a size moved");
    }
    for step in recipe.steps() {
        again(recipe, &mut now, step)?;
    }
    Ok(now)
}

fn again(recipe: &Recipe, now: &mut Recipe, step: &Step) -> Result<()> {
    let maybe = |now: &Recipe, own: Option<&Stated>, kind| {
        own.map(|own| now.stated(own.formula().clone(), kind))
            .transpose()
    };
    match step {
        // the sketch on it brings its plane along
        Step::Plane { .. } => {}
        Step::Sketch(id) => {
            let level = maybe(now, recipe.plane_of(*id), Kind::Length)?;
            let drawn = recipe.sketch_of(*id).clone();
            ensure!(now.sketch_at(drawn, level)? == *id, "a sketch moved");
        }
        Step::Extrude {
            body,
            sketch,
            start,
            height,
        } => {
            let start = maybe(now, start.as_ref(), Kind::Length)?;
            ensure!(
                now.extrude(*sketch, start, *height)? == *body,
                "a body moved"
            );
        }
        Step::Revolve { body, sketch, axis } => {
            ensure!(now.revolve(*sketch, *axis)? == *body, "a body moved");
        }
        Step::Raised {
            body,
            sketch,
            start,
            depth,
            lean,
            op,
        } => {
            let start = maybe(now, start.as_ref(), Kind::Length)?;
            let lean = maybe(now, lean.as_ref(), Kind::Angle)?;
            now.raised(*body, *sketch, (start, *depth, lean), *op)?;
        }
        Step::Turned {
            body,
            sketch,
            axis,
            op,
        } => now.turned(*body, *sketch, *axis, *op)?,
        Step::Swept {
            body,
            sketch,
            corner,
            twist,
        } => {
            let twist = now.stated(twist.formula().clone(), Kind::Angle)?;
            now.swept(*body, *sketch, *corner, twist)?;
        }
        Step::Coil { body, sketch, coil } => {
            let turns = now.stated(coil.turns.formula().clone(), Kind::Number)?;
            now.coil(
                *body,
                *sketch,
                super::super::recipe::Coil {
                    turns,
                    ..coil.clone()
                },
            )?;
        }
        Step::Around {
            circle,
            count,
            turn,
            ..
        } => {
            let count = now.stated(count.formula().clone(), Kind::Number)?;
            let turn = maybe(now, turn.as_ref(), Kind::Angle)?;
            now.around(*circle, count, turn)?;
        }
        Step::Hole {
            body,
            sketch,
            center,
            diameter,
        } => now.hole(*body, *sketch, *center, *diameter)?,
        Step::Fillet {
            body,
            corners,
            radius,
        } => now.fillet(*body, corners.clone(), *radius)?,
        Step::Chamfer {
            body,
            corners,
            size,
        } => now.chamfer(*body, corners.clone(), *size)?,
        Step::Move { body, by } => now.motion(*body, *by)?,
        Step::Combine { body, tool, op } => now.combine(*body, *tool, *op)?,
    }
    Ok(())
}

/// The one body that all steps leave
pub(in super::super) fn solid(recipe: &Recipe) -> Result<Solid> {
    let mut left = recipe.bodies().filter(|&body| !recipe.is_used_up(body));
    let body = left.next().ok_or_eyre("the steps leave no body")?;
    ensure!(left.next().is_none(), "the steps leave several bodies");
    let shapes = states(recipe, Tolerance::STANDARD)?;
    let last = shapes.states().last().ok_or_eyre("there is no step")?;
    Ok(last
        .get(body.index())
        .ok_or_eyre("the body is missing")?
        .clone())
}
