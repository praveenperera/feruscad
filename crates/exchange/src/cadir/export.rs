use super::{
    Error, Result,
    amount::{degrees_name, literal, recovered, scale, unit},
    geometry_error, invalid,
    losses::*,
    primitive::Primitive,
    size::{Equations, Size, Unwritten},
};
use crate::{Origin, Outcome, Transfer, geometry};
use cadmpeg_codec_step::StepCodec;
use cadmpeg_core::{
    decode::{DecodeArena, DecodeContext},
    text::NonBlankString,
};
use cadmpeg_ir::{
    CadIr, Codec, ExternalDocument, Occurrence, ProductDefinition, ProductDefinitionKind, Storage,
    bounds::MAX_EXPRESSION_DEPTH,
    design::{
        container::{Container, OrderedKind, Rollback},
        dimension::{Dimension, ParameterRef, RefTarget},
        evaluation::{CurrentState, EvaluationStatus},
        expr::{AddOp, BinaryOp, Expression, Function, MulOp, Neutral, Node, UnaryOp},
        feature::{Feature, FeatureDefinition, FeatureOperation},
        ids::{ContainerId, FeatureId, ParameterId},
        names::NativeName,
        ops::shared::{Alignment, Joint, JointConnector, JointKind},
        options::{NativeOption, NativeOptions},
        parameter::{DesignParameter, ParameterDefinition, ParameterValue},
        refs::{Member, Position},
        scope::{DesignScope, OccurrenceDesign},
        selection::{
            Anchor, OccurrencePath, PathStep, PickContext, PickTarget, Picked, Selection, StepRef,
        },
        units::{Quantity, ValueKind},
    },
    ids::{BodyId, IdentityKeyTail, OccurrenceId, ProductDefinitionId},
    index::ModelIndex,
    report::{Severity, decode::TransferOutcome},
    scalar::{Angle, FiniteReal, Length},
    schema::rewrite::typed::{IdentityMap, RewriteIdentities},
    tessellation::{Meshed, Tessellation, TessellationId, TessellationMesh},
    transform::Transform,
};
use feruscad_files::{
    PartName, RoundFaces, StepChild, StepGroup, StepPart, StepSchema, parametric as p, write_step,
};
use feruscad_kernel::{Id, MateGeometry, Placement, Tolerance};
use std::{collections::BTreeMap, io::Cursor};

/// The identities of the parameters in one design scope
pub(super) type Params = BTreeMap<p::Key, ParameterId>;

