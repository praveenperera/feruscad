//! Turns a recipe and its solid into the neutral records that the file format library writes

use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::num::NonZeroI8;

use cadmpeg_codec_step::StepCodec;
use cadmpeg_core::decode::{DecodeArena, DecodeContext, DecodeDepth, DecodePolicy};
use cadmpeg_core::text::NonBlankString;
use cadmpeg_ir::codec::{Codec, ContentDigest};
use cadmpeg_ir::design::construction::{
    Construction, ConstructionInput, FrameValue, InputReference, InputRole, Relation, Subject,
};
use cadmpeg_ir::design::container::{Container, OrderedKind, Rollback};
use cadmpeg_ir::design::dimension::Dimension;
use cadmpeg_ir::design::evaluation::{CurrentState, EvaluationStatus};
use cadmpeg_ir::design::expr::{Expression, Neutral, Node, UnaryOp};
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
use cadmpeg_ir::design::ops::swept::{Extrude, ExtrudeDirection, ExtrudeOrigin};
use cadmpeg_ir::design::options::{BodyForm, Boolean, NativeOptions, SolidOutput};
use cadmpeg_ir::design::parameter::{DesignParameter, ParameterDefinition, ParameterValue};
use cadmpeg_ir::design::refs::{Member, Position};
use cadmpeg_ir::design::scope::DesignScope;
use cadmpeg_ir::design::selection::{Anchor, PickTarget, Picked, PrincipalEntity, Selection};
use cadmpeg_ir::design::units::{Quantity, Unit, UnitFactor, UnitSymbol, ValueKind};
use cadmpeg_ir::document::CadIr;
use cadmpeg_ir::ids::ProductDefinitionId;
use cadmpeg_ir::math::{Point2, Point3};
use cadmpeg_ir::report::strictness::Strictness;
use cadmpeg_ir::scalar::{FiniteReal, NonNegativeReal, PositiveLength};
use cadmpeg_ir::units::{FinitePoint2, FinitePoint3, UnitVector3};
use eyre::{OptionExt, Result, bail, eyre};
use feruscad_files::{
    PartName, RoundFaces, StepChild, StepGroup, StepPart, StepSchema, write_step,
};

use feruscad_kernel::{Placement, Solid};

use super::formula::Kind;
use super::recipe::{
    Along, Curve, CurveId, NamedSize, Part, PointId, Recipe, Rule, Size, SizeId, Sketch, SketchId,
    Step,
};

