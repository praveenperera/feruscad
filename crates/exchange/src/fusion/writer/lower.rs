//! Turns a recipe and its solid into the neutral records that the file format library writes

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;

use cadmpeg_codec_step::StepCodec;
use cadmpeg_core::decode::{DecodeArena, DecodeContext, DecodeDepth, DecodePolicy};
use cadmpeg_core::text::NonBlankString;
use cadmpeg_ir::codec::{Codec, ContentDigest};
use cadmpeg_ir::design::construction::{
    Construction, ConstructionInput, FrameValue, InputReference, InputRole, Relation, Subject,
};
use cadmpeg_ir::design::container::{Container, OrderedKind, Rollback};
use cadmpeg_ir::design::dimension::{Dimension, ParameterRef, RefTarget};
use cadmpeg_ir::design::evaluation::{CurrentState, EvaluationStatus};
use cadmpeg_ir::design::expr::{Expression, ExpressionDialect, ExpressionToken};
use cadmpeg_ir::design::feature::{Feature, FeatureDefinition, FeatureOperation};
use cadmpeg_ir::design::ids::{
    ContainerId, FeatureId, ParameterId, SketchConstraintId, SketchEntityId, SketchId as IrSketchId,
};
use cadmpeg_ir::design::ops::shared::{Limit, Span};
use cadmpeg_ir::design::ops::sketch::{
    AngleOperands, AngleSector, DefiningRole, DistanceAxis, EntityDefinition, EntityRole, Operand,
    Planar, PlanarCurve, RadialMeasure, Sketch as IrSketch, SketchConstraint, SketchEntity,
    SketchPlane, SketchRelation, SketchSolve,
};
use cadmpeg_ir::design::ops::swept::{Extrude, ExtrudeDirection, ExtrudeOrigin, Revolve};
use cadmpeg_ir::design::options::{BodyForm, Boolean, NativeOptions, ProfileRef, SolidOutput};
use cadmpeg_ir::design::parameter::{DesignParameter, ParameterDefinition, ParameterValue};
use cadmpeg_ir::design::refs::{Member, Position};
use cadmpeg_ir::design::scope::DesignScope;
use cadmpeg_ir::design::selection::{Anchor, PickTarget, Picked, PrincipalEntity, Selection};
use cadmpeg_ir::design::units::{Quantity, ValueKind};
use cadmpeg_ir::document::CadIr;
use cadmpeg_ir::ids::ProductDefinitionId;
use cadmpeg_ir::math::{Point2, Point3};
use cadmpeg_ir::report::strictness::Strictness;
use cadmpeg_ir::scalar::{Angle, FiniteReal, PositiveLength};
use cadmpeg_ir::units::{FinitePoint2, FinitePoint3, UnitVector3};
use eyre::{OptionExt, Result, bail, ensure, eyre};
use feruscad_files::{
    PartName, RoundFaces, StepChild, StepGroup, StepPart, StepSchema, write_step,
};

use feruscad_kernel::{Placement, Solid};

use super::formula::Kind;
use super::recipe::{
    Along, Curve, CurveId, NamedSize, Part, PointId, Recipe, Rule, Size, SizeId, Sketch, SketchId,
    Stated, Step,
};

