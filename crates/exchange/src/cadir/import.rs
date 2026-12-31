use super::{Result, invalid, losses::*, scale};
use crate::{Outcome, Transfer, geometry};
use cadmpeg_ir::{
    CadIr, ProductDefinition, ProductDefinitionKind, Storage,
    design::{
        dimension::{Dimension, ParameterRef},
        expr::{AddOp, BinaryOp, Expression, Function, MulOp, Neutral, Node, UnaryOp},
        feature::{Feature, FeatureOperation},
        ids::ParameterId,
        names::NativeNameValue,
        ops::{
            shared::{Joint, JointConnector, JointKind, RadialDimension},
            swept::PrimitiveShape,
        },
        options::{BodyForm, Boolean},
        parameter::{DesignParameter, ParameterValue},
        refs::{Member, Position},
        selection::{Anchor, PathStep, PickContext, PickTarget, Picked, Picks, Selection, StepRef},
        units::{Quantity, ValueKind},
    },
    ids::{OccurrenceId, ProductDefinitionId},
    index::ModelIndex,
    scalar::{NonNegativeLength, PositiveLength},
    tessellation::{MeshProperty, Meshed, TessellationMesh},
    topology::BodyKind,
};
use feruscad_files::parametric::{self as p, Formula, Key};
use feruscad_kernel::{FaceName, Mesh, Placement, Tolerance, v2, v3};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[cfg(feature = "fusion")]
use crate::geometry::placement;

// geometry::placement is only compiled by Fusion.
#[cfg(not(feature = "fusion"))]
fn placement(rows: [[f64; 4]; 3]) -> eyre::Result<feruscad_kernel::Placement> {
    use feruscad_kernel::{Affine, Placement};
    let [x, y, z, origin] = [0, 1, 2, 3].map(|i| v3(rows[0][i], rows[1][i], rows[2][i]));
    Ok(Placement::new(Affine::from_columns(x, y, z, origin)?)?)
}

type Params = BTreeMap<ParameterId, Key>;

#[derive(Default)]
struct Names(BTreeSet<Key>);
impl Names {
    fn key(&mut self, name: Option<&str>, id: &str, out: &mut Vec<Transfer>) -> Result<Key> {
        if let Some(k) = name.and_then(|s| s.parse::<Key>().ok())
            && self.0.insert(k.clone())
        {
            return Ok(k);
        }
        if name.is_some() {
            out.push(unsupported(id, "name", "name_replaced"));
        }
        let mut n = self.0.len();
        loop {
            let k: Key = format!("Item{n}").parse().map_err(invalid)?;
            if self.0.insert(k.clone()) {
                return Ok(k);
            }
            n += 1;
        }
    }
}

