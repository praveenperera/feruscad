//! References to faces and edges that stay right when things in a model get another name or size
//!
//! A reference holds the ids of the part, the body and the step that made a face, and never a name.
//! The step leads to the face by itself while it made only one. When a later change splits that face,
//! the shape and place that it had when it was captured decide between the pieces, and where they do
//! not decide clearly, all pieces come back as candidates

mod text;
mod vote;

use std::num::NonZeroU32;

use feruscad_kernel::{
    ChosenEdges, ChosenFaces, Edge, EdgeKind, Face, FaceName, FaceNameError, FaceNameErrorKind,
    FacePart, Id, InspectError, ShapeError, Solid, Surface, Topology, Triangle, V3,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::rename::face_of;
use super::{BodyId, FeatureId, Key, ParametricModel, PartId, PatternLayout, PlannedBody, Work};
use text::{EdgeRefText, EdgeText, FaceRefText, FaceText};
use vote::{Seen, Vote, vote};

/// Why a face or an edge cannot be captured, or why a stored reference is none
#[derive(Clone, Debug, PartialEq, Error)]
pub enum TopoRefError {
    /// The model has no part or no body of that name
    #[error("there is no body {body} in a part {part}")]
    NoBody {
        /// The part
        part: Key,
        /// The body
        body: Key,
    },
    /// The name is not that of a step with an id of its own, such as one inside an operand of a
    /// kernel recipe
    #[error("no step of the body {body} has the name of the face {face}")]
    NoFeature {
        /// The body
        body: Key,
        /// The face
        face: FaceName,
    },
    /// The name leads to no face of the solid, or two names to no common edge
    #[error(transparent)]
    Name(#[from] FaceNameError),
    /// A name with several pieces, where nobody said which one is meant
    #[error("{name} leads to {count} pieces, so one of them has to be picked")]
    Several {
        /// The face, or both faces of the edge
        name: String,
        /// How many there are
        count: usize,
    },
    /// A face or an edge that is no piece of the name on this solid
    #[error("the picked piece does not belong to {name} on this solid")]
    NotAPiece {
        /// The face, or both faces of the edge
        name: String,
    },
    /// The faces of the solid cannot be told apart
    #[error("the faces of the solid cannot be told apart: {0}")]
    Inspect(#[from] InspectError),
    /// A stored reference with a value that no captured one has
    #[error("a stored reference cannot have this {what}")]
    Stored {
        /// Which value it is
        what: &'static str,
    },
}

impl From<ShapeError> for TopoRefError {
    fn from(own: ShapeError) -> Self {
        Self::Inspect(own.into())
    }
}

/// Which of the faces that a step brings it is, besides its start, end or side
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FaceSource {
    /// One that the step made itself
    Step,
    /// A copy in a one-dimensional pattern
    Copy(u32),
    /// A grid copy by zero-based coordinates, independent of the current row width
    Grid {
        /// Row of the copy
        row: u32,
        /// Column within that row
        col: u32,
    },
    /// One that came with an imported solid, under the name that it had there
    Imported(String),
}

/// What kind of surface a face lies on
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[expect(missing_docs, reason = "the names are those of the surfaces")]
pub enum SurfaceKind {
    Flat,
    Cylinder,
    Cone,
    Sphere,
    Torus,
    Turned,
    Free,
    Unknown,
}

/// What kind of curve an edge is
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[expect(missing_docs, reason = "the names are those of the curves")]
pub enum CurveKind {
    Straight,
    Round,
    Curved,
}

/// How many pieces a name had when one of them was captured
#[derive(Clone, Copy, Debug, PartialEq)]
struct Group {
    /// All of them
    pieces: NonZeroU32,
    /// Those that have the shape and direction of the captured one, which counts too
    alike: NonZeroU32,
    /// The balance point of those that are alike
    middle: V3,
}

/// What a face looked like when it was captured, to know it among the pieces that it falls into
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "FaceText", into = "FaceText")]
pub struct FaceFingerprint {
    kind: SurfaceKind,
    outward: Option<V3>,
    center: V3,
    area: f64,
    radius: Option<f64>,
    is_hollow: bool,
    group: Group,
}

impl FaceFingerprint {
    /// The kind of its surface
    pub fn kind(&self) -> SurfaceKind {
        self.kind
    }

    /// The mean direction away from the material, if it has one
    pub fn outward(&self) -> Option<V3> {
        self.outward
    }

    /// Its balance point
    pub fn center(&self) -> V3 {
        self.center
    }

    /// Its area in mm2
    pub fn area(&self) -> f64 {
        self.area
    }

    /// The radius of a cylinder, a ball or the tube of a ring
    pub fn radius(&self) -> Option<f64> {
        self.radius
    }
}

/// What an edge looked like when it was captured, to know it among the pieces that it falls into
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "EdgeText", into = "EdgeText")]
pub struct EdgeFingerprint {
    kind: CurveKind,
    along: Option<V3>,
    middle: V3,
    length: f64,
    radius: Option<f64>,
    group: Group,
}

