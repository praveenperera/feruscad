//! References as they are stored, with ids as numbers and places as lists

use std::num::NonZeroU32;

use feruscad_kernel::{FacePart, V3, v3};
use serde::{Deserialize, Serialize};

use super::{
    CurveKind, EdgeFingerprint, EdgeRef, FaceFingerprint, FaceRef, FaceSource, Group, SurfaceKind,
    TopoRefError,
};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum SourceText {
    Copy(u32),
    Grid { row: u32, col: u32 },
    Imported(String),
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum PartText {
    All,
    Start,
    End,
    Side { n: usize, of: usize },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FaceRefText {
    part: NonZeroU32,
    body: NonZeroU32,
    feature: NonZeroU32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<SourceText>,
    face: PartText,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fingerprint: Option<FaceFingerprint>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct EdgeRefText {
    faces: [FaceRef; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fingerprint: Option<EdgeFingerprint>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupText {
    pieces: NonZeroU32,
    alike: NonZeroU32,
    middle: [f64; 3],
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FaceText {
    kind: SurfaceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    outward: Option<[f64; 3]>,
    center: [f64; 3],
    area: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    radius: Option<f64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    hollow: bool,
    group: GroupText,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct EdgeText {
    kind: CurveKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    along: Option<[f64; 3]>,
    middle: [f64; 3],
    length: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    radius: Option<f64>,
    group: GroupText,
}

fn list(own: V3) -> [f64; 3] {
    [own.x, own.y, own.z]
}

fn kept<T>(own: T, what: &'static str, is_right: impl Fn(&T) -> bool) -> Result<T, TopoRefError> {
    if is_right(&own) {
        Ok(own)
    } else {
        Err(TopoRefError::Stored { what })
    }
}

fn place([x, y, z]: [f64; 3], what: &'static str) -> Result<V3, TopoRefError> {
    kept(v3(x, y, z), what, |own| own.is_in_reach())
}

fn unit(own: Option<[f64; 3]>, what: &'static str) -> Result<Option<V3>, TopoRefError> {
    let own = own.map(|own| place(own, what)).transpose()?;
    kept(own, what, |own| {
        own.is_none_or(|own| (own.len() - 1.0).abs() <= 1e-6)
    })
}

fn size(own: f64, what: &'static str) -> Result<f64, TopoRefError> {
    kept(own, what, |own| own.is_finite() && *own >= 0.0)
}

impl From<Group> for GroupText {
    fn from(own: Group) -> Self {
        Self {
            pieces: own.pieces,
            alike: own.alike,
            middle: list(own.middle),
        }
    }
}

impl TryFrom<GroupText> for Group {
    type Error = TopoRefError;

    fn try_from(own: GroupText) -> Result<Self, TopoRefError> {
        Ok(Self {
            pieces: own.pieces,
            alike: kept(own.alike, "number of pieces", |alike| *alike <= own.pieces)?,
            middle: place(own.middle, "middle")?,
        })
    }
}

impl From<FaceFingerprint> for FaceText {
    fn from(own: FaceFingerprint) -> Self {
        Self {
            kind: own.kind,
            outward: own.outward.map(list),
            center: list(own.center),
            area: own.area,
            radius: own.radius,
            hollow: own.is_hollow,
            group: own.group.into(),
        }
    }
}

impl TryFrom<FaceText> for FaceFingerprint {
    type Error = TopoRefError;

    fn try_from(own: FaceText) -> Result<Self, TopoRefError> {
        Ok(Self {
            kind: own.kind,
            outward: unit(own.outward, "direction")?,
            center: place(own.center, "center")?,
            area: size(own.area, "area")?,
            radius: own.radius.map(|own| size(own, "radius")).transpose()?,
            is_hollow: own.hollow,
            group: own.group.try_into()?,
        })
    }
}

impl From<EdgeFingerprint> for EdgeText {
    fn from(own: EdgeFingerprint) -> Self {
        Self {
            kind: own.kind,
            along: own.along.map(list),
            middle: list(own.middle),
            length: own.length,
            radius: own.radius,
            group: own.group.into(),
        }
    }
}

impl TryFrom<EdgeText> for EdgeFingerprint {
    type Error = TopoRefError;

    fn try_from(own: EdgeText) -> Result<Self, TopoRefError> {
        Ok(Self {
            kind: own.kind,
            along: unit(own.along, "direction")?,
            middle: place(own.middle, "middle")?,
            length: size(own.length, "length")?,
            radius: own.radius.map(|own| size(own, "radius")).transpose()?,
            group: own.group.try_into()?,
        })
    }
}

impl From<FaceRef> for FaceRefText {
    fn from(own: FaceRef) -> Self {
        Self {
            part: own.part.number(),
            body: own.body.number(),
            feature: own.feature.number(),
            source: match own.source {
                FaceSource::Step => None,
                FaceSource::Copy(index) => Some(SourceText::Copy(index)),
                FaceSource::Grid { row, col } => Some(SourceText::Grid { row, col }),
                FaceSource::Imported(name) => Some(SourceText::Imported(name)),
            },
            face: match own.face {
                FacePart::All => PartText::All,
                FacePart::Start => PartText::Start,
                FacePart::End => PartText::End,
                FacePart::Side { n, of } => PartText::Side { n, of },
            },
            fingerprint: own.fingerprint,
        }
    }
}

impl TryFrom<FaceRefText> for FaceRef {
    type Error = TopoRefError;

    fn try_from(own: FaceRefText) -> Result<Self, TopoRefError> {
        Ok(Self {
            part: own.part.into(),
            body: own.body.into(),
            feature: own.feature.into(),
            source: match own.source {
                None => FaceSource::Step,
                Some(SourceText::Copy(index)) => FaceSource::Copy(index),
                Some(SourceText::Grid { row, col }) => FaceSource::Grid { row, col },
                Some(SourceText::Imported(name)) => {
                    FaceSource::Imported(kept(name, "name", |own| !own.trim().is_empty())?)
                }
            },
            face: match own.face {
                PartText::All => FacePart::All,
                PartText::Start => FacePart::Start,
                PartText::End => FacePart::End,
                PartText::Side { n, of } => FacePart::Side {
                    n: kept(n, "side", |n| *n < of)?,
                    of,
                },
            },
            fingerprint: own.fingerprint,
        })
    }
}

impl From<EdgeRef> for EdgeRefText {
    fn from(own: EdgeRef) -> Self {
        Self {
            faces: own.faces,
            fingerprint: own.fingerprint,
        }
    }
}

impl TryFrom<EdgeRefText> for EdgeRef {
    type Error = TopoRefError;

    fn try_from(own: EdgeRefText) -> Result<Self, TopoRefError> {
        let [a, b] = &own.faces;
        if (a.part, a.body) != (b.part, b.body) {
            return Err(TopoRefError::Stored {
                what: "pair of faces on two bodies",
            });
        }
        Ok(Self {
            faces: own.faces,
            fingerprint: own.fingerprint,
        })
    }
}