/// The records of a design whose timeline has `steps` alone, with one of the `bodies` from each
/// extrusion or revolution, which all start on the ground. The records hold the given sizes and no others
pub fn lower(
    recipe: &Recipe,
    steps: &[&Step],
    sizes: &BTreeSet<SizeId>,
    bodies: &[Solid],
) -> Result<CadIr> {
    let mut ir = bodies_of(bodies)?;
    // the library finds the step that made each body by its faces
    let made = ir.geometry.bodies.iter().map(|b| b.id.clone()).collect();
    let root = ir
        .model
        .product_definitions
        .first()
        .ok_or_eyre("the solid has no product")?
        .id
        .clone();

    let stored = recipe.sizes().filter(|(id, _)| sizes.contains(id));
    ir.design.parameters = stored
        .map(|(id, size)| parameter(recipe, id, size, &root))
        .collect::<Result<_>>()?;

    let mut members = Vec::new();
    for (number, step) in steps.iter().enumerate() {
        let id = feature_id(number)?;
        let operation = match **step {
            // the library makes a plane for each sketch that lies on none of the origin
            Step::Plane { .. } => continue,
            Step::Sketch(sketch) => {
                let level = recipe.plane_of(sketch).map(Stated::value);
                add_sketch(&mut ir, sketch, recipe.sketch_of(sketch), level, &id)?;
                FeatureOperation::Sketch(sketch_id(sketch)?)
            }
            Step::Extrude { sketch, height, .. } => {
                FeatureOperation::Extrude(Box::new(extrude(sketch, height)?))
            }
            Step::Revolve { sketch, axis, .. } => {
                FeatureOperation::Revolve(Box::new(revolve(sketch, axis)?))
            }
            Step::Raised { .. }
            | Step::Turned { .. }
            | Step::Swept { .. }
            | Step::Around { .. }
            | Step::Hole { .. }
            | Step::Fillet { .. }
            | Step::Chamfer { .. }
            | Step::Move { .. }
            | Step::Combine { .. } => {
                bail!("the format library cannot write {step:?}")
            }
        };
        members.push(Member::Feature(id.clone()));
        ir.design.features.push(feature(id, operation));
    }

    let last = members.last().ok_or_eyre("no step is in effect")?.clone();
    let timeline = ContainerId::mint("feruscad:design:container#timeline")
        .map_err(|e| eyre!("timeline: {e:?}"))?;
    ir.design.scopes = vec![DesignScope {
        definition: root,
        roots: vec![timeline.clone()],
        active_configuration: None,
        active_arrangements: BTreeSet::new(),
        occurrences: BTreeMap::new(),
        current: vec![CurrentState {
            at: Position::After(last),
            bodies: made,
            poses: BTreeMap::new(),
            status: EvaluationStatus::Current,
            native_ref: None,
        }],
        unproduced: BTreeSet::new(),
        unstated: None,
    }];
    ir.design.containers = vec![Container::Ordered {
        name: None,
        id: timeline,
        kind: OrderedKind::Timeline,
        members,
        folders: Vec::new(),
        rollback: Some(Rollback::End),
        placement: None,
    }];
    ir.finalize();
    Ok(ir)
}

/// The engine could not follow the exact edges of a solid between its facets
#[derive(Debug, thiserror::Error)]
#[error("a curved surface would become facets")]
pub(super) struct Faceted;

/// The exact surfaces and edges of some solids. STEP is the only form that both sides share
pub fn bodies_of(solids: &[Solid]) -> Result<CadIr> {
    let step = exchange(solids, RoundFaces::Exact)?;
    if step.curved.facets > 0 {
        return Err(Faceted.into());
    }
    let mut ir = decode(step, solids.len())?;
    as_written(&mut ir)?;
    Ok(ir)
}

pub(super) fn exchange(solids: &[Solid], round: RoundFaces) -> Result<feruscad_files::StepFile> {
    let painted: Vec<_> = solids.iter().map(Solid::painted).collect();
    let children = painted
        .iter()
        .map(|shape| {
            StepChild::Part(StepPart {
                name: PartName::default(),
                shape,
                places: vec![Placement::STILL],
            })
        })
        .collect();
    Ok(write_step(
        &StepGroup {
            name: PartName::default(),
            children,
        },
        round,
        StepSchema::default(),
    )?)
}

pub(super) fn decode(step: feruscad_files::StepFile, expected: usize) -> Result<CadIr> {
    // the temporary exchange stream needs no document digest or worker threads
    let arena = DecodeArena::new();
    let policy = DecodePolicy::default();
    let (session, root) = DecodeContext::read_root(
        &mut Cursor::new(step.into_text().into_bytes()),
        &arena,
        &policy,
        DecodeDepth::Design,
    )?;
    let read = StepCodec::default().decode_with_context(
        &session,
        root,
        &Strictness::default(),
        ContentDigest::Omit,
    )?;
    session.finish_session()?;
    let ir = read.into_parts().0;
    if ir.geometry.bodies.len() != expected {
        bail!(
            "{expected} solids became {} bodies",
            ir.geometry.bodies.len()
        );
    }
    Ok(ir)
}

macro_rules! mint {
    ($kind:ty, $($id:tt)*) => {{
        let id = format!($($id)*);
        <$kind>::mint(id.clone()).map_err(|e| eyre!("{id}: {e:?}"))
    }};
}

/// Brings the shapes of a solid into the forms that a Fusion file has for them
pub(super) fn as_written(ir: &mut CadIr) -> Result<()> {
    whole_faces(ir)?;
    open_conics(ir)
}

