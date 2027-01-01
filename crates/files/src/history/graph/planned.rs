//! The graph of a parametric model

use std::collections::BTreeMap;

use feruscad_kernel::{InspectError, Placement, V2};
use feruscad_units::Quantity;

use super::faces::described;
use super::{
    FeatureGraph, FeatureKind, GraphConstraint, GraphElement, GraphFaceName, GraphFeature,
    GraphMate, GraphOccurrence, GraphOutput, GraphParameter, GraphPart, GraphRequirement,
    GraphSize, GraphSketch, GraphTransfer,
};
use crate::history::parametric::{
    Boolean, CardinalAxis, Check, Checker, Depth, FirstWork, Formula, Key, OccurrenceFace,
    Parameters, ParametricModel, PlannedBody, PlannedDirection, PlannedLoop, PlannedPart,
    PlannedSketch, Rebuilt, RebuiltBody, RebuiltPart, Sized, SketchState, Status, Work,
    WrittenOutput,
};
use crate::history::{History, Origin, Step, Transfer};

/// The text of an id. Everything in a model has one
fn text(id: Option<impl ToString>) -> String {
    id.map(|own| own.to_string()).unwrap_or_default()
}

pub(super) fn graph(
    built: &Rebuilt,
    written: &[WrittenOutput],
) -> Result<FeatureGraph, InspectError> {
    let model = built.model();
    let known = model.parameters();
    let parameters = known.formulas().iter().map(|(name, formula)| {
        let (value, unit) = amount(known, formula);
        let needs = formula.parameters();
        GraphParameter {
            id: text(model.param_id(name)),
            name: name.to_string(),
            value,
            unit,
            formula: written_as(formula),
            needs: needs.iter().map(ToString::to_string).collect(),
        }
    });
    let mut parts = Vec::new();
    for (plan, own) in model.parts().iter().zip(built.parts()) {
        part(model, plan, own, &mut parts)?;
    }
    let mut held: BTreeMap<&str, bool> = BTreeMap::new();
    for own in model.occurrences() {
        held.insert(own.name.as_str(), own.is_held);
    }
    let mut occurrences = Vec::new();
    for own in built.placed() {
        let part = &built.parts()[own.part];
        let is_held = held.get(own.name.as_str()).copied().unwrap_or(true);
        let occ_id = model.occurrence_id(&own.name).map(|id| id.to_string());
        if part.is_multi_body() {
            for body in part.bodies() {
                let id = occ_id
                    .as_ref()
                    .map(|occ| match model.body_id(&part.name, &body.name) {
                        Some(body_id) => format!("{occ}/{body_id}"),
                        None => occ.clone(),
                    });
                occurrences.push(GraphOccurrence {
                    id,
                    name: format!("{}/{}", own.name, body.name),
                    part: format!("{}/{}", part.name, body.name),
                    place: own.place.numbers(),
                    is_held,
                });
            }
        } else {
            occurrences.push(GraphOccurrence {
                id: occ_id,
                name: own.name.to_string(),
                part: part.name.to_string(),
                place: own.place.numbers(),
                is_held,
            });
        }
    }
    let side = |own: &OccurrenceFace| (own.of.to_string(), GraphFaceName::from(&own.face));
    let mates = model.mates().iter().map(|own| GraphMate {
        id: text(model.mate_id(&own.name)),
        name: own.name.to_string(),
        kind: own.kind(),
        stays: side(&own.stays),
        moves: side(&own.moves),
        sizes: sizes(own.sizes(), known),
    });
    let requirements = model.requirements().map(|(own, status)| GraphRequirement {
        id: text(model.requirement_id(&own.name)),
        name: own.name.to_string(),
        purpose: own.purpose.as_str(),
        reason: own.reason.clone(),
        check: check_text(&own.check),
        status: status.as_str(),
        note: status_note(status),
    });
    let told = |all: &[Transfer]| {
        let all = all.iter();
        all.map(|own| GraphTransfer::new(own, model)).collect()
    };
    let outputs = written.iter().map(|own| GraphOutput {
        id: own.id.to_string(),
        name: own.planned.name.to_string(),
        format: own.planned.format.as_str(),
        transfers: told(&own.transfers),
    });
    let mut transfers = model.selected_transfers();
    transfers.extend(model.assembly_losses());
    Ok(FeatureGraph {
        name: model.name().to_string(),
        parameters: parameters.collect(),
        parts,
        occurrences,
        mates: mates.collect(),
        requirements: requirements.collect(),
        transfers: told(&transfers),
        outputs: outputs.collect(),
    })
}

