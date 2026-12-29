//! Planar operations keep their operands and formulas in the archive.

use feruscad_files::parametric::{PlannedProfile2d, PlannedSegment2d};
use serde::{Deserialize, Serialize};

use super::super::words::{CornerJoinWord, ProfileBoolWord};
use super::{FormulaText, LoopText, Read, Written, each, pair};

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum SegmentText {
    LineTo {
        x: FormulaText,
        y: FormulaText,
    },
    ArcTo {
        through: [FormulaText; 2],
        x: FormulaText,
        y: FormulaText,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum ProfileText {
    Ellipse {
        center: [FormulaText; 2],
        radius_x: FormulaText,
        radius_y: FormulaText,
    },
    Path {
        start: [FormulaText; 2],
        segments: Vec<SegmentText>,
        closed: bool,
    },
    Slot {
        from: [FormulaText; 2],
        to: [FormulaText; 2],
        width: FormulaText,
    },
    RegularPolygon {
        center: [FormulaText; 2],
        radius: FormulaText,
        sides: FormulaText,
        rotation: FormulaText,
    },
    Boolean {
        op: ProfileBoolWord,
        left: Box<Self>,
        right: Box<Self>,
    },
    Offset {
        base: Box<Self>,
        distance: FormulaText,
        join: CornerJoinWord,
    },
    Loop(Box<LoopText>),
}

impl SegmentText {
    fn of(segment: &PlannedSegment2d) -> Written<Self> {
        Ok(match segment {
            PlannedSegment2d::LineTo { x, y } => Self::LineTo {
                x: FormulaText::of(x)?,
                y: FormulaText::of(y)?,
            },
            PlannedSegment2d::ArcTo { through, x, y } => Self::ArcTo {
                through: pair(through.each_ref(), FormulaText::of)?,
                x: FormulaText::of(x)?,
                y: FormulaText::of(y)?,
            },
        })
    }

    fn segment(self) -> Read<PlannedSegment2d> {
        Ok(match self {
            Self::LineTo { x, y } => PlannedSegment2d::LineTo {
                x: x.formula()?,
                y: y.formula()?,
            },
            Self::ArcTo { through, x, y } => PlannedSegment2d::ArcTo {
                through: pair(through.each_ref(), FormulaText::formula)?,
                x: x.formula()?,
                y: y.formula()?,
            },
        })
    }
}

impl ProfileText {
    pub(super) fn of(profile: &PlannedProfile2d) -> Written<Self> {
        Ok(match profile {
            PlannedProfile2d::Ellipse {
                center,
                radius_x,
                radius_y,
            } => Self::Ellipse {
                center: pair(center.each_ref(), FormulaText::of)?,
                radius_x: FormulaText::of(radius_x)?,
                radius_y: FormulaText::of(radius_y)?,
            },
            PlannedProfile2d::Path {
                start,
                segments,
                closed,
            } => Self::Path {
                start: pair(start.each_ref(), FormulaText::of)?,
                segments: each(segments, SegmentText::of)?,
                closed: *closed,
            },
            PlannedProfile2d::Slot { from, to, width } => Self::Slot {
                from: pair(from.each_ref(), FormulaText::of)?,
                to: pair(to.each_ref(), FormulaText::of)?,
                width: FormulaText::of(width)?,
            },
            PlannedProfile2d::RegularPolygon {
                center,
                radius,
                sides,
                rotation,
            } => Self::RegularPolygon {
                center: pair(center.each_ref(), FormulaText::of)?,
                radius: FormulaText::of(radius)?,
                sides: FormulaText::of(sides)?,
                rotation: FormulaText::of(rotation)?,
            },
            PlannedProfile2d::Boolean { op, left, right } => Self::Boolean {
                op: (*op).into(),
                left: Box::new(Self::of(left)?),
                right: Box::new(Self::of(right)?),
            },
            PlannedProfile2d::Offset {
                base,
                distance,
                join,
            } => Self::Offset {
                base: Box::new(Self::of(base)?),
                distance: FormulaText::of(distance)?,
                join: (*join).into(),
            },
            PlannedProfile2d::Loop(own) => Self::Loop(Box::new(LoopText::of(own)?)),
        })
    }

    pub(super) fn profile(self) -> Read<PlannedProfile2d> {
        Ok(match self {
            Self::Ellipse {
                center,
                radius_x,
                radius_y,
            } => PlannedProfile2d::Ellipse {
                center: pair(center, |v| v.formula())?,
                radius_x: radius_x.formula()?,
                radius_y: radius_y.formula()?,
            },
            Self::Path {
                start,
                segments,
                closed,
            } => PlannedProfile2d::Path {
                start: pair(start.each_ref(), FormulaText::formula)?,
                segments: each(segments, SegmentText::segment)?,
                closed,
            },
            Self::Slot { from, to, width } => PlannedProfile2d::Slot {
                from: pair(from.each_ref(), FormulaText::formula)?,
                to: pair(to.each_ref(), FormulaText::formula)?,
                width: width.formula()?,
            },
            Self::RegularPolygon {
                center,
                radius,
                sides,
                rotation,
            } => PlannedProfile2d::RegularPolygon {
                center: pair(center.each_ref(), FormulaText::formula)?,
                radius: radius.formula()?,
                sides: sides.formula()?,
                rotation: rotation.formula()?,
            },
            Self::Boolean { op, left, right } => PlannedProfile2d::Boolean {
                op: op.into(),
                left: Box::new(left.profile()?),
                right: Box::new(right.profile()?),
            },
            Self::Offset {
                base,
                distance,
                join,
            } => PlannedProfile2d::Offset {
                base: Box::new(base.profile()?),
                distance: distance.formula()?,
                join: join.into(),
            },
            Self::Loop(own) => PlannedProfile2d::Loop(Box::new(own.outline()?)),
        })
    }
}