pub(super) fn translate(
    model: &p::ParametricModel,
    rebuilt: &p::Rebuilt,
    out: &mut Vec<Transfer>,
) -> Result<CadIr> {
    let built = rebuilt.model();
    if built.parts() != model.parts()
        || built.parameters() != model.parameters()
        || built.occurrences() != model.occurrences()
        || built.mates() != model.mates()
        || built.assembly() != model.assembly()
    {
        return Err(Error::Geometry("rebuild belongs to another design".into()));
    }
    let mut ir = CadIr::empty();
    crate::parametric::assembly_plan_losses(model, out);
    let assembly = super::is_assembly(model);
    let root = if assembly {
        ProductDefinitionId::mint("feruscad:model:product#root")
    } else {
        ProductDefinitionId::mint(format!("feruscad:model:product#{}", serial(0)))
    }
    .map_err(invalid)?;
    let mut document = ProductDefinition::root(root.clone(), ExternalDocument::default());
    document.title = Some(model.name().to_string());
    let mut products = BTreeMap::new();
    if assembly {
        document.kind = Some(ProductDefinitionKind::Assembly);
        document.source_name = document.title.clone();
    }
    for (n, part) in model.parts().iter().enumerate() {
        let mut product = if n == 0 && !assembly {
            document.clone()
        } else {
            ProductDefinition::new(
                ProductDefinitionId::mint(format!("feruscad:model:product#{}", serial(n)))
                    .map_err(invalid)?,
                Storage::Embedded,
            )
        };
        product.kind = Some(ProductDefinitionKind::Part);
        product.source_name = Some(part.name.to_string());
        product.label = product.source_name.clone();
        products.insert(part.name.clone(), product.id.clone());
        let made = rebuilt
            .part(&part.name)
            .ok_or_else(|| geometry_error(&part.name))?;
        for body in made.bodies() {
            let item = format!("{}/{}", part.name, body.name);
            let place = if !assembly && part.place.is_some() {
                Some(
                    rebuilt
                        .place(&part.name)
                        .ok_or_else(|| geometry_error(&part.name))?,
                )
            } else {
                None
            };
            let source = part
                .body(&body.name)
                .map_or(Origin::Authored, |b| origin(b.first.origin()));
            match append_body(&mut ir, body, &item, out) {
                Ok((id, quality, reason)) => {
                    if let Some(place) = place {
                        ir.geometry
                            .bodies
                            .last_mut()
                            .ok_or_else(|| geometry_error(&body.name))?
                            .transform = Some(transform(place)?);
                    }
                    product.bodies.push(id);
                    out.push(record(&item, "geometry", source, quality, reason));
                }
                Err(error) => {
                    append_mesh(
                        &mut ir,
                        &product.id,
                        body,
                        place.unwrap_or(Placement::STILL),
                    )?;
                    out.push(
                        record(
                            &item,
                            "geometry",
                            source,
                            Outcome::Approximated,
                            "tessellated_fallback",
                        )
                        .detail(error.to_string()),
                    );
                }
            }
        }
        ir.model.product_definitions.push(product);
        out.push(record(
            &part.name,
            "part",
            Origin::Authored,
            Outcome::Translated,
            "product_definition",
        ));
    }
    intent(model, rebuilt, out);
    let mut occurrences = BTreeMap::new();
    if assembly {
        let mut scope = DesignScope::new(root.clone());
        let flat: BTreeMap<_, _> = model.occurrences().iter().map(|o| (&o.name, o)).collect();
        for (n, leaf) in rebuilt.resolved_occurrences()?.iter().enumerate() {
            let id = OccurrenceId::mint(format!("feruscad:model:occurrence#{}", serial(n)))
                .map_err(invalid)?;
            let mut instance = Occurrence::new(
                id.clone(),
                products[&leaf.part].clone(),
                Some(transform(leaf.world)?),
            );
            instance.name = Some(leaf.path.to_string());
            document.occurrences.push(id.clone());
            ir.model.occurrences.push(instance);
            let (held, outcome, reason) = if let [name] = leaf.path.keys()
                && let Some(o) = flat.get(name)
            {
                occurrences.insert(name.clone(), id.clone());
                (o.is_held, Outcome::Preserved, "rigid_placement")
            } else {
                (true, Outcome::Fixed, "nested_world_placement")
            };
            out.push(record(
                &leaf.path,
                "placement",
                Origin::Authored,
                outcome,
                reason,
            ));
            scope.occurrences.insert(
                id,
                OccurrenceDesign {
                    grounded: Some(held),
                    flexible: None,
                    configuration: None,
                    arrangements: Vec::new(),
                    parameters: BTreeMap::new(),
                },
            );
        }
        if !scope.occurrences.is_empty() {
            ir.design.scopes.push(scope);
        }
        ir.model.product_definitions.push(document);
    }
    let params = parameters(&mut ir, &root, model.parameters(), out)?;
    if !params.is_empty() {
        ir.scope_entry(&root);
    }
    let equations = Equations::new(model.parameters());
    for (n, part) in model.parts().iter().enumerate() {
        let id = &products[&part.name];
        let local = Params::new();
        let (bindings, unbound) = if *id == root {
            (&params, "parameter_unavailable")
        } else {
            (&local, "parameter_outside_part_scope")
        };
        for body in part.bodies() {
            let item = format!("{}/{}", part.name, body.name);
            let step = format!("{item}/{}", body.first.name);
            let exact = ir
                .model
                .product_definitions
                .iter()
                .find(|p| p.id == *id)
                .and_then(|p| <[_; 1]>::try_from(p.bodies.clone()).ok())
                .filter(|_| part.body_count() == 1 && part.place.is_none() && body.then.is_empty());
            let written = exact.and_then(|[exact]| {
                let primitive = Primitive::of(&body.first.work, &equations)?;
                Some((exact, primitive.write(model.parameters(), bindings)))
            });
            let (exact, op) = match written {
                Some((exact, Ok(op))) => (exact, op),
                Some((_, Err(why))) => {
                    let reason = match why {
                        Unwritten::OutOfRange => "size_not_positive",
                        Unwritten::NoParameter => unbound,
                    };
                    out.push(omit(step, "size", reason));
                    history(body, &item, out);
                    continue;
                }
                None => {
                    history(body, &item, out);
                    continue;
                }
            };
            let op = FeatureOperation::Primitive(Box::new(op));
            let op = feature(&body.first.name, format!("primitive{}", serial(n)), op)?;
            timeline(&mut ir, id, exact, n, op)?;
            let source = origin(body.first.origin());
            out.push(record(
                &step,
                "feature",
                source,
                Outcome::Translated,
                super::EDITABLE,
            ));
            let p::FirstWork::Pad {
                sketch,
                on: _,
                height: _,
                origin: step_origin,
            } = &body.first.work
            else {
                continue;
            };
            if *step_origin != p::StepOrigin::Authored {
                out.push(record(
                    &step,
                    "origin",
                    source,
                    Outcome::Unsupported,
                    "step_origin_unsupported",
                ));
            }
            out.push(record(
                &item,
                "sketch",
                source,
                Outcome::Translated,
                "primitive_profile",
            ));
            for j in 0..sketch.rules().len() {
                out.push(record(
                    format!("{item}/{j}"),
                    "constraint",
                    source,
                    Outcome::Translated,
                    "primitive_profile",
                ));
            }
        }
        if part.recipes().next().is_some() {
            for (i, (step, source, _)) in part.constraints().enumerate() {
                out.push(record(
                    format!("{}/{step}/{i}", part.name),
                    "constraint",
                    origin(source),
                    Outcome::Unsupported,
                    "recipe_constraint_unsupported",
                ));
            }
        }
        for (body, recipe) in part.recipes() {
            out.push(record(
                format!("{}/{body}", part.name),
                "editability",
                Origin::Authored,
                Outcome::Fixed,
                "recipe_history_fixed",
            ));
            for name in std::iter::once(&recipe.name).chain(recipe.then.iter().map(|(k, _)| k)) {
                out.push(omit(
                    format!("{}/{body}/{name}", part.name),
                    "feature",
                    "recipe_step_unsupported",
                ));
            }
        }
    }
    let mut joints = Vec::new();
    for (i, mate) in model.mates().iter().enumerate() {
        match joint(mate, rebuilt, &equations, &occurrences, &params) {
            Ok(joint) => {
                joints.push(feature(
                    &mate.name,
                    format!("mate{}", serial(i)),
                    FeatureOperation::Joint(Box::new(joint)),
                )?);
                out.push(record(
                    &mate.name,
                    "mate",
                    Origin::Authored,
                    Outcome::Translated,
                    "joint",
                ));
            }
            Err(reason) => out.push(omit(&mate.name, "mate", reason)),
        }
    }
    if !joints.is_empty() {
        ir.add_scope_group(
            &root,
            ContainerId::mint("feruscad:design:container#mates").map_err(invalid)?,
            joints,
        );
    }
    settle_unproduced(&mut ir);
    Ok(ir)
}