pub(super) fn translate(ir: &CadIr, out: &mut Vec<Transfer>) -> Result<(Key, p::ModelParts)> {
    let mut report = cadmpeg_ir::validate::validate_neutral(ir).map_err(invalid)?;
    let mut mismatches = BTreeSet::new();
    report.findings.retain(|finding| {
        if finding.rule.as_str() == "design.expression-root-does-not-parameter-kind"
            && let Some(id) = finding.entity.as_deref()
            && let Some(param) = ir.design.parameters.iter().find(|p| p.id.as_str() == id)
            && cached(param).is_some()
        {
            mismatches.insert(param.id.clone());
            return false;
        }
        true
    });
    if !report.is_ok() {
        return Err(invalid(report.findings));
    }
    other_arenas(ir, out);
    let (parameters, ids) = parameters(ir, &mismatches, out)?;
    let mut parts = p::ModelParts {
        parameters,
        ..Default::default()
    };
    let index = ModelIndex::new_model_only(ir);
    let mut prototypes = BTreeMap::new();
    let mut names = Names::default();
    let mut used = BTreeSet::new();
    let mut root = None;
    for product in &ir.model.product_definitions {
        let ProductDefinition {
            id,
            kind,
            source_name,
            label,
            description,
            part_number,
            title,
            bom_properties,
            generated_from,
            storage,
            bodies: body_ids,
            occurrences: children,
            instance_bodies,
            representations,
            default_representation,
            units,
            general_tolerance,
            unstated,
            active,
            native_ref,
        } = product;
        let id = id.as_str();
        if product.is_root() {
            root = title.as_deref().or(source_name.as_deref());
        }
        if unstated.is_some() {
            out.push(Transfer::imported(
                id,
                "product",
                Outcome::Missing,
                "incomplete_product",
            ));
        }
        for instance in instance_bodies {
            for body in &instance.bodies {
                out.push(unsupported(
                    body.as_str(),
                    "body",
                    "instance_body_unsupported",
                ));
            }
        }
        if !instance_bodies.is_empty()
            || representations.is_some()
            || default_representation.is_some()
            || units.is_some()
            || native_ref.is_some()
            || !bom_properties.is_empty()
            || general_tolerance.is_some()
            || description.is_some()
            || part_number.is_some()
            || generated_from.is_some()
            || active.is_some()
            || label.is_some() && source_name.is_some() && label != source_name
            || title.is_some() && !product.is_root()
            || matches!(
                kind,
                Some(
                    ProductDefinitionKind::Group
                        | ProductDefinitionKind::LinkGroup
                        | ProductDefinitionKind::Object
                )
            )
            || matches!(storage, Storage::File {document, source} if source.is_some() || *document != Default::default())
        {
            out.push(unsupported(id, "product", "product_metadata_unsupported"));
        }
        if matches!(storage, Storage::External(_)) {
            out.push(Transfer::imported(
                id,
                "product",
                Outcome::Missing,
                "external_document_unresolved",
            ));
            continue;
        }
        let mut bodies = Vec::new();
        let mut body_names = Names::default();
        for body_id in body_ids {
            let item = body_id.as_str();
            let Some(body) = ir.geometry.bodies.iter().find(|b| b.id == *body_id) else {
                out.push(Transfer::imported(
                    item,
                    "body",
                    Outcome::Missing,
                    "body_unavailable",
                ));
                continue;
            };
            let cadmpeg_ir::topology::Body {
                id: _,
                kind,
                transform,
                name: body_name,
                color,
                visible,
                unstated,
            } = body;
            if color.is_some() || *visible == Some(false) {
                out.push(unsupported(item, "appearance", "body_display_unsupported"));
            }
            if *kind != BodyKind::Solid || unstated.is_some() {
                out.push(unsupported(item, "body", "incomplete_or_non_solid"));
                continue;
            }
            let Some(place) = placement(transform.unwrap_or_default().affine_rows()).ok() else {
                out.push(unsupported(item, "placement", "non_rigid_body"));
                continue;
            };
            let exact = match geometry::build(&ir.geometry, &index, body_id, Tolerance::STANDARD) {
                Ok(exact) => exact,
                Err(e) => {
                    let mut loss = unsupported(item, "geometry", "brep_conversion_failed");
                    loss.consequence = Some(e.to_string());
                    out.push(loss);
                    continue;
                }
            };
            let solid = if transform.is_some() {
                match exact.solid.moved(place.map()) {
                    Ok(solid) => Arc::new(solid),
                    Err(e) => {
                        out.push(
                            unsupported(item, "placement", "body_transform_failed")
                                .detail(e.to_string()),
                        );
                        continue;
                    }
                }
            } else {
                exact.solid
            };
            let name = body_names.key(body_name.as_deref(), item, out)?;
            let mut first = p::FirstFeature {
                name: "Imported".parse().map_err(invalid)?,
                work: p::FirstWork::Imported(Arc::clone(&solid)),
            };
            if transform.is_none()
                && product.bodies.len() == 1
                && let Some(scope) = ir.design.scopes.iter().find(|s| s.definition == product.id)
                && let [state] = scope.current.as_slice()
                && state.status == cadmpeg_ir::design::evaluation::EvaluationStatus::Current
                && state.bodies == product.bodies
                && let Position::After(Member::Feature(feature_id)) = &state.at
                && let Some(f) = ir.design.features.iter().find(|f| f.id == *feature_id)
                && let Some(editable) = primitive(f, &ids)
                && agrees(&name, &editable, &parts.parameters, &solid)
            {
                first = editable;
                used.insert(f.id.clone());
                out.push(Transfer::imported(
                    f.id.as_str(),
                    "feature",
                    Outcome::Translated,
                    "editable_primitive",
                ));
            }
            bodies.push(p::PlannedBody {
                name,
                first,
                then: vec![],
            });
            out.push(Transfer::imported(
                item,
                "geometry",
                Outcome::Preserved,
                "exact_brep",
            ));
        }
        for mesh in &ir.model.tessellations {
            let Meshed::Definition {
                definition,
                name,
                color,
                visible,
            } = &mesh.of
            else {
                continue;
            };
            if *definition != product.id {
                continue;
            }
            let item = mesh.id.as_str();
            if mesh.state.is_some() {
                out.push(unsupported(item, "state", "non_current_mesh"));
                continue;
            }
            if color.is_some() || visible.is_some() {
                out.push(unsupported(item, "appearance", "mesh_display_unsupported"));
            }
            for property in mesh.stated_properties() {
                let field = match property {
                    MeshProperty::ChordalDeflection
                    | MeshProperty::Strips
                    | MeshProperty::FeatureEdges
                    | MeshProperty::TriangleGroups => "mesh",
                    MeshProperty::SourceObject => "source",
                    MeshProperty::CornerNormals
                    | MeshProperty::TextureAssignments
                    | MeshProperty::TextureCoordinates
                    | MeshProperty::Channels
                    | MeshProperty::Colors => "appearance",
                };
                out.push(
                    unsupported(item, field, "mesh_attributes_unsupported").detail(property.name()),
                );
            }
            match mesh.mesh() {
                TessellationMesh::ShadedList {
                    vertices: _,
                    triangles: _,
                }
                | TessellationMesh::ShadedStrips { strips: _ } => out.push(unsupported(
                    item,
                    "appearance",
                    "vertex_normals_unsupported",
                )),
                TessellationMesh::List {
                    vertices: _,
                    triangles: _,
                }
                | TessellationMesh::CornerShadedList {
                    vertices: _,
                    triangles: _,
                }
                | TessellationMesh::Strips { strips: _ } => {}
            }
            let points = mesh
                .vertices()
                .into_iter()
                .map(|p| {
                    let p = p.get();
                    v3(p.x, p.y, p.z)
                })
                .collect();
            match Mesh::new(points, mesh.triangles()).and_then(Mesh::to_solid) {
                Ok(solid) => {
                    bodies.push(p::PlannedBody {
                        name: body_names.key(name.as_ref().map(|n| n.as_str()), item, out)?,
                        first: p::FirstFeature {
                            name: "Imported".parse().map_err(invalid)?,
                            work: p::FirstWork::Imported(Arc::new(solid)),
                        },
                        then: vec![],
                    });
                    out.push(Transfer::imported(
                        item,
                        "geometry",
                        Outcome::Approximated,
                        "tessellated_solid",
                    ));
                }
                Err(_) => out.push(unsupported(item, "geometry", "mesh_not_closed")),
            }
        }
        if bodies.is_empty() {
            if children.is_empty() {
                out.push(Transfer::imported(
                    id,
                    "product",
                    Outcome::Missing,
                    "no_usable_body",
                ));
            }
            continue;
        }
        let name = names.key(
            product.source_name.as_deref().or(product.label.as_deref()),
            id,
            out,
        )?;
        prototypes.insert(product.id.clone(), name.clone());
        parts.parts.push(p::PlannedPart::new_bodies(name, bodies)?);
        out.push(Transfer::imported(
            id,
            "part",
            Outcome::Translated,
            "planned_part",
        ));
    }
    for mesh in &ir.model.tessellations {
        if !matches!(
            mesh.of,
            Meshed::Definition {
                definition: _,
                name: _,
                color: _,
                visible: _
            }
        ) {
            out.push(unsupported(
                mesh.id.as_str(),
                "tessellation",
                "display_mesh_unsupported",
            ));
        }
    }
    let model_name = Names::default().key(root, "document", out)?;
    let occurrences = assemble(ir, &prototypes, &mut parts, out)?;
    for f in &ir.design.features {
        if used.contains(&f.id) {
            continue;
        }
        let id = f.id.as_str();
        if let FeatureOperation::Joint(j) = &f.definition.operation {
            if let Some(mate) = mate(f, j, &occurrences, &ids) {
                parts.mates.push(mate);
                if p::ParametricModel::new(model_name.clone(), parts.clone())
                    .is_ok_and(|m| m.rebuild().is_ok())
                {
                    used.insert(f.id.clone());
                    out.push(Transfer::imported(
                        id,
                        "mate",
                        Outcome::Translated,
                        "planned_mate",
                    ));
                    continue;
                }
                parts.mates.pop();
            }
            out.push(unsupported(
                id,
                "joint",
                "joint_or_face_reference_unsupported",
            ));
        } else {
            out.push(unsupported(id, "feature", "feature_unsupported"));
        }
    }
    for container in &ir.design.containers {
        if !container
            .members()
            .into_iter()
            .all(|m| matches!(m,Member::Feature(id) if used.contains(id)))
        {
            out.push(unsupported(
                container.id().as_str(),
                "container",
                "history_container_unsupported",
            ));
        }
    }
    Ok((model_name, parts))
}

