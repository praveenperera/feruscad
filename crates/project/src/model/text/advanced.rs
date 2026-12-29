//! Archive representation of editable advanced features.
use super::shapes::{PathText, point, point_text};
use super::*;
use feruscad_files::parametric::{
    PlannedAdvancedOp, PlannedAdvancedShape, PlannedEdgeFilter, PlannedPath3D,
};

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum FilterText {
    Concave,
    Convex,
    Straight,
    Curved,
    Along(DirectionText),
    At([FormulaText; 3]),
}
impl FilterText {
    pub(super) fn of(f: &PlannedEdgeFilter) -> Written<Self> {
        Ok(match f {
            PlannedEdgeFilter::Concave => Self::Concave,
            PlannedEdgeFilter::Convex => Self::Convex,
            PlannedEdgeFilter::Straight => Self::Straight,
            PlannedEdgeFilter::Curved => Self::Curved,
            PlannedEdgeFilter::Along(d) => Self::Along(DirectionText::of(d)?),
            PlannedEdgeFilter::At(p) => Self::At(point_text(p)?),
        })
    }
    pub(super) fn filter(self) -> Read<PlannedEdgeFilter> {
        Ok(match self {
            Self::Concave => PlannedEdgeFilter::Concave,
            Self::Convex => PlannedEdgeFilter::Convex,
            Self::Straight => PlannedEdgeFilter::Straight,
            Self::Curved => PlannedEdgeFilter::Curved,
            Self::Along(d) => PlannedEdgeFilter::Along(d.direction()?),
            Self::At(p) => PlannedEdgeFilter::At(point(p)?),
        })
    }
}

impl PathText {
    pub(super) fn of(path: &PlannedPath3D) -> Written<Self> {
        Ok(match path {
            PlannedPath3D::Polyline(p) => Self::Polyline(each(p, point_text)?),
            PlannedPath3D::Arc(p) => Self::Arc(triple(p.each_ref(), point_text)?),
        })
    }
    pub(super) fn path(self) -> Read<PlannedPath3D> {
        Ok(match self {
            Self::Polyline(p) => PlannedPath3D::Polyline(each(p, point)?),
            Self::Arc(p) => PlannedPath3D::Arc(Box::new(triple(p, point)?)),
        })
    }
}