impl EdgeFingerprint {
    /// The kind of its curve
    pub fn kind(&self) -> CurveKind {
        self.kind
    }

    /// The way that a straight edge runs, or the axis of a round one, either way
    pub fn along(&self) -> Option<V3> {
        self.along
    }

    /// Its balance point, which is the middle of a straight edge
    pub fn middle(&self) -> V3 {
        self.middle
    }

    /// Its length in mm
    pub fn length(&self) -> f64 {
        self.length
    }

    /// The radius of a round edge
    pub fn radius(&self) -> Option<f64> {
        self.radius
    }
}

/// A face of a body by the step that made it, which no new name of anything breaks
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "FaceRefText", into = "FaceRefText")]
pub struct FaceRef {
    part: PartId,
    body: BodyId,
    feature: FeatureId,
    source: FaceSource,
    face: FacePart,
    fingerprint: Option<FaceFingerprint>,
}

/// An edge of a body by the two faces that meet in it
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "EdgeRefText", into = "EdgeRefText")]
pub struct EdgeRef {
    faces: [FaceRef; 2],
    fingerprint: Option<EdgeFingerprint>,
}

/// Why nothing is left of a face or an edge
#[derive(Clone, Debug, PartialEq, Error)]
pub enum LostReason {
    /// The part is not in the model any more
    #[error("{0} is gone")]
    PartDeleted(PartId),
    /// The body is not in the model any more
    #[error("{0} is gone")]
    BodyDeleted(BodyId),
    /// The step is not in the model any more, or not in that body
    #[error("{0} is gone")]
    FeatureDeleted(FeatureId),
    /// Another definition of the part has the step, and a choice does not select that one now
    #[error("{0} is not in the definition that is selected now")]
    NotSelected(FeatureId),
    /// The step is there, and the solid has no such face
    #[error("nothing is left of {0}")]
    Vanished(FaceName),
    /// The outline of the step has another number of sides, so nobody knows which one it was
    #[error("the outline of {face} has {sides} sides now")]
    OutlineChanged {
        /// The side
        face: FaceName,
        /// How many the outline has
        sides: usize,
    },
    /// The face became one with others, and the line between them is gone
    #[error("{face} is one face with {}", if .with.is_empty() { "a neighbor".into() } else { .with.join(", ") })]
    Merged {
        /// The face
        face: FaceName,
        /// The other names on it
        with: Vec<String>,
    },
    /// Other pieces of the name are there, and this one is not
    #[error("the piece is gone, and others of the same step are left")]
    PieceGone,
    /// Both faces of the edge are there and do not meet
    #[error("{} and {} do not meet", .0[0], .0[1])]
    Apart([FaceName; 2]),
    /// The faces of the solid cannot be told apart
    #[error("the faces of the solid cannot be told apart: {0}")]
    Unreadable(InspectError),
}