struct Assembly<'a> {
    products: BTreeMap<ProductDefinitionId, &'a ProductDefinition>,
    instances: BTreeMap<OccurrenceId, &'a cadmpeg_ir::Occurrence>,
    scopes: BTreeMap<ProductDefinitionId, &'a cadmpeg_ir::design::scope::DesignScope>,
    prototypes: &'a BTreeMap<ProductDefinitionId, Key>,
    path: BTreeSet<ProductDefinitionId>,
    visited: BTreeSet<ProductDefinitionId>,
    direct: BTreeMap<OccurrenceId, Key>,
    names: Names,
    placed: Vec<p::Occurrence>,
    remaining: u64,
}

fn assemble(
    ir: &CadIr,
    prototypes: &BTreeMap<ProductDefinitionId, Key>,
    parts: &mut p::ModelParts,
    out: &mut Vec<Transfer>,
) -> Result<BTreeMap<OccurrenceId, Key>> {
    if ir.model.occurrences.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut assembly = Assembly {
        products: ir
            .model
            .product_definitions
            .iter()
            .map(|p| (p.id.clone(), p))
            .collect(),
        instances: ir
            .model
            .occurrences
            .iter()
            .map(|o| (o.id.clone(), o))
            .collect(),
        scopes: ir
            .design
            .scopes
            .iter()
            .map(|s| (s.definition.clone(), s))
            .collect(),
        prototypes,
        path: BTreeSet::new(),
        visited: BTreeSet::new(),
        direct: BTreeMap::new(),
        names: Names::default(),
        placed: vec![],
        remaining: geometry::decode_options().policy.limits.max_entities,
    };
    for root in ir.model.product_definitions.iter().filter(|p| p.is_root()) {
        if let Some(part) = prototypes.get(&root.id) {
            assembly.placed.push(p::Occurrence {
                name: assembly
                    .names
                    .key(Some(part.as_str()), root.id.as_str(), out)?,
                part: part.clone(),
                place: Placement::STILL,
                is_held: true,
            });
        }
        assembly.visit(root, Placement::STILL, out)?;
    }
    for product in &ir.model.product_definitions {
        if !assembly.visited.contains(&product.id) {
            out.push(unsupported(
                product.id.as_str(),
                "assembly",
                "unreachable_product",
            ));
        }
    }
    parts.occurrences = assembly.placed;
    let placed: BTreeSet<_> = parts.occurrences.iter().map(|o| &o.part).collect();
    parts.parts.retain(|p| placed.contains(&p.name));
    Ok(assembly.direct)
}

