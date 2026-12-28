//! The solid after each step, as faces, edges and corners that keep their names from step to step
//!
//! A part of this writer is an outline and some cuts, all upright, so each loop is a ring of walls. Every name comes from
//! the step and the sketch curve that make the entity. That lets the kernel history say which entities a step adds,
//! changes or removes. Lengths are in metres

use eyre::{OptionExt, Result};

use super::graph::{FinishKind, Owner, Reach, Solved, turn};
use super::ir::{Curve, Sketch, distance};

/// One end of the boss or a cut
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum End {
    /// On the sketch plane
    Start,
    /// Across from the sketch plane
    Far,
}

/// What takes material out of the boss
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tool {
    /// One cut
    Cut(usize),
    /// A copy of the cut of a pattern
    Copy {
        /// The pattern
        repeat: usize,
        /// Its steps from the original in both directions
        steps: [u32; 2],
    },
}

/// What a ring of walls belongs to
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Profile {
    /// The boss
    Boss,
    /// A cut or a copy of one
    Hole(Tool),
}

/// What replaces a corner of the outline, by its place in the feature
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Finish {
    /// A quarter of a cylinder
    Round(usize),
    /// A flat at 45 degrees
    Bevel(usize),
}

/// A face, by the step and curve that make it
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FaceId {
    /// An end of the boss
    Cap(End),
    /// The wall over one curve
    Wall(Profile, usize),
    /// The floor of a blind cut
    Floor(Tool),
    /// The fillet or chamfer over a corner of the outline
    Finish(Finish),
}

/// The upright line or point after a piece of a ring
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Joint {
    /// Between a curve and the next one
    Corner(Profile, usize),
    /// Where a fillet or a chamfer starts
    Entry(Finish),
    /// Where it ends
    Exit(Finish),
}

/// An edge
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EdgeId {
    /// Along one end of a wall
    Rim(FaceId, End),
    /// Upright
    Upright(Joint),
}

/// A corner
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct VertexId(pub Joint, pub End);

pub type Vector = [f64; 3];

