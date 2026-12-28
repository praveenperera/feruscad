//! How a solid was made, in steps that a CAD program can repeat
//!
//! The kernel keeps the finished surface and forgets the drawing behind it. A [`History`] keeps the
//! drawing, the sizes and the order of the steps, and the finished surface only where no other
//! description exists

pub mod graph;
mod ids;
mod leaves;
mod origin;
pub mod parametric;
mod similarity;
pub(crate) mod sketch;

use std::fmt;
use std::sync::Arc;

use feruscad_kernel::{Bounds, ChosenEdges, ShapeError, Side, Solid, V3};

pub(crate) use leaves::corners_of;
pub use leaves::{Primitive, PrimitiveKind, Prism, Turned};
pub use origin::{IntentKind, Origin, Outcome, Transfer};
pub use similarity::Similarity;

/// Most steps on top of each other. A model that cuts in a loop would otherwise keep a chain that is
/// too long to walk, and no person edits a tree that deep
const MOST_DEEP: usize = 200;

/// Most features that one solid may stand for, with those of its copies
const MOST_FEATURES: usize = 1000;

/// How a solid was made
///
/// Cheap to clone. A solid from a step without a description of its own is [`Step::Fixed`], and
/// steps after that one are kept again
#[derive(Clone, Debug)]
pub struct History(Arc<Node>);

#[derive(Debug)]
struct Node {
    step: Step,
    depth: usize,
    /// The features of the tree, where a shared branch counts each time
    features: usize,
}

/// The last step of a history
#[derive(Clone, Debug)]
pub enum Step {
    /// A ready-made shape with its sizes
    Primitive(Primitive),
    /// A drawing pushed along the normal of its plane
    Prism(Prism),
    /// A drawing turned around an axis in its plane
    Turned(Turned),
    /// What is left of `base` without the tools
    Cut {
        /// What loses material
        base: History,
        /// What is taken away
        tools: Vec<History>,
        /// The box around the base, which tells whether a tool goes all the way through
        room: Bounds,
        /// What is known about how deep the tools go
        depth: CutDepth,
    },
    /// Everything in any of them. Never empty
    Join(Vec<History>),
    /// Everything that is in all of them. Never empty
    Common(Vec<History>),
    /// The same shape moved, turned, mirrored or in another size
    Moved {
        /// The shape before
        of: History,
        /// The way it goes
        by: Similarity,
    },
    /// Edges that were rounded or chamfered
    Finished {
        /// The shape with its sharp edges
        of: History,
        /// Those that change
        edges: Vec<EdgeTrace>,
        /// What becomes of them
        finish: Finish,
        /// The finished surface, for a program that cannot tell which of its own edges are meant
        made: Arc<Solid>,
    },
    /// A finished surface without a description
    Fixed {
        /// The shape
        solid: Arc<Solid>,
        /// Why nothing more is known
        why: FixedReason,
    },
}

/// What is known about how deep the tools of a cut go
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CutDepth {
    /// The tool starts at the authored mouth and stops at its specified length
    Blind,
    /// Somebody said that they go all the way through, however thick the part gets
    Through,
    /// Keep the drawn depth even when it reaches the far face. FreeCAD export infers a through
    /// pocket only when the cutter extends beyond both faces of the stock
    AsDrawn,
}

/// What becomes of a sharp edge
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Finish {
    /// A round of this radius in mm
    Round(f64),
    /// A chamfer that takes so much off both faces, in mm
    Chamfer(f64),
}

/// Why only the finished surface of a solid is known
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FixedReason {
    /// The step with this name keeps no description, such as a loft
    Step(&'static str),
    /// It came from a file of another program, which keeps no steps
    Imported,
    /// The steps, or the features they stand for, are too many to be of use to a person
    TooLong,
    /// The other program numbers its edges in its own way, and nobody can tell which are meant
    Edges,
    /// An outline has so many lines and arcs that a sketch of them would not solve in a usable time
    Outline,
    /// A surface without a description, which later steps change, has too many faces for that
    ManyFaces,
    /// A move takes a sketch out of reach
    OutOfReach,
}

impl fmt::Display for FixedReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Step(name) => f.write_str(name),
            Self::Imported => f.write_str("imported from a file without its steps"),
            Self::TooLong => f.write_str("too many steps"),
            Self::Edges => f.write_str("a fillet or chamfer on edges without a sure number"),
            Self::Outline => f.write_str("an outline with too many lines and arcs"),
            Self::ManyFaces => f.write_str("steps on a surface with too many faces"),
            Self::OutOfReach => f.write_str("a sketch out of reach"),
        }
    }
}

/// The places along one piece of an edge of a solid, both ends of it
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeTrace(pub [V3; 2]);

impl EdgeTrace {
    /// The same piece after a move
    pub(crate) fn moved(self, by: Similarity) -> Self {
        Self(self.0.map(|p| by.map().point(p)))
    }