impl Assembly<'_> {
    fn visit(
        &mut self,
        product: &ProductDefinition,
        world: Placement,
        out: &mut Vec<Transfer>,
    ) -> Result<()> {
        self.path.insert(product.id.clone());
        self.visited.insert(product.id.clone());
        for key in &product.occurrences {
            let id = key.as_str();
            if self.remaining == 0 || self.path.len() > 64 {
                out.push(unsupported(id, "assembly", "assembly_expansion_limit"));
                break;
            }
            self.remaining -= 1;
            let Some(&instance) = self.instances.get(key) else {
                out.push(unsupported(id, "occurrence", "occurrence_unavailable"));
                continue;
            };
            let cadmpeg_ir::Occurrence {
                id: _,
                prototype,
                transform,
                suppressed,
                visible,
                excluded_from_bom,
                representation,
                overrides,
                name,
                native_ref,
            } = instance;
            if *suppressed == Some(true) {
                out.push(unsupported(id, "occurrence", "suppressed_occurrence"));
                continue;
            }
            if !overrides.is_empty()
                || *visible == Some(false)
                || *excluded_from_bom == Some(true)
                || representation.is_some()
                || native_ref.is_some()
            {
                out.push(unsupported(
                    id,
                    "occurrence",
                    "occurrence_overrides_unsupported",
                ));
            }
            let Some(&child) = self.products.get(prototype) else {
                out.push(Transfer::imported(
                    id,
                    "occurrence",
                    Outcome::Missing,
                    "prototype_unavailable",
                ));
                continue;
            };
            if self.path.contains(prototype) {
                out.push(unsupported(id, "assembly", "assembly_cycle"));
                continue;
            }
            if !child.occurrences.is_empty() {
                out.push(unsupported(id, "assembly", "nested_assembly_flattened"));
            }
            let Some(transform) = transform else {
                out.push(Transfer::imported(
                    id,
                    "occurrence",
                    Outcome::Missing,
                    "placement_unknown",
                ));
                continue;
            };
            let Ok(local) = placement(transform.affine_rows()) else {
                out.push(unsupported(id, "placement", "non_rigid_occurrence"));
                continue;
            };
            let Ok(place) = Placement::new(local.then(world).map()) else {
                out.push(unsupported(id, "placement", "world_placement_unavailable"));
                continue;
            };
            let grounded = self
                .scopes
                .get(&product.id)
                .and_then(|s| s.occurrences.get(key))
                .and_then(|d| d.grounded);
            if grounded.is_none() {
                out.push(Transfer::imported(
                    id,
                    "grounded",
                    Outcome::Fixed,
                    "grounding_unknown",
                ));
            }
            if let Some(part) = self.prototypes.get(prototype) {
                let name = self.names.key(name.as_deref(), id, out)?;
                let direct = self.path.len() == 1;
                if direct {
                    self.direct.insert(key.clone(), name.clone());
                }
                self.placed.push(p::Occurrence {
                    name,
                    part: part.clone(),
                    place,
                    is_held: grounded.unwrap_or(true),
                });
                if direct {
                    out.push(Transfer::imported(
                        id,
                        "placement",
                        Outcome::Preserved,
                        "rigid_placement",
                    ));
                } else {
                    out.push(Transfer::imported(
                        id,
                        "placement",
                        Outcome::Translated,
                        "composed_world_placement",
                    ));
                }
            } else if child.occurrences.is_empty() {
                out.push(Transfer::imported(
                    id,
                    "occurrence",
                    Outcome::Missing,
                    "prototype_unavailable",
                ));
            }
            self.visit(child, place, out)?;
        }
        self.path.remove(&product.id);
        Ok(())
    }
}