/// The text of a formula that says more than its value does
fn written_as(formula: &Formula) -> Option<String> {
    (!formula.is_fixed()).then(|| formula.to_string())
}

/// The value of a formula and its unit in a model that was built, where all of them have one
fn amount(known: &Parameters, formula: &Formula) -> (f64, String) {
    let own = known.value_of(formula);
    own.map_or((f64::NAN, String::new()), Quantity::in_usual_unit)
}

fn sizes(all: Vec<Sized<'_>>, known: &Parameters) -> Vec<GraphSize> {
    let own = |own: Sized<'_>| {
        let (value, unit) = amount(known, own.formula);
        GraphSize {
            name: own.label.into(),
            value,
            unit,
            formula: written_as(own.formula),
        }
    };
    all.into_iter().map(own).collect()
}

fn check_text(check: &Check) -> String {
    match check {
        Check::Formula { left, limit, right } => format!("{left} {} {right}", limit.as_str()),
        Check::Measured {
            part,
            measurement,
            limit,
            size,
        } => {
            let label = measurement.label();
            let sign = limit.as_str();
            format!("{label} of {part} {sign} {size}")
        }
        Check::Diameter {
            part,
            face,
            limit,
            size,
        } => format!("diameter of {face} on {part} {} {size}", limit.as_str()),
        Check::Distance {
            part,
            between: [a, b],
            limit,
            size,
        } => format!(
            "distance from {a} to {b} on {part} {} {size}",
            limit.as_str()
        ),
        Check::Clearance {
            between: [first, second],
            gap,
            within,
            pulled,
        } => {
            let pulled = pulled.as_ref().map_or(String::new(), |[x, y, z]| {
                format!(" with {second} moved by ({x}, {y}, {z})")
            });
            format!("gap between {first} and {second}{pulled} == {gap} ± {within}")
        }
        Check::RestsOn {
            upper,
            lower,
            down,
            within,
        } => format!(
            "{upper} rests on {lower} within {within} towards {}",
            direction_text(down)
        ),
        Check::AssemblyOrder { base, steps } => {
            let base: Vec<_> = base.iter().map(ToString::to_string).collect();
            let steps = steps.iter().map(|step| {
                let (part, distance) = (&step.part, &step.distance);
                let way = direction_text(&step.approach);
                format!(", then {part} over {distance} towards {way}")
            });
            let steps: String = steps.collect();
            format!("goes together from {}{steps}", base.join(" and "))
        }
        Check::Motion(m) => m.label().into(),
        Check::IndependentParts => "parts never go together".into(),
        Check::Outside => "somebody outside has to say it".into(),
    }
}

fn direction_text(own: &PlannedDirection) -> String {
    match own {
        PlannedDirection::Cardinal(axis) => match axis {
            CardinalAxis::PosX => "+x",
            CardinalAxis::NegX => "-x",
            CardinalAxis::PosY => "+y",
            CardinalAxis::NegY => "-y",
            CardinalAxis::PosZ => "+z",
            CardinalAxis::NegZ => "-z",
        }
        .into(),
        PlannedDirection::Vector([x, y, z]) => format!("({x}, {y}, {z})"),
    }
}

fn checker_text(by: &Checker) -> String {
    match by {
        Checker::Rebuild => "measured by a rebuild".into(),
        Checker::Outside(name) => format!("said by {name}"),
    }
}

fn status_note(status: &Status) -> Option<String> {
    match status {
        Status::Declared | Status::Unchecked => None,
        Status::Measured => Some(checker_text(&Checker::Rebuild)),
        Status::Claimed { by } => Some(format!("claimed by {by}, and nobody here checked it")),
        Status::Failed { by, reason } => Some(format!("{}: {reason}", checker_text(by))),
        Status::Invalidated {
            held_before,
            by,
            by_change,
        } => {
            let before = if *held_before { "held" } else { "failed" };
            let by = checker_text(by);
            Some(format!("{before} before the change {by_change}, {by}"))
        }
    }
}

