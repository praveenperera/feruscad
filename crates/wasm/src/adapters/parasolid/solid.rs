//! A closed solid, from the draft of one

use thiserror::Error;

use crate::adapters::parasolid::geometry::{Curve, Surface, Vector, numbers};
use crate::adapters::parasolid::look::Color;

/// The number of a corner in [`Draft::vertices`]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VertexId(pub usize);

/// The number of an edge in [`Draft::edges`]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EdgeId(pub usize);

/// The number of a face in [`Draft::faces`]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FaceId(pub usize);

/// Where an edge starts and ends
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ends {
    /// A closed curve without a corner
    Ring,
    /// From one corner to another, or around to the same one
    Between(VertexId, VertexId),
}

/// An edge that nobody has checked yet
#[derive(Clone, Debug, PartialEq)]
pub struct DraftEdge {
    /// Its shape
    pub curve: Curve,
    /// Whether it runs the way that `curve` does
    pub with_curve: bool,
    /// Its corners, in its own direction
    pub ends: Ends,
}

/// An edge as a part of a loop
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Use {
    /// The edge
    pub edge: EdgeId,
    /// Whether the loop runs the way that the edge does
    pub forward: bool,
}

/// A face that nobody has checked yet
#[derive(Clone, Debug, PartialEq)]
pub struct DraftFace {
    /// Its shape
    pub surface: Surface,
    /// Whether the surface's own normal points out of the material
    pub outward: bool,
    /// Seen from outside, the face is on the left of each
    pub loops: Vec<Vec<Use>>,
    /// Corners without any edge inside the face, as the tip of a cone
    pub tips: Vec<VertexId>,
    /// Its own color, if it has one
    pub color: Option<Color>,
}

/// A solid that nobody has checked yet
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    /// Corners
    pub vertices: Vec<Vector>,
    /// The borders between faces
    pub edges: Vec<DraftEdge>,
    /// The skin
    pub faces: Vec<DraftFace>,
    /// The faces around the outside
    pub outside: Vec<FaceId>,
    /// The faces around each hollow
    pub hollows: Vec<Vec<FaceId>>,
}

/// Why a draft is no solid
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum Fault {
    /// A spline has invalid knots, dimensions or weights
    #[error("invalid spline basis or control net")]
    Spline,
    /// A spline has a crease, or closes without a smooth run through its closing point, so that the format takes no face or edge of it.
    /// [`Draft::smoothed`] takes such a shape apart
    #[error("a spline of a face or an edge has a crease, or closes without a period")]
    Crease,
    /// A crease or the seam of a closed spline goes through a face that is not the whole patch
    #[error("the crease or seam of face {} runs through a face with other borders", .0.0)]
    TrimmedCrease(FaceId),
    /// A placement stretches or reflects the part
    #[error("placement is not a proper rigid transform")]
    Placement,
    /// A name that is blank or too long, or has a character that the writer does not write
    #[error("a name has 1 to 255 characters, none of them a control character or above U+FFFF")]
    Name,
    /// A share of a color that is not from 0 to 1
    #[error("the shares of a color are not from 0 to 1")]
    Color,
    /// A vector of no length where a direction has to be
    #[error("a direction has no length")]
    NoDirection,
    /// A place outside of the largest body of the format
    #[error("a place is more than 500 m from the origin, or no number")]
    Outside,
    /// A radius or an angle that the format does not have
    #[error("a radius or an angle does not make a shape")]
    Size,
    /// Axes that are not square to each other
    #[error("the axes of a shape are not square to each other")]
    Slanted,
    /// A number that leads nowhere
    #[error("something names a part that is not there")]
    Missing,
    /// An open curve without ends
    #[error("edge {} has no corners, but its shape is open", .0.0)]
    EndlessCurve(EdgeId),
    /// A torus that crosses itself, with a face that nothing keeps from the crossing
    #[error("face {} is a whole torus that crosses itself", .0.0)]
    WholeApple(FaceId),
    /// An edge that does not have one face on each side
    #[error("edge {} does not have one face on each side", .0.0)]
    OpenEdge(EdgeId),
    /// A loop that is empty, or whose edges do not follow each other
    #[error("a loop of face {} is broken", .0.0)]
    BrokenLoop(FaceId),
    /// A face that is in no shell, or in several
    #[error("face {} is not in exactly one shell", .0.0)]
    Shells(FaceId),
    /// The tip of a face that an edge or another face uses too
    #[error("corner {} is a tip and also part of something else", .0.0)]
    BusyTip(VertexId),
    /// A corner without any edge
    #[error("corner {} has no edge", .0.0)]
    Loose(VertexId),
}