fn quantity(n: f64, kind: Quantity) -> Option<Formula> {
    let value = n / scale(kind);
    if !value.is_finite() {
        return None;
    }
    Some(match kind {
        Quantity::REAL => Formula::number(value),
        Quantity::LENGTH => Formula::mm(value),
        Quantity::ANGLE => Formula::degrees(value),
        _ => {
            let p::FormulaExpr::Value(mut amount) = *Formula::number(value).view() else {
                return None;
            };
            for (unit, exponent) in [
                (Formula::mm(1.), kind.length),
                (Formula::degrees(1.), kind.angle),
                (Formula::value("1t".parse().ok()?), kind.mass),
                (Formula::value("1s".parse().ok()?), kind.time),
            ] {
                let p::FormulaExpr::Value(base) = unit.view() else {
                    return None;
                };
                amount.dimension = amount
                    .dimension
                    .times(base.dimension.power(exponent).ok()?)
                    .ok()?;
            }
            Formula::value(amount)
        }
    })
}

fn cached(param: &DesignParameter) -> Option<Formula> {
    match (&param.value, &param.kind) {
        (Some(ParameterValue::Number(n)), Some(ValueKind::Quantity(q))) => quantity(n.get(), *q),
        (Some(ParameterValue::Integer(n)), Some(ValueKind::Integer)) => {
            Some(Formula::number(*n as f64))
        }
        _ => None,
    }
}