    /// How far a place is from it in mm
    pub(crate) fn distance_to(self, p: V3) -> f64 {
        let [a, b] = self.0;
        let way = b - a;
        let long = way.dot(way);
        let part = if long > 0.0 {
            ((p - a).dot(way) / long).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (p - (a + way * part)).len()
    }
}

impl History {
    fn of(step: Step) -> Self {
        let (first, rest): (Option<&Self>, &[Self]) = match &step {
            Step::Cut { base, tools, .. } => (Some(base), tools),
            Step::Join(all) | Step::Common(all) => (None, all),
            Step::Moved { of, .. } | Step::Finished { of, .. } => (Some(of), &[]),
            Step::Primitive(_) | Step::Prism(_) | Step::Turned(_) | Step::Fixed { .. } => {
                (None, &[])
            }
        };
        let (mut depth, mut features) = (0, 1_usize);
        for own in first.into_iter().chain(rest) {
            depth = depth.max(own.0.depth + 1);
            features = features.saturating_add(own.0.features);
        }
        Self(Arc::new(Node {
            step,
            depth,
            features,
        }))
    }

    /// The step, or only its result where the tree behind it grows out of hand
    fn within(step: Step, made: &Arc<Solid>) -> Self {
        let own = Self::of(step);
        if own.0.depth > MOST_DEEP || own.0.features > MOST_FEATURES {
            Self::fixed(Arc::clone(made), FixedReason::TooLong)
        } else {
            own
        }
    }

    /// A surface that nothing more is known about
    pub fn fixed(solid: Arc<Solid>, why: FixedReason) -> Self {
        Self::of(Step::Fixed { solid, why })
    }

    /// A ready-made shape
    pub fn primitive(primitive: Primitive) -> Self {
        Self::of(Step::Primitive(primitive))
    }

    /// A drawing pushed along the normal of its plane
    pub fn prism(prism: Prism) -> Self {
        Self::of(Step::Prism(prism))
    }

    /// A drawing turned around an axis
    pub fn turned(turned: Turned) -> Self {
        Self::of(Step::Turned(turned))
    }

    /// `base` without the tools, which made the solid `made`. Without any tool it is the base
    pub fn cut(base: &Self, tools: Vec<Self>, room: Bounds, made: &Arc<Solid>) -> Self {
        Self::cut_as(base, tools, room, CutDepth::AsDrawn, made)
    }

    /// The same for tools that go all the way through because somebody said so
    pub fn cut_through(base: &Self, tools: Vec<Self>, room: Bounds, made: &Arc<Solid>) -> Self {
        Self::cut_as(base, tools, room, CutDepth::Through, made)
    }

    /// Cuts from the specified mouth without inferring a through hole from the tool extent
    pub fn cut_blind(base: &Self, tools: Vec<Self>, room: Bounds, made: &Arc<Solid>) -> Self {
        Self::cut_as(base, tools, room, CutDepth::Blind, made)
    }

    fn cut_as(
        base: &Self,
        tools: Vec<Self>,
        room: Bounds,
        depth: CutDepth,
        made: &Arc<Solid>,
    ) -> Self {
        if tools.is_empty() {
            return base.clone();
        }
        let base = base.clone();
        let step = Step::Cut {
            base,
            tools,
            room,
            depth,
        };
        Self::within(step, made)
    }

    /// Everything in any of some solids, which made the solid `made`
    pub fn join(all: Vec<Self>, made: &Arc<Solid>) -> Self {
        Self::gathered(all, Step::Join, made)
    }

    /// What all of some solids share, which made the solid `made`
    pub fn common(all: Vec<Self>, made: &Arc<Solid>) -> Self {
        Self::gathered(all, Step::Common, made)
    }

    fn gathered(all: Vec<Self>, step: impl FnOnce(Vec<Self>) -> Step, made: &Arc<Solid>) -> Self {
        match all.as_slice() {
            [] => Self::fixed(Arc::clone(made), FixedReason::Step("nothing")),
            [only] => only.clone(),
            _ => Self::within(step(all), made),
        }
    }

    /// The same shape after a move
    pub fn moved(&self, by: Similarity, made: &Arc<Solid>) -> Self {
        let step = match self.step() {
            // the surface of the result is there already
            Step::Fixed { why, .. } => return Self::fixed(Arc::clone(made), *why),
            // moves in a row are one, so that a model which nudges a part in a loop stays short
            Step::Moved { of, by: first } => Step::Moved {
                of: of.clone(),
                by: first.then(by),
            },
            _ => Step::Moved {
                of: self.clone(),
                by,
            },
        };
        Self::within(step, made)
    }

    /// The same shape after work on some of its edges
    ///
    /// `on` is the solid with the sharp edges, on which they were chosen
    pub fn finished(
        &self,
        on: &Solid,
        edges: &ChosenEdges,
        finish: Finish,
        made: &Arc<Solid>,
    ) -> Result<Self, ShapeError> {
        let start = |side: Side| on.points()[on.corners()[side]];
        // the same side runs the other way in the triangle beside it, and starts where this one ends
        let trace = |&side: &Side| EdgeTrace([start(side), start(on.pair()[side])]);
        let edges = edges.sides_on(on)?.iter().map(trace).collect();
        let of = self.clone();
        let step = Step::Finished {
            of,
            edges,
            finish,
            made: Arc::clone(made),
        };
        Ok(Self::within(step, made))
    }

    /// The last step
    pub fn step(&self) -> &Step {
        &self.0.step
    }

    /// Whether more is known than the finished surface
    pub fn is_described(&self) -> bool {
        !matches!(self.step(), Step::Fixed { .. })
    }

    /// Whether both are one and the same value, and not only alike
    pub fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
