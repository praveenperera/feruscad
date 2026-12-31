//! A parametric model in JSON, and the way back to one that is checked

mod advanced;
mod checks_extra;
mod drawing;
mod gears;
mod heights;
mod mechanical;
mod motion;
mod profiles2d;
mod seams;
mod shapes;
mod solids;
mod text_inputs;
use mechanical::{MechanicalText, PrintText};
use shapes::{ShapeOpText, ShapeText};
use std::collections::BTreeMap;
use std::sync::Arc;

use feruscad_files::parametric::{
    Boolean, Check, Depth, EdgeName, FirstFeature, FirstWork, Key, ModelParts, Occurrence,
    OccurrenceFace, Operand, OutputFormat, Parameters, ParametricModel, PatternLayout, PatternOp,
    PlannedBody, PlannedDirection, PlannedDrillHead, PlannedFeature, PlannedInsertStep,
    PlannedLoop, PlannedMate, PlannedMateRule, PlannedOutput, PlannedPart, PlannedPattern,
    PlannedPlane, PlannedPoint, PlannedRequirement, PlannedRule, PlannedSketch, PlannedTransform,
    PrinterDerived, Support, Work,
};
use feruscad_kernel::{Affine, FaceName, FacePart, Placement, Solid, v2, v3};
use serde::{Deserialize, Serialize};
use serde_json::value::{RawValue, to_raw_value};

use super::formula::FormulaText;
use super::solid::SolidText;
use super::words::{
    AxisWord, LimitWord, MeasurementWord, PlaneWord, PurposeWord, SchemaWord, StepOriginWord,
};
use super::{MAX_TOOL_DEPTH, ModelReadError, NotPortable};
use crate::json::{Name, Number};
use profiles2d::ProfileText;

/// Most parameters that need each other in a row. Working them out goes one call deeper for each
const MOST_IN_A_ROW: usize = 256;