// A scope also answers for the bodies of the definitions it spans, and that span shrinks when
// another definition gets a scope of its own.
fn settle_unproduced(ir: &mut CadIr) {
    let unproduced: Vec<_> = ir
        .design
        .scopes
        .iter()
        .map(|scope| ir.unproduced_bodies(scope))
        .collect();
    for (scope, bodies) in ir.design.scopes.iter_mut().zip(unproduced) {
        scope.unproduced = bodies;
    }
}

// A finished document sorts its records by identity as text
fn serial(n: usize) -> String {
    format!("{n:08}")
}

fn transform(place: Placement) -> Result<Transform> {
    let a = place.numbers();
    Transform::affine(std::array::from_fn(|i| {
        [a[i], a[i + 3], a[i + 6], a[i + 9]]
    }))
    .ok_or_else(|| geometry_error("invalid placement"))
}

fn append_mesh(
    ir: &mut CadIr,
    definition: &ProductDefinitionId,
    body: &p::RebuiltBody,
    place: Placement,
) -> Result<()> {
    let mesh = body.solid.to_mesh();
    let vertices = mesh
        .points()
        .iter()
        .map(|&point| {
            let p = place.point(point);
            cadmpeg_ir::math::Point3::new(p.x, p.y, p.z)
        })
        .collect();
    let triangles = mesh
        .triangles()
        .iter()
        .map(|tri| tri.map(|point| point.row() as u32))
        .collect();
    let index = ir.model.tessellations.len();
    let id = TessellationId::mint(format!("feruscad:mesh:tessellation#{}", serial(index)))
        .map_err(invalid)?;
    let mesh = Tessellation::new(
        id,
        TessellationMesh::List {
            vertices,
            triangles,
        },
        vec![],
    )
    .map_err(geometry_error)?
    .with_of(Meshed::Definition {
        definition: definition.clone(),
        name: NonBlankString::new(body.name.to_string()),
        color: None,
        visible: None,
    });
    ir.model.tessellations.push(mesh);
    Ok(())
}