fn parameters(
    ir: &CadIr,
    mismatches: &BTreeSet<ParameterId>,
    out: &mut Vec<Transfer>,
) -> Result<(p::Parameters, Params)> {
    let mut names = Names::default();
    let mut ids = Params::new();
    for param in &ir.design.parameters {
        let key = names.key(
            param.name.as_ref().map(|s| s.as_str()),
            param.id.as_str(),
            out,
        )?;
        ids.insert(param.id.clone(), key);
    }
    let mut pending = Vec::new();
    let mut rows = Vec::new();
    for param in &ir.design.parameters {
        let DesignParameter {
            id,
            scope,
            owner,
            position,
            name: _,
            kind,
            unit,
            definition,
            value: _,
            display,
            tolerance,
            decimals,
            comment,
            native_options,
            source_settings,
            native_ref,
        } = param;
        let id = id.as_str();
        if owner.is_some()
            || !ir
                .model
                .product_definitions
                .iter()
                .any(|p| p.is_root() && p.id == *scope)
            || position.is_some()
            || native_ref.is_some()
            || decimals.is_some()
            || tolerance.is_some()
            || display.is_some()
            || comment.is_some()
            || !source_settings.is_empty()
            || !native_options.is_empty()
            || matches!(kind, Some(ValueKind::Integer))
        {
            out.push(unsupported(
                id,
                "parameter",
                "parameter_metadata_unsupported",
            ));
        }
        if let Some(unit) = unit
            && !matches!((unit.canonical(),kind), (Some((_,actual)),Some(ValueKind::Quantity(expected))) if actual == *expected)
        {
            out.push(unsupported(id, "unit", "parameter_unit_mismatch"));
        }
        if mismatches.contains(&param.id) {
            out.push(unsupported(id, "expression", "parameter_formula_mismatch"));
            fallback(param, &ids, &mut rows, out);
            continue;
        }
        let expr = match definition.expression() {
            Some(Expression::Neutral(Neutral(node))) => formula(node, &ids),
            _ => None,
        };
        if let Some(expr) = expr {
            pending.push((param, expr));
        } else {
            fallback(param, &ids, &mut rows, out);
        }
    }
    let mut parameters = p::Parameters::new(rows.clone()).map_err(invalid)?;
    while !pending.is_empty() {
        let before = pending.len();
        pending.retain(|(param, expr)| {
            let Ok(actual) = parameters.value_of(expr) else {
                return true;
            };
            let expected = cached(param).and_then(|f| parameters.value_of(&f).ok());
            if !expected.is_some_and(|v| {
                v.dimension == actual.dimension
                    && (v.value - actual.value).abs() <= 1e-9 * v.value.abs().max(1.)
            }) {
                out.push(unsupported(
                    param.id.as_str(),
                    "expression",
                    "parameter_formula_mismatch",
                ));
                fallback(param, &ids, &mut rows, out);
                return false;
            }
            rows.push((ids[&param.id].clone(), expr.clone()));
            out.push(Transfer::imported(
                param.id.as_str(),
                "parameter",
                Outcome::Translated,
                "formula",
            ));
            false
        });
        if pending.len() == before {
            for (param, _) in pending.drain(..) {
                out.push(unsupported(
                    param.id.as_str(),
                    "expression",
                    "parameter_formula_mismatch",
                ));
                fallback(param, &ids, &mut rows, out);
            }
        }
        parameters = p::Parameters::new(rows.clone()).map_err(invalid)?;
    }
    ids.retain(|_, name| parameters.value(name).is_ok());
    Ok((parameters, ids))
}

fn fallback(
    param: &DesignParameter,
    ids: &Params,
    rows: &mut Vec<(Key, Formula)>,
    out: &mut Vec<Transfer>,
) {
    let id = param.id.as_str();
    if let Some(value) = cached(param) {
        rows.push((ids[&param.id].clone(), value));
        out.push(Transfer::imported(
            id,
            "expression",
            Outcome::Fixed,
            "cached_parameter_value",
        ));
    } else {
        out.push(unsupported(id, "parameter", "parameter_unsupported"));
    }
}

fn formula(node: &Node<ParameterRef>, ids: &Params) -> Option<Formula> {
    let sub = |x: &Node<ParameterRef>| formula(x, ids);
    Some(match node {
        Node::Number { value, unit } => {
            let (factor, q) = unit.canonical()?;
            quantity(value.get() * factor, q)?
        }
        Node::Reference(r) => Formula::parameter(ids.get(r.local()?)?.clone()),
        Node::Unary {
            op: UnaryOp::Negate,
            operand,
        } => -sub(operand)?,
        Node::Sum { first, rest } => rest.iter().try_fold(sub(first)?, |l, (op, r)| {
            Some(match op {
                AddOp::Add => l + sub(r)?,
                AddOp::Subtract => l - sub(r)?,
            })
        })?,
        Node::Product { first, rest } => rest.iter().try_fold(sub(first)?, |l, (op, r)| {
            Some(match op {
                MulOp::Multiply => l * sub(r)?,
                MulOp::Divide => l / sub(r)?,
            })
        })?,
        Node::Binary {
            op: BinaryOp::Power,
            left,
            right,
        } if sub(right)? == Formula::number(2.) => sub(left)?.squared(),
        Node::Call { function, args } => match (function, args.as_slice()) {
            (Function::Sin, [x]) => sub(x)?.sin(),
            (Function::Cos, [x]) => sub(x)?.cos(),
            (Function::Tan, [x]) => sub(x)?.tan(),
            (Function::Abs, [x]) => sub(x)?.abs(),
            (Function::Sqrt, [x]) => sub(x)?.sqrt(),
            (Function::Floor, [x]) => sub(x)?.floor(),
            (Function::Min, [a, b]) => sub(a)?.min(sub(b)?),
            (Function::Max, [a, b]) => sub(a)?.max(sub(b)?),
            _ => return None,
        },
        _ => return None,
    })
}

