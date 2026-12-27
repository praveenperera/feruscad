//! A history without its moves, as FreeCAD can build it
//!
//! A feature of FreeCAD has a place of its own, but no size factor and no mirror. So every move goes
//! down to the sketches and the ready-made shapes, which take it without any error

use std::sync::Arc;

use feruscad_kernel::{ShapeError, ShapeErrorKind, Solid, V3};

use super::edges::{self, Reach};
use crate::history::{
    CutDepth, EdgeTrace, Finish, FixedReason, History, Primitive, Prism, Similarity, Step, Turned,
    corners_of,
};

/// How a solid comes about, with everything where it goes
#[derive(Clone, Debug)]
pub(super) enum Shape {
    Primitive(Primitive),
    Prism(Prism),
    Turned(Turned),
    Cut {
        base: Box<Self>,
        tools: Vec<Self>,
        /// Corners around the base
        room: [V3; 8],
        depth: CutDepth,
    },
    /// Two or more
    Join(Vec<Self>),
    /// Two or more
    Common(Vec<Self>),
    Finished {
        of: Box<Self>,
        /// The numbers that FreeCAD gives those edges of `of`, from 1 on
        edges: Vec<usize>,
        finish: Finish,
    },
    Fixed {
        solid: Arc<Solid>,
        why: FixedReason,
    },
}

impl Shape {
    /// The shape after a move of all of it
    pub(super) fn of(history: &History, by: Similarity) -> Result<Self, ShapeError> {
        Ok(match history.step() {
            Step::Primitive(own) => match own.moved(by) {
                Some(moved) => Self::Primitive(moved),
                None => return Err(ShapeErrorKind::OutOfReach.into()),
            },
            Step::Prism(own) => Self::Prism(own.moved(by)?),
            Step::Turned(own) => Self::Turned(own.moved(by)?),
            Step::Cut {
                base,
                tools,
                room,
                depth,
            } => Self::cut(
                Self::of(base, by)?,
                Self::all_of(tools, by)?,
                corners_of(*room).map(|p| by.map().point(p)),
                *depth,
            ),
            Step::Join(all) => Self::join(Self::all_of(all, by)?),
            Step::Common(all) => Self::common(Self::all_of(all, by)?),
            Step::Moved { of, by: first } => Self::of(of, first.then(by))?,
            Step::Finished {
                of,
                edges,
                finish,
                made,
            } => {
                let edges: Vec<EdgeTrace> = edges.iter().map(|own| own.moved(by)).collect();
                let finish = match *finish {
                    Finish::Round(radius) => Finish::Round(radius * by.scale()),
                    Finish::Chamfer(size) => Finish::Chamfer(size * by.scale()),
                };
                match Self::of(of, by)?.finished(&edges, finish) {
                    Some(done) => done,
                    None => Self::fixed(made, FixedReason::Edges, by)?,
                }
            }
            Step::Fixed { solid, why } => Self::fixed(solid, *why, by)?,
        })
    }

    fn all_of(all: &[History], by: Similarity) -> Result<Vec<Self>, ShapeError> {
        all.iter().map(|own| Self::of(own, by)).collect()
    }

    fn fixed(solid: &Arc<Solid>, why: FixedReason, by: Similarity) -> Result<Self, ShapeError> {
        let solid = if by == Similarity::NONE {
            Arc::clone(solid)
        } else {
            Arc::new(solid.moved(by.map())?)
        };
        Ok(Self::Fixed { solid, why })
    }

    /// Each part of a joined tool is a tool of its own, which gives a feature for each hole
    fn cut(base: Self, tools: Vec<Self>, room: [V3; 8], depth: CutDepth) -> Self {
        let parts = tools.into_iter().flat_map(|tool| match tool {
            Self::Join(all) => all,
            one => vec![one],
        });
        Self::Cut {
            base: Box::new(base),
            tools: parts.collect(),
            room,
            depth,
        }
    }

    fn join(all: Vec<Self>) -> Self {
        let parts = all.into_iter().flat_map(|own| match own {
            Self::Join(all) => all,
            one => vec![one],
        });
        Self::Join(parts.collect())
    }

    fn common(all: Vec<Self>) -> Self {
        let parts = all.into_iter().flat_map(|own| match own {
            Self::Common(all) => all,
            one => vec![one],
        });
        Self::Common(parts.collect())
    }

    /// The shape with work on some edges, where the numbers of those edges are certain
    ///
    /// Only the first feature has edges with known numbers. Cuts and other parts that stay away from
    /// the edges give the same solid before the work as after it, so the work goes ahead of them
    fn finished(self, traces: &[EdgeTrace], finish: Finish) -> Option<Self> {
        match self {
            Self::Primitive(_) | Self::Prism(_) => {
                let edges = edges::numbers_of(&self, traces)?;
                Some(Self::Finished {
                    of: Box::new(self),
                    edges,
                    finish,
                })
            }
            Self::Cut {
                base,
                tools,
                room,
                depth,
            } => {
                let reach = Reach::of(traces, finish, base.first()?)?;
                tools
                    .iter()
                    .all(|own| reach.is_away_from(own))
                    .then_some(())?;
                Some(Self::Cut {
                    base: Box::new(base.finished(traces, finish)?),
                    tools,
                    room,
                    depth,
                })
            }
            Self::Join(all) => {
                let mut all = all.into_iter();
                let first = all.next()?;
                let reach = Reach::of(traces, finish, first.first()?)?;
                let rest: Vec<Self> = all.collect();
                rest.iter()
                    .all(|own| reach.is_away_from(own))
                    .then_some(())?;
                let first = first.finished(traces, finish)?;
                Some(Self::Join([first].into_iter().chain(rest).collect()))
            }
            Self::Turned(_) | Self::Common(_) | Self::Finished { .. } | Self::Fixed { .. } => None,
        }
    }

    /// The shape that all cuts and additions started from
    pub(super) fn first(&self) -> Option<&Self> {
        match self {
            Self::Cut { base, .. } => base.first(),
            Self::Join(all) => all.first()?.first(),
            Self::Primitive(_) | Self::Prism(_) | Self::Turned(_) => Some(self),
            Self::Common(_) | Self::Finished { .. } | Self::Fixed { .. } => None,
        }
    }

    /// Why each surface in it has no description
    pub(super) fn fixed_reasons(&self) -> Vec<FixedReason> {
        match self {
            Self::Primitive(_) | Self::Prism(_) | Self::Turned(_) => Vec::new(),
            Self::Cut { base, tools, .. } => {
                let mut all = base.fixed_reasons();
                all.extend(tools.iter().flat_map(Self::fixed_reasons));
                all
            }
            Self::Join(all) | Self::Common(all) => {
                all.iter().flat_map(Self::fixed_reasons).collect()
            }
            Self::Finished { of, .. } => of.fixed_reasons(),
            Self::Fixed { why, .. } => vec![*why],
        }
    }

    /// Whether every step is a feature with sizes
    pub(super) fn is_described(&self) -> bool {
        self.fixed_reasons().is_empty()
    }
}