/// All of a model but the answers to its requirements
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ModelText {
    name: Name,
    #[serde(skip_serializing_if = "Option::is_none")]
    printer: Option<PrinterText>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    choices: Vec<ChoiceText>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    contents: Vec<text_inputs::ContentText>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    drawn: Vec<text_inputs::DrawnText>,
    parameters: Vec<ParameterText>,
    parts: Vec<PartText>,
    occurrences: Vec<OccurrenceText>,
    mates: Vec<MateText>,
    requirements: Vec<RequirementText>,
    outputs: Vec<OutputText>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PrinterText {
    nozzle: f64,
    layer_height: f64,
    hole_compensation: f64,
    press: f64,
    snug: f64,
    sliding: f64,
    loose: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bed_room: Option<f64>,
    rules: Vec<(Name, PrinterRuleText)>,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum PrinterRuleText {
    Hole { nominal: FormulaText },
    Gap { fit: String },
    FirstLayer,
    BedRoom,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChoiceText {
    name: Name,
    variants: Vec<String>,
    selected: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum ChoiceRuleText {
    Lookup {
        choice: Name,
        arms: Vec<(String, FormulaText)>,
    },
    FitGap {
        choice: Name,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ParameterText {
    #[serde(skip_serializing_if = "Option::is_none")]
    rule: Option<ChoiceRuleText>,
    #[serde(skip_serializing_if = "Option::is_none")]
    integer: Option<[i32; 2]>,
    name: Name,
    formula: FormulaText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BodyText {
    name: Name,
    first: FirstText,
    then: Vec<StepText>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PartText {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    reference: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    place: Option<TransformText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recipes: Option<Vec<solids::RecipeText>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    split: Option<Box<seams::SplitText>>,
    name: Name,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    print: Option<TransformText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    print_settings: Option<PrintText>,
    #[serde(skip_serializing_if = "Option::is_none")]
    manufacturing: Option<mechanical::ManufacturingText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    first: Option<FirstText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    then: Option<Vec<StepText>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bodies: Option<Vec<BodyText>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    arms: Option<Box<text_inputs::ArmsText>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FirstText {
    name: Name,
    work: FirstWorkText,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum DirectionText {
    Cardinal(AxisWord),
    Vector([FormulaText; 3]),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum DetailedPlaneText {
    Axial {
        origin: [FormulaText; 3],
        normal: DirectionText,
    },
    Canonical {
        plane: PlaneWord,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<FormulaText>,
    },
    Facing {
        origin: [FormulaText; 3],
        normal: DirectionText,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        x: Option<DirectionText>,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum PlaneText {
    Legacy(PlaneWord),
    Detailed(Box<DetailedPlaneText>),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum FirstWorkText {
    Mechanical(MechanicalText),
    Shape(ShapeText),
    Pad {
        on: PlaneText,
        sketch: SketchText,
        height: FormulaText,
        origin: StepOriginWord,
    },
    Imported(SolidText),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StepText {
    name: Name,
    origin: StepOriginWord,
    work: WorkText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum TransformText {
    Translate([FormulaText; 3]),
    RotateAxis { axis: AxisWord, angle: FormulaText },
    Compose(Vec<Self>),
}

impl TransformText {
    fn of(motion: &PlannedTransform) -> Written<Self> {
        Ok(match motion {
            PlannedTransform::ShapeOp(_) => {
                return Err(NotPortable::Text("expected a rigid motion".into()));
            }
            PlannedTransform::Translate(by) => {
                Self::Translate(triple(by.each_ref(), FormulaText::of)?)
            }
            PlannedTransform::RotateAxis { axis, angle } => Self::RotateAxis {
                axis: (*axis).into(),
                angle: FormulaText::of(angle)?,
            },
            PlannedTransform::Compose(parts) => Self::Compose(each(parts, Self::of)?),
        })
    }
    fn motion(self) -> Read<PlannedTransform> {
        Ok(match self {
            Self::Translate(by) => PlannedTransform::Translate(triple(by, |f| f.formula())?),
            Self::RotateAxis { axis, angle } => PlannedTransform::RotateAxis {
                axis: axis.into(),
                angle: angle.formula()?,
            },
            Self::Compose(parts) => PlannedTransform::Compose(each(parts, Self::motion)?),
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum WorkText {
    Pattern {
        layout: Box<LayoutText>,
        op: PatternOpText,
    },
    ShapeOp(ShapeOpText),
    Move(TransformText),
    Join(OperandText),
    Cut(OperandText),
    Common(OperandText),
    Pad {
        on: SupportText,
        sketch: SketchText,
        height: FormulaText,
    },
    Pocket {
        on: SupportText,
        sketch: SketchText,
        depth: DepthText,
    },
    Round {
        edges: Vec<[FaceText; 2]>,
        radius: FormulaText,
    },
    Chamfer {
        edges: Vec<[FaceText; 2]>,
        size: FormulaText,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum PatternOpText {
    Cut(OperandText),
    Join(OperandText),
    Body,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum LayoutText {
    Linear {
        count: FormulaText,
        step: [FormulaText; 3],
        centered: bool,
    },
    Grid {
        cols: FormulaText,
        rows: FormulaText,
        step_x: [FormulaText; 3],
        step_y: [FormulaText; 3],
        centered: bool,
        row_stagger: Option<FormulaText>,
    },
    Circular {
        count: FormulaText,
        origin: [FormulaText; 3],
        axis: DirectionText,
        start_angle: FormulaText,
        step_angle: Option<FormulaText>,
    },
    Ring {
        count: FormulaText,
        radius: FormulaText,
        start_angle: FormulaText,
        step_angle: FormulaText,
    },
}

impl LayoutText {
    fn of(layout: &PatternLayout) -> Written<Self> {
        Ok(match layout {
            PatternLayout::Linear {
                count,
                step,
                centered,
            } => Self::Linear {
                count: FormulaText::of(count)?,
                step: triple(step.each_ref(), FormulaText::of)?,
                centered: *centered,
            },
            PatternLayout::Grid {
                cols,
                rows,
                step_x,
                step_y,
                centered,
                row_stagger,
            } => Self::Grid {
                cols: FormulaText::of(cols)?,
                rows: FormulaText::of(rows)?,
                step_x: triple(step_x.each_ref(), FormulaText::of)?,
                step_y: triple(step_y.each_ref(), FormulaText::of)?,
                centered: *centered,
                row_stagger: row_stagger.as_ref().map(FormulaText::of).transpose()?,
            },
            PatternLayout::Circular {
                count,
                origin,
                axis,
                start_angle,
                step_angle,
            } => Self::Circular {
                count: FormulaText::of(count)?,
                origin: triple(origin.each_ref(), FormulaText::of)?,
                axis: DirectionText::of(axis)?,
                start_angle: FormulaText::of(start_angle)?,
                step_angle: step_angle.as_ref().map(FormulaText::of).transpose()?,
            },
            PatternLayout::Ring {
                count,
                radius,
                start_angle,
                step_angle,
            } => Self::Ring {
                count: FormulaText::of(count)?,
                radius: FormulaText::of(radius)?,
                start_angle: FormulaText::of(start_angle)?,
                step_angle: FormulaText::of(step_angle)?,
            },
        })
    }

    fn layout(self) -> Read<PatternLayout> {
        Ok(match self {
            Self::Linear {
                count,
                step,
                centered,
            } => PatternLayout::Linear {
                count: count.formula()?,
                step: triple(step, |f| f.formula())?,
                centered,
            },
            Self::Grid {
                cols,
                rows,
                step_x,
                step_y,
                centered,
                row_stagger,
            } => PatternLayout::Grid {
                cols: cols.formula()?,
                rows: rows.formula()?,
                step_x: triple(step_x, |f| f.formula())?,
                step_y: triple(step_y, |f| f.formula())?,
                centered,
                row_stagger: row_stagger.map(|f| f.formula()).transpose()?,
            },
            Self::Circular {
                count,
                origin,
                axis,
                start_angle,
                step_angle,
            } => PatternLayout::Circular {
                count: count.formula()?,
                origin: triple(origin, |f| f.formula())?,
                axis: axis.direction()?,
                start_angle: start_angle.formula()?,
                step_angle: step_angle.map(|f| f.formula()).transpose()?,
            },
            Self::Ring {
                count,
                radius,
                start_angle,
                step_angle,
            } => PatternLayout::Ring {
                count: count.formula()?,
                radius: radius.formula()?,
                start_angle: start_angle.formula()?,
                step_angle: step_angle.formula()?,
            },
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum OperandText {
    Mechanical(MechanicalText),
    Shape(ShapeText),
    Prism {
        on: PlaneText,
        sketch: SketchText,
        height: FormulaText,
    },
    // read one chain at a time so the tool limit applies before serde descends
    Construction(Box<RawValue>),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SupportText {
    Plane(PlaneText),
    Face(FaceText),
    FaceOffset { face: FaceText, offset: FormulaText },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum DepthText {
    /// A drill without a head
    Drill(Option<FormulaText>),
    HeadedDrill {
        /// Null is a hole through everything, and a text without it is refused
        #[serde(deserialize_with = "Option::deserialize")]
        depth: Option<FormulaText>,
        head: DrillHeadText,
    },
    Blind(FormulaText),
    AlongNormal(FormulaText),
    Through,
}

/// A widening that is there, so that a plain drill has only one text
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum DrillHeadText {
    Counterbore {
        radius: FormulaText,
        depth: FormulaText,
    },
    Countersink {
        radius: FormulaText,
        angle: FormulaText,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FaceText {
    feature: String,
    part: FacePartText,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum FacePartText {
    All,
    Start,
    End,
    Side { n: usize, of: usize },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SketchText {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    offset: Option<FormulaText>,
    points: Vec<PointText>,
    rules: Vec<RuleText>,
    outline: Box<LoopText>,
    holes: Vec<LoopText>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PointText {
    name: Name,
    near: [Number; 2],
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum RuleText {
    At {
        point: Name,
        x: FormulaText,
        y: FormulaText,
    },
    Coordinates {
        point: Name,
        x: FormulaText,
        y: FormulaText,
    },
    Horizontal {
        a: Name,
        b: Name,
    },
    Vertical {
        a: Name,
        b: Name,
    },
    Distance {
        a: Name,
        b: Name,
        length: FormulaText,
    },
    OnLine {
        point: Name,
        a: Name,
        b: Name,
    },
    EqualLength {
        a: Name,
        b: Name,
        c: Name,
        d: Name,
    },
    Angle {
        a: Name,
        b: Name,
        c: Name,
        d: Name,
        angle: FormulaText,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum LoopText {
    Profile2d(Box<ProfileText>),
    RoundedRectangle {
        center: Name,
        width: FormulaText,
        height: FormulaText,
        radius: FormulaText,
    },
    Polygon(Vec<Name>),
    UnorientedPolygon(Vec<Name>),
    Circle {
        center: Name,
        radius: FormulaText,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OccurrenceText {
    name: Name,
    part: Name,
    /// Where the x, y and z directions go, and then the move
    place: [Number; 12],
    is_held: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MateText {
    name: Name,
    stays: OccurrenceFaceText,
    moves: OccurrenceFaceText,
    rule: MateRuleText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OccurrenceFaceText {
    of: Name,
    face: FaceText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum MateRuleText {
    Coincident,
    Concentric,
    Distance(FormulaText),
    Angle(FormulaText),
}

/// A requirement in the archive, which is also what a verdict about it is bound to
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RequirementText {
    name: Name,
    purpose: PurposeWord,
    reason: String,
    check: CheckText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum CheckText {
    Motion(Box<motion::MotionText>),
    FitOf {
        between: [Name; 2],
        fit_gap: Name,
        pulled: Option<[FormulaText; 3]>,
    },
    KeepsClear {
        between: [Name; 2],
        travel: [FormulaText; 3],
        gap: FormulaText,
    },
    Measured {
        part: Name,
        measurement: MeasurementWord,
        limit: LimitWord,
        size: FormulaText,
    },
    Formula {
        left: FormulaText,
        limit: LimitWord,
        right: FormulaText,
    },
    Diameter {
        part: Name,
        face: FaceText,
        limit: LimitWord,
        size: FormulaText,
    },
    Distance {
        part: Name,
        between: [FaceText; 2],
        limit: LimitWord,
        size: FormulaText,
    },
    Clearance {
        between: [Name; 2],
        gap: FormulaText,
        within: FormulaText,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pulled: Option<[FormulaText; 3]>,
    },
    RestsOn {
        upper: Name,
        lower: Name,
        down: DirectionText,
        within: FormulaText,
    },
    AssemblyOrder {
        base: Vec<Name>,
        steps: Vec<InsertStepText>,
    },
    IndependentParts,
    Outside,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InsertStepText {
    part: Name,
    approach: DirectionText,
    distance: FormulaText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OutputText {
    name: Name,
    format: OutputFormatText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum OutputFormatText {
    Step(SchemaWord),
    FreeCad,
}

type Written<T> = Result<T, NotPortable>;
type Read<T> = Result<T, ModelReadError>;

/// Writes or reads every one of some things, and stops at the first that fails
fn each<A, B, E>(
    all: impl IntoIterator<Item = A>,
    with: impl FnMut(A) -> Result<B, E>,
) -> Result<Vec<B>, E> {
    all.into_iter().map(with).collect()
}

fn pair<A, B, E>(all: [A; 2], with: impl Fn(A) -> Result<B, E>) -> Result<[B; 2], E> {
    let [a, b] = all;
    Ok([with(a)?, with(b)?])
}

fn triple<A, B, E>(all: [A; 3], with: impl Fn(A) -> Result<B, E>) -> Result<[B; 3], E> {
    let [a, b, c] = all;
    Ok([with(a)?, with(b)?, with(c)?])
}

impl DirectionText {
    fn of(own: &PlannedDirection) -> Written<Self> {
        Ok(match own {
            PlannedDirection::Cardinal(axis) => Self::Cardinal((*axis).into()),
            PlannedDirection::Vector(coords) => {
                Self::Vector(triple(coords.each_ref(), FormulaText::of)?)
            }
        })
    }

    fn direction(self) -> Read<PlannedDirection> {
        Ok(match self {
            Self::Cardinal(axis) => PlannedDirection::Cardinal(axis.into()),
            Self::Vector(coords) => PlannedDirection::Vector(triple(coords, |own| own.formula())?),
        })
    }
}

impl PlaneText {
    fn of(own: &PlannedPlane) -> Written<Self> {
        Ok(match own {
            PlannedPlane::Canonical {
                plane,
                offset: None,
            } => Self::Legacy((*plane).into()),
            PlannedPlane::Canonical {
                plane,
                offset: Some(offset),
            } => Self::Detailed(Box::new(DetailedPlaneText::Canonical {
                plane: (*plane).into(),
                offset: Some(FormulaText::of(offset)?),
            })),
            PlannedPlane::Axial { origin, normal } => {
                Self::Detailed(Box::new(DetailedPlaneText::Axial {
                    origin: triple(origin.each_ref(), FormulaText::of)?,
                    normal: DirectionText::of(normal)?,
                }))
            }
            PlannedPlane::Facing(facing) => Self::Detailed(Box::new(DetailedPlaneText::Facing {
                origin: triple(facing.origin.each_ref(), FormulaText::of)?,
                normal: DirectionText::of(&facing.normal)?,
                x: facing.x.as_ref().map(DirectionText::of).transpose()?,
            })),
        })
    }

    fn plane(self, legacy_offset: Option<FormulaText>) -> Read<PlannedPlane> {
        match self {
            Self::Legacy(plane) => Ok(PlannedPlane::Canonical {
                plane: plane.into(),
                offset: legacy_offset
                    .as_ref()
                    .map(FormulaText::formula)
                    .transpose()?
                    .map(Box::new),
            }),
            Self::Detailed(detailed) => match *detailed {
                DetailedPlaneText::Canonical { plane, offset } => {
                    let offset = match (offset, legacy_offset) {
                        (Some(own), None) => Some(own.formula()?),
                        (None, Some(own)) => Some(own.formula()?),
                        (None, None) => None,
                        (Some(_), Some(_)) => {
                            return Err(ModelReadError::Text(
                                "duplicate sketch and plane offsets".into(),
                            ));
                        }
                    };
                    Ok(PlannedPlane::Canonical {
                        plane: plane.into(),
                        offset: offset.map(Box::new),
                    })
                }
                DetailedPlaneText::Axial { origin, normal } => {
                    if legacy_offset.is_some() {
                        return Err(ModelReadError::Text(
                            "axial plane cannot carry an offset".into(),
                        ));
                    }
                    Ok(PlannedPlane::Axial {
                        origin: Box::new(triple(origin, |f| f.formula())?),
                        normal: Box::new(normal.direction()?),
                    })
                }
                DetailedPlaneText::Facing { origin, normal, x } => {
                    if legacy_offset.is_some() {
                        return Err(ModelReadError::Text(
                            "facing plane cannot also carry a legacy sketch offset".into(),
                        ));
                    }
                    Ok(PlannedPlane::Facing(Box::new(
                        feruscad_files::parametric::FacingPlane {
                            origin: triple(origin, |own| own.formula())?,
                            normal: normal.direction()?,
                            x: x.map(DirectionText::direction).transpose()?,
                        },
                    )))
                }
            },
        }
    }
}

fn printer_rule_text(rule: &PrinterDerived) -> Written<PrinterRuleText> {
    match rule {
        PrinterDerived::Hole { nominal } => Ok(PrinterRuleText::Hole {
            nominal: FormulaText::of(nominal)?,
        }),
        PrinterDerived::Gap { fit } => Err(NotPortable::Text(format!("{fit:?} has no name"))),
        PrinterDerived::FirstLayer => Ok(PrinterRuleText::FirstLayer),
        PrinterDerived::BedRoom => Ok(PrinterRuleText::BedRoom),
    }
}

impl ModelText {
    /// `solids` has the text of each `(part, body)` that starts from an imported solid
    pub(super) fn of(
        model: &ParametricModel,
        mut solids: BTreeMap<(Key, Key), SolidText>,
    ) -> Written<Self> {
        Ok(Self {
            name: model.name().into(),
            printer: model
                .printer()
                .map(|profile| {
                    let mut rules = Vec::new();
                    for (name, _) in model.parameters().formulas() {
                        if let Some(rule) = model.parameters().printer_rule(name) {
                            let value = if let Some(nominal) = rule.nominal() {
                                PrinterRuleText::Hole {
                                    nominal: FormulaText::of(nominal)?,
                                }
                            } else if let Some(fit) = rule.fit() {
                                PrinterRuleText::Gap { fit: fit.into() }
                            } else {
                                printer_rule_text(rule)?
                            };
                            rules.push((name.into(), value));
                        }
                    }
                    Ok::<_, NotPortable>(PrinterText {
                        nozzle: profile.nozzle,
                        layer_height: profile.layer_height,
                        hole_compensation: profile.hole_compensation,
                        press: profile.press,
                        snug: profile.snug,
                        sliding: profile.sliding,
                        loose: profile.loose,
                        bed_room: profile.bed_room,
                        rules,
                    })
                })
                .transpose()?,
            choices: model
                .parameters()
                .choices()
                .map(|(name, variants, selected)| ChoiceText {
                    name: name.into(),
                    variants: variants.to_vec(),
                    selected: selected.into(),
                })
                .collect(),
            contents: model
                .parameters()
                .contents()
                .map(text_inputs::ContentText::of)
                .collect(),
            drawn: each(model.parameters().drawn_rules(), text_inputs::DrawnText::of)?,
            parameters: each(
                model
                    .parameters()
                    .formulas()
                    .iter()
                    .filter(|(name, _)| model.parameters().printer_rule(name).is_none()),
                |(name, formula)| {
                    let rule = match model.parameters().choice_rule(name) {
                        None => None,
                        Some((choice, None)) => Some(ChoiceRuleText::FitGap {
                            choice: choice.into(),
                        }),
                        Some((choice, Some(arms))) => Some(ChoiceRuleText::Lookup {
                            choice: choice.into(),
                            arms: each(arms, |(v, f)| {
                                Ok::<_, NotPortable>((v.clone(), FormulaText::of(f)?))
                            })?,
                        }),
                    };
                    Ok::<_, NotPortable>(ParameterText {
                        rule,
                        integer: model
                            .parameters()
                            .integer_bounds(name)
                            .map(|r| [*r.start(), *r.end()]),
                        name: name.into(),
                        formula: FormulaText::of(formula)?,
                    })
                },
            )?,
            parts: each(model.parts(), |own| {
                PartText::of(own, &mut solids, MAX_TOOL_DEPTH)
            })?,
            occurrences: model.occurrences().iter().map(OccurrenceText::of).collect(),
            mates: each(model.mates(), MateText::of)?,
            requirements: each(model.requirements(), |(own, _)| {
                RequirementText::of(own, model.parameters())
            })?,
            outputs: model.outputs().iter().map(OutputText::of).collect(),
        })
    }

    /// The solids that the model starts from, by `(part, body)`
    pub(super) fn solids(&self) -> impl Iterator<Item = ((&Key, &Key), &SolidText)> {
        self.parts.iter().flat_map(|own| {
            let single = own.first.iter().filter_map(move |first| match &first.work {
                FirstWorkText::Imported(solid) => Some(((&own.name.0, &own.name.0), solid)),
                FirstWorkText::Pad { .. }
                | FirstWorkText::Mechanical(_)
                | FirstWorkText::Shape(_) => None,
            });
            let multi =
                own.bodies
                    .iter()
                    .flatten()
                    .filter_map(move |body| match &body.first.work {
                        FirstWorkText::Imported(solid) => {
                            Some(((&own.name.0, &body.name.0), solid))
                        }
                        FirstWorkText::Pad { .. }
                        | FirstWorkText::Mechanical(_)
                        | FirstWorkText::Shape(_) => None,
                    });
            let recipes = own.recipes.iter().flatten();
            let recipes = recipes.filter_map(solids::RecipeText::solid);
            let recipes = recipes.map(move |(body, solid)| ((&own.name.0, body), solid));
            single.chain(multi).chain(recipes)
        })
    }

    /// The model with the solids that were read for it. Nobody has looked at its requirements yet
    pub(super) fn model(self, solids: &BTreeMap<(Key, Key), Arc<Solid>>) -> Read<ParametricModel> {
        let mut integers = Vec::new();
        let mut bindings = Vec::new();
        // Bound dependency depth for future edits too, including inactive arms.
        let mut alternatives = BTreeMap::new();
        let contents = each(self.contents, text_inputs::ContentText::content)?;
        let drawn = each(self.drawn, text_inputs::DrawnText::rule)?;
        for (name, rule) in &drawn {
            alternatives.insert(name.clone(), rule.needs());
        }
        let parameters = each(self.parameters, |own| {
            if let Some(rule) = own.rule {
                let (choice, arms) = match rule {
                    ChoiceRuleText::FitGap { choice } => (choice, None),
                    ChoiceRuleText::Lookup { choice, arms } => (
                        choice,
                        Some(each(arms, |(v, f)| {
                            Ok::<_, ModelReadError>((v, f.formula()?))
                        })?),
                    ),
                };
                if let Some(table) = &arms {
                    alternatives.insert(
                        own.name.0.clone(),
                        table.iter().flat_map(|(_, f)| f.parameters()).collect(),
                    );
                }
                bindings.push((own.name.0.clone(), choice.0, arms));
            }
            if let Some([min, max]) = own.integer {
                integers.push((own.name.0.clone(), min..=max));
            }
            Ok::<_, ModelReadError>((own.name.0, own.formula.formula()?))
        })?;
        let mut parameters = if let Some(p) = self.printer {
            let mut printer = Parameters::calibration(
                p.nozzle,
                p.layer_height,
                p.hole_compensation,
                [p.press, p.snug, p.sliding, p.loose],
            )?;
            if let Some(room) = p.bed_room {
                printer = printer.with_bed_room(room)?;
            }
            let rules = each(p.rules, |(name, rule)| {
                let value = match rule {
                    PrinterRuleText::Hole { nominal } => Parameters::hole(nominal.formula()?),
                    PrinterRuleText::Gap { fit } => Parameters::gap(&fit)?,
                    PrinterRuleText::FirstLayer => PrinterDerived::FirstLayer,
                    PrinterRuleText::BedRoom => PrinterDerived::BedRoom,
                };
                printer.supports(&value)?;
                Ok::<_, ModelReadError>((name.0, value))
            })?;
            let mut all = parameters.clone();
            all.extend(
                rules
                    .iter()
                    .map(|(name, rule)| (name.clone(), rule.equation(printer))),
            );
            check_rows(&all, alternatives)?;
            Parameters::for_printer(parameters, printer, rules)?
        } else {
            check_rows(&parameters, alternatives)?;
            Parameters::new(parameters)?
        };
        for c in self.choices {
            parameters = parameters.with_choice(c.name.0, c.variants, &c.selected)?;
        }
        parameters = parameters
            .restore_choice_rules(bindings)?
            .restore_drawn(contents, drawn)?;
        for (name, bounds) in integers {
            parameters = parameters.with_integer(&name, bounds)?;
        }
        let requirements = each(self.requirements, |r| r.requirement(&mut parameters))?;
        let parts = ModelParts {
            parameters,
            parts: each(self.parts, |own| own.part(solids, MAX_TOOL_DEPTH))?,
            occurrences: each(self.occurrences, OccurrenceText::occurrence)?,
            mates: each(self.mates, MateText::mate)?,
            requirements,
            outputs: self.outputs.into_iter().map(OutputText::output).collect(),
        };
        let model = ParametricModel::new(self.name.0, parts)?;
        model.check_pattern_counts()?;
        Ok(model)
    }
}

/// Refuses parameters that need each other in a very long row, before anybody follows the row
fn check_rows(
    all: &[(Key, feruscad_files::parametric::Formula)],
    mut alternatives: BTreeMap<Key, std::collections::BTreeSet<Key>>,
) -> Read<()> {
    let needs: BTreeMap<&Key, _> = all
        .iter()
        .map(|(name, own)| {
            let mut deps = own.parameters();
            if let Some(others) = alternatives.remove(name) {
                deps.extend(others);
            }
            (name, deps)
        })
        .collect();
    let mut wait: BTreeMap<&Key, usize> = BTreeMap::new();
    let mut waiting: BTreeMap<&Key, Vec<&Key>> = BTreeMap::new();
    for (name, own) in &needs {
        // one that is not there makes no row, and the model says later that it is missing
        let known: Vec<&Key> = own.iter().filter(|own| needs.contains_key(own)).collect();
        wait.insert(name, known.len());
        for need in known {
            waiting.entry(need).or_default().push(name);
        }
    }
    let free = wait.iter().filter(|own| *own.1 == 0);
    let mut ready: Vec<&Key> = free.map(|own| *own.0).collect();
    let mut left = needs.len();
    for _ in 0..MOST_IN_A_ROW {
        left -= ready.len();
        let mut next = Vec::new();
        for name in ready
            .into_iter()
            .flat_map(|own| waiting.remove(own))
            .flatten()
        {
            let count = wait.get_mut(name).expect("every parameter waits");
            *count -= 1;
            if *count == 0 {
                next.push(name);
            }
        }
        ready = next;
        if ready.is_empty() {
            break;
        }
    }
    // what is left goes in a circle or comes after a very long row
    if ready.is_empty() && left <= MOST_IN_A_ROW {
        Ok(())
    } else {
        Err(ModelReadError::LongRow)
    }
}

impl BodyText {
    fn of(
        own: &PlannedBody,
        owner: Option<&Key>,
        solids: &mut BTreeMap<(Key, Key), SolidText>,
        remaining: usize,
    ) -> Written<Self> {
        let work = match &own.first.work {
            FirstWork::Pad {
                on,
                sketch,
                height,
                origin,
            } => FirstWorkText::Pad {
                on: PlaneText::of(on)?,
                sketch: SketchText::of(sketch)?,
                height: FormulaText::of(height)?,
                origin: (*origin).into(),
            },
            FirstWork::Mechanical(m) => FirstWorkText::Mechanical(MechanicalText::of(m)?),
            FirstWork::Shape(shape) => FirstWorkText::Shape(ShapeText::of(shape, remaining)?),
            FirstWork::Imported(_) => {
                let part = owner.unwrap_or(&own.name);
                let solid = solids.remove(&(part.clone(), own.name.clone()));
                FirstWorkText::Imported(
                    solid.ok_or_else(|| NotPortable::Solid { part: part.clone() })?,
                )
            }
        };
        Ok(Self {
            name: (&own.name).into(),
            first: FirstText {
                name: (&own.first.name).into(),
                work,
            },
            then: each(&own.then, |step| StepText::of(step, remaining))?,
        })
    }

    fn body(
        self,
        owner: Option<&Key>,
        solids: &BTreeMap<(Key, Key), Arc<Solid>>,
        remaining: usize,
    ) -> Read<PlannedBody> {
        let name = self.name.0;
        let work = match self.first.work {
            FirstWorkText::Pad {
                on,
                sketch,
                height,
                origin,
            } => {
                let (sketch, legacy_offset) = sketch.sketch()?;
                FirstWork::Pad {
                    on: on.plane(legacy_offset)?,
                    sketch,
                    height: height.formula()?,
                    origin: origin.into(),
                }
            }
            FirstWorkText::Mechanical(m) => FirstWork::Mechanical(m.mechanical()?),
            FirstWorkText::Shape(shape) => FirstWork::Shape(shape.shape(remaining)?),
            FirstWorkText::Imported(_) => {
                let part = owner.unwrap_or(&name);
                let solid = solids.get(&(part.clone(), name.clone())).cloned();
                let missing = || ModelReadError::NoSolid { part: part.clone() };
                FirstWork::Imported(solid.ok_or_else(missing)?)
            }
        };
        Ok(PlannedBody {
            name,
            first: FirstFeature {
                name: self.first.name.0,
                work,
            },
            then: each(self.then, |step| step.step(remaining))?,
        })
    }
}

impl PartText {
    fn of(
        own: &PlannedPart,
        solids: &mut BTreeMap<(Key, Key), SolidText>,
        remaining: usize,
    ) -> Written<Self> {
        let place = own.place.as_ref().map(TransformText::of).transpose()?;
        let reference = own.reference;
        let arms = text_inputs::ArmsText::of(own, remaining)?;
        let manufacturing = mechanical::ManufacturingText::of(own)?;
        let print_settings = own.print_settings.as_ref().map(PrintText::of).transpose()?;
        let print = own.print.as_ref().map(TransformText::of).transpose()?;
        let split = own.planned_split().map(seams::SplitText::of).transpose()?;
        let mut text = Self {
            name: (&own.name).into(),
            print,
            print_settings,
            manufacturing,
            reference,
            place,
            recipes: None,
            split: split.map(Box::new),
            first: None,
            then: None,
            bodies: None,
            arms,
        };
        if own.first_recipe().is_some() {
            text.recipes = Some(each(own.recipes(), |body| {
                solids::RecipeText::of(&own.name, body, solids)
            })?);
        } else if let Some(body) = own.single_body()
            && body.name == own.name
        {
            let body = BodyText::of(body, Some(&own.name), solids, remaining)?;
            text.first = Some(body.first);
            text.then = Some(body.then);
        } else {
            text.bodies = Some(each(own.bodies(), |body| {
                BodyText::of(body, Some(&own.name), solids, remaining)
            })?);
        }
        Ok(text)
    }

    fn part(
        self,
        solids: &BTreeMap<(Key, Key), Arc<Solid>>,
        remaining: usize,
    ) -> Read<PlannedPart> {
        let mut part = match (self.first, self.then, self.bodies, self.recipes) {
            (None, None, None, Some(recipes)) => {
                let name = self.name.0;
                let recipes = each(recipes, |body| body.recipe(&name, solids))?;
                PlannedPart::from_recipes(name, recipes)?
            }
            (Some(first), Some(then), None, None) => {
                let name = self.name.0.clone();
                let body = BodyText {
                    name: self.name,
                    first,
                    then,
                }
                .body(Some(&name), solids, remaining)?;
                PlannedPart::from_body(name, body)
            }
            (None, None, Some(bodies), None) => {
                let name = self.name.0;
                let bodies = each(bodies, |body| body.body(Some(&name), solids, remaining))?;
                PlannedPart::new_bodies(name, bodies)?
            }
            _ => {
                return Err(ModelReadError::Text(
                    "a part has first and then, bodies or recipes".into(),
                ));
            }
        };
        if let Some(split) = self.split {
            part = part.with_split(split.split()?);
        }
        if let Some(settings) = self.manufacturing {
            settings.apply(&mut part)?;
        }
        part.print_settings = self.print_settings.map(PrintText::settings).transpose()?;
        part.reference = self.reference;
        part.place = self.place.map(TransformText::motion).transpose()?;
        part.print = self.print.map(TransformText::motion).transpose()?;
        match self.arms {
            Some(arms) => arms.part(part, remaining),
            None => Ok(part),
        }
    }
}

impl StepText {
    fn of(own: &PlannedFeature, remaining: usize) -> Written<Self> {
        let edges = |all: &[EdgeName]| each(all, |own| pair(own.0.each_ref(), FaceText::of));
        let work = match &own.work {
            Work::Pattern(plan) => WorkText::Pattern {
                layout: Box::new(LayoutText::of(&plan.layout)?),
                op: match &plan.op {
                    PatternOp::Cut(t) => PatternOpText::Cut(OperandText::of(t, remaining)?),
                    PatternOp::Join(t) => PatternOpText::Join(OperandText::of(t, remaining)?),
                    PatternOp::Body => PatternOpText::Body,
                },
            },
            Work::Move(PlannedTransform::ShapeOp(op)) => {
                WorkText::ShapeOp(ShapeOpText::of(op, remaining)?)
            }
            Work::Move(by) => WorkText::Move(TransformText::of(by)?),
            Work::Boolean { op, tool } => {
                let tool = OperandText::of(tool, remaining)?;
                match op {
                    Boolean::Join => WorkText::Join(tool),
                    Boolean::Cut => WorkText::Cut(tool),
                    Boolean::Common => WorkText::Common(tool),
                }
            }
            Work::Pad { on, sketch, height } => WorkText::Pad {
                on: SupportText::of(on)?,
                sketch: SketchText::of(sketch)?,
                height: FormulaText::of(height)?,
            },
            Work::Pocket { on, sketch, depth } => WorkText::Pocket {
                on: SupportText::of(on)?,
                sketch: SketchText::of(sketch)?,
                depth: DepthText::of(depth)?,
            },
            Work::Round { edges: all, radius } => WorkText::Round {
                edges: edges(all)?,
                radius: FormulaText::of(radius)?,
            },
            Work::Chamfer { edges: all, size } => WorkText::Chamfer {
                edges: edges(all)?,
                size: FormulaText::of(size)?,
            },
        };
        Ok(Self {
            name: (&own.name).into(),
            origin: own.origin.into(),
            work,
        })
    }

    fn step(self, remaining: usize) -> Read<PlannedFeature> {
        let edges = |all: Vec<[FaceText; 2]>| {
            let all = all.into_iter();
            all.map(|own| EdgeName(own.map(FaceText::face))).collect()
        };
        let work = match self.work {
            WorkText::Pattern { layout, op } => Work::Pattern(PlannedPattern {
                layout: Box::new(layout.layout()?),
                op: match op {
                    PatternOpText::Cut(t) => PatternOp::Cut(t.operand(remaining)?),
                    PatternOpText::Join(t) => PatternOp::Join(t.operand(remaining)?),
                    PatternOpText::Body => PatternOp::Body,
                },
            }),
            WorkText::ShapeOp(op) => Work::ShapeOp(op.operation(remaining)?),
            WorkText::Move(by) => Work::Move(by.motion()?),
            WorkText::Join(tool) => tool.boolean(Boolean::Join, remaining)?,
            WorkText::Cut(tool) => tool.boolean(Boolean::Cut, remaining)?,
            WorkText::Common(tool) => tool.boolean(Boolean::Common, remaining)?,
            WorkText::Pad { on, sketch, height } => {
                let (sketch, legacy_offset) = sketch.sketch()?;
                Work::Pad {
                    on: on.support(legacy_offset)?,
                    sketch,
                    height: height.formula()?,
                }
            }
            WorkText::Pocket { on, sketch, depth } => {
                let (sketch, legacy_offset) = sketch.sketch()?;
                Work::Pocket {
                    on: on.support(legacy_offset)?,
                    sketch,
                    depth: depth.depth()?,
                }
            }
            WorkText::Round { edges: all, radius } => Work::Round {
                edges: edges(all),
                radius: radius.formula()?,
            },
            WorkText::Chamfer { edges: all, size } => Work::Chamfer {
                edges: edges(all),
                size: size.formula()?,
            },
        };
        Ok(PlannedFeature {
            name: self.name.0,
            work,
            origin: self.origin.into(),
        })
    }
}

impl DrillHeadText {
    /// None for a plain hole
    fn of(own: &PlannedDrillHead) -> Written<Option<Self>> {
        Ok(match own {
            PlannedDrillHead::Plain => None,
            PlannedDrillHead::Counterbore { radius, depth } => Some(Self::Counterbore {
                radius: FormulaText::of(radius)?,
                depth: FormulaText::of(depth)?,
            }),
            PlannedDrillHead::Countersink { radius, angle } => Some(Self::Countersink {
                radius: FormulaText::of(radius)?,
                angle: FormulaText::of(angle)?,
            }),
        })
    }

    fn head(self) -> Read<PlannedDrillHead> {
        Ok(match self {
            Self::Counterbore { radius, depth } => PlannedDrillHead::Counterbore {
                radius: radius.formula()?,
                depth: depth.formula()?,
            },
            Self::Countersink { radius, angle } => PlannedDrillHead::Countersink {
                radius: radius.formula()?,
                angle: angle.formula()?,
            },
        })
    }
}

impl DepthText {
    fn of(own: &Depth) -> Written<Self> {
        Ok(match own {
            Depth::Drill { depth, head } => {
                let depth = depth.as_ref().map(FormulaText::of).transpose()?;
                match DrillHeadText::of(head)? {
                    None => Self::Drill(depth),
                    Some(head) => Self::HeadedDrill { depth, head },
                }
            }
            Depth::Blind(own) => Self::Blind(FormulaText::of(own)?),
            Depth::AlongNormal(own) => Self::AlongNormal(FormulaText::of(own)?),
            Depth::Through => Self::Through,
        })
    }

    fn depth(self) -> Read<Depth> {
        let drill = |depth: Option<FormulaText>, head| {
            let depth = depth.map(|own| own.formula()).transpose()?;
            Ok(Depth::Drill { depth, head })
        };
        match self {
            Self::Drill(depth) => drill(depth, PlannedDrillHead::Plain),
            Self::HeadedDrill { depth, head } => drill(depth, head.head()?),
            Self::Blind(own) => Ok(Depth::Blind(own.formula()?)),
            Self::AlongNormal(own) => Ok(Depth::AlongNormal(own.formula()?)),
            Self::Through => Ok(Depth::Through),
        }
    }
}

impl OperandText {
    fn of(tool: &Operand, remaining: usize) -> Written<Self> {
        Ok(match tool {
            Operand::Mechanical(m) => OperandText::Mechanical(MechanicalText::of(m)?),
            Operand::Shape(shape) => Self::Shape(ShapeText::of(shape, remaining)?),
            Operand::Prism { on, sketch, height } => OperandText::Prism {
                on: PlaneText::of(on)?,
                sketch: SketchText::of(sketch)?,
                height: FormulaText::of(height)?,
            },
            Operand::Construction(body) => {
                let next = remaining.checked_sub(1).ok_or(NotPortable::ToolNesting)?;
                let nested = BodyText::of(body, None, &mut BTreeMap::new(), next)?;
                OperandText::Construction(
                    to_raw_value(&nested).map_err(|e| NotPortable::Text(e.to_string()))?,
                )
            }
        })
    }

    fn boolean(self, op: Boolean, remaining: usize) -> Read<Work> {
        Ok(Work::Boolean {
            op,
            tool: self.operand(remaining)?,
        })
    }

    fn operand(self, remaining: usize) -> Read<Operand> {
        let tool = match self {
            Self::Shape(shape) => Operand::Shape(shape.shape(remaining)?),
            Self::Prism { on, sketch, height } => {
                let (sketch, legacy_offset) = sketch.sketch()?;
                Operand::Prism {
                    on: on.plane(legacy_offset)?,
                    sketch,
                    height: height.formula()?,
                }
            }
            Self::Mechanical(m) => Operand::Mechanical(m.mechanical()?),
            Self::Construction(raw) => {
                let next = remaining
                    .checked_sub(1)
                    .ok_or(ModelReadError::ToolNesting)?;
                let body: BodyText = serde_json::from_str(raw.get())
                    .map_err(|e| ModelReadError::Text(e.to_string()))?;
                drop(raw);
                Operand::Construction(Box::new(body.body(None, &BTreeMap::new(), next)?))
            }
        };
        Ok(tool)
    }
}

impl SupportText {
    fn of(own: &Support) -> Written<Self> {
        Ok(match own {
            Support::Plane(own) => Self::Plane(PlaneText::of(own)?),
            Support::Face(own) => Self::Face(FaceText::of(own)?),
            Support::FaceOffset { face, offset } => Self::FaceOffset {
                face: FaceText::of(face)?,
                offset: FormulaText::of(offset)?,
            },
        })
    }

    fn support(self, legacy_offset: Option<FormulaText>) -> Read<Support> {
        match self {
            Self::Plane(own) => Ok(Support::Plane(own.plane(legacy_offset)?)),
            Self::Face(own) => match legacy_offset {
                None => Ok(Support::Face(own.face())),
                Some(offset) => Ok(Support::face_with_offset(own.face(), offset.formula()?)),
            },
            Self::FaceOffset { face, offset } => {
                if legacy_offset.is_some() {
                    return Err(ModelReadError::Text(
                        "duplicate sketch and face offsets".into(),
                    ));
                }
                Ok(Support::face_with_offset(face.face(), offset.formula()?))
            }
        }
    }
}

impl FaceText {
    fn of(own: &FaceName) -> Written<Self> {
        Ok(Self {
            feature: own.feature_name().into(),
            part: match own.selection() {
                FacePart::All => FacePartText::All,
                FacePart::Start => FacePartText::Start,
                FacePart::End => FacePartText::End,
                FacePart::Side { n, of } => FacePartText::Side { n, of },
            },
        })
    }

    fn face(self) -> FaceName {
        let own = FaceName::feature(&self.feature);
        match self.part {
            FacePartText::All => own,
            FacePartText::Start => own.start(),
            FacePartText::End => own.end(),
            FacePartText::Side { n, of } => own.side(n, of),
        }
    }
}

impl SketchText {
    fn of(own: &PlannedSketch) -> Written<Self> {
        let point = |own: &PlannedPoint| PointText {
            name: (&own.name).into(),
            near: [Number(own.near.x), Number(own.near.y)],
        };
        Ok(Self {
            offset: None,
            points: own.points().iter().map(point).collect(),
            rules: each(own.rules(), RuleText::of)?,
            outline: Box::new(LoopText::of(own.outline())?),
            holes: each(own.holes(), LoopText::of)?,
        })
    }

    fn sketch(self) -> Read<(PlannedSketch, Option<FormulaText>)> {
        let point = |own: PointText| PlannedPoint {
            name: own.name.0,
            near: v2(own.near[0].0, own.near[1].0),
        };
        let sketch = PlannedSketch::new(
            self.points.into_iter().map(point).collect(),
            each(self.rules, RuleText::rule)?,
            self.outline.outline()?,
            each(self.holes, LoopText::outline)?,
        )?;
        Ok((sketch, self.offset))
    }
}

impl RuleText {
    fn of(own: &PlannedRule) -> Written<Self> {
        Ok(match own {
            PlannedRule::At { point, x, y } => Self::At {
                point: point.into(),
                x: FormulaText::of(x)?,
                y: FormulaText::of(y)?,
            },
            PlannedRule::Coordinates { point, x, y } => Self::Coordinates {
                point: point.into(),
                x: FormulaText::of(x)?,
                y: FormulaText::of(y)?,
            },
            PlannedRule::Horizontal { a, b } => Self::Horizontal {
                a: a.into(),
                b: b.into(),
            },
            PlannedRule::Vertical { a, b } => Self::Vertical {
                a: a.into(),
                b: b.into(),
            },
            PlannedRule::Distance { a, b, length } => Self::Distance {
                a: a.into(),
                b: b.into(),
                length: FormulaText::of(length)?,
            },
            PlannedRule::OnLine { point, a, b } => Self::OnLine {
                point: point.into(),
                a: a.into(),
                b: b.into(),
            },
            PlannedRule::EqualLength { a, b, c, d } => Self::EqualLength {
                a: a.into(),
                b: b.into(),
                c: c.into(),
                d: d.into(),
            },
            PlannedRule::Angle { a, b, c, d, angle } => Self::Angle {
                a: a.into(),
                b: b.into(),
                c: c.into(),
                d: d.into(),
                angle: FormulaText::of(angle)?,
            },
        })
    }

    fn rule(self) -> Read<PlannedRule> {
        Ok(match self {
            Self::At { point, x, y } => PlannedRule::At {
                point: point.0,
                x: x.formula()?,
                y: y.formula()?,
            },
            Self::Coordinates { point, x, y } => PlannedRule::Coordinates {
                point: point.0,
                x: x.formula()?,
                y: y.formula()?,
            },
            Self::Horizontal { a, b } => PlannedRule::Horizontal { a: a.0, b: b.0 },
            Self::Vertical { a, b } => PlannedRule::Vertical { a: a.0, b: b.0 },
            Self::Distance { a, b, length } => PlannedRule::Distance {
                a: a.0,
                b: b.0,
                length: length.formula()?,
            },
            Self::OnLine { point, a, b } => PlannedRule::OnLine {
                point: point.0,
                a: a.0,
                b: b.0,
            },
            Self::EqualLength { a, b, c, d } => PlannedRule::EqualLength {
                a: a.0,
                b: b.0,
                c: c.0,
                d: d.0,
            },
            Self::Angle { a, b, c, d, angle } => PlannedRule::Angle {
                a: a.0,
                b: b.0,
                c: c.0,
                d: d.0,
                angle: angle.formula()?,
            },
        })
    }
}

impl LoopText {
    fn of(own: &PlannedLoop) -> Written<Self> {
        Ok(match own {
            PlannedLoop::Profile2d(profile) => Self::Profile2d(Box::new(ProfileText::of(profile)?)),
            PlannedLoop::UnorientedPolygon(points) => {
                Self::UnorientedPolygon(points.iter().map(Name::from).collect())
            }
            PlannedLoop::Polygon(points) => Self::Polygon(points.iter().map(Name::from).collect()),
            PlannedLoop::RoundedRectangle {
                center,
                width,
                height,
                radius,
            } => Self::RoundedRectangle {
                center: center.into(),
                width: FormulaText::of(width)?,
                height: FormulaText::of(height)?,
                radius: FormulaText::of(radius)?,
            },
            PlannedLoop::Circle { center, radius } => Self::Circle {
                center: center.into(),
                radius: FormulaText::of(radius)?,
            },
        })
    }

    fn outline(self) -> Read<PlannedLoop> {
        Ok(match self {
            Self::Profile2d(profile) => PlannedLoop::Profile2d(Box::new(profile.profile()?)),
            Self::UnorientedPolygon(points) => {
                PlannedLoop::UnorientedPolygon(points.into_iter().map(|own| own.0).collect())
            }
            Self::Polygon(points) => {
                PlannedLoop::Polygon(points.into_iter().map(|own| own.0).collect())
            }
            Self::RoundedRectangle {
                center,
                width,
                height,
                radius,
            } => PlannedLoop::RoundedRectangle {
                center: center.0,
                width: width.formula()?,
                height: height.formula()?,
                radius: radius.formula()?,
            },
            Self::Circle { center, radius } => PlannedLoop::Circle {
                center: center.0,
                radius: radius.formula()?,
            },
        })
    }
}

impl OccurrenceText {
    fn of(own: &Occurrence) -> Self {
        Self {
            name: (&own.name).into(),
            part: (&own.part).into(),
            place: own.place.numbers().map(Number),
            is_held: own.is_held,
        }
    }

    fn occurrence(self) -> Read<Occurrence> {
        let [xx, xy, xz, yx, yy, yz, zx, zy, zz, x, y, z] = self.place.map(|own| own.0);
        let map = Affine {
            x: v3(xx, xy, xz),
            y: v3(yx, yy, yz),
            z: v3(zx, zy, zz),
            origin: v3(x, y, z),
        };
        let place = Placement::new(map).map_err(|why| ModelReadError::Place {
            occurrence: self.name.0.clone(),
            why,
        })?;
        Ok(Occurrence {
            name: self.name.0,
            part: self.part.0,
            place,
            is_held: self.is_held,
        })
    }
}

impl MateText {
    fn of(own: &PlannedMate) -> Written<Self> {
        let side = |own: &OccurrenceFace| {
            Ok::<_, NotPortable>(OccurrenceFaceText {
                of: (&own.of).into(),
                face: FaceText::of(&own.face)?,
            })
        };
        Ok(Self {
            name: (&own.name).into(),
            stays: side(&own.stays)?,
            moves: side(&own.moves)?,
            rule: match &own.rule {
                PlannedMateRule::Coincident => MateRuleText::Coincident,
                PlannedMateRule::Concentric => MateRuleText::Concentric,
                PlannedMateRule::Distance(own) => MateRuleText::Distance(FormulaText::of(own)?),
                PlannedMateRule::Angle(own) => MateRuleText::Angle(FormulaText::of(own)?),
            },
        })
    }

    fn mate(self) -> Read<PlannedMate> {
        let side = |own: OccurrenceFaceText| OccurrenceFace {
            of: own.of.0,
            face: own.face.face(),
        };
        Ok(PlannedMate {
            name: self.name.0,
            stays: side(self.stays),
            moves: side(self.moves),
            rule: match self.rule {
                MateRuleText::Coincident => PlannedMateRule::Coincident,
                MateRuleText::Concentric => PlannedMateRule::Concentric,
                MateRuleText::Distance(own) => PlannedMateRule::Distance(own.formula()?),
                MateRuleText::Angle(own) => PlannedMateRule::Angle(own.formula()?),
            },
        })
    }
}

impl RequirementText {
    pub(super) fn of(own: &PlannedRequirement, p: &Parameters) -> Written<Self> {
        let check = match &own.check {
            Check::Formula { left, limit, right } => CheckText::Formula {
                left: FormulaText::of(left)?,
                limit: (*limit).into(),
                right: FormulaText::of(right)?,
            },
            Check::Measured {
                part,
                measurement,
                limit,
                size,
            } => CheckText::Measured {
                part: part.into(),
                measurement: (*measurement).into(),
                limit: (*limit).into(),
                size: FormulaText::of(size)?,
            },
            Check::Diameter {
                part,
                face,
                limit,
                size,
            } => CheckText::Diameter {
                part: part.into(),
                face: FaceText::of(face)?,
                limit: (*limit).into(),
                size: FormulaText::of(size)?,
            },
            Check::Distance {
                part,
                between,
                limit,
                size,
            } => CheckText::Distance {
                part: part.into(),
                between: pair(between.each_ref(), FaceText::of)?,
                limit: (*limit).into(),
                size: FormulaText::of(size)?,
            },
            Check::Clearance {
                between,
                gap,
                pulled,
                ..
            } if p.is_fit_of(&own.name) => {
                let feruscad_files::parametric::FormulaExpr::Parameter(key) = gap.view() else {
                    return Err(NotPortable::NotBack(
                        ModelReadError::Text("fit needs a printer gap".into()).into(),
                    ));
                };
                CheckText::FitOf {
                    between: between.each_ref().map(Name::from),
                    fit_gap: key.into(),
                    pulled: pulled
                        .as_ref()
                        .map(|v| triple(v.each_ref(), FormulaText::of))
                        .transpose()?,
                }
            }
            Check::Clearance {
                between,
                gap,
                pulled: Some(v),
                ..
            } if p.is_keeps_clear(&own.name) => CheckText::KeepsClear {
                between: between.each_ref().map(Name::from),
                travel: triple(v.each_ref(), FormulaText::of)?,
                gap: FormulaText::of(gap)?,
            },
            Check::Clearance {
                between,
                gap,
                within,
                pulled,
            } => CheckText::Clearance {
                between: between.each_ref().map(Name::from),
                gap: FormulaText::of(gap)?,
                within: FormulaText::of(within)?,
                pulled: pulled
                    .as_ref()
                    .map(|by| triple(by.each_ref(), FormulaText::of))
                    .transpose()?,
            },
            Check::RestsOn {
                upper,
                lower,
                down,
                within,
            } => CheckText::RestsOn {
                upper: upper.into(),
                lower: lower.into(),
                down: DirectionText::of(down)?,
                within: FormulaText::of(within)?,
            },
            Check::AssemblyOrder { base, steps } => CheckText::AssemblyOrder {
                base: base.iter().map(Name::from).collect(),
                steps: each(steps, |step| {
                    Ok::<_, NotPortable>(InsertStepText {
                        part: (&step.part).into(),
                        approach: DirectionText::of(&step.approach)?,
                        distance: FormulaText::of(&step.distance)?,
                    })
                })?,
            },
            Check::Motion(m) => CheckText::Motion(Box::new(motion::MotionText::of(m)?)),
            Check::IndependentParts => CheckText::IndependentParts,
            Check::Outside => CheckText::Outside,
        };
        Ok(Self {
            name: (&own.name).into(),
            purpose: own.purpose.into(),
            reason: own.reason.clone(),
            check,
        })
    }

    fn requirement(self, p: &mut Parameters) -> Read<PlannedRequirement> {
        let check = match self.check {
            CheckText::FitOf {
                between,
                fit_gap,
                pulled,
            } => {
                p.fit_of(
                    self.name.0.clone(),
                    between.map(|k| k.0),
                    fit_gap.0,
                    pulled
                        .as_ref()
                        .map(|v| triple(v.each_ref(), FormulaText::formula))
                        .transpose()?,
                )?
                .check
            }
            CheckText::KeepsClear {
                between,
                travel,
                gap,
            } => {
                p.keeps_clear(
                    self.name.0.clone(),
                    between.map(|k| k.0),
                    triple(travel.each_ref(), FormulaText::formula)?,
                    gap.formula()?,
                )?
                .check
            }
            CheckText::Formula { left, limit, right } => Check::Formula {
                left: left.formula()?,
                limit: limit.into(),
                right: right.formula()?,
            },
            CheckText::Measured {
                part,
                measurement,
                limit,
                size,
            } => Check::Measured {
                part: part.0,
                measurement: measurement.into(),
                limit: limit.into(),
                size: size.formula()?,
            },
            CheckText::Diameter {
                part,
                face,
                limit,
                size,
            } => Check::Diameter {
                part: part.0,
                face: face.face(),
                limit: limit.into(),
                size: size.formula()?,
            },
            CheckText::Distance {
                part,
                between,
                limit,
                size,
            } => Check::Distance {
                part: part.0,
                between: between.map(FaceText::face),
                limit: limit.into(),
                size: size.formula()?,
            },
            CheckText::Clearance {
                between,
                gap,
                within,
                pulled,
            } => Check::Clearance {
                between: between.map(|own| own.0),
                gap: gap.formula()?,
                within: within.formula()?,
                pulled: pulled
                    .map(|by| triple(by, |own| own.formula()))
                    .transpose()?,
            },
            CheckText::RestsOn {
                upper,
                lower,
                down,
                within,
            } => Check::RestsOn {
                upper: upper.0,
                lower: lower.0,
                down: down.direction()?,
                within: within.formula()?,
            },
            CheckText::AssemblyOrder { base, steps } => Check::AssemblyOrder {
                base: base.into_iter().map(|own| own.0).collect(),
                steps: each(steps, |step| {
                    Ok::<_, ModelReadError>(PlannedInsertStep {
                        part: step.part.0,
                        approach: step.approach.direction()?,
                        distance: step.distance.formula()?,
                    })
                })?,
            },
            CheckText::Motion(m) => Check::Motion(Box::new(m.check()?)),
            CheckText::IndependentParts => Check::IndependentParts,
            CheckText::Outside => Check::Outside,
        };
        Ok(PlannedRequirement {
            name: self.name.0,
            purpose: self.purpose.into(),
            reason: self.reason,
            check,
        })
    }
}

impl OutputText {
    fn of(own: &PlannedOutput) -> Self {
        Self {
            name: (&own.name).into(),
            format: match own.format {
                OutputFormat::Step(own) => OutputFormatText::Step(own.into()),
                OutputFormat::FreeCad => OutputFormatText::FreeCad,
            },
        }
    }

    fn output(self) -> PlannedOutput {
        PlannedOutput {
            name: self.name.0,
            format: match self.format {
                OutputFormatText::Step(own) => OutputFormat::Step(own.into()),
                OutputFormatText::FreeCad => OutputFormat::FreeCad,
            },
        }
    }
}