fn dimension<T>(
    d: &Dimension<T>,
    ids: &Params,
    literal: impl FnOnce(&T) -> Formula,
) -> Option<Formula> {
    Some(match d {
        Dimension::Literal(v) => literal(v),
        Dimension::Parameter(id) => Formula::of(ids.get(id)?),
        Dimension::Negated(id) => -Formula::of(ids.get(id)?),
    })
}

fn plain(f: &Feature) -> bool {
    f.native_ref.is_none()
        && f.placement.is_none()
        && f.suppressed.is_none()
        && f.driven_by.is_none()
        && f.definition.assembly.is_none()
        && f.definition.refine.is_none()
        && f.definition.fuzzy_tolerance.is_none()
        && f.component.is_none()
        && f.unstated.is_none()
}

fn agrees(
    name: &Key,
    feature: &p::FirstFeature,
    parameters: &p::Parameters,
    solid: &feruscad_kernel::Solid,
) -> bool {
    let parts = p::ModelParts {
        parts: vec![p::PlannedPart::single(
            name.clone(),
            feature.clone(),
            vec![],
        )],
        parameters: parameters.clone(),
        ..Default::default()
    };
    let Ok(model) = p::ParametricModel::new(name.clone(), parts) else {
        return false;
    };
    let Ok(rebuilt) = model.rebuild() else {
        return false;
    };
    let Some(body) = rebuilt.part(name).and_then(p::RebuiltPart::single_body) else {
        return false;
    };
    super::same_geometry(&body.solid, solid)
}

fn primitive(f: &Feature, ids: &Params) -> Option<p::FirstFeature> {
    let FeatureOperation::Primitive(op) = &f.definition.operation else {
        return None;
    };
    if !plain(f)
        || op.placement.is_some()
        || op.output.body != Some(BodyForm::Solid)
        || op.output.boolean != Some(Boolean::NewBody)
        || !op.native_options.is_empty()
        || !op.source_settings.is_empty()
    {
        return None;
    }
    let length = |d: &Dimension<PositiveLength>| dimension(d, ids, |v| Formula::mm(v.get()));
    let zero = || Formula::mm(0.);
    let work = match &op.shape {
        PrimitiveShape::Box {
            size: [Some(w), Some(h), Some(height)],
        } => {
            let (w, h) = (length(w)?, length(h)?);
            let mut points = Vec::new();
            let mut rules = Vec::new();
            let mut corners = Vec::new();
            for (i, (x, y)) in [
                (zero(), zero()),
                (w.clone(), zero()),
                (w, h.clone()),
                (zero(), h),
            ]
            .into_iter()
            .enumerate()
            {
                let point: Key = format!("Corner{i}").parse().ok()?;
                points.push(p::PlannedPoint {
                    name: point.clone(),
                    near: v2(0., 0.),
                });
                corners.push(point.clone());
                rules.push(p::PlannedRule::Coordinates { point, x, y });
            }
            let sketch =
                p::PlannedSketch::new(points, rules, p::PlannedLoop::Polygon(corners), vec![])
                    .ok()?;
            p::FirstWork::Pad {
                on: p::PlannedPlane::xy(),
                sketch,
                height: length(height)?,
                origin: p::StepOrigin::Authored,
            }
        }
        PrimitiveShape::Torus {
            radii:
                [
                    Some(RadialDimension::Radius(major)),
                    Some(RadialDimension::Radius(minor)),
                ],
            latitudes: None,
            longitude: None,
        } => p::FirstWork::Shape(p::PlannedShape::Torus {
            on: p::PlannedPlane::xy(),
            major_radius: length(major)?,
            minor_radius: length(minor)?,
        }),
        PrimitiveShape::Cone {
            radii:
                [
                    Some(RadialDimension::Radius(bottom)),
                    Some(RadialDimension::Radius(top)),
                ],
            height: Some(h),
            angle: None,
        } => {
            let radius =
                |d: &Dimension<NonNegativeLength>| dimension(d, ids, |v| Formula::mm(v.get()));
            p::FirstWork::Shape(p::PlannedShape::Cone {
                on: p::PlannedPlane::xy(),
                bottom_radius: radius(bottom)?,
                top_radius: radius(top)?,
                height: length(h)?,
            })
        }
        PrimitiveShape::Sphere {
            radius: Some(RadialDimension::Radius(r)),
            latitudes: None,
            longitude: None,
        } => p::FirstWork::Shape(p::PlannedShape::Sphere {
            center: [zero(), zero(), zero()],
            radius: length(r)?,
        }),
        PrimitiveShape::Cylinder {
            radius: Some(RadialDimension::Radius(r)),
            height: Some(h),
            angle: None,
        } => {
            let center: Key = "Center".parse().ok()?;
            let sketch = p::PlannedSketch::new(
                vec![p::PlannedPoint {
                    name: center.clone(),
                    near: v2(0., 0.),
                }],
                vec![p::PlannedRule::Coordinates {
                    point: center.clone(),
                    x: zero(),
                    y: zero(),
                }],
                p::PlannedLoop::Circle {
                    center,
                    radius: length(r)?,
                },
                vec![],
            )
            .ok()?;
            p::FirstWork::Pad {
                on: p::PlannedPlane::xy(),
                sketch,
                height: length(h)?,
                origin: p::StepOrigin::Authored,
            }
        }
        _ => return None,
    };
    Some(p::FirstFeature {
        name: f.name.as_deref()?.parse().ok()?,
        work,
    })
}

