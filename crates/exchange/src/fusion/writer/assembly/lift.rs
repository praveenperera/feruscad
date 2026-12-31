//! Motions at the end of a part as its place
//!
//! A part can end with motions that turn its sketches in a way that no sketch of the file follows. A
//! joint can hold the part there instead, and its steps stay as they were before these motions

use eyre::Result;
use feruscad_files::parametric::{
    Check, FirstFeature, FirstWork, Key, ModelParts, Operand, ParametricModel, PlannedBody,
    PlannedPart, PlannedTransform, Rebuilt, SolidEdit, SolidOp, StepOrigin, Work,
};

/// A part of a model without the longest run of motions at its end that `can_place` accepts as its
/// place. It is the only part of a model of its own, with all sizes of the other one
pub(super) fn lifted(
    model: &ParametricModel,
    part: &PlannedPart,
    can_place: impl Fn(&PlannedPart) -> bool,
) -> Result<Option<Rebuilt>> {
    let cores = std::iter::successors(without_last(part), without_last);
    let Some(core) = cores.filter(|core| can_place(core)).last() else {
        return Ok(None);
    };
    let own = ModelParts {
        parameters: model.parameters().clone(),
        requirements: model
            .requirements()
            .filter(|(own, _)| matches!(own.check, Check::Formula { .. }))
            .map(|(own, _)| own.clone())
            .collect(),
        parts: vec![core],
        ..Default::default()
    };
    Ok(Some(
        ParametricModel::new(model.name().clone(), own)?.rebuild()?,
    ))
}

/// The part before its last motion, with that motion at the start of its place
fn without_last(part: &PlannedPart) -> Option<PlannedPart> {
    let (mut core, by) = if let Some(body) = part.single_body() {
        let last = body.then.last()?;
        let Work::Move(by) = &last.work else {
            return None;
        };
        let mut core = part.clone();
        core.single_body_mut()?.then.pop();
        (core, by)
    } else {
        without_wrapper(part)?
    };
    if matches!(by, PlannedTransform::ShapeOp(_)) {
        return None;
    }
    let place = std::iter::once(by.clone()).chain(core.place.take());
    core.place = Some(PlannedTransform::Compose(place.collect()));
    Some(core)
}

/// The same for a motion around a kernel recipe
fn without_wrapper(part: &PlannedPart) -> Option<(PlannedPart, &PlannedTransform)> {
    let mut recipes = part.recipes();
    let (_, own) = recipes.next()?;
    if recipes.next().is_some() || !own.then.is_empty() {
        return None;
    }
    let SolidOp::Edited { base, edit } = &own.first else {
        return None;
    };
    let SolidEdit::Move { by } = &**edit else {
        return None;
    };
    let name = part.name.clone();
    let mut core = match &*base.0 {
        SolidOp::Stock { solid } => PlannedPart::from_body(name, plain(part, &own.name, &solid.0)),
        first => PlannedPart::from_steps(name, own.name.clone(), first.clone(), Vec::new()),
    };
    if let Some(split) = part.planned_split() {
        core = core.with_split(split.clone());
    }
    core.place.clone_from(&part.place);
    core.reference = part.reference;
    core.print.clone_from(&part.print);
    core.print_settings.clone_from(&part.print_settings);
    core.manufacturing.clone_from(&part.manufacturing);
    Some((core, &by.0))
}

/// The body of a part whose kernel recipe has nothing but a plain solid
fn plain(part: &PlannedPart, step: &Key, stock: &Operand) -> PlannedBody {
    let work = match stock {
        Operand::Construction(body) => {
            return PlannedBody {
                name: part.name.clone(),
                ..PlannedBody::clone(body)
            };
        }
        Operand::Mechanical(own) => FirstWork::Mechanical(own.clone()),
        Operand::Shape(own) => FirstWork::Shape(own.clone()),
        Operand::Prism { on, sketch, height } => FirstWork::Pad {
            on: on.clone(),
            sketch: sketch.clone(),
            height: height.clone(),
            origin: StepOrigin::Authored,
        },
    };
    PlannedBody {
        name: part.name.clone(),
        first: FirstFeature {
            name: step.clone(),
            work,
        },
        then: Vec::new(),
    }
}
