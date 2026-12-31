use super::{Error, Result, geometry_error, invalid, losses::*, scale};
use crate::{Origin, Outcome, Transfer, geometry};
use cadmpeg_codec_step::StepCodec;
use cadmpeg_core::{
    decode::{DecodeArena, DecodeContext},
    text::NonBlankString,
};
use cadmpeg_ir::{
    CadIr, Codec, ExternalDocument, Occurrence, ProductDefinition, ProductDefinitionKind, Storage,
    design::{
        container::{Container, OrderedKind, Rollback},
        dimension::{Dimension, ParameterRef, RefTarget},
        evaluation::{CurrentState, EvaluationStatus},
        expr::{AddOp, BinaryOp, Expression, Function, MulOp, Neutral, Node, UnaryOp},
        feature::{Feature, FeatureDefinition, FeatureOperation},
        ids::{ContainerId, FeatureId, ParameterId},
        names::NativeName,
        ops::{
            shared::{Joint, JointConnector, JointKind, RadialDimension},
            swept::{Primitive, PrimitiveShape},
        },
        options::{BodyForm, Boolean, SolidOutput},
        parameter::{DesignParameter, ParameterDefinition, ParameterValue},
        refs::{Member, Position},
        scope::{DesignScope, OccurrenceDesign},
        selection::{
            Anchor, OccurrencePath, PathStep, PickContext, PickTarget, Picked, Selection, StepRef,
        },
        units::{Quantity, Unit, UnitFactor, UnitSymbol, ValueKind},
    },
    ids::{IdentityKeyTail, OccurrenceId, ProductDefinitionId},
    index::ModelIndex,
    report::{Severity, decode::TransferOutcome},
    scalar::{Angle, FiniteReal, Length, NonNegativeLength, PositiveLength},
    schema::rewrite::typed::{IdentityMap, RewriteIdentities},
    tessellation::{Meshed, Tessellation, TessellationId, TessellationMesh},
    transform::Transform,
};
use feruscad_files::{
    PartName, RoundFaces, StepChild, StepGroup, StepPart, StepSchema, parametric as p, write_step,
};
use feruscad_kernel::{Id, Placement, Tolerance};
use std::{collections::BTreeMap, io::Cursor, num::NonZeroI8};