/// Where a reference leads on a solid
#[derive(Clone, Debug, PartialEq)]
#[must_use]
pub enum TopoResolution<T> {
    /// The ids lead to one piece by themselves, as when it was captured
    Exact(T),
    /// The ids lead to several pieces, and shape and place clearly tell which one it is
    Disambiguated(T),
    /// Several pieces can be the one, and nothing tells which
    Ambiguous {
        /// All that can be it
        candidates: Vec<T>,
    },
    /// It is not there any more
    Lost {
        /// What became of it
        reason: LostReason,
    },
}

impl<T> TopoResolution<T> {
    /// The only one that it can be
    pub fn found(self) -> Option<T> {
        match self {
            Self::Exact(own) | Self::Disambiguated(own) => Some(own),
            Self::Ambiguous { .. } | Self::Lost { .. } => None,
        }
    }

    fn of(vote: Vote, mut all: Vec<T>) -> Self {
        match vote {
            Vote::Only => Self::Exact(all.swap_remove(0)),
            Vote::For(own) => Self::Disambiguated(all.swap_remove(own)),
            Vote::Tie(own) => {
                let all = all.into_iter().enumerate();
                let candidates = all.filter(|(i, _)| own.contains(i)).map(|(_, own)| own);
                Self::Ambiguous {
                    candidates: candidates.collect(),
                }
            }
            Vote::Gone => LostReason::PieceGone.into(),
        }
    }
}

impl<T> From<LostReason> for TopoResolution<T> {
    fn from(reason: LostReason) -> Self {
        Self::Lost { reason }
    }
}

/// A face that a reference leads to
#[derive(Clone, Debug, PartialEq)]
pub struct FaceResolution {
    /// The name that leads to it now, for a step or a requirement
    pub name: FaceName,
    /// The face in the [topology](Solid::topology) of the solid. A flush face of another step can be
    /// a part of it
    pub face: Face,
    /// What the step has of the face, for a change such as a shell
    pub chosen: ChosenFaces,
}

/// An edge that a reference leads to
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeResolution {
    /// The names of the faces that meet in it now
    pub names: [FaceName; 2],
    /// The edge in the [topology](Solid::topology) of the solid
    pub edge: Edge,
    /// What both faces have of the edge, for a round or a chamfer
    pub chosen: ChosenEdges,
}

/// Find the layout even when the pattern is in a nested Boolean tool.
fn pattern<'a>(body: &'a PlannedBody, name: &Key) -> Option<&'a PatternLayout> {
    for step in &body.then {
        if step.name == *name {
            return match &step.work {
                Work::Pattern(own) => Some(&own.layout),
                _ => None,
            };
        }
        if let Some(tool) = step.construction()
            && let Some(layout) = pattern(tool, name)
        {
            return Some(layout);
        }
    }
    None
}

struct Copies {
    grid: bool,
    cols: u32,
    rows: u32,
}

impl Copies {
    fn of(model: &ParametricModel, part: &Key, body: &Key, step: &Key) -> Option<Self> {
        let layout = pattern(model.part(part)?.body(body)?, step)?;
        let (cols, rows) = layout.counts(model.parameters()).ok()?;
        Some(Self {
            grid: matches!(layout, PatternLayout::Grid { .. }),
            cols: u32::try_from(cols).ok()?,
            rows: u32::try_from(rows).ok()?,
        })
    }

    fn source(&self, index: u32) -> Option<FaceSource> {
        if index >= self.cols * self.rows {
            return None;
        }
        Some(if self.grid {
            FaceSource::Grid {
                row: index / self.cols,
                col: index % self.cols,
            }
        } else {
            FaceSource::Copy(index)
        })
    }

    fn index(&self, source: &FaceSource) -> Option<u32> {
        // A legacy ordinal does not identify a grid cell after a width change.
        match *source {
            FaceSource::Copy(i) if !self.grid && i < self.cols => Some(i),
            FaceSource::Grid { row, col } if self.grid && row < self.rows && col < self.cols => {
                Some(row * self.cols + col)
            }
            _ => None,
        }
    }
}

