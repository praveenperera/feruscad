//! Finds steps that the file cannot hold before any of them is built

use eyre::{OptionExt, Result, WrapErr, bail, eyre};
use feruscad_files::parametric::{
    Depth, FirstWork, Key, Operand, ParametricModel, PlannedBody, PlannedFeature, PlannedLoop,
    PlannedPlane, PlannedSketch, PlannedTransform, RebuiltBody, Support, Work,
};
use feruscad_kernel::{Curve as Edge, Loop, PlaneName, Profile, v2};

use super::grow::is_grounded;
use super::outline::{is_one_simple_loop, plain};
use super::spring::Spring;
use super::{mechanical, pattern, turned};

struct Cut {
    index: usize,
    outline: Loop,
    low: f64,
    high: f64,
}

/// Find the last step that must be stored before building any history solids
pub(in super::super) fn preflight(
    model: &ParametricModel,
    part: &PlannedBody,
    built: &RebuiltBody,
) -> Result<(), (usize, eyre::Report)> {
    let steps = part.then.iter().enumerate().rev();
    for (i, step) in steps {
        supported(&step.work).map_err(|error| (i + 2, error.wrap_err(step.name.to_string())))?;
    }
    if Spring::starts(&part.first.work) {
        let mut steps = part.then.iter().enumerate();
        let other = steps.find(|(_, step)| !matches!(step.work, Work::Move(_)));
        return other.map_or(Ok(()), |(i, step)| {
            let error = eyre!(
                "only motions can follow a spring, as the ends of its coil are not those of the source"
            );
            Err((i + 2, error.wrap_err(step.name.to_string())))
        });
    }
    // combined and moved bodies have no single outline that could be compared with the cuts
    if is_one_block(part) {
        apart(model, part, built)
    } else {
        Ok(())
    }
}

fn supported(work: &Work) -> Result<()> {
    match work {
        Work::Pattern(own) => pattern::supported(own),
        Work::Move(by) => steady(by),
        Work::Boolean { tool, .. } => match tool {
            Operand::Shape(shape) => turned::supported(shape),
            Operand::Mechanical(own) => mechanical::supported(own),
            Operand::Prism { .. } => Ok(()),
            Operand::Construction(plan) => {
                if let FirstWork::Mechanical(own) = &plan.first.work {
                    mechanical::supported(own).wrap_err_with(|| plan.first.name.to_string())?;
                }
                for step in &plan.then {
                    supported(&step.work).wrap_err_with(|| step.name.to_string())?;
                }
                Ok(())
            }
        },
        Work::Pad { .. } | Work::Pocket { .. } | Work::Round { .. } | Work::Chamfer { .. } => {
            Ok(())
        }
    }
}

/// Fails for a motion that no step of the file can follow
fn steady(by: &PlannedTransform) -> Result<()> {
    match by {
        PlannedTransform::ShapeOp(_) => bail!("shape operations are unsupported"),
        PlannedTransform::Translate(_) | PlannedTransform::RotateAxis { .. } => Ok(()),
        PlannedTransform::Compose(parts) => parts.iter().try_for_each(steady),
    }
}

fn is_one_block(part: &PlannedBody) -> bool {
    let is_simple = |sketch: Option<&PlannedSketch>| sketch.is_none_or(is_one_simple_loop);
    is_grounded(&part.first.work)
        && is_simple(first_sketch(&part.first.work))
        && part.then.iter().all(|step| match &step.work {
            Work::Round { .. } | Work::Chamfer { .. } => true,
            Work::Pocket { on, depth, sketch } => {
                is_one_simple_loop(sketch)
                    && matches!(
                        (on, depth),
                        (
                            Support::Plane(PlannedPlane::Canonical {
                                plane: PlaneName::Xy,
                                offset: None,
                            }),
                            Depth::AlongNormal(_),
                        ) | (Support::Face(_), Depth::Through | Depth::Blind(_))
                    )
            }
            _ => false,
        })
}

fn first_sketch(work: &FirstWork) -> Option<&PlannedSketch> {
    match work {
        FirstWork::Pad { sketch, .. } => Some(sketch),
        _ => None,
    }
}