/// A solid whose edges all have one face on each side and whose loops are closed
///
/// Nobody checks here that edges lie on their faces, or that faces do not cross
#[derive(Clone, Debug, PartialEq)]
pub struct Solid(Draft);

impl Solid {
    /// The solid that a draft describes
    pub fn new(draft: Draft) -> Result<Self, Fault> {
        for &at in &draft.vertices {
            numbers(at)?;
        }
        let mut has_edge = vec![false; draft.vertices.len()];
        for (i, e) in draft.edges.iter().enumerate() {
            e.curve.check()?;
            match e.ends {
                Ends::Ring if !e.curve.is_ring() => return Err(Fault::EndlessCurve(EdgeId(i))),
                Ends::Ring => {}
                Ends::Between(a, b) => {
                    for v in [a, b] {
                        *has_edge.get_mut(v.0).ok_or(Fault::Missing)? = true;
                    }
                }
            }
        }
        for v in draft.faces.iter().flat_map(|f| &f.tips) {
            // a tip is in one face alone, and no edge touches it
            if std::mem::replace(has_edge.get_mut(v.0).ok_or(Fault::Missing)?, true) {
                return Err(Fault::BusyTip(*v));
            }
        }
        if let Some(v) = has_edge.iter().position(|has| !has) {
            return Err(Fault::Loose(VertexId(v)));
        }
        let mut uses = vec![[0usize; 2]; draft.edges.len()];
        for (i, f) in draft.faces.iter().enumerate() {
            f.surface.check()?;
            if f.surface.crosses_itself() && f.loops.is_empty() {
                return Err(Fault::WholeApple(FaceId(i)));
            }
            for around in &f.loops {
                for u in around {
                    uses.get_mut(u.edge.0).ok_or(Fault::Missing)?[usize::from(u.forward)] += 1;
                }
                if !is_closed(&draft.edges, around) {
                    return Err(Fault::BrokenLoop(FaceId(i)));
                }
            }
        }
        if let Some(e) = uses.iter().position(|&u| u != [1, 1]) {
            return Err(Fault::OpenEdge(EdgeId(e)));
        }
        let mut shells = vec![0usize; draft.faces.len()];
        for f in draft.outside.iter().chain(draft.hollows.iter().flatten()) {
            *shells.get_mut(f.0).ok_or(Fault::Missing)? += 1;
        }
        if let Some(f) = shells.iter().position(|&n| n != 1) {
            return Err(Fault::Shells(FaceId(f)));
        }
        if draft.outside.is_empty() || draft.hollows.iter().any(Vec::is_empty) {
            return Err(Fault::Missing);
        }
        Ok(Self(draft))
    }

    pub(crate) fn parts(&self) -> &Draft {
        &self.0
    }

    /// The faces of each shell, the outside first
    pub(crate) fn shells(&self) -> impl Iterator<Item = &[FaceId]> {
        std::iter::once(&self.0.outside[..]).chain(self.0.hollows.iter().map(|h| &h[..]))
    }
}

/// Whether each edge of a loop starts where the one before it ends. A ring makes a loop alone
fn is_closed(edges: &[DraftEdge], around: &[Use]) -> bool {
    let ends: Option<Vec<(VertexId, VertexId)>> = around
        .iter()
        .map(|u| match (edges[u.edge.0].ends, u.forward) {
            (Ends::Ring, _) => None,
            (Ends::Between(a, b), true) => Some((a, b)),
            (Ends::Between(a, b), false) => Some((b, a)),
        })
        .collect();
    match ends {
        None => around.len() == 1,
        Some(ends) => {
            let next = ends.iter().cycle().skip(1);
            !ends.is_empty() && ends.iter().zip(next).all(|(e, n)| e.1 == n.0)
        }
    }
}