/// Writes each arc of a hyperbola or parabola as the spline that it is. The file has only circles
/// and ellipses as conics
fn open_conics(ir: &mut CadIr) -> Result<()> {
    use cadmpeg_ir::geometry::{CurveGeometry, SolvedCurveGeometry};
    const MOST_ARCS: u32 = 64;
    for curve in &mut ir.geometry.curves {
        let CurveGeometry::Solved(
            shape @ (SolvedCurveGeometry::Hyperbola(_) | SolvedCurveGeometry::Parabola(_)),
        ) = &curve.geometry
        else {
            continue;
        };
        let mut edges = ir.geometry.edges.iter().map(|edge| &edge.carrier);
        let edge = edges.find(|own| own.curve() == Some(&curve.id));
        let range = edge.and_then(|own| own.param_range());
        let range = range.ok_or_eyre("an open conic has no ends")?;
        let spline = shape.to_nurbs(range.get(), MOST_ARCS)?;
        curve.geometry = CurveGeometry::Solved(SolvedCurveGeometry::Nurbs(spline));
    }
    Ok(())
}

/// Gives each whole sphere and torus the edges that a Fusion file needs. STEP describes such a
/// face with one point and no edge. A seam runs over the face and back, so the face stays whole
fn whole_faces(ir: &mut CadIr) -> Result<()> {
    use cadmpeg_ir::{
        geometry::{SolvedSurfaceGeometry, analytic::CircleCurve},
        ids::{PointId, VertexId},
        math::Vector3,
        topology::{EdgeEnds, LoopBoundary, LoopRing, Point, Sense, Vertex},
    };
    use std::f64::consts::{PI, TAU};
    let (g, mut seams) = (&mut ir.geometry, Seams::default());
    for (i, ring) in g.loops.iter_mut().enumerate() {
        let Some((start, _)) = ring.singular_vertex() else {
            continue;
        };
        let face = g.faces.iter().find(|face| face.id == ring.face);
        let face = face.ok_or_eyre("missing face")?;
        let surface = g.surfaces.iter().find(|own| own.id == face.surface);
        let surface = surface.ok_or_eyre("missing surface")?;
        let coedges = match surface.geometry.solved() {
            Some(SolvedSurfaceGeometry::Sphere(sphere)) => {
                let center = sphere.center().get();
                let radius = sphere.radius().get().abs();
                let at = FinitePoint3::new(Point3::new(center.x, center.y, center.z - radius));
                let at = at.ok_or_eyre("invalid south pole")?;
                let point = mint!(PointId, "feruscad:geometry:point#south{i}")?;
                let south = mint!(VertexId, "feruscad:geometry:vertex#south{i}")?;
                g.points.push(Point::new(point.clone(), at, None));
                g.vertices.push(Vertex {
                    id: south.clone(),
                    point,
                    tolerance: None,
                });
                let (x, z) = (Vector3::new(1., 0., 0.), Vector3::new(0., 0., 1.));
                let meridian = CircleCurve::try_new(center, x, z, radius).map_err(|e| eyre!(e))?;
                let ends = EdgeEnds::new(start.clone(), south);
                let edge = seams.edge(&format!("seam{i}"), meridian, PI, ends)?;
                seams.walk(
                    &ring.id,
                    i,
                    &[(&edge, Sense::Forward), (&edge, Sense::Reversed)],
                )?
            }
            Some(SolvedSurfaceGeometry::Torus(torus)) => {
                let vertex = g.vertices.iter().find(|own| own.id == *start);
                let point = vertex.and_then(|own| g.points.iter().find(|p| p.id == own.point));
                let at = point.ok_or_eyre("missing point")?.position().get();
                let center = torus.center().get();
                let axis = *torus.frame().axis().as_raw();
                let from = at.vector_from(center);
                let rise = from.dot(axis);
                let out = from - axis.scale(rise);
                let outward = out.unit().ok_or_eyre("a torus starts on its axis")?;
                let major = torus.major_radius().get();
                let middle = center.translated(outward, major);
                let up = at.vector_from(middle);
                let across = up.unit().ok_or_eyre("a torus has no thickness")?;
                let around =
                    CircleCurve::try_new(center.translated(axis, rise), axis, outward, out.norm())
                        .map_err(|e| eyre!(e))?;
                let tube = CircleCurve::try_new(middle, outward.cross(axis), across, up.norm())
                    .map_err(|e| eyre!(e))?;
                let ends = || EdgeEnds::new(start.clone(), start.clone());
                let around = seams.edge(&format!("around{i}"), around, TAU, ends())?;
                let tube = seams.edge(&format!("tube{i}"), tube, TAU, ends())?;
                let path = [
                    (&around, Sense::Forward),
                    (&tube, Sense::Forward),
                    (&around, Sense::Reversed),
                    (&tube, Sense::Reversed),
                ];
                seams.walk(&ring.id, i, &path)?
            }
            _ => continue,
        };
        ring.boundary = LoopBoundary::Ring(LoopRing::new(coedges, vec![])?);
    }
    g.curves.append(&mut seams.curves);
    g.edges.append(&mut seams.edges);
    g.coedges.append(&mut seams.coedges);
    Ok(())
}