fn append_body(
    ir: &mut CadIr,
    body: &p::RebuiltBody,
    item: &str,
    out: &mut Vec<Transfer>,
) -> Result<(BodyId, Outcome, &'static str)> {
    if body.solid.shell_count() > 1 && body.solid.bodies().map_err(geometry_error)?.len() != 1 {
        return Err(geometry_error("separate solids in one body"));
    }
    let shape = body.solid.painted();
    let group = StepGroup {
        name: PartName::default(),
        children: vec![StepChild::Part(StepPart {
            name: PartName::default(),
            shape: &shape,
            places: vec![Placement::STILL],
        })],
    };
    let step = write_step(&group, RoundFaces::Exact, StepSchema::Ap242).map_err(geometry_error)?;
    let options = geometry::decode_options();
    let decoded = StepCodec::default()
        .decode(&mut Cursor::new(step.text().as_bytes()), &options)
        .map_err(geometry_error)?;
    let (decoded, report, _) = decoded.into_parts();
    let before = out.len();
    for loss in report.losses {
        let outcome = if loss.severity == Severity::Info {
            Outcome::Translated
        } else {
            Outcome::Unsupported
        };
        out.push(
            record(item, "step", Origin::Generated, outcome, "step_decode_loss")
                .detail(loss.message),
        );
    }
    for note in report.notes {
        let outcome = if note.starts_with("byte accounting:") || note.starts_with("schema ") {
            Outcome::Translated
        } else {
            Outcome::Unsupported
        };
        out.push(record(item, "step", Origin::Generated, outcome, "step_decode_note").detail(note));
    }
    for entry in report.transfer_ledger.entries {
        let (outcome, note) = match entry.outcome {
            TransferOutcome::Emitted { target: _ }
            | TransferOutcome::Retained { target: _, note: _ } => continue,
            TransferOutcome::Omitted { note } => (Outcome::Missing, note),
            TransferOutcome::Approximated { target: _, note } => (Outcome::Approximated, note),
        };
        let mut transfer = record(
            format!("{item}/{}", entry.source),
            "step",
            Origin::Generated,
            outcome,
            "step_decode_transfer",
        );
        transfer.consequence = note;
        out.push(transfer);
    }
    let g = &decoded.geometry;
    if g.bodies.len() != 1
        || g.bodies[0].kind != cadmpeg_ir::topology::BodyKind::Solid
        || g.bodies[0].unstated.is_some()
        || g.bodies[0].transform.unwrap_or_default() != Transform::identity()
    {
        return Err(geometry_error("expected one solid per rebuilt body"));
    }
    geometry::build(
        g,
        &ModelIndex::new_model_only(&decoded),
        &g.bodies[0].id,
        Tolerance::STANDARD,
    )
    .map_err(geometry_error)?;
    let (quality, reason) = if step.curved.facets != 0
        || body
            .solid
            .face_numbers()
            .iter()
            .any(|&face| match body.solid.smooth_patch(face) {
                Some(patch) => patch.accuracy.max_error() > 0.,
                None => matches!(
                    body.solid.surface(face),
                    None | Some(feruscad_kernel::Surface::Unknown {
                        degrees: _,
                        within: _,
                        flat: _
                    })
                ),
            }) {
        (Outcome::Approximated, "faceted_brep")
    } else if !partition_losses(&out[before..]).is_empty() {
        (Outcome::Fixed, "step_decode_inexact")
    } else {
        (Outcome::Preserved, "exact_brep")
    };
    let arena = DecodeArena::new();
    let (ctx, _) = DecodeContext::from_root_bytes(step.text().as_bytes(), &arena, &options.policy)
        .map_err(geometry_error)?;
    let index = ir.geometry.bodies.len();
    let tail = IdentityKeyTail::try_new(format!("_body{index}")).map_err(invalid)?;
    let mut map = IdentityMap::key_tail(&tail);
    let mut geometry = decoded
        .geometry
        .rewrite_identities(&ctx, &mut map)
        .map_err(geometry_error)?;
    map.finish().map_err(geometry_error)?;
    drop(map);
    ctx.finish_session().map_err(geometry_error)?;
    let saved = &mut geometry.bodies[0];
    saved.name = Some(body.name.to_string());
    let id = saved.id.clone();
    ir.try_append(geometry, Default::default(), Default::default(), |_| {
        Ok(Ok::<_, Error>(()))
    })
    .map_err(geometry_error)??;
    Ok((id, quality, reason))
}