fn part(
    model: &ParametricModel,
    plan: &PlannedPart,
    built: &RebuiltPart,
    out: &mut Vec<GraphPart>,
) -> Result<(), InspectError> {
    let multi = plan.is_multi_body();
    for (body_plan, body_built) in plan.bodies().zip(built.bodies()) {
        let features = chain(model, &plan.name, &body_plan.name, body_plan, body_built);
        let (faces, edges) = described(&body_built.solid, |topology, face| {
            let names = topology.names_of(face)?;
            Ok(names.iter().map(GraphFaceName::from).collect())
        })?;
        let name = if multi {
            format!("{}/{}", plan.name, body_plan.name)
        } else {
            plan.name.to_string()
        };
        let named_body = multi || body_plan.name != plan.name;
        out.push(GraphPart {
            id: model
                .body_id(&plan.name, &body_plan.name)
                .map(|own| own.to_string()),
            name,
            part: named_body.then(|| plan.name.to_string()),
            body: named_body.then(|| body_plan.name.to_string()),
            features,
            faces,
            edges,
        });
    }
    Ok(())
}

fn chain(
    model: &ParametricModel,
    owner: &Key,
    body: &Key,
    plan: &PlannedBody,
    built: &RebuiltBody,
) -> Vec<GraphFeature> {
    let known = model.parameters();
    let feature_id = |step: &Key| {
        model
            .feature_id(owner, body, step)
            .map(|own| own.to_string())
    };
    let sketch_id = |step: &Key| {
        model
            .sketch_id(owner, body, step)
            .map(|own| own.to_string())
    };
    let state = |name: &str| {
        let mut all = built.sketches.iter();
        all.find(|own| own.feature.as_str() == name)
    };
    let first = &plan.first;
    let kind = match first.work {
        FirstWork::Shape(ref shape) => shape.kind(),
        FirstWork::Pad { .. } => FeatureKind::Pad,
        FirstWork::Imported(_) => FeatureKind::Imported,
        FirstWork::Mechanical(_) => FeatureKind::Mechanical,
    };
    let own = state(first.name.as_str());
    let mut features = vec![GraphFeature {
        id: feature_id(&first.name),
        name: first.name.to_string(),
        kind,
        origin: first.origin().as_str(),
        needs: Vec::new(),
        on: Vec::new(),
        sizes: sizes(first.sizes(), known),
        place: own.map(place_of),
        sketch: own.zip(first.sketch()).map(|(own, plan)| GraphSketch {
            id: sketch_id(&first.name),
            ..sketch(plan, own, known, first.origin(), &built.steps[0].history)
        }),
        note: None,
    }];
    for (row, own) in plan.then.iter().enumerate() {
        let mut needs: Vec<String> = features
            .last()
            .map(|own| own.name.clone())
            .into_iter()
            .collect();
        if let Some(tool) = own.construction() {
            let operand = built.tool(&own.name).expect("rebuilt operand");
            features.extend(chain(model, owner, body, tool, operand));
            needs.push(features.last().expect("tool seed").name.clone());
        }
        for face in own.faces() {
            let feature = face.feature_name().to_string();
            // a name that an imported solid brought along belongs to the first step
            let is_step = features.iter().any(|own| own.name == feature);
            let feature = if is_step {
                feature
            } else {
                first.name.to_string()
            };
            if !needs.contains(&feature) {
                needs.push(feature);
            }
        }
        let state = state(own.name.as_str());
        let note = match own.work {
            Work::Pocket {
                depth: Depth::Through | Depth::Drill { depth: None, .. },
                ..
            } => Some("goes through all of the part".into()),
            Work::Pocket {
                depth: Depth::AlongNormal(_),
                ..
            } => Some("cuts along the support normal".into()),
            _ => None,
        };
        features.push(GraphFeature {
            id: feature_id(&own.name),
            name: own.name.to_string(),
            kind: match own.work {
                Work::Boolean { op, .. } => match op {
                    Boolean::Join => FeatureKind::Join,
                    Boolean::Cut => FeatureKind::Cut,
                    Boolean::Common => FeatureKind::Common,
                },
                Work::Pattern(_) => FeatureKind::Pattern,
                Work::Pad { .. } => FeatureKind::Pad,
                Work::Pocket { .. } => FeatureKind::Pocket,
                Work::Round { .. } => FeatureKind::Fillet,
                Work::Move(crate::parametric::PlannedTransform::ShapeOp(ref op)) => op.kind(),
                Work::Move(_) => FeatureKind::Move,
                Work::Chamfer { .. } => FeatureKind::Chamfer,
            },
            origin: Origin::from(own.origin).as_str(),
            needs,
            on: own.faces().into_iter().map(GraphFaceName::from).collect(),
            sizes: sizes(own.sizes(), known),
            place: match &own.work {
                Work::Move(by) => by.resolve(known).ok().map(Placement::numbers),
                _ => state.map(place_of),
            },
            sketch: state.zip(own.sketch()).map(|(state, plan)| GraphSketch {
                id: sketch_id(&own.name),
                ..sketch(
                    plan,
                    state,
                    known,
                    own.origin.into(),
                    &built.steps[row + 1].history,
                )
            }),
            note,
        });
    }
    features
}