type Params = BTreeMap<p::Key, ParameterId>;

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
    {
        return Err(Error::Geometry("rebuild belongs to another design".into()));
    }
    intent(model, rebuilt, out);
    let mut ir = CadIr::empty();
    let assembly = !model.occurrences().is_empty();
    let root = ProductDefinitionId::mint("feruscad:model:product#root").map_err(invalid)?;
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
                ProductDefinitionId::mint(format!("feruscad:model:product#{n}"))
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
            match append_body(&mut ir, body, &item, source, out) {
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
        let mut scope = DesignScope::new(product.id.clone());
        scope.unproduced.extend(product.bodies.iter().cloned());
        ir.design.scopes.push(scope);
        ir.model.product_definitions.push(product);
        out.push(record(
            &part.name,
            "part",
            Origin::Authored,
            Outcome::Translated,
            "product_definition",
        ));
    }
    let mut occurrences = BTreeMap::new();
    for (n, o) in model.occurrences().iter().enumerate() {
        let id = OccurrenceId::mint(format!("feruscad:model:occurrence#{n}")).map_err(invalid)?;
        let place = rebuilt
            .place(&o.name)
            .ok_or_else(|| geometry_error(&o.name))?;
        let transform = transform(place)?;
        let mut instance = Occurrence::new(id.clone(), products[&o.part].clone(), Some(transform));
        instance.name = Some(o.name.to_string());
        document.occurrences.push(id.clone());
        occurrences.insert(o.name.clone(), id);
        ir.model.occurrences.push(instance);
        out.push(record(
            &o.name,
            "placement",
            Origin::Authored,
            Outcome::Preserved,
            "rigid_placement",
        ));
    }
    if assembly {
        ir.model.product_definitions.push(document);
        for o in model.occurrences() {
            ir.scope_entry(&root).occurrences.insert(
                occurrences[&o.name].clone(),
                OccurrenceDesign {
                    grounded: Some(o.is_held),
                    flexible: None,
                    configuration: None,
                    arrangements: Vec::new(),
                    parameters: BTreeMap::new(),
                },
            );
        }
    }
    let params = parameters(&mut ir, &root, model.parameters(), out)?;
    for (n, part) in model.parts().iter().enumerate() {
        let id = &products[&part.name];
        let local = Params::new();
        let bindings = if *id == root { &params } else { &local };
        for body in part.bodies() {
            let item = format!("{}/{}", part.name, body.name);
            if ir
                .model
                .product_definitions
                .iter()
                .any(|p| p.id == *id && p.bodies.len() == 1)
                && part.body_count() == 1
                && part.place.is_none()
                && let Some(shape) = primitive(body, bindings)
            {
                let op = FeatureOperation::Primitive(Box::new(Primitive {
                    shape,
                    placement: None,
                    output: SolidOutput {
                        body: Some(BodyForm::Solid),
                        boolean: Some(Boolean::NewBody),
                    },
                    native_options: Default::default(),
                    source_settings: Default::default(),
                }));
                timeline(
                    &mut ir,
                    id,
                    n,
                    feature(&body.first.name, format!("primitive{n}"), op)?,
                )?;
                out.push(record(
                    format!("{item}/{}", body.first.name),
                    "feature",
                    origin(body.first.origin()),
                    Outcome::Translated,
                    "editable_primitive",
                ));
                if let p::FirstWork::Pad {
                    sketch,
                    on: _,
                    height: _,
                    origin: _,
                } = &body.first.work
                {
                    out.push(record(
                        &item,
                        "sketch",
                        origin(body.first.origin()),
                        Outcome::Translated,
                        "primitive_profile",
                    ));
                    for (j, point) in sketch.points().iter().enumerate() {
                        let restored = if sketch.points().len() == 1 {
                            "Center".to_string()
                        } else {
                            format!("Corner{j}")
                        };
                        if point.name.as_str() != restored {
                            out.push(omit(
                                format!("{item}/{}", point.name),
                                "sketch_point",
                                "primitive_point_name_unsupported",
                            ));
                        }
                    }
                    for (j, _) in sketch.rules().iter().enumerate() {
                        out.push(record(
                            format!("{item}/{j}"),
                            "constraint",
                            origin(body.first.origin()),
                            Outcome::Translated,
                            "primitive_origin",
                        ));
                    }
                }
            } else {
                history(body, &item, out);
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
        if let Some(joint) = joint(mate, &occurrences, &params) {
            joints.push(feature(
                &mate.name,
                format!("mate{i}"),
                FeatureOperation::Joint(Box::new(joint)),
            )?);
            out.push(record(
                &mate.name,
                "mate",
                Origin::Authored,
                Outcome::Translated,
                "joint",
            ));
        } else {
            out.push(omit(&mate.name, "mate", "mate_formula_unsupported"));
        }
    }
    if !joints.is_empty() {
        ir.add_scope_group(
            &root,
            ContainerId::mint("feruscad:design:container#mates").map_err(invalid)?,
            joints,
        );
    }
    Ok(ir)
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
    let id =
        TessellationId::mint(format!("feruscad:mesh:tessellation#{index}")).map_err(invalid)?;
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
    source: Origin,
    out: &mut Vec<Transfer>,
) -> Result<(cadmpeg_ir::ids::BodyId, Outcome, &'static str)> {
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
    let solid = geometry::build(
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
    } else if !super::same_geometry(&body.solid, &solid.solid) {
        (Outcome::Approximated, "step_geometry_mismatch")
    } else if source == Origin::Imported {
        (Outcome::Fixed, "fixed_source_brep")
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

fn units(value: f64, exponents: [i8; 5]) -> Option<(Unit, Quantity, f64)> {
    let [l, m, t, 0, a] = exponents else {
        return None;
    };
    let q = Quantity::of(l, m, a, t);
    let factors = [
        (UnitSymbol::Mm, l),
        (UnitSymbol::Kg, m),
        (UnitSymbol::Deg, a),
        (UnitSymbol::S, t),
    ];
    Some((
        Unit(
            factors
                .into_iter()
                .filter_map(|(symbol, p)| {
                    Some(UnitFactor {
                        symbol,
                        power: NonZeroI8::new(p)?,
                    })
                })
                .collect(),
        ),
        q,
        value * scale(q),
    ))
}

fn parameters(
    ir: &mut CadIr,
    root: &ProductDefinitionId,
    params: &p::Parameters,
    out: &mut Vec<Transfer>,
) -> Result<Params> {
    let mut ids = Params::new();
    let mut values = Vec::new();
    for (name, f) in params.formulas() {
        let value = params.value(name).map_err(invalid)?;
        let Some((unit, kind, n)) = units(value.value, value.dimension.exponents()) else {
            out.push(omit(name, "parameter", "unit_unsupported"));
            continue;
        };
        let id = ParameterId::mint(format!("feruscad:design:parameter#{name}")).map_err(invalid)?;
        ids.insert(name.clone(), id);
        values.push((name, f, unit, kind, n));
    }
    for (name, f, unit, kind, n) in values {
        if params.integer_bounds(name).is_some() {
            out.push(omit(name, "bounds", "integer_range_unsupported"));
        }
        let expr = if params.choice_rule(name).is_some() || params.printer_rule(name).is_some() {
            None
        } else {
            expression(f.view(), &ids)
        };
        let node = if let Some(node) = expr {
            node
        } else {
            out.push(omit(name, "expression", "expression_replaced_by_value"));
            Node::stored(n, unit.clone()).ok_or_else(|| invalid(name))?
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
                FiniteReal::new(n).ok_or_else(|| invalid(name))?,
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
        E::Value(v) => {
            let (unit, _, n) = units(v.value, v.dimension.exponents())?;
            Node::stored(n, unit)?
        }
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
        E::Squared(x) => Node::binary(BinaryOp::Power, sub(x)?, Node::literal(2., Unit(vec![]))?),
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

fn dimension<T>(
    f: &p::Formula,
    ids: &Params,
    make: impl FnOnce(f64) -> Option<T>,
) -> Option<Dimension<T>> {
    match f.view() {
        p::FormulaExpr::Value(v) => Some(Dimension::Literal(make(v.value)?)),
        p::FormulaExpr::Parameter(name) => Some(Dimension::Parameter(ids.get(name)?.clone())),
        _ => None,
    }
}

fn primitive(body: &p::PlannedBody, ids: &Params) -> Option<PrimitiveShape> {
    if !body.then.is_empty() {
        return None;
    }
    let radius = |r| {
        Some(RadialDimension::Radius(dimension(
            r,
            ids,
            PositiveLength::new,
        )?))
    };
    let zero = p::Formula::mm(0.);
    match &body.first.work {
        p::FirstWork::Shape(p::PlannedShape::Torus {
            on,
            major_radius,
            minor_radius,
        }) if *on == p::PlannedPlane::xy() => Some(PrimitiveShape::Torus {
            radii: [Some(radius(major_radius)?), Some(radius(minor_radius)?)],
            latitudes: None,
            longitude: None,
        }),
        p::FirstWork::Shape(p::PlannedShape::Cone {
            on,
            bottom_radius,
            top_radius,
            height,
        }) if *on == p::PlannedPlane::xy() => {
            let r = |v| {
                Some(RadialDimension::Radius(dimension(
                    v,
                    ids,
                    NonNegativeLength::new,
                )?))
            };
            Some(PrimitiveShape::Cone {
                radii: [Some(r(bottom_radius)?), Some(r(top_radius)?)],
                height: Some(dimension(height, ids, PositiveLength::new)?),
                angle: None,
            })
        }
        p::FirstWork::Shape(p::PlannedShape::Sphere { center, radius: r })
            if center.iter().all(|v| *v == zero) =>
        {
            Some(PrimitiveShape::Sphere {
                radius: Some(radius(r)?),
                latitudes: None,
                longitude: None,
            })
        }
        p::FirstWork::Pad {
            on,
            sketch,
            height,
            origin: _,
        } if *on == p::PlannedPlane::xy()
            && sketch.holes().is_empty()
            && sketch.points().len() == 4 =>
        {
            let p::PlannedLoop::Polygon(points) = sketch.outline() else {
                return None;
            };
            let [a, b, c, d] = points.as_slice() else {
                return None;
            };
            let [
                p::PlannedRule::Coordinates {
                    point: pa,
                    x: x0,
                    y: y0,
                },
                p::PlannedRule::Coordinates {
                    point: pb,
                    x: w,
                    y: y1,
                },
                p::PlannedRule::Coordinates {
                    point: pc,
                    x: w2,
                    y: h,
                },
                p::PlannedRule::Coordinates {
                    point: pd,
                    x: x3,
                    y: h2,
                },
            ] = sketch.rules()
            else {
                return None;
            };
            if [a, b, c, d] != [pa, pb, pc, pd]
                || *x0 != zero
                || *y0 != zero
                || *x3 != zero
                || *y1 != zero
                || w != w2
                || h != h2
            {
                return None;
            }
            let length = |v| dimension(v, ids, PositiveLength::new);
            Some(PrimitiveShape::Box {
                size: [Some(length(w)?), Some(length(h)?), Some(length(height)?)],
            })
        }
        p::FirstWork::Pad {
            on,
            sketch,
            height,
            origin: _,
        } if *on == p::PlannedPlane::xy()
            && sketch.holes().is_empty()
            && sketch.points().len() == 1 =>
        {
            let p::PlannedLoop::Circle { center, radius: r } = sketch.outline() else {
                return None;
            };
            let [p::PlannedRule::Coordinates { point, x, y }] = sketch.rules() else {
                return None;
            };
            if point != center || *x != zero || *y != zero {
                return None;
            }
            Some(PrimitiveShape::Cylinder {
                radius: Some(radius(r)?),
                height: Some(dimension(height, ids, PositiveLength::new)?),
                angle: None,
            })
        }
        _ => None,
    }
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
    n: usize,
    feature: Feature,
) -> Result<()> {
    let id =
        ContainerId::mint(format!("feruscad:design:container#timeline{n}")).map_err(invalid)?;
    let member = Member::Feature(feature.id.clone());
    let scope = ir.scope_entry(product);
    scope.roots.push(id.clone());
    scope.current.push(CurrentState {
        at: Position::After(member.clone()),
        bodies: std::mem::take(&mut scope.unproduced).into_iter().collect(),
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
    m: &p::PlannedMate,
    occurrences: &BTreeMap<p::Key, OccurrenceId>,
    ids: &Params,
) -> Option<Joint> {
    let connector = |side: &p::OccurrenceFace| {
        let mut pick = Picked::new(PickTarget::Native { within: None });
        pick.native = Some(NativeName::text(
            cadmpeg_ir::codec_id!("feruscad"),
            NonBlankString::new(side.face.to_string())?,
        ));
        pick.context = Some(PickContext::Occurrence(OccurrencePath(vec![PathStep {
            occurrence: StepRef::Occurrence(occurrences.get(&side.of)?.clone()),
            configuration: None,
        }])));
        Some(JointConnector::Entity(Selection::one(
            Anchor::Current,
            pick,
        )))
    };
    let kind = match &m.rule {
        p::PlannedMateRule::Coincident => JointKind::Coincident { offset: None },
        p::PlannedMateRule::Concentric => JointKind::Concentric,
        p::PlannedMateRule::Distance(f) => JointKind::Distance {
            distance: Some(dimension(f, ids, Length::new)?),
            limits: None,
        },
        p::PlannedMateRule::Angle(f) => JointKind::Angle {
            angle: Some(dimension(f, ids, |x| Angle::new(x.to_radians()))?),
            limits: None,
        },
    };
    Some(Joint {
        connectors: [connector(&m.stays)?, connector(&m.moves)?],
        kind,
        alignment: None,
        native_options: Default::default(),
        source_settings: Default::default(),
    })
}
