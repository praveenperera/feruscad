//! Turns a recipe and its solid into the neutral records that the file format library writes

use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::num::NonZeroI8;

use cadmpeg_codec_step::StepCodec;
use cadmpeg_core::text::NonBlankString;
use cadmpeg_ir::codec::{Codec, DecodeOptions};
use cadmpeg_ir::design::construction::{
    Construction, ConstructionInput, FrameValue, InputReference, InputRole, Relation, Subject,
};
use cadmpeg_ir::design::container::{Container, OrderedKind, Rollback};
use cadmpeg_ir::design::dimension::Dimension;
use cadmpeg_ir::design::evaluation::{CurrentState, EvaluationStatus};
use cadmpeg_ir::design::expr::{Expression, Neutral, Node};
use cadmpeg_ir::design::feature::{Feature, FeatureDefinition, FeatureOperation};
use cadmpeg_ir::design::ids::{
    ContainerId, FeatureId, ParameterId, SketchConstraintId, SketchEntityId, SketchId as IrSketchId,
};
use cadmpeg_ir::design::names::{GenerationRole, Generator, NameKind, TopoName};
use cadmpeg_ir::design::ops::dressup::{
    BlendControls, Bore, Fillet, FilletProfile, FilletSection, FilletSet, FilletSize, Hole,
    HolePositions, HoleShape,
};
use cadmpeg_ir::design::ops::shared::{Limit, Span};
use cadmpeg_ir::design::ops::sketch::{
    Contact, DefiningRole, DistanceAxis, EntityDefinition, EntityRole, Operand, Planar,
    PlanarCurve, RadialMeasure, Sketch as IrSketch, SketchConstraint, SketchEntity, SketchPlane,
    SketchRelation, SketchSolve,
};
use cadmpeg_ir::design::ops::swept::{Extrude, ExtrudeDirection, ExtrudeOrigin};
use cadmpeg_ir::design::options::{
    BodyForm, Boolean, BooleanOp, NativeOptions, SolidOutput, Targets,
};
use cadmpeg_ir::design::parameter::{DesignParameter, ParameterDefinition, ParameterValue};
use cadmpeg_ir::design::refs::{Member, Position};
use cadmpeg_ir::design::scope::DesignScope;
use cadmpeg_ir::design::selection::{
    Anchor, Members, PickTarget, Picked, Picks, PrincipalEntity, Selection,
};
use cadmpeg_ir::design::units::{Quantity, Unit, UnitFactor, UnitSymbol, ValueKind};
use cadmpeg_ir::document::CadIr;
use cadmpeg_ir::ids::ProductDefinitionId;
use cadmpeg_ir::math::{Point2, Point3};
use cadmpeg_ir::scalar::{Angle, FiniteReal, NonNegativeReal, PositiveLength};
use cadmpeg_ir::units::{FinitePoint2, FinitePoint3, UnitVector3};
use color_eyre::eyre::{OptionExt, Result, bail, eyre};
use feruscad_files::{PartName, RoundFaces, StepChild, StepGroup, StepPart, write_step};
use feruscad_kernel::trig::{atan2, hypot};
use feruscad_kernel::{Painted, Placement};

use crate::recipe::{
    Along, Curve, CurveId, ExtrudeId, Marker, Outcome, Part, PointId, Recipe, Rule, Size, SizeId,
    Sketch, SketchId, Step,
};

/// The records of a part: `solid` as the result at the timeline marker, and the recipe as its design
pub fn lower(recipe: &Recipe, solid: &Painted) -> Result<CadIr> {
    let mut ir = body_of(solid)?;
    let root = ir
        .model
        .product_definitions
        .first()
        .ok_or_eyre("the solid has no product")?
        .id
        .clone();

    let sizes = recipe.sizes();
    ir.design.parameters = sizes
        .map(|(id, s)| parameter(id, s.name, s.size, &root))
        .collect::<Result<_>>()?;

    let mut members = Vec::new();
    for (number, step) in recipe.steps().iter().enumerate() {
        let id = feature_id(number)?;
        let operation = match *step {
            Step::Sketch(sketch) => {
                add_sketch(&mut ir, sketch, recipe.sketch_of(sketch), &id)?;
                FeatureOperation::Sketch(sketch_id(sketch)?)
            }
            Step::Extrude {
                sketch,
                height,
                outcome,
                ..
            } => FeatureOperation::Extrude(Box::new(extrude(sketch, height, outcome)?)),
            Step::Hole {
                sketch,
                center,
                diameter,
            } => FeatureOperation::Hole(Box::new(hole(sketch, center, diameter)?)),
            Step::Fillet {
                extrude,
                sketch,
                corners,
                radius,
            } => {
                let block = made_by(recipe, extrude)?;
                FeatureOperation::Fillet(Box::new(fillet(&block, sketch, corners, radius)?))
            }
        };
        members.push(Member::Feature(id.clone()));
        ir.design.features.push(feature(id, operation));
    }

    let (rollback, last) = match recipe.marker() {
        Marker::End => (Rollback::End, members.last()),
        Marker::Before(step) => {
            let before = members[..step].last();
            (Rollback::Before(members[step].clone()), before)
        }
    };
    let last = last.ok_or_eyre("no step is in effect")?.clone();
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
            bodies: ir.geometry.bodies.iter().map(|b| b.id.clone()).collect(),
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
        rollback: Some(rollback),
        placement: None,
    }];
    Ok(ir)
}