impl FaceRef {
    /// The part that it is on
    pub fn part(&self) -> PartId {
        self.part
    }

    /// The body that it is on
    pub fn body(&self) -> BodyId {
        self.body
    }

    /// The step that made it, or the import that brought it
    pub fn feature(&self) -> FeatureId {
        self.feature
    }

    /// Which of the faces of the step it is, besides its start, end or side
    pub fn source(&self) -> &FaceSource {
        &self.source
    }

    /// The start, end or side of the step
    pub fn face(&self) -> FacePart {
        self.face
    }

    /// What it looked like, if a solid was there to look at
    pub fn fingerprint(&self) -> Option<&FaceFingerprint> {
        self.fingerprint.as_ref()
    }

    /// The name that leads to the face in a model as it is now, whatever anything was called before
    pub fn name_in(&self, model: &ParametricModel) -> Result<FaceName, LostReason> {
        let ids = &model.ids;
        if !ids.parts.has(self.part) {
            return Err(LostReason::PartDeleted(self.part));
        }
        if !ids.bodies.has(self.body) {
            return Err(LostReason::BodyDeleted(self.body));
        }
        let step = ids.features.name_of(self.feature).filter(|own| {
            let (part, body, _) = own;
            model.part_id(part) == Some(self.part) && model.body_id(part, body) == Some(self.body)
        });
        let (part, body, step) = step.ok_or(LostReason::FeatureDeleted(self.feature))?;
        if model.selected_step(part, body, step).is_none() {
            return Err(LostReason::NotSelected(self.feature));
        }
        let name = match &self.source {
            FaceSource::Step => step.to_string(),
            FaceSource::Copy(_) | FaceSource::Grid { .. } => {
                let index = Copies::of(model, part, body, step)
                    .and_then(|copies| copies.index(&self.source))
                    .ok_or(LostReason::PieceGone)?;
                format!("{step}[{index}]")
            }
            FaceSource::Imported(own) => {
                let face = face_of(own, self.face);
                let captured = Self::unseen(model, part, body, &face);
                let valid =
                    captured.is_ok_and(|r| r.feature == self.feature && r.source == self.source);
                if !valid {
                    return Err(LostReason::Vanished(face));
                }
                return Ok(face);
            }
        };
        Ok(face_of(&name, self.face))
    }

    fn unseen(
        model: &ParametricModel,
        part: &Key,
        body: &Key,
        face: &FaceName,
    ) -> Result<Self, TopoRefError> {
        let known = model.part(part);
        let known = known.filter(|own| own.body_names().any(|name| name == body));
        let (Some(known), Some(part_id), Some(body_id)) =
            (known, model.part_id(part), model.body_id(part, body))
        else {
            return Err(TopoRefError::NoBody {
                part: part.clone(),
                body: body.clone(),
            });
        };
        let name = face.feature_name();
        let step = |name: &str| {
            let own = model.selected_step(part, body, &name.parse().ok()?)?;
            model.feature_id(part, body, own.name)
        };
        let copy = || {
            let (own, index) = name.strip_suffix(']')?.rsplit_once('[')?;
            let key = own.parse().ok()?;
            let feature = step(own)?;
            let copies = Copies::of(model, part, body, &key)?;
            Some((feature, copies.source(index.parse().ok()?)?))
        };
        let imported = || {
            let known = known.body(body)?;
            let is_there = known.imported_names().iter().any(|own| own == name);
            let first = step(known.first.name.as_str())?;
            is_there.then(|| (first, FaceSource::Imported(name.into())))
        };
        let found = step(name).map(|own| (own, FaceSource::Step));
        let Some((feature, source)) = found.or_else(imported).or_else(copy) else {
            return Err(TopoRefError::NoFeature {
                body: body.clone(),
                face: face.clone(),
            });
        };
        Ok(Self {
            part: part_id,
            body: body_id,
            feature,
            source,
            face: face.selection(),
            fingerprint: None,
        })
    }
}

