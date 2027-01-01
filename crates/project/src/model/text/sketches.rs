//! Sketches, and the planes and faces that they lie on

use feruscad_files::parametric::{
    FacingPlane, PlannedLoop, PlannedPoint, PlannedProfile2d, PlannedRule, PlannedSegment2d,
};

use super::*;
use crate::model::words::{CornerJoinWord, ProfileBoolWord};

archived! {
    #[derive(Clone)]
    enum DirectionText for PlannedDirection {
        Cardinal(axis: AxisWord),
        Vector(coords: [FormulaText; 3]),
    }

    enum DetailedPlaneText for PlannedPlane {
        Axial { origin: Box<[FormulaText; 3]>, normal: Box<DirectionText> },
        Canonical {
            plane: PlaneWord,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            offset: Option<Box<FormulaText>>,
        },
        Facing {
            origin: [FormulaText; 3],
            normal: DirectionText,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            x: Option<DirectionText>,
        } = (PlannedPlane::Facing(own)) where own = (FacingPlane { origin, normal, x }),
    }

    enum SupportText for Support {
        Plane(plane: PlaneText),
        Face(face: FaceText),
        FaceOffset { face: FaceText, offset: Box<FormulaText> },
    }

    enum LoopText for PlannedLoop {
        Profile2d(profile: Box<ProfileText>),
        RoundedRectangle {
            center: Name,
            width: FormulaText,
            height: FormulaText,
            radius: FormulaText,
        },
        Polygon(points: Vec<Name>),
        UnorientedPolygon(points: Vec<Name>),
        Circle { center: Name, radius: FormulaText },
    }

    enum RuleText for PlannedRule {
        At { point: Name, x: FormulaText, y: FormulaText },
        Coordinates { point: Name, x: FormulaText, y: FormulaText },
        Horizontal { a: Name, b: Name },
        Vertical { a: Name, b: Name },
        Distance { a: Name, b: Name, length: FormulaText },
        OnLine { point: Name, a: Name, b: Name },
        EqualLength { a: Name, b: Name, c: Name, d: Name },
        Angle { a: Name, b: Name, c: Name, d: Name, angle: FormulaText },
        DistanceX { a: Name, b: Name, offset: FormulaText },
        DistanceY { a: Name, b: Name, offset: FormulaText },
        Parallel { a: Name, b: Name, c: Name, d: Name },
        Perpendicular { a: Name, b: Name, c: Name, d: Name },
        Midpoint { point: Name, a: Name, b: Name },
        Symmetric { a: Name, b: Name, axis_a: Name, axis_b: Name },
        PointOnCircle { point: Name, center: Name, radius: FormulaText },
        TangentLineCircle { a: Name, b: Name, center: Name, radius: FormulaText },
    }

    enum SegmentText for PlannedSegment2d {
        LineTo { x: FormulaText, y: FormulaText },
        ArcTo { through: [FormulaText; 2], x: FormulaText, y: FormulaText },
    }

    enum ProfileText for PlannedProfile2d {
        Ellipse { center: [FormulaText; 2], radius_x: FormulaText, radius_y: FormulaText },
        Path { start: [FormulaText; 2], segments: Vec<SegmentText>, closed: bool },
        Slot { from: [FormulaText; 2], to: [FormulaText; 2], width: FormulaText },
        RegularPolygon {
            center: [FormulaText; 2],
            radius: FormulaText,
            sides: FormulaText,
            rotation: FormulaText,
        },
        Boolean { op: ProfileBoolWord, left: Box<Self>, right: Box<Self> },
        Offset { base: Box<Self>, distance: FormulaText, join: CornerJoinWord },
        Loop(own: Box<LoopText>),
    }
}

/// Planes of older files have only a name
#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum PlaneText {
    Legacy(PlaneWord),
    Detailed(Box<DetailedPlaneText>),
}

impl Text for PlaneText {
    type Own = PlannedPlane;

