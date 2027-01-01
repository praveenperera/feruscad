use super::{
    Result,
    amount::{constant, degrees_name, product, recovered, scale, stored},
    invalid,
    losses::*,
    primitive::Primitive,
    size::Size,
};
use crate::{Outcome, Transfer, geometry};
use cadmpeg_ir::{
    CadIr, ProductDefinition, ProductDefinitionKind, Storage,
    design::{
        dimension::{Dimension, ParameterRef},
        expr::{AddOp, BinaryOp, Expression, Function, MulOp, Neutral, Node, UnaryOp},
        feature::{Feature, FeatureOperation},
        ids::{FeatureId, ParameterId},
        names::NativeNameValue,
        ops::shared::{self, Alignment, JointConnector, JointKind},
        options::NativeOption,
        parameter::{DesignParameter, ParameterValue},
        refs::{Member, Position},
        selection::{Anchor, PathStep, PickContext, PickTarget, Picked, Picks, Selection, StepRef},
        units::{Quantity, ValueKind},
    },
    ids::{OccurrenceId, ProductDefinitionId},
    index::ModelIndex,
    scalar::{Angle, Length},
    tessellation::{MeshProperty, Meshed, TessellationMesh},
    topology::BodyKind,
};
use feruscad_files::parametric::{self as p, Formula, Key};
use feruscad_kernel::{FaceName, Mesh, Placement, Tolerance, v3};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use crate::geometry::placement;

/// The names of the parameters that a document has
pub(super) type Params = BTreeMap<ParameterId, Key>;