impl EdgeRef {
    /// The faces that meet in it. What one of them looks like is not recorded, as the edge has a
    /// fingerprint of its own
    pub fn faces(&self) -> &[FaceRef; 2] {
        &self.faces
    }

    /// What it looked like, if a solid was there to look at
    pub fn fingerprint(&self) -> Option<&EdgeFingerprint> {
        self.fingerprint.as_ref()
    }

    /// The names of the faces that meet in it in a model as it is now
    pub fn names_in(&self, model: &ParametricModel) -> Result<[FaceName; 2], LostReason> {
        let [a, b] = &self.faces;
        Ok([a.name_in(model)?, b.name_in(model)?])
    }

    fn unseen(
        model: &ParametricModel,
        part: &Key,
        body: &Key,
        [a, b]: [&FaceName; 2],
    ) -> Result<Self, TopoRefError> {
        let face = |name| FaceRef::unseen(model, part, body, name);
        Ok(Self {
            faces: [face(a)?, face(b)?],
            fingerprint: None,
        })
    }
}

/// The pieces of a name on a solid, each with what it looks like
type Pieces<T, S> = (Vec<T>, Vec<S>);

fn reason_of(own: FaceNameError) -> LostReason {
    let FaceNameError { name, kind } = own;
    match kind {
        FaceNameErrorKind::OtherSides { sides } => LostReason::OutlineChanged { face: name, sides },
        FaceNameErrorKind::Joined { with } => LostReason::Merged {
            face: name,
            with: with.iter().map(ToString::to_string).collect(),
        },
        FaceNameErrorKind::Apart { other } => LostReason::Apart([name, other]),
        FaceNameErrorKind::Inspect(why) => LostReason::Unreadable(why),
        FaceNameErrorKind::Blank
        | FaceNameErrorKind::Taken
        | FaceNameErrorKind::Foreign
        | FaceNameErrorKind::NotAnEdit
        | FaceNameErrorKind::NoNewFace
        | FaceNameErrorKind::BadSide
        | FaceNameErrorKind::Unknown { .. }
        | FaceNameErrorKind::NoParts
        | FaceNameErrorKind::Gone
        | FaceNameErrorKind::Several { .. }
        | FaceNameErrorKind::NotExact => LostReason::Vanished(name),
    }
}

fn reason_why(own: TopoRefError, vanished: impl FnOnce() -> LostReason) -> LostReason {
    match own {
        TopoRefError::Name(own) => reason_of(own),
        TopoRefError::Inspect(own) => LostReason::Unreadable(own),
        TopoRefError::NoBody { .. }
        | TopoRefError::NoFeature { .. }
        | TopoRefError::Several { .. }
        | TopoRefError::NotAPiece { .. }
        | TopoRefError::Stored { .. } => vanished(),
    }
}

/// The total weight of some places and their balance point
fn balance(all: impl IntoIterator<Item = (V3, f64)>) -> (V3, f64) {
    let mut at = V3::default();
    let mut total = 0.0;
    for (own, weight) in all {
        total += weight;
        if total > 0.0 {
            at = at + (own - at) * (weight / total);
        }
    }
    (at, total)
}

fn looks_of_face(solid: &Solid, face: &Face, own: &[Triangle]) -> FaceFingerprint {
    let (center, area) = balance(own.iter().map(|&t| {
        let [a, b, c] = solid.triangle(t);
        ((a + b + c) * (1.0 / 3.0), (b - a).cross(c - a).len() / 2.0)
    }));
    let (kind, radius, is_hollow) = match face.surface() {
        Surface::Flat { .. } => (SurfaceKind::Flat, None, false),
        Surface::Cylinder { radius, hollow, .. } => (SurfaceKind::Cylinder, Some(radius), hollow),
        Surface::Cone { hollow, .. } => (SurfaceKind::Cone, None, hollow),
        Surface::Sphere { radius, hollow, .. } => (SurfaceKind::Sphere, Some(radius), hollow),
        Surface::Torus {
            tube_radius,
            hollow,
            ..
        } => (SurfaceKind::Torus, Some(tube_radius), hollow),
        Surface::Turned { .. } => (SurfaceKind::Turned, None, false),
        Surface::Free => (SurfaceKind::Free, None, false),
        Surface::Unknown { .. } => (SurfaceKind::Unknown, None, false),
    };
    FaceFingerprint {
        kind,
        outward: face.outward().map(feruscad_kernel::Direction::vector),
        center,
        area,
        radius,
        is_hollow,
        group: Group::alone(center),
    }
}