    fn of(own: &PlannedPlane, room: Room) -> Written<Self> {
        Ok(match own {
            PlannedPlane::Canonical {
                plane,
                offset: None,
            } => Self::Legacy((*plane).into()),
            own => Self::Detailed(Box::new(Text::of(own, room)?)),
        })
    }
    fn own(self, room: Room) -> Read<PlannedPlane> {
        match self {
            Self::Legacy(plane) => Ok(PlannedPlane::canonical(plane.into())),
            Self::Detailed(own) => (*own).own(room),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SketchText {
    /// Only in older files. It belongs to what the sketch lies on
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

impl Text for SketchText {
    type Own = PlannedSketch;

    fn of(own: &PlannedSketch, room: Room) -> Written<Self> {
        let point = |own: &PlannedPoint| PointText {
            name: (&own.name).into(),
            near: [Number(own.near.x), Number(own.near.y)],
        };
        Ok(Self {
            offset: None,
            points: own.points().iter().map(point).collect(),
            rules: each(own.rules(), room)?,
            outline: Box::new(Text::of(own.outline(), room)?),
            holes: each(own.holes(), room)?,
        })
    }
    fn own(self, room: Room) -> Read<PlannedSketch> {
        if self.offset.is_some() {
            return Err(ModelReadError::Text("unexpected sketch offset".into()));
        }
        let point = |own: PointText| PlannedPoint {
            name: own.name.0,
            near: v2(own.near[0].0, own.near[1].0),
        };
        Ok(PlannedSketch::new(
            self.points.into_iter().map(point).collect(),
            self.rules.own(room)?,
            (*self.outline).own(room)?,
            self.holes.own(room)?,
        )?)
    }
}

/// What a sketch lies on
pub(super) trait Base: Sized {
    fn raised(self, by: FormulaText) -> Read<Self>;
}

/// Puts an offset that an older file keeps with the sketch where it belongs
pub(super) fn raised<B: Base>(on: B, mut sketch: SketchText) -> Read<(B, SketchText)> {
    let on = match sketch.offset.take() {
        Some(by) => on.raised(by)?,
        None => on,
    };
    Ok((on, sketch))
}

impl Base for PlaneText {
    fn raised(self, by: FormulaText) -> Read<Self> {
        let why = match self {
            Self::Legacy(plane) => return Ok(Self::offset(plane, by)),
            Self::Detailed(own) => match *own {
                DetailedPlaneText::Canonical {
                    plane,
                    offset: None,
                } => return Ok(Self::offset(plane, by)),
                DetailedPlaneText::Canonical { .. } => "duplicate sketch and plane offsets",
                DetailedPlaneText::Axial { .. } => "axial plane cannot carry an offset",
                DetailedPlaneText::Facing { .. } => {
                    "facing plane cannot also carry a legacy sketch offset"
                }
            },
        };
        Err(ModelReadError::Text(why.into()))
    }
}

impl PlaneText {
    fn offset(plane: PlaneWord, by: FormulaText) -> Self {
        Self::Detailed(Box::new(DetailedPlaneText::Canonical {
            plane,
            offset: Some(Box::new(by)),
        }))
    }
}

impl Base for SupportText {
    fn raised(self, by: FormulaText) -> Read<Self> {
        match self {
            Self::Plane(own) => Ok(Self::Plane(own.raised(by)?)),
            Self::Face(face) => Ok(Self::FaceOffset {
                face,
                offset: Box::new(by),
            }),
            Self::FaceOffset { .. } => Err(ModelReadError::Text(
                "duplicate sketch and face offsets".into(),
            )),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FaceText {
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

impl Text for FaceText {
    type Own = FaceName;

    fn of(own: &FaceName, _: Room) -> Written<Self> {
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
    fn own(self, _: Room) -> Read<FaceName> {
        let own = FaceName::feature(&self.feature);
        Ok(match self.part {
            FacePartText::All => own,
            FacePartText::Start => own.start(),
            FacePartText::End => own.end(),
            FacePartText::Side { n, of } => own.side(n, of),
        })
    }
}