/// The exact surfaces and edges of a solid. STEP is the only form that both sides share
fn body_of(solid: &Painted) -> Result<CadIr> {
    let name = PartName::default();
    let part = StepPart {
        name: name.clone(),
        shape: solid,
        places: vec![Placement::STILL],
    };
    let children = vec![StepChild::Part(part)];
    let step = write_step(&StepGroup { name, children }, RoundFaces::Exact)?;
    let read = StepCodec::default().decode(
        &mut Cursor::new(step.into_text().into_bytes()),
        &DecodeOptions::default(),
    )?;
    let ir = read.into_parts().0;
    if ir.geometry.bodies.len() != 1 {
        bail!("one solid became {} bodies", ir.geometry.bodies.len());
    }
    Ok(ir)
}

macro_rules! mint {
    ($kind:ty, $($id:tt)*) => {{
        let id = format!($($id)*);
        <$kind>::mint(id.clone()).map_err(|e| eyre!("{id}: {e:?}"))
    }};
}

fn feature_id(step: usize) -> Result<FeatureId> {
    mint!(FeatureId, "feruscad:design:feature#step{step}")
}

fn parameter_id(size: SizeId) -> Result<ParameterId> {
    mint!(
        ParameterId,
        "feruscad:design:parameter#size{}",
        size.index()
    )
}

fn sketch_id(sketch: SketchId) -> Result<IrSketchId> {
    mint!(
        IrSketchId,
        "feruscad:design:sketch#sketch{}",
        sketch.index()
    )
}

fn point_id(sketch: SketchId, point: PointId) -> Result<SketchEntityId> {
    let (sketch, point) = (sketch.index(), point.index());
    mint!(
        SketchEntityId,
        "feruscad:design:entity#sketch{sketch}-point{point}"
    )
}

fn curve_id(sketch: SketchId, curve: CurveId) -> Result<SketchEntityId> {
    let (sketch, curve) = (sketch.index(), curve.index());
    mint!(
        SketchEntityId,
        "feruscad:design:entity#sketch{sketch}-curve{curve}"
    )
}