/// The shape of an edge. A rim runs along its ring, and an upright edge runs up
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Line {
    Straight {
        through: Vector,
        along: Vector,
    },
    Circle {
        centre: Vector,
        normal: Vector,
        x: Vector,
        radius: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Surface {
    Plane {
        through: Vector,
        normal: Vector,
        x: Vector,
    },
    Cylinder {
        through: Vector,
        axis: Vector,
        x: Vector,
        radius: f64,
        /// If the material is inside the cylinder
        outward: bool,
    },
}

/// An edge in a loop, with or against its direction
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Use {
    pub edge: EdgeId,
    pub forward: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Face {
    pub id: FaceId,
    pub surface: Surface,
    /// Each loop has its face on the left, seen from outside
    pub loops: Vec<Vec<Use>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Edge {
    pub id: EdgeId,
    pub line: Line,
    /// None for a full circle
    pub ends: Option<[VertexId; 2]>,
}

/// One closed solid
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Solid {
    pub faces: Vec<Face>,
    pub edges: Vec<Edge>,
    pub vertices: Vec<(VertexId, Vector)>,
}

const UP: Vector = [0.0, 0.0, 1.0];
const DOWN: Vector = [0.0, 0.0, -1.0];

/// A wall in the plan, with the joint at its end
struct Piece {
    wall: FaceId,
    path: Path,
    end: Option<(Joint, [f64; 2])>,
}

enum Path {
    Straight,
    /// An arc or a full circle, and if it turns left
    Arc {
        centre: [f64; 2],
        radius: f64,
        left: bool,
    },
}

/// The solid after the first `step` steps, or `None` before the boss
pub fn after(solved: &Solved, step: usize) -> Option<Solid> {
    let part = solved.part();
    let steps = part.steps();
    let done = &steps[..step];
    let mut rest = done.iter();
    rest.next()?;
    let top = part.thickness.metres();
    let mut solid = Solid::default();

    let outline = outline(solved, done);
    let mut start = vec![rim(&outline, End::Start, false)];
    let mut far = vec![rim(&outline, End::Far, true)];
    solid.walls(&outline, [0.0, top], true);
    let holes = rest.flat_map(|owner| match owner {
        Owner::Cut(at) => vec![(Tool::Cut(*at), *at, [0.0; 2])],
        Owner::Repeat(repeat) => {
            let own = &part.repeats[*repeat];
            let copies = own.copies().into_iter();
            let copy = |(steps, away)| {
                let repeat = *repeat;
                (Tool::Copy { repeat, steps }, own.cut, away)
            };
            copies.map(copy).collect()
        }
        _ => Vec::new(),
    });
    for (tool, cut, away) in holes {
        let cut = &part.cuts[cut];
        let ring = ring(&Sketch::cut(&cut.shape), Profile::Hole(tool), away);
        if matches!(cut.reach, Reach::Blind(d)|Reach::FromTop(d) if d.metres()==top) {
            start.push(rim(&ring, End::Start, true));
            far.push(rim(&ring, End::Far, false));
            solid.walls(&ring, [0., top], false);
            continue;
        }
        if let Reach::FromTop(depth) = &cut.reach {
            let z = top - depth.metres();
            far.push(rim(&ring, End::Far, false));
            solid.faces.push(Face {
                id: FaceId::Floor(tool),
                surface: level(z, UP),
                loops: vec![rim(&ring, End::Start, true)],
            });
            solid.walls(&ring, [z, top], false);
            continue;
        }
        start.push(rim(&ring, End::Start, true));
        let end = match &cut.reach {
            Reach::Through | Reach::ThroughFromTop => {
                far.push(rim(&ring, End::Far, false));
                top
            }
            Reach::Blind(depth) | Reach::FromTop(depth) => {
                let depth = depth.metres();
                solid.faces.push(Face {
                    id: FaceId::Floor(tool),
                    surface: level(depth, DOWN),
                    loops: vec![rim(&ring, End::Far, false)],
                });
                depth
            }
        };
        solid.walls(&ring, [0.0, end], false);
    }
    for (end, at, normal, loops) in [(End::Start, 0.0, DOWN, start), (End::Far, top, UP, far)] {
        solid.faces.push(Face {
            id: FaceId::Cap(end),
            surface: level(at, normal),
            loops,
        });
    }
    // the kernel lists follow these orders, so a step changes as few links as possible
    solid.faces.sort_by_key(|face| face.id);
    solid.edges.sort_by_key(|edge| edge.id);
    solid.vertices.sort_by_key(|(id, _)| *id);
    Some(solid)
}

fn level(at: f64, normal: Vector) -> Surface {
    Surface::Plane {
        through: [0.0, 0.0, at],
        normal,
        x: [1.0, 0.0, 0.0],
    }
}

/// The curves of a sketch as walls, counter-clockwise from above and `away` from their place in millimetres
fn ring(sketch: &Sketch, profile: Profile, away: [f64; 2]) -> Vec<Piece> {
    let at = |point: super::ir::PointId| {
        let point = sketch.points[point.0];
        [0, 1].map(|axis| (point[axis].value() + away[axis]) / 1000.0)
    };
    let pieces = sketch.curves.iter().enumerate().map(|(curve, drawn)| {
        let wall = FaceId::Wall(profile, curve);
        match *drawn {
            Curve::Line(_, to) => Piece {
                wall,
                path: Path::Straight,
                end: Some((Joint::Corner(profile, curve), at(to))),
            },
            Curve::Circle { centre, radius, .. } => Piece {
                wall,
                path: Path::Arc {
                    centre: at(centre),
                    radius: radius.metres(),
                    left: true,
                },
                end: None,
            },
        }
    });
    pieces.collect()
}

/// The walls of the boss, with an arc or a flat in place of each corner that a finished step replaces
fn outline(solved: &Solved, done: &[Owner]) -> Vec<Piece> {
    let part = solved.part();
    let sketch = Sketch::outline(&part.outline);
    let corners = sketch.corners();
    let count = corners.len();
    let edge = part
        .finish
        .as_ref()
        .filter(|edge| done.contains(&edge.kind.owner()));
    let finish = |at: usize| {
        let edge = edge?;
        let place = edge.corners.iter().position(|corner| *corner == at)?;
        let id = match edge.kind {
            FinishKind::Round => Finish::Round(place),
            FinishKind::Bevel => Finish::Bevel(place),
        };
        Some((id, edge.size.metres()))
    };
    let mut pieces = Vec::new();
    let sharp = ring(&sketch, Profile::Boss, [0.0; 2]);
    for (at, piece) in sharp.into_iter().enumerate() {
        let Some((finish, size)) = finish(at) else {
            pieces.push(piece);
            continue;
        };
        let [a, tip, b] = [at, at + 1, at + 2].map(|at| corners[at % count].map(|v| v / 1000.0));
        let towards = |to: [f64; 2]| {
            let length = distance(tip, to);
            [0, 1].map(|x| (to[x] - tip[x]) / length * size)
        };
        let (back, on) = (towards(a), towards(b));
        pieces.push(Piece {
            end: Some((Joint::Entry(finish), [0, 1].map(|x| tip[x] + back[x]))),
            ..piece
        });
        pieces.push(Piece {
            wall: FaceId::Finish(finish),
            path: match finish {
                Finish::Round(_) => Path::Arc {
                    centre: [0, 1].map(|x| tip[x] + back[x] + on[x]),
                    radius: size,
                    left: turn(&corners, at),
                },
                Finish::Bevel(_) => Path::Straight,
            },
            end: Some((Joint::Exit(finish), [0, 1].map(|x| tip[x] + on[x]))),
        });
    }
    pieces
}

/// The loop that a ring makes in a flat face at one of its ends
fn rim(ring: &[Piece], end: End, forward: bool) -> Vec<Use> {
    let mut uses: Vec<Use> = ring
        .iter()
        .map(|piece| Use {
            edge: EdgeId::Rim(piece.wall, end),
            forward,
        })
        .collect();
    if !forward {
        uses.reverse();
    }
    uses
}

impl Solid {
    /// Follow the left wall from its bottom edge, across each edge to the opposite face
    pub(super) fn left_wall(&self) -> Result<[FaceId; 5]> {
        let left = FaceId::Wall(Profile::Boss, 3);
        let wall = self
            .faces
            .iter()
            .find(|f| f.id == left)
            .ok_or_eyre("missing left wall")?;
        let [edges] = wall.loops.as_slice() else {
            eyre::bail!("expected a single left wall loop")
        };
        let [a, b, c, d] = edges.as_slice() else {
            eyre::bail!("expected four left wall edges")
        };
        let across = |edge: &Use| {
            let other = Use {
                edge: edge.edge,
                forward: !edge.forward,
            };
            self.faces
                .iter()
                .find(|f| f.loops.iter().any(|ring| ring.contains(&other)))
                .map(|f| f.id)
                .ok_or_eyre("open left wall")
        };
        Ok([left, across(a)?, across(b)?, across(c)?, across(d)?])
    }

    /// Adds the walls of a ring between two heights, with the material on the left or on the right
    fn walls(&mut self, ring: &[Piece], heights: [f64; 2], left: bool) {
        for (at, piece) in ring.iter().enumerate() {
            let before = &ring[(at + ring.len() - 1) % ring.len()];
            for (end, z) in [(End::Start, heights[0]), (End::Far, heights[1])] {
                let ends = before.end.zip(piece.end);
                let from = before.end.map_or([0.0; 2], |(_, point)| point);
                self.edges.push(Edge {
                    id: EdgeId::Rim(piece.wall, end),
                    line: piece.line(from, z),
                    ends: ends.map(|((from, _), (to, _))| [VertexId(from, end), VertexId(to, end)]),
                });
                if let Some((joint, [x, y])) = piece.end {
                    self.vertices.push((VertexId(joint, end), [x, y, z]));
                }
            }
            if let Some((joint, [x, y])) = piece.end {
                self.edges.push(Edge {
                    id: EdgeId::Upright(joint),
                    line: Line::Straight {
                        through: [x, y, 0.0],
                        along: UP,
                    },
                    ends: Some([End::Start, End::Far].map(|end| VertexId(joint, end))),
                });
            }
            let mut loops = vec![vec![Use {
                edge: EdgeId::Rim(piece.wall, End::Start),
                forward: left,
            }]];
            let top = Use {
                edge: EdgeId::Rim(piece.wall, End::Far),
                forward: !left,
            };
            match (before.end, piece.end) {
                (Some((entry, _)), Some((exit, _))) => {
                    let upright = |joint, forward| Use {
                        edge: EdgeId::Upright(joint),
                        forward,
                    };
                    let (up, down) = if left { (exit, entry) } else { (entry, exit) };
                    loops[0].extend([upright(up, true), top, upright(down, false)]);
                }
                _ => loops.push(vec![top]),
            }
            let from = before.end.map_or([0.0; 2], |(_, point)| point);
            self.faces.push(Face {
                id: piece.wall,
                surface: piece.surface(from, left),
                loops,
            });
        }
    }
}

impl Piece {
    /// The direction of a straight piece from its start
    fn along(&self, from: [f64; 2]) -> [f64; 2] {
        let to = self.end.map_or(from, |(_, point)| point);
        let length = distance(from, to);
        // adding zero turns a negative zero into a plain one
        [0, 1].map(|x| (to[x] - from[x]) / length + 0.0)
    }

    fn line(&self, from: [f64; 2], z: f64) -> Line {
        match self.path {
            Path::Straight => {
                let [x, y] = self.along(from);
                Line::Straight {
                    through: [from[0], from[1], z],
                    along: [x, y, 0.0],
                }
            }
            Path::Arc {
                centre: [x, y],
                radius,
                left,
            } => Line::Circle {
                centre: [x, y, z],
                normal: if left { UP } else { DOWN },
                x: [1.0, 0.0, 0.0],
                radius,
            },
        }
    }

    /// The surface of the wall, with the material on the left or right of the piece
    fn surface(&self, from: [f64; 2], left: bool) -> Surface {
        match self.path {
            Path::Straight => {
                let [x, y] = self.along(from);
                let side = if left { 1.0 } else { -1.0 };
                Surface::Plane {
                    through: [from[0], from[1], 0.0],
                    normal: [y * side + 0.0, -x * side + 0.0, 0.0],
                    x: [x, y, 0.0],
                }
            }
            Path::Arc {
                centre: [x, y],
                radius,
                left: turns_left,
            } => Surface::Cylinder {
                through: [x, y, 0.0],
                axis: UP,
                x: [1.0, 0.0, 0.0],
                radius,
                outward: left == turns_left,
            },
        }
    }
}