/// The new edges of the whole faces of a solid
#[derive(Default)]
struct Seams {
    curves: Vec<cadmpeg_ir::geometry::Curve>,
    edges: Vec<cadmpeg_ir::topology::Edge>,
    coedges: Vec<cadmpeg_ir::topology::Coedge>,
}

impl Seams {
    fn edge(
        &mut self,
        name: &str,
        circle: cadmpeg_ir::geometry::analytic::CircleCurve,
        turn: f64,
        ends: cadmpeg_ir::topology::EdgeEnds,
    ) -> Result<cadmpeg_ir::ids::EdgeId> {
        use cadmpeg_ir::geometry::{Curve, CurveGeometry, SolvedCurveGeometry};
        use cadmpeg_ir::ids::{CurveId, EdgeId};
        use cadmpeg_ir::topology::{Edge, EdgeCarrier};
        let curve = mint!(CurveId, "feruscad:geometry:curve#{name}")?;
        let edge = mint!(EdgeId, "feruscad:geometry:edge#{name}")?;
        self.curves.push(Curve {
            id: curve.clone(),
            geometry: CurveGeometry::Solved(SolvedCurveGeometry::Circle(circle)),
            parameter_range: None,
            source_object: None,
        });
        self.edges.push(Edge {
            id: edge.clone(),
            carrier: EdgeCarrier::new(Some(curve), Some([0., turn])).map_err(|e| eyre!(e))?,
            ends: Some(ends),
            tolerance: None,
        });
        Ok(edge)
    }

    /// Walks a `path` that uses each edge twice
    fn walk(
        &mut self,
        ring: &cadmpeg_ir::ids::LoopId,
        face: usize,
        path: &[(&cadmpeg_ir::ids::EdgeId, cadmpeg_ir::topology::Sense)],
    ) -> Result<Vec<cadmpeg_ir::ids::CoedgeId>> {
        use cadmpeg_ir::ids::CoedgeId;
        let ids = (0..path.len())
            .map(|at| mint!(CoedgeId, "feruscad:geometry:coedge#seam{face}-{at}"))
            .collect::<Result<Vec<_>>>()?;
        for (at, (edge, sense)) in path.iter().enumerate() {
            let back = path
                .iter()
                .enumerate()
                .find(|(other, (own, _))| *other != at && own == edge);
            let (back, _) = back.ok_or_eyre("a seam runs one way only")?;
            self.coedges.push(cadmpeg_ir::topology::Coedge {
                id: ids[at].clone(),
                owner_loop: ring.clone(),
                edge: (*edge).clone(),
                radial_next: ids[back].clone(),
                sense: *sense,
                pcurves: vec![],
                use_curve: None,
            });
        }
        Ok(ids)
    }
}

// the library sorts everything by its name, so all numbers have one width
fn feature_id(step: usize) -> Result<FeatureId> {
    mint!(FeatureId, "feruscad:design:feature#step{step:04}")
}

fn parameter_id(size: SizeId) -> Result<ParameterId> {
    mint!(
        ParameterId,
        "feruscad:design:parameter#size{:04}",
        size.index()
    )
}

fn sketch_id(sketch: SketchId) -> Result<IrSketchId> {
    mint!(
        IrSketchId,
        "feruscad:design:sketch#sketch{:04}",
        sketch.index()
    )
}

fn point_id(sketch: SketchId, point: PointId) -> Result<SketchEntityId> {
    let (sketch, point) = (sketch.index(), point.index());
    mint!(
        SketchEntityId,
        "feruscad:design:entity#sketch{sketch:04}-point{point:04}"
    )
}