fn made_by(recipe: &Recipe, wanted: ExtrudeId) -> Result<FeatureId> {
    let step = recipe
        .steps()
        .iter()
        .position(|step| matches!(step, Step::Extrude { id, .. } if *id == wanted))
        .ok_or_eyre("the extrusion is of another recipe")?;
    feature_id(step)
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

fn angle(center: [f64; 2], at: [f64; 2]) -> f64 {
    atan2(at[1] - center[1], at[0] - center[0])
}

fn parameter(
    id: SizeId,
    name: &str,
    size: Size,
    root: &ProductDefinitionId,
) -> Result<DesignParameter> {
    let mm = UnitFactor {
        symbol: UnitSymbol::Mm,
        power: NonZeroI8::new(1).ok_or_eyre("a power of 0")?,
    };
    let number = Node::Number {
        value: NonNegativeReal::new(size.mm()).ok_or_eyre("a size is negative")?,
        unit: Unit(vec![mm]),
    };
    Ok(DesignParameter {
        id: parameter_id(id)?,
        scope: root.clone(),
        owner: None,
        position: None,
        name: NonBlankString::new(name.to_owned()),
        kind: Some(ValueKind::Quantity(Quantity::LENGTH)),
        unit: None,
        definition: ParameterDefinition::Expression(Expression::Neutral(Neutral(number))),
        value: Some(ParameterValue::Number(finite(size.mm())?)),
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
            Curve::Arc { center, start, end } => (Some(center), Some(start), Some(end)),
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
        Curve::Arc { center, start, end } => {
            let [c, s, e] = [center, start, end].map(|p| sketch.place(p));
            let from = angle(c, s);
            let turn = (angle(c, e) - from).rem_euclid(std::f64::consts::TAU);
            PlanarCurve::Arc {
                center: finite_point(c)?,
                radius: positive(Size::new(hypot(s[0] - c[0], s[1] - c[1]))?)?,
                start: Angle::new(from).ok_or_eyre("an arc has no start")?,
                end: Angle::new(from + turn).ok_or_eyre("an arc has no end")?,
            }
        }
    })
}

fn relation(id: SketchId, rule: Rule) -> Result<SketchRelation<Planar>> {
    let operand = |part: Part| {
        Ok::<_, color_eyre::Report>(match part {
            Part::Origin => Operand::Frame(PrincipalEntity::Origin),
            Part::Point(p) => Operand::Entity(point_id(id, p)?),
            Part::Curve(c) => Operand::Entity(curve_id(id, c)?),
        })
    };
    let curve = |c: CurveId| operand(Part::Curve(c));
    let radial = |c: CurveId, measure, size: SizeId| {
        Ok::<_, color_eyre::Report>(SketchRelation::Radial {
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
        Rule::Tangent { line, arc, at } => SketchRelation::Tangent {
            a: curve(line)?,
            b: curve(arc)?,
            contact: Some(Contact::Via(point_id(id, at)?)),
        },
        Rule::SameRadius(a, b) => SketchRelation::Equal {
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
        Rule::Diameter(circle, size) => radial(circle, RadialMeasure::Diameter, size)?,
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
        let curve = entity(id, curve_id(id, c)?, drawn(sketch, curve)?)?;
        ir.design.sketch_entities.push(curve);
    }
    for (number, &rule) in sketch.all_rules().iter().enumerate() {
        let of = id.index();
        ir.design.sketch_constraints.push(SketchConstraint {
            id: mint!(
                SketchConstraintId,
                "feruscad:design:constraint#sketch{of}-rule{number}"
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

fn extrude(sketch: SketchId, height: SizeId, outcome: Outcome) -> Result<Extrude> {
    let boolean = match outcome {
        Outcome::NewBody => Boolean::NewBody,
        Outcome::Cut => Boolean::Apply {
            op: BooleanOp::Cut,
            targets: Some(Targets::All),
        },
    };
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
            boolean: Some(boolean),
        },
        native_options: NativeOptions::new(),
        source_settings: NativeOptions::new(),
    })
}

fn hole(sketch: SketchId, center: PointId, diameter: SizeId) -> Result<Hole> {
    let center = PickTarget::SketchEntity(point_id(sketch, center)?);
    Ok(Hole {
        positions: HolePositions::Points {
            points: Selection::one(Anchor::Input, Picked::new(center)),
            centers: None,
        },
        start: None,
        direction: Some(Construction::new(Vec::new(), Some(UnitVector3::Z_AXIS))),
        shape: HoleShape::Bore(Bore {
            diameter: Some(Dimension::Parameter(parameter_id(diameter)?)),
            head: None,
            taper: None,
            bottom: None,
            near_chamfer: None,
            neck_chamfer: None,
            far_chamfer: None,
        }),
        extent: Some(Limit::ThroughAll),
        standard: None,
        thread: None,
        targets: Some(Targets::All),
        series: Vec::new(),
        native_options: NativeOptions::new(),
        source_settings: NativeOptions::new(),
    })
}

fn fillet(
    block: &FeatureId,
    sketch: SketchId,
    corners: [PointId; 4],
    radius: SizeId,
) -> Result<Fillet> {
    // an edge is named by the corner that it was made from, which stays the same when a size changes
    let edges = corners
        .into_iter()
        .map(|corner| {
            Ok(Picked::new(PickTarget::Entity(TopoName::Generated {
                kind: NameKind::Edge,
                feature: block.clone(),
                role: Some(GenerationRole::Side),
                generator: Some(Generator::SketchEntity(point_id(sketch, corner)?)),
                index: None,
            })))
        })
        .collect::<Result<Vec<_>>>()?;
    let edges = Members::new(edges).map_err(|e| eyre!("the rounded edges: {e}"))?;
    Ok(Fillet {
        sets: vec![FilletSet::Edges {
            edges: Selection {
                at: Anchor::Input,
                picks: Picks::Named(edges),
                native: None,
            },
            section: FilletSection {
                size: Some(FilletSize::Radius(Dimension::Parameter(parameter_id(
                    radius,
                )?))),
                profile: Some(FilletProfile::Circular),
                weight: None,
            },
            spine: None,
            hold: [None, None],
        }],
        controls: BlendControls::default(),
        native_options: NativeOptions::new(),
        source_settings: NativeOptions::new(),
    })
}
