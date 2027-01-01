//! Steps of a body, and the tools that they use

use feruscad_files::parametric::{
    EdgeName, PatternLayout, PatternOp, PlannedDrillHead, PlannedFeature, PlannedPattern,
    PlannedTransform, Work,
};

use super::mechanical::MechanicalText;
use super::shapes::{ShapeOpText, ShapeText};
use super::*;

archived! {
    struct StepText for PlannedFeature {
        name: Name,
        origin: StepOriginWord,
        work: WorkText,
    }

    enum WorkText for Work {
        Pattern { layout: Box<LayoutText>, op: PatternOpText }
            = (Work::Pattern(PlannedPattern { op, layout })),
        ShapeOp(op: Box<ShapeOpText>) = (Work::Move(PlannedTransform::ShapeOp(op))),
        Move(by: TransformText),
        Join(tool: OperandText) = (Work::Boolean { op: Boolean::Join, tool }),
        Cut(tool: OperandText) = (Work::Boolean { op: Boolean::Cut, tool }),
        Common(tool: OperandText) = (Work::Boolean { op: Boolean::Common, tool }),
        Pad { on: SupportText, sketch: SketchText, height: FormulaText } raising on by sketch,
        Pocket { on: SupportText, sketch: SketchText, depth: DepthText } raising on by sketch,
        Round { edges: Vec<EdgeText>, radius: FormulaText },
        Chamfer { edges: Vec<EdgeText>, size: FormulaText },
    }

    enum TransformText for PlannedTransform
        refusing PlannedTransform::ShapeOp(_) => "expected a rigid motion"
    {
        Translate(by: [FormulaText; 3]),
        RotateAxis { axis: AxisWord, angle: FormulaText },
        Compose(parts: Vec<Self>),
    }

    enum PatternOpText for PatternOp {
        Cut(tool: OperandText),
        Join(tool: OperandText),
        Body,
    }

    enum LayoutText for PatternLayout {
        Linear { count: FormulaText, step: [FormulaText; 3], centered: bool },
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

    enum OperandText for Operand {
        Mechanical(own: MechanicalText),
        Shape(shape: ShapeText),
        Prism { on: PlaneText, sketch: SketchText, height: FormulaText } raising on by sketch,
        Construction(body: Deeper<Later<Box<BodyText>>>),
    }

    enum DepthText for Depth {
        Drill(depth: Option<FormulaText>) = (Depth::Drill { depth, head: PlannedDrillHead::Plain }),
        HeadedDrill {
            /// Null is a hole through everything, and a text without it is refused
            #[serde(deserialize_with = "Option::deserialize")]
            depth: Option<FormulaText>,
            head: DrillHeadText,
        } = (Depth::Drill { depth, head }),
        Blind(depth: FormulaText),
        AlongNormal(depth: FormulaText),
        Through,
    }

    enum DrillHeadText for PlannedDrillHead
        refusing PlannedDrillHead::Plain => "a plain hole has no head"
    {
        Counterbore { radius: FormulaText, depth: FormulaText },
        Countersink { radius: FormulaText, angle: FormulaText },
    }
}

/// An edge by the two faces that meet there
#[derive(Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct EdgeText([FaceText; 2]);

impl Text for EdgeText {
    type Own = EdgeName;

    fn of(own: &EdgeName, room: Room) -> Written<Self> {
        Text::of(&own.0, room).map(Self)
    }
    fn own(self, room: Room) -> Read<EdgeName> {
        self.0.own(room).map(EdgeName)
    }
}