fn parameters(
    ir: &mut CadIr,
    root: &ProductDefinitionId,
    params: &p::Parameters,
    out: &mut Vec<Transfer>,
) -> Result<Params> {
    let mut ids = Params::new();
    let mut values = Vec::new();
    for (n, (name, f)) in params.formulas().iter().enumerate() {
        let value = params.value(name).map_err(invalid)?;
        let Some((unit, kind)) = unit(value.dimension.exponents()) else {
            out.push(omit(name, "parameter", "unit_unsupported"));
            continue;
        };
        let id = ParameterId::mint(format!("feruscad:design:parameter#{}", serial(n)))
            .map_err(invalid)?;
        ids.insert(name.clone(), id);
        values.push((name, f, unit, kind, value));
    }
    for (name, f, unit, kind, value) in values {
        if params.integer_bounds(name).is_some() {
            out.push(omit(name, "bounds", "integer_range_unsupported"));
        }
        let expr = if params.choice_rule(name).is_some() || params.printer_rule(name).is_some() {
            None
        } else {
            expression(f.view(), &ids).filter(|node| node.depth() <= MAX_EXPRESSION_DEPTH)
        };
        let node = if let Some(node) = expr {
            node
        } else {
            out.push(omit(name, "expression", "expression_replaced_by_value"));
            literal(value.value, value.dimension.exponents()).ok_or_else(|| invalid(name))?
        };
        ir.design.parameters.push(DesignParameter {
            id: ids[name].clone(),
            scope: root.clone(),
            name: NonBlankString::new(name.to_string()),
            owner: None,
            position: None,
            kind: Some(ValueKind::Quantity(kind)),
            unit: Some(unit),
            definition: ParameterDefinition::Expression(Expression::Neutral(Neutral(node))),
            value: Some(ParameterValue::Number(
                FiniteReal::new(value.value * scale(kind)).ok_or_else(|| invalid(name))?,
            )),
            display: None,
            tolerance: None,
            decimals: None,
            comment: None,
            native_options: Default::default(),
            source_settings: Default::default(),
            native_ref: None,
        });
        out.push(record(
            name,
            "parameter",
            Origin::Authored,
            Outcome::Translated,
            "design_parameter",
        ));
    }
    Ok(ids)
}