/// The records of a design whose timeline has `steps` alone, with one of the `bodies` from each
/// extrusion, which all start on the ground. The records hold the given sizes and no others
pub fn lower(
    recipe: &Recipe,
    steps: &[&Step],
    sizes: &BTreeSet<SizeId>,
    bodies: &[Solid],
) -> Result<CadIr> {
    let mut ir = bodies_of(bodies)?;
    // the library finds the extrusion of each body by its faces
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
        .map(|(id, size)| parameter(id, size, &root))
        .collect::<Result<_>>()?;

    let mut members = Vec::new();
    for (number, step) in steps.iter().enumerate() {
        let id = feature_id(number)?;
        let operation = match **step {
            Step::Sketch(sketch) => {
                add_sketch(&mut ir, sketch, recipe.sketch_of(sketch), &id)?;
                FeatureOperation::Sketch(sketch_id(sketch)?)
            }
            Step::Extrude { sketch, height, .. } => {
                FeatureOperation::Extrude(Box::new(extrude(sketch, height)?))
            }
            Step::Pocket { .. }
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

/// The exact surfaces and edges of some solids. STEP is the only form that both sides share
pub fn bodies_of(solids: &[Solid]) -> Result<CadIr> {
    let step = exchange(solids, RoundFaces::Exact)?;
    eyre::ensure!(step.curved.facets == 0, "exact curved surface required");
    decode(step, solids.len())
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

// STEP describes a whole sphere with a vertex loop at +Z. The ASM writer
// requires edges. Traverse the same analytic meridian in both directions,
// so the seam is internal and the sphere remains a single closed face.
pub(super) fn sphere_seams(ir: &mut CadIr) -> Result<()> {
    use cadmpeg_ir::{
        geometry::{
            Curve, CurveGeometry, SolvedCurveGeometry, SolvedSurfaceGeometry, analytic::CircleCurve,
        },
        ids::{CoedgeId, CurveId, EdgeId, PointId, VertexId},
        math::Vector3,
        topology::{
            Coedge, Edge, EdgeCarrier, EdgeEnds, LoopBoundary, LoopRing, Point, Sense, Vertex,
        },
    };
    let g = &mut ir.geometry;
    for (i, ring) in g.loops.iter_mut().enumerate() {
        let Some((north, _)) = ring.singular_vertex() else {
            continue;
        };
        let face = g
            .faces
            .iter()
            .find(|f| f.id == ring.face)
            .ok_or_eyre("missing face")?;
        let surface = g
            .surfaces
            .iter()
            .find(|s| s.id == face.surface)
            .ok_or_eyre("missing surface")?;
        let Some(SolvedSurfaceGeometry::Sphere(sphere)) = surface.geometry.solved() else {
            continue;
        };
        let center = sphere.center().get();
        let radius = sphere.radius().get().abs();
        let at = FinitePoint3::new(Point3::new(center.x, center.y, center.z - radius))
            .ok_or_eyre("invalid south pole")?;
        let point = mint!(PointId, "feruscad:geometry:point#south{i}")?;
        let south = mint!(VertexId, "feruscad:geometry:vertex#south{i}")?;
        let curve = mint!(CurveId, "feruscad:geometry:curve#seam{i}")?;
        let edge = mint!(EdgeId, "feruscad:geometry:edge#seam{i}")?;
        let down = mint!(CoedgeId, "feruscad:geometry:coedge#down{i}")?;
        let up = mint!(CoedgeId, "feruscad:geometry:coedge#up{i}")?;
        g.points.push(Point::new(point.clone(), at, None));
        g.vertices.push(Vertex {
            id: south.clone(),
            point,
            tolerance: None,
        });
        let meridian = CircleCurve::try_new(
            center,
            Vector3::new(1., 0., 0.),
            Vector3::new(0., 0., 1.),
            radius,
        )
        .map_err(|e| eyre!(e))?;
        g.curves.push(Curve {
            id: curve.clone(),
            geometry: CurveGeometry::Solved(SolvedCurveGeometry::Circle(meridian)),
            parameter_range: None,
            source_object: None,
        });
        g.edges.push(Edge {
            id: edge.clone(),
            carrier: EdgeCarrier::new(Some(curve), Some([0., std::f64::consts::PI]))
                .map_err(|e| eyre!(e))?,
            ends: Some(EdgeEnds::new(north.clone(), south)),
            tolerance: None,
        });
        for (id, next, sense) in [(&down, &up, Sense::Forward), (&up, &down, Sense::Reversed)] {
            g.coedges.push(Coedge {
                id: id.clone(),
                owner_loop: ring.id.clone(),
                edge: edge.clone(),
                radial_next: next.clone(),
                sense,
                pcurves: vec![],
                use_curve: None,
            });
        }
        ring.boundary = LoopBoundary::Ring(LoopRing::new(vec![down, up], vec![])?);
    }
    Ok(())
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

fn parameter(id: SizeId, size: &NamedSize, root: &ProductDefinitionId) -> Result<DesignParameter> {
    let (kind, symbol, value) = match size.kind() {
        Kind::Length => (Quantity::LENGTH, Some(UnitSymbol::Mm), size.value()),
        // an angle is written in degrees and counted in radians
        Kind::Angle => (
            Quantity::ANGLE,
            Some(UnitSymbol::Deg),
            size.value().to_radians(),
        ),
        Kind::Number => (Quantity::REAL, None, size.value()),
    };
    let power = NonZeroI8::new(1).ok_or_eyre("a power of 0")?;
    let units = symbol.map(|symbol| UnitFactor { symbol, power });
    let number = Node::Number {
        value: NonNegativeReal::new(size.value().abs()).ok_or_eyre("a size is negative")?,
        unit: Unit(units.into_iter().collect()),
    };
    let number = if size.value() < 0. {
        Node::Unary {
            op: UnaryOp::Negate,
            operand: Box::new(number),
        }
    } else {
        number
    };
    Ok(DesignParameter {
        id: parameter_id(id)?,
        scope: root.clone(),
        owner: None,
        position: None,
        name: NonBlankString::new(size.name().to_owned()),
        kind: Some(ValueKind::Quantity(kind)),
        unit: None,
        definition: ParameterDefinition::Expression(Expression::Neutral(Neutral(number))),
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
        let (center, start, end) = match curve {
            Curve::Line { start, end } => (None, Some(start), Some(end)),
            Curve::Circle { center, .. } => (Some(center), None, None),
        };
        let uses = [
            (center, DefiningRole::Center),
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

fn add_sketch(ir: &mut CadIr, id: SketchId, sketch: &Sketch, owner: &FeatureId) -> Result<()> {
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
    let on_ground = ConstructionInput {
        role: Some(InputRole {
            subject: Subject::Whole,
            relation: Relation::Coincident,
        }),
        reference: Some(InputReference::Picks(Selection::one(
            Anchor::Input,
            Picked::new(PickTarget::Principal {
                entity: PrincipalEntity::XyPlane,
                container: None,
            }),
        ))),
        value: None,
        reversed: None,
    };
    let frame = FrameValue {
        origin: FinitePoint3::new(Point3::new(0.0, 0.0, 0.0)).ok_or_eyre("no origin")?,
        x_axis: UnitVector3::X_AXIS,
        y_axis: UnitVector3::Y_AXIS,
        z_axis: UnitVector3::Z_AXIS,
    };
    ir.design.sketches.push(IrSketch {
        loops: Vec::new(),
        id: sketch_id(id)?,
        owner: owner.clone(),
        name: None,
        plane: SketchPlane::Placed(Box::new(Construction::new(vec![on_ground], Some(frame)))),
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

fn extrude(sketch: SketchId, height: SizeId) -> Result<Extrude> {
    Ok(Extrude {
        profile: Selection::one(
            Anchor::Input,
            Picked::new(PickTarget::Sketch(sketch_id(sketch)?)),
        ),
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
        output: SolidOutput {
            body: Some(BodyForm::Solid),
            boolean: Some(Boolean::NewBody),
        },
        native_options: NativeOptions::new(),
        source_settings: NativeOptions::new(),
    })
}