fn curve_id(sketch: SketchId, curve: CurveId) -> Result<SketchEntityId> {
    let (sketch, curve) = (sketch.index(), curve.index());
    mint!(
        SketchEntityId,
        "feruscad:design:entity#sketch{sketch:04}-curve{curve:04}"
    )
}

fn finite(value: f64) -> Result<FiniteReal> {
    FiniteReal::new(value).ok_or_else(|| eyre!("{value} is not finite"))
}

fn finite_point([u, v]: [f64; 2]) -> Result<FinitePoint2> {
    FinitePoint2::new(Point2::new(u, v)).ok_or_eyre("a point of a sketch is not finite")
}

fn positive(size: Size) -> Result<PositiveLength> {
    PositiveLength::new(size.mm()).ok_or_eyre("a size is not above 0")
}

/// Stands for the size with the next number in a text, which no name contains
const MARK: char = '\u{E000}';

/// The equation of a size with a reference for each name, in Fusion's own words
///
/// The library cannot say it from a neutral tree: it separates the values of `min` and `max` with a
/// comma, which Fusion reads as a decimal sign, where Fusion has a semicolon. It keeps the words of
/// an expression that already is one of Fusion, and only fills in the names
fn equation(recipe: &Recipe, size: &NamedSize) -> Result<Expression> {
    let named = RefCell::new(Vec::new());
    let text = size.formula().text(&|id| {
        named.borrow_mut().push(id);
        MARK.to_string()
    });
    let mut parts = text.split(MARK);
    let mut tokens: Vec<_> = parts.by_ref().take(1).map(text_token).collect();
    let named = named.into_inner();
    ensure!(
        text.matches(MARK).count() == named.len(),
        "an equation has a name that no size has"
    );
    for (id, after) in named.into_iter().zip(parts) {
        ensure!(recipe.sizes().any(|(own, _)| own == id), "no such size");
        tokens.push(ExpressionToken::Reference(ParameterRef {
            target: RefTarget::Parameter(parameter_id(id)?),
            through: None,
        }));
        tokens.push(text_token(after));
    }
    tokens.retain(|own| !matches!(own, ExpressionToken::Text(text) if text.is_empty()));
    Ok(Expression::Source {
        dialect: ExpressionDialect::Fusion,
        tokens,
        unplaced: Vec::new(),
    })
}

fn text_token(text: &str) -> ExpressionToken<ParameterRef> {
    ExpressionToken::Text(text.to_owned())
}

fn parameter(
    recipe: &Recipe,
    id: SizeId,
    size: &NamedSize,
    root: &ProductDefinitionId,
) -> Result<DesignParameter> {
    let kind = match size.kind() {
        Kind::Length => Quantity::LENGTH,
        Kind::Angle => Quantity::ANGLE,
        Kind::Number => Quantity::REAL,
    };
    // the library counts a length in mm and an angle in radians
    let value = match size.kind() {
        Kind::Angle => Kind::Angle.in_file(size.value()),
        Kind::Length | Kind::Number => size.value(),
    };
    Ok(DesignParameter {
        id: parameter_id(id)?,
        scope: root.clone(),
        owner: None,
        position: None,
        name: NonBlankString::new(size.name().to_owned()),
        kind: Some(ValueKind::Quantity(kind)),
        unit: None,
        definition: ParameterDefinition::Expression(equation(recipe, size)?),
        value: Some(ParameterValue::Number(finite(value)?)),
        display: None,
        tolerance: None,
        decimals: None,
        comment: None,
        native_options: NativeOptions::new(),
        source_settings: NativeOptions::new(),
        native_ref: None,
    })
}

fn feature(id: FeatureId, operation: FeatureOperation) -> Feature {
    Feature {
        unstated: None,
        id,
        name: None,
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
        native_ref: None,
    }
}

fn entity(
    sketch: SketchId,
    id: SketchEntityId,
    curve: PlanarCurve,
) -> Result<SketchEntity<Planar>> {
    Ok(SketchEntity {
        id,
        sketch: sketch_id(sketch)?,
        definition: EntityDefinition::Free(curve),
        roles: Vec::new(),
        construction: None,
        centerline: None,
        native: None,
        native_options: NativeOptions::new(),
        source_settings: NativeOptions::new(),
        native_ref: None,
    })
}

