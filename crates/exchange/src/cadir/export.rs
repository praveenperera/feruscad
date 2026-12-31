use super::{Error, Result, geometry_error, invalid, losses::*, scale};
use crate::{Origin, Outcome, Transfer, geometry};
use cadmpeg_codec_step::StepCodec;
use cadmpeg_core::{
    CodecError,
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
    document::EntityRewrite,
    ids::{IdentityKeyTail, OccurrenceId, ProductDefinitionId},
    scalar::{Angle, FiniteReal, Length, NonNegativeLength, PositiveLength},
    schema::rewrite::typed::{IdentityMap, RewriteIdentities},
    transform::Transform,
};
use feruscad_files::{
    PartName, RoundFaces, StepChild, StepGroup, StepPart, StepSchema, parametric as p, write_step,
};
use feruscad_kernel::Placement;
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
            let (id, quality) = append_body(&mut ir, body)?;
            if !assembly && part.place.is_some() {
                let place = rebuilt
                    .place(&part.name)
                    .ok_or_else(|| geometry_error(&part.name))?;
                ir.geometry
                    .bodies
                    .last_mut()
                    .ok_or_else(|| geometry_error(&body.name))?
                    .transform = Some(transform(place)?);
            }
            product.bodies.push(id);
            let source = part
                .body(&body.name)
                .map_or(Origin::Authored, |b| origin(b.first.origin()));
            out.push(record(
                &item,
                "geometry",
                source,
                quality,
                if quality == Outcome::Preserved {
                    "exact_brep"
                } else {
                    "faceted_brep"
                },
            ));
        }
        // Install child scopes before computing the assembly's unproduced bodies.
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
                    ..Default::default()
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
            if part.body_count() == 1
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
                if let p::FirstWork::Pad { sketch, .. } = &body.first.work {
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

// Each independent STEP decode starts its own identity space.
struct LocalGeometry<'a, 'b> {
    ctx: &'a DecodeContext<'b>,
    map: IdentityMap<'a>,
}
impl EntityRewrite for LocalGeometry<'_, '_> {
    type Error = CodecError;
    fn rewrite<T: RewriteIdentities>(&mut self, entity: T) -> std::result::Result<T, CodecError> {
        entity.rewrite_identities(self.ctx, &mut self.map)
    }
}

fn append_body(
    ir: &mut CadIr,
    body: &p::RebuiltBody,
) -> Result<(cadmpeg_ir::ids::BodyId, Outcome)> {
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
    let quality = if step.curved.facets == 0 {
        Outcome::Preserved
    } else {
        Outcome::Approximated
    };
    let options = geometry::decode_options();
    let decoded = StepCodec::default()
        .decode(&mut Cursor::new(step.text().as_bytes()), &options)
        .map_err(geometry_error)?;
    let g = decoded.into_parts().0.geometry;
    if g.bodies.len() != 1
        || g.bodies[0].kind != cadmpeg_ir::topology::BodyKind::Solid
        || g.bodies[0].unstated.is_some()
    {
        return Err(geometry_error("expected one solid per rebuilt body"));
    }
    let arena = DecodeArena::new();
    let (ctx, _) = DecodeContext::from_root_bytes(step.text().as_bytes(), &arena, &options.policy)
        .map_err(geometry_error)?;
    let index = ir.geometry.bodies.len();
    let tail = IdentityKeyTail::try_new(format!("_body{index}")).map_err(invalid)?;
    let mut rewrite = LocalGeometry {
        ctx: &ctx,
        map: IdentityMap::key_tail(&tail),
    };
    ir.geometry
        .extend_rewritten(g, &mut rewrite)
        .map_err(geometry_error)?;
    rewrite.map.finish().map_err(geometry_error)?;
    drop(rewrite);
    ctx.finish_session().map_err(geometry_error)?;
    let saved = &mut ir.geometry.bodies[index];
    saved.name = Some(body.name.to_string());
    Ok((saved.id.clone(), quality))
}

fn units(value: feruscad_units::Quantity) -> Option<(Unit, Quantity, f64)> {
    let [l, m, t, 0, a] = value.dimension.exponents() else {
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
        value.value * scale(q),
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
        let Some((unit, kind, n)) = units(value) else {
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
            let (unit, _, n) = units(*v)?;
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
            on, sketch, height, ..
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
            on, sketch, height, ..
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