fn face_pieces(
    solid: &Solid,
    name: &FaceName,
) -> Result<Pieces<FaceResolution, FaceFingerprint>, TopoRefError> {
    let named = solid.choose_named(name)?;
    let named = named.triangles_on(solid)?;
    let topology = solid.topology()?;
    let mut pieces = Pieces::default();
    for face in topology.faces().iter() {
        let own = face.triangles().iter().copied();
        let own: Vec<_> = own.filter(|t| named.binary_search(t).is_ok()).collect();
        if own.is_empty() {
            continue;
        }
        pieces.1.push(looks_of_face(solid, face, &own));
        pieces.0.push(FaceResolution {
            name: name.clone(),
            face: face.clone(),
            chosen: solid.choose_faces(&own)?,
        });
    }
    Ok(pieces)
}

fn edge_pieces(
    solid: &Solid,
    names: &[FaceName; 2],
) -> Result<Pieces<EdgeResolution, EdgeFingerprint>, TopoRefError> {
    let named = solid.named_edges(&names[0], &names[1])?;
    let named = named.sides_on(solid)?;
    let topology: Topology<'_> = solid.topology()?;
    let mut pieces = Pieces::default();
    for edge in topology.edges().iter() {
        let all = topology.pick_edges([edge])?;
        let own = all.sides_on(solid)?.iter().copied();
        let own: Vec<_> = own.filter(|h| named.binary_search(h).is_ok()).collect();
        if own.is_empty() {
            continue;
        }
        let (middle, length) = balance(own.iter().map(|h| {
            let corners = solid.triangle(h.triangle());
            let (a, b) = (corners[h.row() % 3], corners[(h.row() + 1) % 3]);
            ((a + b) * 0.5, a.distance_to(b))
        }));
        let (kind, along, radius) = match edge.kind() {
            EdgeKind::Straight { along } => (CurveKind::Straight, Some(along), None),
            EdgeKind::Round { axis, radius, .. } => (CurveKind::Round, Some(axis), Some(radius)),
            EdgeKind::Curved => (CurveKind::Curved, None, None),
        };
        pieces.1.push(EdgeFingerprint {
            kind,
            along: along.map(feruscad_kernel::Direction::vector),
            middle,
            length,
            radius,
            group: Group::alone(middle),
        });
        pieces.0.push(EdgeResolution {
            names: names.clone(),
            edge: edge.clone(),
            chosen: solid.choose_edges(&own)?,
        });
    }
    Ok(pieces)
}

/// The looks of one piece, with how it is among all
fn looks_among<S: Seen>(all: &[S], own: usize) -> S {
    all[own].among(Group::of(all, &all[own]))
}

fn only_one<S: Seen>(all: &[S], name: String) -> Result<S, TopoRefError> {
    match all {
        [_] => Ok(looks_among(all, 0)),
        _ => Err(TopoRefError::Several {
            name,
            count: all.len(),
        }),
    }
}

/// Holds on to a face by its name, such as a face that somebody clicked at
///
/// With the finished solid of the body it also records what the face looks like, which decides when
/// a later change splits it. The name has to lead to one face then. For one of several pieces there
/// is [`capture_face_piece`]
pub fn capture_face_ref(
    model: &ParametricModel,
    part: &Key,
    body: &Key,
    face: &FaceName,
    solid: Option<&Solid>,
) -> Result<FaceRef, TopoRefError> {
    let own = FaceRef::unseen(model, part, body, face)?;
    let looks = |solid| only_one(&face_pieces(solid, face)?.1, face.to_string());
    Ok(FaceRef {
        fingerprint: solid.map(looks).transpose()?,
        ..own
    })
}