fn place_of(own: &SketchState) -> [f64; 12] {
    Placement::onto(own.plane).numbers()
}

fn sketch(
    plan: &PlannedSketch,
    state: &SketchState,
    known: &Parameters,
    origin: Origin,
    history: &History,
) -> GraphSketch {
    let places: BTreeMap<&str, V2> = state
        .places
        .iter()
        .map(|(name, at)| (name.as_str(), *at))
        .collect();
    let pair = |at: V2| [at.x, at.y];
    let mut elements = Vec::new();
    for own in [plan.outline()].into_iter().chain(plan.holes()) {
        match own {
            PlannedLoop::Profile2d(_) => {
                // Computed boundaries can split and merge. Use the whole finished drawing.
                let tool = match history.step() {
                    Step::Join(tools) | Step::Cut { tools, .. } => tools.last().map(History::step),
                    step => Some(step),
                };
                elements.clear();
                if let Some(Step::Prism(prism)) = tool
                    && let Ok(geometry) = crate::history::sketch::Sketched::geometry(&prism.drawing)
                {
                    elements = super::recorded::elements(&geometry);
                }
                break;
            }
            PlannedLoop::Polygon(points) | PlannedLoop::UnorientedPolygon(points) => {
                let next = points.iter().cycle().skip(1);
                elements.extend(points.iter().zip(next).map(|(a, b)| GraphElement::Line {
                    name: format!("{a}-{b}"),
                    from: pair(places[a.as_str()]),
                    to: pair(places[b.as_str()]),
                }));
            }
            PlannedLoop::RoundedRectangle {
                center,
                width,
                height,
                radius,
            } => elements.push(GraphElement::RoundedRectangle {
                name: format!("around {center}"),
                center: pair(places[center.as_str()]),
                width: amount(known, width).0,
                height: amount(known, height).0,
                radius: amount(known, radius).0,
            }),
            PlannedLoop::Circle { center, radius } => elements.push(GraphElement::Circle {
                name: format!("around {center}"),
                center: pair(places[center.as_str()]),
                radius: amount(known, radius).0,
            }),
        }
    }
    let rules = plan.rules().iter().map(|own| GraphConstraint {
        kind: own.kind(),
        origin: origin.as_str(),
        of: own.points().into_iter().map(ToString::to_string).collect(),
        sizes: sizes(own.sizes(), known),
    });
    let radii = [plan.outline()]
        .into_iter()
        .chain(plan.holes())
        .filter_map(|own| match own {
            PlannedLoop::Profile2d(_) => Some(GraphConstraint {
                kind: "profile2d",
                origin: origin.as_str(),
                of: own.points().into_iter().map(ToString::to_string).collect(),
                sizes: sizes(own.sizes(), known),
            }),
            PlannedLoop::RoundedRectangle { center, .. } => Some(GraphConstraint {
                kind: "rounded_rectangle",
                origin: origin.as_str(),
                of: vec![format!("around {center}")],
                sizes: sizes(own.sizes(), known),
            }),
            PlannedLoop::Circle { center, .. } => Some(GraphConstraint {
                kind: "radius",
                origin: origin.as_str(),
                of: vec![format!("around {center}")],
                sizes: sizes(own.sizes(), known),
            }),
            PlannedLoop::Polygon(_) | PlannedLoop::UnorientedPolygon(_) => None,
        });
    GraphSketch {
        id: None,
        elements,
        constraints: rules.chain(radii).collect(),
        freedom: state.freedom,
    }
}