fn mate(
    f: &Feature,
    j: &Joint,
    occurrences: &BTreeMap<OccurrenceId, Key>,
    ids: &Params,
) -> Option<p::PlannedMate> {
    if !plain(f)
        || j.alignment.is_some()
        || !j.native_options.is_empty()
        || !j.source_settings.is_empty()
    {
        return None;
    }
    let connector = |c: &JointConnector| {
        let JointConnector::Entity(selection) = c else {
            return None;
        };
        let Selection {
            at: Anchor::Current,
            picks: Picks::Named(picks),
            native: None,
        } = selection
        else {
            return None;
        };
        let [
            Picked {
                target: PickTarget::Native { within: None },
                context: Some(PickContext::Occurrence(path)),
                native: Some(native),
                domain: None,
                witness: None,
                resolved: None,
                resolution: None,
            },
        ] = picks.as_slice()
        else {
            return None;
        };
        let [
            PathStep {
                occurrence: StepRef::Occurrence(id),
                configuration: None,
            },
        ] = path.0.as_slice()
        else {
            return None;
        };
        let cadmpeg_ir::design::names::NativeName {
            codec,
            value: NativeNameValue::Text(text),
        } = native
        else {
            return None;
        };
        if *codec != cadmpeg_ir::codec_id!("feruscad") {
            return None;
        }
        let face = face_name(text.as_str())?;
        Some(p::OccurrenceFace {
            of: occurrences.get(id)?.clone(),
            face,
        })
    };
    let rule = match &j.kind {
        JointKind::Coincident { offset: None } => p::PlannedMateRule::Coincident,
        JointKind::Concentric => p::PlannedMateRule::Concentric,
        JointKind::Distance {
            distance: Some(d),
            limits: None,
        } => p::PlannedMateRule::Distance(dimension(d, ids, |v| Formula::mm(v.get()))?),
        JointKind::Angle {
            angle: Some(d),
            limits: None,
        } => p::PlannedMateRule::Angle(dimension(d, ids, |v| {
            Formula::degrees(v.get().to_degrees())
        })?),
        _ => return None,
    };
    Some(p::PlannedMate {
        name: f.name.as_deref()?.parse().ok()?,
        stays: connector(&j.connectors[0])?,
        moves: connector(&j.connectors[1])?,
        rule,
    })
}

// FaceName's display spelling is scoped to the FerusCAD native pick codec.
fn face_name(s: &str) -> Option<FaceName> {
    let mut fields = s.split_whitespace();
    let feature = fields.next()?.parse::<Key>().ok()?;
    let face = FaceName::feature(feature.as_str());
    Some(match fields.collect::<Vec<_>>().as_slice() {
        [] => face,
        ["start"] => face.start(),
        ["end"] => face.end(),
        ["side", n, "of", of] => {
            let n = n.parse().ok()?;
            let of = of.parse().ok()?;
            if n >= of {
                return None;
            }
            face.side(n, of)
        }
        _ => return None,
    })
}