/// A body that the document has as a mesh
pub(super) const MESH: &str = "tessellated_solid";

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
    let mut contradicted = BTreeSet::new();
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
            {
                if agrees(&name, &editable, &parts.parameters, &solid) {
                    first = editable;
                    used.insert(f.id.clone());
                    out.push(Transfer::imported(
                        f.id.as_str(),
                        "feature",
                        Outcome::Translated,
                        super::EDITABLE,
                    ));
                } else {
                    contradicted.insert(f.id.clone());
                    out.push(unsupported(
                        f.id.as_str(),
                        "feature",
                        "feature_geometry_mismatch",
                    ));
                }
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
            if color.is_some() || *visible == Some(false) {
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
                        MESH,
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
    let mut joints = Vec::new();
    let mut mate_names = Names::default();
    for f in &ir.design.features {
        if used.contains(&f.id) || contradicted.contains(&f.id) {
            continue;
        }
        let id = f.id.as_str();
        let FeatureOperation::Joint(j) = &f.definition.operation else {
            out.push(unsupported(id, "feature", "feature_unsupported"));
            continue;
        };
        match mate(f, j, &occurrences, &parts.parameters, &ids) {
            Some(mut mate) => {
                mate.name = mate_names.key(Some(mate.name.as_str()), id, out)?;
                joints.push((&f.id, mate));
            }
            None => out.push(unsupported(id, "joint", UNREADABLE)),
        }
    }
    for (id, mate) in settled(&parts, joints, out) {
        used.insert(id.clone());
        out.push(Transfer::imported(
            id.as_str(),
            "mate",
            Outcome::Translated,
            "planned_mate",
        ));
        parts.mates.push(mate);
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

const UNREADABLE: &str = "joint_or_face_reference_unsupported";
const MISPLACED: &str = "joint_placement_mismatch";

type Joint<'a> = (&'a FeatureId, p::PlannedMate);

/// Which joints become mates
///
/// Mates hold together or not at all, as one can need another one to reach a part that stands still.
/// So all of them are tried first. If they fail, each has to hold on its own between the stored
/// places. Then each group of them that shares parts which can move holds or goes, and no group
/// takes another one with it.
fn settled<'a>(
    parts: &p::ModelParts,
    joints: Vec<Joint<'a>>,
    out: &mut Vec<Transfer>,
) -> Vec<Joint<'a>> {
    let mates = |joints: &[Joint<'_>]| joints.iter().map(|(_, mate)| mate.clone()).collect();
    if joints.is_empty() || check_mates(parts, mates(&joints)).is_ok() {
        return joints;
    }
    let mut lose = |id: &FeatureId, reason| out.push(unsupported(id.as_str(), "joint", reason));
    let mut kept = Vec::new();
    for (id, mate) in joints {
        let mut pair = between(parts, std::slice::from_ref(&mate));
        for own in &mut pair.occurrences {
            own.is_held = true;
        }
        match check_mates(&pair, vec![mate.clone()]) {
            Ok(()) => kept.push((id, mate)),
            Err(reason) => lose(id, reason),
        }
    }

    let moved: BTreeSet<_> = kept.iter().map(|(_, mate)| &mate.moves.of).collect();
    let free: BTreeSet<_> = (parts.occurrences.iter())
        .filter(|own| !own.is_held && moved.contains(&own.name))
        .map(|own| own.name.clone())
        .collect();
    let groups = groups_of(&kept, &free);
    let failed: BTreeMap<_, _> = (groups.iter().collect::<BTreeSet<_>>().into_iter())
        .filter_map(|group| {
            let own: Vec<_> = (kept.iter().zip(&groups))
                .filter(|(_, other)| *other == group)
                .map(|((_, mate), _)| mate.clone())
                .collect();
            let is_anchored = (own.iter().flat_map(sides)).any(|side| !free.contains(side));
            let checked = if is_anchored {
                check_mates(&between(parts, &own), own)
            } else {
                Err("joint_unanchored")
            };
            Some((*group, checked.err()?))
        })
        .collect();
    (kept.into_iter().zip(groups))
        .filter_map(|(joint, group)| match failed.get(&group) {
            Some(reason) => {
                lose(joint.0, *reason);
                None
            }
            None => Some(joint),
        })
        .collect()
}

fn sides(mate: &p::PlannedMate) -> [&Key; 2] {
    [&mate.stays.of, &mate.moves.of]
}

/// The occurrences that mates touch, with their parts
fn between(parts: &p::ModelParts, mates: &[p::PlannedMate]) -> p::ModelParts {
    let occurrences: Vec<_> = (parts.occurrences.iter())
        .filter(|own| mates.iter().any(|mate| sides(mate).contains(&&own.name)))
        .cloned()
        .collect();
    p::ModelParts {
        parameters: parts.parameters.clone(),
        parts: (parts.parts.iter())
            .filter(|part| occurrences.iter().any(|own| own.part == part.name))
            .cloned()
            .collect(),
        occurrences,
        ..Default::default()
    }
}

/// The group of each joint, where a shared occurrence that can move joins two groups
fn groups_of(joints: &[Joint<'_>], free: &BTreeSet<Key>) -> Vec<usize> {
    let mut groups: Vec<usize> = (0..joints.len()).collect();
    for (row, (_, mate)) in joints.iter().enumerate() {
        for (other, (_, earlier)) in joints.iter().enumerate().take(row) {
            let is_joined = (sides(mate).into_iter())
                .any(|side| free.contains(side) && sides(earlier).contains(&side));
            let [from, to] = [groups[row], groups[other]];
            if is_joined && from != to {
                for group in groups.iter_mut().filter(|group| **group == from) {
                    *group = to;
                }
            }
        }
    }
    groups
}

/// Whether the mates hold and leave every occurrence where the document has it
fn check_mates(
    parts: &p::ModelParts,
    mates: Vec<p::PlannedMate>,
) -> std::result::Result<(), &'static str> {
    let parts = p::ModelParts {
        mates,
        ..parts.clone()
    };
    let places = parts.occurrences.clone();
    let name = "Mates".parse().map_err(|_| UNREADABLE)?;
    let model = p::ParametricModel::new(name, parts).map_err(|_| UNREADABLE)?;
    let built = model.rebuild().map_err(|why| match why {
        p::RebuildError::Unsolved(_) => MISPLACED,
        _ => UNREADABLE,
    })?;
    let is_still = places.iter().all(|own| {
        let place = built.place(&own.name);
        place.is_some_and(|place| crate::brep::same_place(place, own.place))
    });
    is_still.then_some(()).ok_or(MISPLACED)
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
        let is_spare = prototypes.contains_key(&product.id)
            && product.occurrences.is_empty()
            && !assembly.placed.is_empty();
        if !assembly.visited.contains(&product.id) && !is_spare {
            out.push(unsupported(
                product.id.as_str(),
                "assembly",
                "unreachable_product",
            ));
        }
    }
    parts.occurrences = assembly.placed;
    // without occurrences every part would stand at the origin
    if parts.occurrences.is_empty() {
        parts.parts.clear();
    }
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

fn cached(param: &DesignParameter) -> Option<Formula> {
    match (&param.value, &param.kind) {
        (Some(ParameterValue::Number(n)), Some(ValueKind::Quantity(q))) => stored(n.get(), *q),
        (Some(ParameterValue::Integer(n)), Some(ValueKind::Integer)) => {
            Some(Formula::number(*n as f64))
        }
        _ => None,
    }
}

enum FormulaCheck {
    Verified,
    Unverified,
    Mismatch,
}

fn check_formula(param: &DesignParameter, value: f64, exponents: [i8; 5]) -> FormulaCheck {
    use FormulaCheck::*;
    let [length, mass, time, 0, angle] = exponents else {
        return Mismatch;
    };
    let kind = Quantity::of(length, mass, angle, time);
    let expected = match (&param.kind, &param.value) {
        (Some(ValueKind::Quantity(q)), cache) if *q == kind => match cache {
            Some(ParameterValue::Number(n)) => Some(n.get()),
            None => None,
            _ => return Mismatch,
        },
        (Some(ValueKind::Integer), cache) if kind == Quantity::REAL && value.fract() == 0. => {
            return match cache {
                Some(ParameterValue::Integer(n)) if value == *n as f64 => Verified,
                None => Unverified,
                _ => Mismatch,
            };
        }
        _ => return Mismatch,
    };
    let factor = scale(kind);
    let actual = value * factor;
    if !actual.is_finite() || factor == 0. {
        return Mismatch;
    }
    let Some(expected) = expected else {
        return Unverified;
    };
    let relative = 1e-9 * actual.abs().max(expected.abs());
    if (actual - expected).abs() <= relative.max(32. * f64::EPSILON) {
        Verified
    } else {
        Mismatch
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
            match check_formula(param, actual.value, actual.dimension.exponents()) {
                FormulaCheck::Verified => {}
                FormulaCheck::Unverified => out.push(Transfer::imported(
                    param.id.as_str(),
                    "value",
                    Outcome::Missing,
                    "parameter_value_unverified",
                )),
                FormulaCheck::Mismatch => {
                    out.push(unsupported(
                        param.id.as_str(),
                        "expression",
                        "parameter_formula_mismatch",
                    ));
                    fallback(param, &ids, &mut rows, out);
                    return false;
                }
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
                    "parameter_unresolved",
                ));
                fallback(param, &ids, &mut rows, out);
            }
        }
        parameters = p::Parameters::new(rows.clone()).map_err(invalid)?;
    }
    let order: BTreeMap<_, _> = ir
        .design
        .parameters
        .iter()
        .enumerate()
        .map(|(row, param)| (&ids[&param.id], row))
        .collect();
    rows.sort_by_key(|(name, _)| order.get(name).copied());
    let parameters = p::Parameters::new(rows).map_err(invalid)?;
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
    if let Some((value, unit)) = node.as_literal() {
        return constant(value, unit);
    }
    Some(match node {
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
                MulOp::Multiply => product(l, sub(r)?),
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
    plain(f).then_some(())?;
    Some(p::FirstFeature {
        name: f.name.as_deref()?.parse().ok()?,
        work: Primitive::read(op, ids)?.work()?,
    })
}

/// The degrees that the exporter keeps beside an angle which the radians alone cannot give back
fn written_degrees(j: &shared::Joint) -> Option<f64> {
    let mut options = j.native_options.iter();
    let (Some((name, NativeOption::Real(Dimension::Literal(degrees)))), None) =
        (options.next(), options.next())
    else {
        return None;
    };
    (*name == degrees_name()).then(|| degrees.get())
}

fn mate(
    f: &Feature,
    j: &shared::Joint,
    occurrences: &BTreeMap<OccurrenceId, Key>,
    parameters: &p::Parameters,
    ids: &Params,
) -> Option<p::PlannedMate> {
    if !plain(f)
        || !match j.alignment {
            None => true,
            Some(Alignment::Nearest) => matches!(j.kind, JointKind::Coincident { .. }),
            Some(_) => false,
        }
        || !j.native_options.is_empty()
            && !(matches!(j.kind, JointKind::Angle { .. }) && written_degrees(j).is_some())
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
    let length = |d| Some(Size::read(d, ids, |v: &Length| v.get())?.formula(Formula::mm));
    let rule = match &j.kind {
        JointKind::Coincident { offset: None } => p::PlannedMateRule::Coincident,
        JointKind::Coincident { offset: Some(d) } => p::PlannedMateRule::Distance(length(d)?),
        JointKind::Concentric => p::PlannedMateRule::Concentric,
        JointKind::Distance {
            distance: Some(d),
            limits: None,
        } => {
            let length = length(d)?;
            let value = parameters.value_of(&length).ok()?.value;
            (value >= 0.).then_some(())?;
            p::PlannedMateRule::Distance(length)
        }
        JointKind::Angle {
            angle: Some(d),
            limits: None,
        } => p::PlannedMateRule::Angle(match (d, written_degrees(j)) {
            (Dimension::Literal(v), Some(degrees)) => {
                if degrees * scale(Quantity::ANGLE) != v.get() {
                    return None;
                }
                Formula::degrees(degrees)
            }
            (_, Some(_)) => return None,
            (_, None) => {
                let degrees = |v: &Angle| recovered(v.get(), Quantity::ANGLE);
                Size::read(d, ids, degrees)?.formula(Formula::degrees)
            }
        }),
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
