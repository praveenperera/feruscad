//! Text of free solids and operations on the preceding solid.

use super::super::FormulaTextError;
use super::*;
use feruscad_files::parametric::Formula;
use feruscad_files::parametric::{PlannedSection, PlannedShape, PlannedShapeOp};

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum ShapeText {
    Advanced(Box<advanced::AdvancedShapeText>),
    Cone {
        on: PlaneText,
        bottom_radius: FormulaText,
        top_radius: FormulaText,
        height: FormulaText,
    },
    Sphere {
        center: [FormulaText; 3],
        radius: FormulaText,
    },
    Torus {
        on: PlaneText,
        major_radius: FormulaText,
        minor_radius: FormulaText,
    },
    Revolve {
        on: PlaneText,
        sketch: SketchText,
        axis_origin: [FormulaText; 2],
        axis_dir: [FormulaText; 2],
        angle: FormulaText,
    },
    Loft {
        sections: Vec<SectionText>,
    },
    Pipe {
        path: PathText,
        radius: FormulaText,
    },
    // Decode only one level at a time, sharing the Boolean tool depth budget.
    Hull(Vec<Box<RawValue>>),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SectionText {
    on: PlaneText,
    sketch: SketchText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum PathText {
    Polyline(Vec<[FormulaText; 3]>),
    Arc([[FormulaText; 3]; 3]),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum ShapeOpText {
    Advanced(Box<advanced::AdvancedOpText>),
    Mirror(PlaneText),
    Resize {
        scale: [FormulaText; 3],
        about: Option<[FormulaText; 3]>,
    },
    Shell {
        thickness: FormulaText,
        open_faces: Vec<FaceText>,
    },
    Hollow {
        wall: FormulaText,
    },
    Offset {
        distance: FormulaText,
    },
}

pub(super) fn point_text(p: &[Formula; 3]) -> Result<[FormulaText; 3], FormulaTextError> {
    triple(p.each_ref(), FormulaText::of)
}

pub(super) fn point(p: [FormulaText; 3]) -> Result<[Formula; 3], FormulaTextError> {
    triple(p, |f| f.formula())
}

impl ShapeText {
    pub(super) fn of(shape: &PlannedShape, remaining: usize) -> Written<Self> {
        Ok(match shape {
            PlannedShape::Advanced(a) => {
                Self::Advanced(Box::new(advanced::AdvancedShapeText::of(a)?))
            }
            PlannedShape::Cone {
                on,
                bottom_radius,
                top_radius,
                height,
            } => Self::Cone {
                on: PlaneText::of(on)?,
                bottom_radius: FormulaText::of(bottom_radius)?,
                top_radius: FormulaText::of(top_radius)?,
                height: FormulaText::of(height)?,
            },
            PlannedShape::Sphere { center, radius } => Self::Sphere {
                center: point_text(center)?,
                radius: FormulaText::of(radius)?,
            },
            PlannedShape::Torus {
                on,
                major_radius,
                minor_radius,
            } => Self::Torus {
                on: PlaneText::of(on)?,
                major_radius: FormulaText::of(major_radius)?,
                minor_radius: FormulaText::of(minor_radius)?,
            },
            PlannedShape::Revolve {
                on,
                sketch,
                axis_origin,
                axis_dir,
                angle,
            } => Self::Revolve {
                on: PlaneText::of(on)?,
                sketch: SketchText::of(sketch)?,
                axis_origin: pair(axis_origin.each_ref(), FormulaText::of)?,
                axis_dir: pair(axis_dir.each_ref(), FormulaText::of)?,
                angle: FormulaText::of(angle)?,
            },
            PlannedShape::Loft { sections } => Self::Loft {
                sections: each(sections, |s| -> Written<_> {
                    Ok(SectionText {
                        on: PlaneText::of(&s.on)?,
                        sketch: SketchText::of(&s.sketch)?,
                    })
                })?,
            },
            PlannedShape::Pipe { path, radius } => Self::Pipe {
                path: PathText::of(path)?,
                radius: FormulaText::of(radius)?,
            },
            PlannedShape::Hull(operands) => {
                let next = remaining.checked_sub(1).ok_or(NotPortable::ToolNesting)?;
                Self::Hull(each(operands, |tool| {
                    let text = OperandText::of(tool, next)?;
                    to_raw_value(&text).map_err(|e| NotPortable::Text(e.to_string()))
                })?)
            }
        })
    }

    pub(super) fn shape(self, remaining: usize) -> Read<PlannedShape> {
        Ok(match self {
            Self::Advanced(a) => PlannedShape::Advanced(Box::new(a.decode()?)),
            Self::Cone {
                on,
                bottom_radius,
                top_radius,
                height,
            } => PlannedShape::Cone {
                on: on.plane(None)?,
                bottom_radius: bottom_radius.formula()?,
                top_radius: top_radius.formula()?,
                height: height.formula()?,
            },
            Self::Sphere { center, radius } => PlannedShape::Sphere {
                center: point(center)?,
                radius: radius.formula()?,
            },
            Self::Torus {
                on,
                major_radius,
                minor_radius,
            } => PlannedShape::Torus {
                on: on.plane(None)?,
                major_radius: major_radius.formula()?,
                minor_radius: minor_radius.formula()?,
            },
            Self::Revolve {
                on,
                sketch,
                axis_origin,
                axis_dir,
                angle,
            } => {
                let (sketch, offset) = sketch.sketch()?;
                PlannedShape::Revolve {
                    on: on.plane(offset)?,
                    sketch,
                    axis_origin: pair(axis_origin, |f| f.formula())?,
                    axis_dir: pair(axis_dir, |f| f.formula())?,
                    angle: angle.formula()?,
                }
            }
            Self::Loft { sections } => PlannedShape::Loft {
                sections: each(sections, |s| -> Read<_> {
                    let (sketch, offset) = s.sketch.sketch()?;
                    Ok(PlannedSection {
                        on: s.on.plane(offset)?,
                        sketch,
                    })
                })?,
            },
            Self::Pipe { path, radius } => PlannedShape::Pipe {
                path: path.path()?,
                radius: radius.formula()?,
            },
            Self::Hull(operands) => {
                let next = remaining
                    .checked_sub(1)
                    .ok_or(ModelReadError::ToolNesting)?;
                PlannedShape::Hull(each(operands, |raw| {
                    let tool: OperandText = serde_json::from_str(raw.get())
                        .map_err(|e| ModelReadError::Text(e.to_string()))?;
                    tool.operand(next)
                })?)
            }
        })
    }
}

impl ShapeOpText {
    pub(super) fn of(op: &PlannedShapeOp, remaining: usize) -> Written<Self> {
        Ok(match op {
            PlannedShapeOp::Advanced(a) => {
                Self::Advanced(Box::new(advanced::AdvancedOpText::of(a, remaining)?))
            }
            PlannedShapeOp::Mirror(on) => Self::Mirror(PlaneText::of(on)?),
            PlannedShapeOp::Resize { scale, about } => Self::Resize {
                scale: point_text(scale)?,
                about: about.as_ref().map(point_text).transpose()?,
            },
            PlannedShapeOp::Shell {
                thickness,
                open_faces,
            } => Self::Shell {
                thickness: FormulaText::of(thickness)?,
                open_faces: each(open_faces, FaceText::of)?,
            },
            PlannedShapeOp::Hollow { wall } => Self::Hollow {
                wall: FormulaText::of(wall)?,
            },
            PlannedShapeOp::Offset { distance } => Self::Offset {
                distance: FormulaText::of(distance)?,
            },
        })
    }

    pub(super) fn operation(self, remaining: usize) -> Read<PlannedShapeOp> {
        Ok(match self {
            Self::Advanced(a) => PlannedShapeOp::Advanced(Box::new(a.decode(remaining)?)),
            Self::Mirror(on) => PlannedShapeOp::Mirror(on.plane(None)?),
            Self::Resize { scale, about } => PlannedShapeOp::Resize {
                scale: point(scale)?,
                about: about.map(point).transpose()?,
            },
            Self::Shell {
                thickness,
                open_faces,
            } => PlannedShapeOp::Shell {
                thickness: thickness.formula()?,
                open_faces: open_faces.into_iter().map(FaceText::face).collect(),
            },
            Self::Hollow { wall } => PlannedShapeOp::Hollow {
                wall: wall.formula()?,
            },
            Self::Offset { distance } => PlannedShapeOp::Offset {
                distance: distance.formula()?,
            },
        })
    }
}