pub(super) fn local_sketch(text: SketchText) -> Read<PlannedSketch> {
    let (s, offset) = text.sketch()?;
    if offset.is_some() {
        return Err(ModelReadError::Text(
            "unexpected sketch offset in advanced feature".into(),
        ));
    }
    Ok(s)
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum AdvancedShapeText {
    Sweep {
        on: PlaneText,
        sketch: SketchText,
        path: PathText,
        up: Option<DirectionText>,
    },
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
impl AdvancedShapeText {
    pub(super) fn of(value: &PlannedAdvancedShape) -> Written<Self> {
        Ok(match value {
            PlannedAdvancedShape::Sweep {
                on,
                sketch,
                path,
                up,
            } => Self::Sweep {
                on: PlaneText::of(on)?,
                sketch: SketchText::of(sketch)?,
                path: PathText::of(path)?,
                up: up.as_ref().map(DirectionText::of).transpose()?,
            },
            PlannedAdvancedShape::SweepBetween {
                stops,
                path,
                straight,
                up,
            } => Self::SweepBetween {
                stops: each(stops, |(at, s)| -> Written<_> {
                    Ok((FormulaText::of(at)?, SketchText::of(s)?))
                })?,
                path: PathText::of(path)?,
                straight: *straight,
                up: up.as_ref().map(DirectionText::of).transpose()?,
            },
            PlannedAdvancedShape::BeveledExtrude {
                on,
                sketch,
                height,
                bevel,
            } => Self::BeveledExtrude {
                on: PlaneText::of(on)?,
                sketch: SketchText::of(sketch)?,
                height: FormulaText::of(height)?,
                bevel: FormulaText::of(bevel)?,
            },
            PlannedAdvancedShape::ThreadRidge {
                radius,
                pitch,
                height,
                depth,
                half_width,
                crest,
            } => Self::ThreadRidge {
                radius: FormulaText::of(radius)?,
                pitch: FormulaText::of(pitch)?,
                height: FormulaText::of(height)?,
                depth: FormulaText::of(depth)?,
                half_width: FormulaText::of(half_width)?,
                crest: FormulaText::of(crest)?,
            },
        })
    }
    pub(super) fn decode(self) -> Read<PlannedAdvancedShape> {
        Ok(match self {
            Self::Sweep {
                on,
                sketch,
                path,
                up,
            } => PlannedAdvancedShape::Sweep {
                on: on.plane(None)?,
                sketch: local_sketch(sketch)?,
                path: path.path()?,
                up: up.map(DirectionText::direction).transpose()?,
            },
            Self::SweepBetween {
                stops,
                path,
                straight,
                up,
            } => PlannedAdvancedShape::SweepBetween {
                stops: each(stops, |(at, s)| -> Read<_> {
                    Ok((at.formula()?, local_sketch(s)?))
                })?,
                path: path.path()?,
                straight,
                up: up.map(DirectionText::direction).transpose()?,
            },
            Self::BeveledExtrude {
                on,
                sketch,
                height,
                bevel,
            } => PlannedAdvancedShape::BeveledExtrude {
                on: on.plane(None)?,
                sketch: local_sketch(sketch)?,
                height: height.formula()?,
                bevel: bevel.formula()?,
            },
            Self::ThreadRidge {
                radius,
                pitch,
                height,
                depth,
                half_width,
                crest,
            } => PlannedAdvancedShape::ThreadRidge {
                radius: radius.formula()?,
                pitch: pitch.formula()?,
                height: height.formula()?,
                depth: depth.formula()?,
                half_width: half_width.formula()?,
                crest: crest.formula()?,
            },
        })
    }
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum AdvancedOpText {
    Blend {
        other: Box<OperandText>,
        radius: FormulaText,
        cell: FormulaText,
    },
    ShellAround {
        wall: FormulaText,
        open_flat: bool,
        open_faces: Vec<FaceText>,
    },
    Thicken {
        faces: Vec<FaceText>,
        thickness: FormulaText,
    },
    Draft {
        faces: Vec<FaceText>,
        angle: FormulaText,
        neutral: PlaneText,
    },
    Stretch {
        axis: DirectionText,
        at: FormulaText,
        delta: FormulaText,
    },
    MoveFaces {
        faces: Vec<FaceText>,
        distance: FormulaText,
        others: FormulaText,
    },
    PushFaces {
        faces: Vec<FaceText>,
        distance: FormulaText,
    },
    RoundFiltered {
        filter: Vec<FilterText>,
        radius: FormulaText,
    },
    ChamferFiltered {
        filter: Vec<FilterText>,
        size: FormulaText,
    },
}
impl AdvancedOpText {
    pub(super) fn of(value: &PlannedAdvancedOp, remaining: usize) -> Written<Self> {
        Ok(match value {
            PlannedAdvancedOp::Blend {
                other,
                radius,
                cell,
            } => Self::Blend {
                other: Box::new(OperandText::of(other, remaining)?),
                radius: FormulaText::of(radius)?,
                cell: FormulaText::of(cell)?,
            },
            PlannedAdvancedOp::ShellAround {
                wall,
                open_flat,
                open_faces,
            } => Self::ShellAround {
                wall: FormulaText::of(wall)?,
                open_flat: *open_flat,
                open_faces: each(open_faces, FaceText::of)?,
            },
            PlannedAdvancedOp::Thicken { faces, thickness } => Self::Thicken {
                faces: each(faces, FaceText::of)?,
                thickness: FormulaText::of(thickness)?,
            },
            PlannedAdvancedOp::Draft {
                faces,
                angle,
                neutral,
            } => Self::Draft {
                faces: each(faces, FaceText::of)?,
                angle: FormulaText::of(angle)?,
                neutral: PlaneText::of(neutral)?,
            },
            PlannedAdvancedOp::Stretch { axis, at, delta } => Self::Stretch {
                axis: DirectionText::of(axis)?,
                at: FormulaText::of(at)?,
                delta: FormulaText::of(delta)?,
            },
            PlannedAdvancedOp::MoveFaces {
                faces,
                distance,
                others,
            } => Self::MoveFaces {
                faces: each(faces, FaceText::of)?,
                distance: FormulaText::of(distance)?,
                others: FormulaText::of(others)?,
            },
            PlannedAdvancedOp::PushFaces { faces, distance } => Self::PushFaces {
                faces: each(faces, FaceText::of)?,
                distance: FormulaText::of(distance)?,
            },
            PlannedAdvancedOp::RoundFiltered { filter, radius } => Self::RoundFiltered {
                filter: each(filter, FilterText::of)?,
                radius: FormulaText::of(radius)?,
            },
            PlannedAdvancedOp::ChamferFiltered { filter, size } => Self::ChamferFiltered {
                filter: each(filter, FilterText::of)?,
                size: FormulaText::of(size)?,
            },
        })
    }
    pub(super) fn decode(self, remaining: usize) -> Read<PlannedAdvancedOp> {
        Ok(match self {
            Self::Blend {
                other,
                radius,
                cell,
            } => PlannedAdvancedOp::Blend {
                other: Box::new(other.operand(remaining)?),
                radius: radius.formula()?,
                cell: cell.formula()?,
            },
            Self::ShellAround {
                wall,
                open_flat,
                open_faces,
            } => PlannedAdvancedOp::ShellAround {
                wall: wall.formula()?,
                open_flat,
                open_faces: open_faces.into_iter().map(FaceText::face).collect(),
            },
            Self::Thicken { faces, thickness } => PlannedAdvancedOp::Thicken {
                faces: faces.into_iter().map(FaceText::face).collect(),
                thickness: thickness.formula()?,
            },
            Self::Draft {
                faces,
                angle,
                neutral,
            } => PlannedAdvancedOp::Draft {
                faces: faces.into_iter().map(FaceText::face).collect(),
                angle: angle.formula()?,
                neutral: neutral.plane(None)?,
            },
            Self::Stretch { axis, at, delta } => PlannedAdvancedOp::Stretch {
                axis: axis.direction()?,
                at: at.formula()?,
                delta: delta.formula()?,
            },
            Self::MoveFaces {
                faces,
                distance,
                others,
            } => PlannedAdvancedOp::MoveFaces {
                faces: faces.into_iter().map(FaceText::face).collect(),
                distance: distance.formula()?,
                others: others.formula()?,
            },
            Self::PushFaces { faces, distance } => PlannedAdvancedOp::PushFaces {
                faces: faces.into_iter().map(FaceText::face).collect(),
                distance: distance.formula()?,
            },
            Self::RoundFiltered { filter, radius } => PlannedAdvancedOp::RoundFiltered {
                filter: each(filter, FilterText::filter)?,
                radius: radius.formula()?,
            },
            Self::ChamferFiltered { filter, size } => PlannedAdvancedOp::ChamferFiltered {
                filter: each(filter, FilterText::filter)?,
                size: size.formula()?,
            },
        })
    }
}