/// The same as [`capture_face_ref`] for one face among several with that name, as after a slot
/// through a plate or on a round of several edges
///
/// The piece comes from the [topology](Solid::topology) of the solid
pub fn capture_face_piece(
    model: &ParametricModel,
    part: &Key,
    body: &Key,
    face: &FaceName,
    solid: &Solid,
    piece: &Face,
) -> Result<FaceRef, TopoRefError> {
    let own = FaceRef::unseen(model, part, body, face)?;
    let (all, looks) = face_pieces(solid, face)?;
    let found = all.iter().position(|own| own.face.is_same(piece));
    let found = found.ok_or_else(|| TopoRefError::NotAPiece {
        name: face.to_string(),
    })?;
    Ok(FaceRef {
        fingerprint: Some(looks_among(&looks, found)),
        ..own
    })
}

/// Holds on to the edge where two named faces meet
///
/// With the finished solid of the body it also records what the edge looks like. The faces have to
/// meet in one edge then. For one of several edges there is [`capture_edge_piece`]
pub fn capture_edge_ref(
    model: &ParametricModel,
    part: &Key,
    body: &Key,
    faces: [&FaceName; 2],
    solid: Option<&Solid>,
) -> Result<EdgeRef, TopoRefError> {
    let own = EdgeRef::unseen(model, part, body, faces)?;
    let looks = |solid| {
        let (_, looks) = edge_pieces(solid, &faces.map(FaceName::clone))?;
        only_one(&looks, words_for(faces))
    };
    Ok(EdgeRef {
        fingerprint: solid.map(looks).transpose()?,
        ..own
    })
}

/// The same as [`capture_edge_ref`] for one edge among several between the same faces
pub fn capture_edge_piece(
    model: &ParametricModel,
    part: &Key,
    body: &Key,
    faces: [&FaceName; 2],
    solid: &Solid,
    piece: &Edge,
) -> Result<EdgeRef, TopoRefError> {
    let own = EdgeRef::unseen(model, part, body, faces)?;
    let (all, looks) = edge_pieces(solid, &faces.map(FaceName::clone))?;
    let found = all.iter().position(|own| own.edge.is_same(piece));
    let found = found.ok_or_else(|| TopoRefError::NotAPiece {
        name: words_for(faces),
    })?;
    Ok(EdgeRef {
        fingerprint: Some(looks_among(&looks, found)),
        ..own
    })
}

fn words_for([a, b]: [&FaceName; 2]) -> String {
    format!("the edge of {a} and {b}")
}

/// The face that a reference leads to on a solid, which has to be the finished one of its body
///
/// It never picks one of several pieces unless shape and place tell them apart clearly
pub fn resolve_face_ref(
    model: &ParametricModel,
    solid: &Solid,
    reference: &FaceRef,
) -> TopoResolution<FaceResolution> {
    let name = match reference.name_in(model) {
        Ok(name) => name,
        Err(reason) => return reason.into(),
    };
    match face_pieces(solid, &name) {
        Ok((all, looks)) => TopoResolution::of(vote(reference.fingerprint.as_ref(), &looks), all),
        Err(why) => reason_why(why, || LostReason::Vanished(name)).into(),
    }
}

/// The edge that a reference leads to on a solid, which has to be the finished one of its body
///
/// It never picks one of several edges unless shape and place tell them apart clearly
pub fn resolve_edge_ref(
    model: &ParametricModel,
    solid: &Solid,
    reference: &EdgeRef,
) -> TopoResolution<EdgeResolution> {
    let names = match reference.names_in(model) {
        Ok(names) => names,
        Err(reason) => return reason.into(),
    };
    match edge_pieces(solid, &names) {
        Ok((all, looks)) => TopoResolution::of(vote(reference.fingerprint.as_ref(), &looks), all),
        Err(why) => reason_why(why, || LostReason::Apart(names)).into(),
    }
}