fn expression(f: &p::FormulaExpr, ids: &Params) -> Option<Node<ParameterRef>> {
    use p::{FormulaExpr as E, FormulaOp as Op};
    let sub = |v: &E| expression(v, ids);
    let call = |function, x: &E| {
        Some(Node::Call {
            function,
            args: vec![sub(x)?],
        })
    };
    Some(match f {
        E::Value(v) => literal(v.value, v.dimension.exponents())?,
        E::Parameter(k) => Node::Reference(ParameterRef {
            target: RefTarget::Parameter(ids.get(k)?.clone()),
            through: None,
        }),
        E::Negative(x) => Node::Unary {
            op: UnaryOp::Negate,
            operand: Box::new(sub(x)?),
        },
        E::Absolute(x) => call(Function::Abs, x)?,
        E::Sin(x) => call(Function::Sin, x)?,
        E::Cos(x) => call(Function::Cos, x)?,
        E::Tan(x) => call(Function::Tan, x)?,
        E::Sqrt(x) => call(Function::Sqrt, x)?,
        E::Floor(x) => call(Function::Floor, x)?,
        E::Squared(x) => Node::binary(BinaryOp::Power, sub(x)?, literal(2., [0; 5])?),
        E::PositiveLength(_) => return None,
        E::Both(l, op, r) => {
            let (l, r) = (sub(l)?, sub(r)?);
            match op {
                Op::Plus => Node::add(l, AddOp::Add, r),
                Op::Minus => Node::add(l, AddOp::Subtract, r),
                Op::Times => Node::mul(l, MulOp::Multiply, r),
                Op::Over => Node::mul(l, MulOp::Divide, r),
                Op::Maximum | Op::Minimum => Node::Call {
                    function: if *op == Op::Maximum {
                        Function::Max
                    } else {
                        Function::Min
                    },
                    args: vec![l, r],
                },
            }
        }
    })
}

fn feature(name: &p::Key, key: String, operation: FeatureOperation) -> Result<Feature> {
    Ok(Feature {
        id: FeatureId::mint(format!("feruscad:design:feature#{key}")).map_err(invalid)?,
        name: Some(name.to_string()),
        suppressed: None,
        definition: FeatureDefinition {
            operation,
            assembly: None,
            refine: None,
            fuzzy_tolerance: None,
        },
        placement: None,
        component: None,
        driven_by: None,
        unstated: None,
        native_ref: None,
    })
}

fn timeline(
    ir: &mut CadIr,
    product: &ProductDefinitionId,
    body: BodyId,
    n: usize,
    feature: Feature,
) -> Result<()> {
    let id = ContainerId::mint(format!("feruscad:design:container#timeline{}", serial(n)))
        .map_err(invalid)?;
    let member = Member::Feature(feature.id.clone());
    let scope = ir.scope_entry(product);
    scope.roots.push(id.clone());
    scope.current.push(CurrentState {
        at: Position::After(member.clone()),
        bodies: vec![body],
        poses: Default::default(),
        status: EvaluationStatus::Current,
        native_ref: None,
    });
    ir.design.containers.push(Container::Ordered {
        id,
        name: None,
        kind: OrderedKind::Timeline,
        members: vec![member],
        folders: vec![],
        rollback: Some(Rollback::End),
        placement: None,
    });
    ir.design.features.push(feature);
    Ok(())
}