/// What a point is for the curves that use it
fn roles(id: SketchId, sketch: &Sketch, point: PointId) -> Result<Vec<EntityRole<Planar>>> {
    let mut roles = Vec::new();
    for (c, curve) in sketch.curves() {
        let [start, end] = curve.ends().map_or([None; 2], |ends| ends.map(Some));
        let uses = [
            (curve.center(), DefiningRole::Center),
            (start, DefiningRole::Start),
            (end, DefiningRole::End),
        ];
        for (_, role) in uses.into_iter().filter(|(used, _)| *used == Some(point)) {
            let of = curve_id(id, c)?;
            roles.push(EntityRole { of, role });
        }
    }
    Ok(roles)
}

fn drawn(sketch: &Sketch, curve: Curve) -> Result<PlanarCurve> {
    let place = |p| finite_point(sketch.place(p));
    Ok(match curve {
        Curve::Line { start, end } => PlanarCurve::Line {
            start: place(start)?,
            end: place(end)?,
        },
        Curve::Arc { center, start, end } => {
            let arc = sketch.arc([center, start, end]);
            let angle = |own| Angle::new(own).ok_or_eyre("an angle of an arc is not finite");
            PlanarCurve::Arc {
                center: place(center)?,
                radius: positive(Size::new(arc.radius)?)?,
                start: angle(arc.from)?,
                end: angle(arc.to)?,
            }
        }
        Curve::Circle { center, radius } => PlanarCurve::Circle {
            center: place(center)?,
            radius: positive(radius)?,
        },
    })
}

fn relation(id: SketchId, rule: Rule) -> Result<SketchRelation<Planar>> {
    let operand = |part: Part| {
        Ok::<_, eyre::Report>(match part {
            Part::Origin => Operand::Frame(PrincipalEntity::Origin),
            Part::Point(p) => Operand::Entity(point_id(id, p)?),
            Part::Curve(c) => Operand::Entity(curve_id(id, c)?),
        })
    };
    let curve = |c: CurveId| operand(Part::Curve(c));
    let radial = |c: CurveId, measure, size: SizeId| {
        Ok::<_, eyre::Report>(SketchRelation::Radial {
            of: curve_id(id, c)?,
            measure,
            value: Dimension::Parameter(parameter_id(size)?),
        })
    };
    Ok(match rule {
        Rule::Coincident(a, b) => SketchRelation::Coincident {
            a: operand(a)?,
            b: operand(b)?,
        },
        Rule::Horizontal(line) => SketchRelation::Horizontal {
            a: curve(line)?,
            b: None,
        },
        Rule::Vertical(line) => SketchRelation::Vertical {
            a: curve(line)?,
            b: None,
        },
        Rule::Level(a, b) => SketchRelation::Horizontal {
            a: operand(a)?,
            b: Some(operand(b)?),
        },
        Rule::Plumb(a, b) => SketchRelation::Vertical {
            a: operand(a)?,
            b: Some(operand(b)?),
        },
        Rule::Parallel(a, b) => SketchRelation::Parallel {
            a: curve(a)?,
            b: curve(b)?,
        },
        Rule::Perpendicular(a, b) => SketchRelation::Perpendicular {
            a: curve(a)?,
            b: curve(b)?,
        },
        Rule::Angle(from, to, size) => SketchRelation::Angle {
            between: AngleOperands::Between([curve(from)?, curve(to)?]),
            sector: Some(AngleSector::Minor),
            value: Dimension::Parameter(parameter_id(size)?),
        },
        Rule::SameLength(a, b) => SketchRelation::Equal {
            members: vec![curve(a)?, curve(b)?],
        },
        Rule::Distance(a, b, along, size) => SketchRelation::Distance {
            a: operand(a)?,
            b: operand(b)?,
            along: Some(match along {
                Along::Shortest => DistanceAxis::Aligned,
                Along::X => DistanceAxis::Horizontal,
                Along::Y => DistanceAxis::Vertical,
            }),
            doubled: None,
            value: Dimension::Parameter(parameter_id(size)?),
        },
        Rule::Radius(arc, size) => radial(arc, RadialMeasure::Radius, size)?,
    })
}

