//! Solids that stand on their own, and operations on the solid before

use feruscad_files::parametric::{
    PlannedAdvancedOp, PlannedAdvancedShape, PlannedEdgeFilter, PlannedPath3D, PlannedSection,
    PlannedShape, PlannedShapeOp,
};

use super::features::OperandText;
use super::*;

archived! {
    enum ShapeText for PlannedShape {
        Advanced(shape: Box<AdvancedShapeText>),
        Cone {
            on: PlaneText,
            bottom_radius: FormulaText,
            top_radius: FormulaText,
            height: FormulaText,
        },
        Sphere { center: [FormulaText; 3], radius: FormulaText },
        Torus { on: PlaneText, major_radius: FormulaText, minor_radius: FormulaText },
        Revolve {
            on: PlaneText,
            sketch: SketchText,
            axis_origin: [FormulaText; 2],
            axis_dir: [FormulaText; 2],
            angle: FormulaText,
        } raising on by sketch,
        Loft { sections: Vec<SectionText> },
        Pipe { path: PathText, radius: FormulaText },
        Hull(tools: Deeper<Vec<Later<OperandText>>>),
    }

    struct SectionText for PlannedSection raising on by sketch {
        on: PlaneText,
        sketch: SketchText,
    }

    enum PathText for PlannedPath3D {
        Polyline(points: Vec<[FormulaText; 3]>),
        Arc(points: Box<[[FormulaText; 3]; 3]>),
    }

    enum AdvancedShapeText for PlannedAdvancedShape {
        Sweep { on: PlaneText, sketch: SketchText, path: PathText, up: Option<DirectionText> },
        SweepBetween {
            stops: Vec<(FormulaText, SketchText)>,
            path: PathText,
            straight: bool,
            up: Option<DirectionText>,
        },
        BeveledExtrude {
            on: PlaneText,
            sketch: SketchText,
            height: FormulaText,
            bevel: FormulaText,
        },
        ThreadRidge {
            radius: FormulaText,
            pitch: FormulaText,
            height: FormulaText,
            depth: FormulaText,
            half_width: FormulaText,
            crest: FormulaText,
        },
    }

    enum ShapeOpText for PlannedShapeOp {
        Advanced(op: Box<AdvancedOpText>),
        Mirror(on: PlaneText),
        Resize { scale: [FormulaText; 3], about: Option<[FormulaText; 3]> },
        Shell { thickness: FormulaText, open_faces: Vec<FaceText> },
        Hollow { wall: FormulaText },
        Offset { distance: FormulaText },
    }

    enum AdvancedOpText for PlannedAdvancedOp {
        Blend { other: Box<OperandText>, radius: FormulaText, cell: FormulaText },
        ShellAround { wall: FormulaText, open_flat: bool, open_faces: Vec<FaceText> },
        Thicken { faces: Vec<FaceText>, thickness: FormulaText },
        Draft { faces: Vec<FaceText>, angle: FormulaText, neutral: PlaneText },
        Stretch { axis: DirectionText, at: FormulaText, delta: FormulaText },
        MoveFaces { faces: Vec<FaceText>, distance: FormulaText, others: FormulaText },
        PushFaces { faces: Vec<FaceText>, distance: FormulaText },
        RoundFiltered { filter: Vec<FilterText>, radius: FormulaText },
        ChamferFiltered { filter: Vec<FilterText>, size: FormulaText },
    }

    enum FilterText for PlannedEdgeFilter {
        Concave,
        Convex,
        Straight,
        Curved,
        Along(way: DirectionText),
        At(at: [FormulaText; 3]),
    }
}