fn joint(
    mate: &p::PlannedMate,
    rebuilt: &p::Rebuilt,
    equations: &Equations<'_>,
    occurrences: &BTreeMap<p::Key, OccurrenceId>,
    ids: &Params,
) -> std::result::Result<Joint, &'static str> {
    let connector = |side: &p::OccurrenceFace| {
        let of = occurrences
            .get(&side.of)
            .ok_or("mate_occurrence_unavailable")?;
        let name = NonBlankString::new(side.face.to_string()).ok_or("mate_face_unsupported")?;
        let mut pick = Picked::new(PickTarget::Native { within: None });
        pick.native = Some(NativeName::text(cadmpeg_ir::codec_id!("feruscad"), name));
        pick.context = Some(PickContext::Occurrence(OccurrencePath(vec![PathStep {
            occurrence: StepRef::Occurrence(of.clone()),
            configuration: None,
        }])));
        let pick = Selection::one(Anchor::Current, pick);
        Ok::<_, &'static str>(JointConnector::Entity(pick))
    };
    let parameters = rebuilt.model().parameters();
    let size = |formula| equations.size(formula).ok_or("mate_formula_unsupported");
    let unwritten = |why| match why {
        Unwritten::OutOfRange => "mate_size_unsupported",
        Unwritten::NoParameter => "parameter_unavailable",
    };
    let length = |formula| {
        let size = size(formula)?;
        size.write(parameters, ids, Length::new).map_err(unwritten)
    };
    // a face is flat or round, and no mate connects one of each
    let is_flat = is_flat(rebuilt, &mate.stays)?;
    // the solver keeps the nearer one of the two ways that flat faces can face
    let nearest = is_flat.then_some(Alignment::Nearest);
    let mut alignment = None;
    let mut native_options = NativeOptions::new();
    let kind = match &mate.rule {
        p::PlannedMateRule::Coincident => {
            alignment = nearest;
            JointKind::Coincident { offset: None }
        }
        p::PlannedMateRule::Concentric => JointKind::Concentric,
        // a flat face gives a distance its side, and only an offset from the first face has one
        p::PlannedMateRule::Distance(gap) if is_flat => {
            alignment = nearest;
            JointKind::Coincident {
                offset: Some(length(gap)?),
            }
        }
        p::PlannedMateRule::Distance(gap) => JointKind::Distance {
            distance: Some(length(gap)?),
            limits: None,
        },
        p::PlannedMateRule::Angle(angle) => {
            let size = size(angle)?;
            if let Size::Number(degrees) = size
                && recovered(degrees * scale(Quantity::ANGLE), Quantity::ANGLE) != degrees
            {
                let degrees = FiniteReal::new(degrees).ok_or("mate_size_unsupported")?;
                native_options.insert(
                    degrees_name(),
                    NativeOption::Real(Dimension::Literal(degrees)),
                );
            }
            let radians = |degrees| Angle::new(degrees * scale(Quantity::ANGLE));
            JointKind::Angle {
                angle: Some(size.write(parameters, ids, radians).map_err(unwritten)?),
                limits: None,
            }
        }
    };
    Ok(Joint {
        connectors: [connector(&mate.stays)?, connector(&mate.moves)?],
        kind,
        alignment,
        native_options,
        source_settings: Default::default(),
    })
}

fn is_flat(
    rebuilt: &p::Rebuilt,
    side: &p::OccurrenceFace,
) -> std::result::Result<bool, &'static str> {
    let occurrences = rebuilt.model().occurrences();
    let own = occurrences.iter().find(|own| own.name == side.of);
    let own = own.ok_or("mate_occurrence_unavailable")?;
    let body = rebuilt
        .part(&own.part)
        .and_then(p::RebuiltPart::single_body);
    let solid = &body.ok_or("mate_face_unsupported")?.solid;
    (solid.choose_named(&side.face).ok())
        .and_then(|faces| solid.mate_faces(&faces).ok())
        .map(|geometry| matches!(geometry, MateGeometry::Flat(_)))
        .ok_or("mate_face_unsupported")
}