/// Refuses cuts that leave the outline or cross each other
fn apart(
    model: &ParametricModel,
    part: &PlannedBody,
    built: &RebuiltBody,
) -> Result<(), (usize, eyre::Report)> {
    let solved = |name: &Key| {
        built
            .sketches
            .iter()
            .find(|s| &s.feature == name)
            .ok_or_eyre("missing solved sketch")
    };
    let outline = |name: &Key, path: &PlannedLoop| -> Result<Loop> {
        let state = solved(name)?;
        let point = |p: &Key| {
            let (_, local) = state
                .places
                .iter()
                .find(|(k, _)| k == p)
                .ok_or_eyre("missing solved point")?;
            let at = state.plane.to_world(*local);
            Ok::<_, eyre::Report>(v2(at.x, at.y))
        };
        Ok(match plain(path) {
            PlannedLoop::Profile2d(_) | PlannedLoop::RoundedRectangle { .. } => {
                bail!("only straight lines and circles can be compared")
            }
            PlannedLoop::Circle { center, radius } => {
                let r = model.parameters().value_of(radius)?.value;
                Loop::from_curves(&[Edge::circle(point(center)?, r)?])?
            }
            PlannedLoop::Polygon(points) | PlannedLoop::UnorientedPolygon(points) => {
                Loop::polygon(&points.iter().map(point).collect::<Result<Vec<_>>>()?)?
            }
        })
    };
    let base_outline = || match &part.first.work {
        FirstWork::Pad { sketch, .. } => outline(&part.first.name, sketch.outline()),
        _ => bail!("the first step is no pad"),
    };
    let mut base = None;
    let mut later: Vec<Cut> = Vec::new();
    let check = |index, step: &PlannedFeature| -> Result<Option<Cut>> {
        let Work::Pocket { sketch, depth, .. } = &step.work else {
            return Ok(None);
        };
        let cut = outline(&step.name, sketch.outline())?;
        let plane = solved(&step.name)?.plane;
        let start = plane.origin().z;
        let (low, high) = match depth {
            Depth::Drill { .. } => return Ok(None),
            Depth::Through => (f64::NEG_INFINITY, f64::INFINITY),
            Depth::Blind(size) | Depth::AlongNormal(size) => {
                let distance = model.parameters().value_of(size)?.value * plane.normal().vector().z;
                let end = if matches!(depth, Depth::Blind(_)) {
                    start - distance
                } else {
                    start + distance
                };
                (start.min(end), start.max(end))
            }
        };
        Ok(Some(Cut {
            index,
            outline: cut,
            low,
            high,
        }))
    };
    for (i, step) in part.then.iter().enumerate().rev() {
        let cut = match check(i, step) {
            Ok(Some(cut)) => cut,
            Ok(None) => continue,
            Err(error) => return Err((i + 2, error.wrap_err(step.name.to_string()))),
        };
        let boundary = match &base {
            Some(outline) => outline,
            None => base.insert(base_outline().map_err(|e| (i + 2, e))?),
        };
        Profile::with_holes(boundary.clone(), vec![cut.outline.clone()])
            .wrap_err_with(|| format!("{}: cut outside the base outline", step.name))
            .map_err(|e| (i + 2, e))?;
        // crossing or touching tools can change the faces named by the later cut,
        // while strictly nested cuts (counterbores, stepped pockets, holes in pockets) work
        let bounds = cut.outline.bounds();
        for other in &later {
            if cut.low <= other.high
                && other.low <= cut.high
                && bounds.meets(other.outline.bounds())
            {
                let apart = Profile::with_holes(
                    boundary.clone(),
                    vec![cut.outline.clone(), other.outline.clone()],
                )
                .is_ok();
                let nested = !apart && {
                    let (a, b) = (cut.outline.area().abs(), other.outline.area().abs());
                    (a >= b
                        && Profile::with_holes(cut.outline.clone(), vec![other.outline.clone()])
                            .is_ok())
                        || (b >= a
                            && Profile::with_holes(
                                other.outline.clone(),
                                vec![cut.outline.clone()],
                            )
                            .is_ok())
                };
                if !apart && !nested {
                    let name = &part.then[other.index].name;
                    return Err((
                        other.index + 2,
                        eyre!("{name}: overlapping cuts with {}", step.name),
                    ));
                }
            }
        }
        later.push(cut);
    }
    Ok(())
}