fn add_sketch(
    ir: &mut CadIr,
    id: SketchId,
    sketch: &Sketch,
    level: Option<f64>,
    owner: &FeatureId,
) -> Result<()> {
    for (p, place) in sketch.points() {
        let mut point = entity(
            id,
            point_id(id, p)?,
            PlanarCurve::Point(finite_point(place)?),
        )?;
        point.roles = roles(id, sketch, p)?;
        ir.design.sketch_entities.push(point);
    }
    for (c, curve) in sketch.curves() {
        let mut curve = entity(id, curve_id(id, c)?, drawn(sketch, curve)?)?;
        curve.construction = sketch.is_guide(c).then_some(true);
        ir.design.sketch_entities.push(curve);
    }
    for (number, &rule) in sketch.all_rules().iter().enumerate() {
        let of = id.index();
        ir.design.sketch_constraints.push(SketchConstraint {
            id: mint!(
                SketchConstraintId,
                "feruscad:design:constraint#sketch{of:04}-rule{number:04}"
            )?,
            sketch: sketch_id(id)?,
            relation: relation(id, rule)?,
            name: None,
            active: None,
            native_options: NativeOptions::new(),
            source_settings: NativeOptions::new(),
            native_ref: None,
        });
    }
    let support = match level {
        // sketches with one support share a plane, so each names itself
        Some(_) => PickTarget::Feature(owner.clone()),
        None => PickTarget::Principal {
            entity: PrincipalEntity::XyPlane,
            container: None,
        },
    };
    let origin = Point3::new(0.0, 0.0, level.unwrap_or_default());
    let frame = FrameValue {
        origin: FinitePoint3::new(origin).ok_or_eyre("no origin")?,
        x_axis: UnitVector3::X_AXIS,
        y_axis: UnitVector3::Y_AXIS,
        z_axis: UnitVector3::Z_AXIS,
    };
    ir.design.sketches.push(IrSketch {
        loops: Vec::new(),
        id: sketch_id(id)?,
        owner: owner.clone(),
        name: None,
        plane: SketchPlane::Placed(Box::new(Construction::new(
            vec![lying_on(support)],
            Some(frame),
        ))),
        origin: None,
        solve: SketchSolve {
            state: None,
            status: EvaluationStatus::Current,
        },
        native_options: NativeOptions::new(),
        source_settings: NativeOptions::new(),
        native_ref: None,
    });
    Ok(())
}

/// An input that lies on something as a whole
fn lying_on(target: PickTarget) -> ConstructionInput {
    ConstructionInput {
        role: Some(InputRole {
            subject: Subject::Whole,
            relation: Relation::Coincident,
        }),
        reference: Some(InputReference::Picks(Selection::one(
            Anchor::Input,
            Picked::new(target),
        ))),
        value: None,
        reversed: None,
    }
}

fn region_of(sketch: SketchId) -> Result<ProfileRef> {
    Ok(Selection::one(
        Anchor::Input,
        Picked::new(PickTarget::Sketch(sketch_id(sketch)?)),
    ))
}

const NEW_SOLID: SolidOutput = SolidOutput {
    body: Some(BodyForm::Solid),
    boolean: Some(Boolean::NewBody),
};

fn revolve(sketch: SketchId, axis: CurveId) -> Result<Revolve> {
    let line = lying_on(PickTarget::SketchEntity(curve_id(sketch, axis)?));
    let turn = Angle::new(std::f64::consts::TAU).ok_or_eyre("no full turn")?;
    Ok(Revolve {
        profile: region_of(sketch)?,
        loops: None,
        axis: Some(Construction::new(vec![line], None)),
        span: Some(Span::Between {
            start: Box::new(Limit::AtOrigin),
            end: Box::new(Limit::Amount(Dimension::Literal(turn))),
        }),
        fit: None,
        output: NEW_SOLID,
        native_options: NativeOptions::new(),
        source_settings: NativeOptions::new(),
    })
}

fn extrude(sketch: SketchId, height: SizeId) -> Result<Extrude> {
    Ok(Extrude {
        profile: region_of(sketch)?,
        loops: None,
        direction: Some(ExtrudeDirection::ProfileNormal { reversed: None }),
        origin: Some(ExtrudeOrigin::ProfilePlane),
        span: Some(Span::Between {
            start: Box::new(Limit::AtOrigin),
            end: Box::new(Limit::Amount(Dimension::Parameter(parameter_id(height)?))),
        }),
        draft: None,
        fit: None,
        outside: None,
        sheet_cut: None,
        output: NEW_SOLID,
        native_options: NativeOptions::new(),
        source_settings: NativeOptions::new(),
    })
}
