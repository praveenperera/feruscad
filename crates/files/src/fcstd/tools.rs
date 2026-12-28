//! What features add or take away, with sketches where a person would draw them

use std::sync::Arc;

use feruscad_kernel::{Affine2, Bounds2, Direction, Drawing, Plane, V3, v2, v3};

use super::object::Depth;
use super::shape::Shape;
use crate::history::{CutDepth, Prism, Turned};

/// How far directions, planes and depths may differ and still be the same
pub(super) const SAME: f64 = 1e-9;

/// How far apart the boxes around two holes have to be for one sketch to have both, in mm
const APART: f64 = 1e-3;

/// A feature that one sketch makes
#[derive(Clone, Debug)]
pub(super) enum Tool {
    Prism(Prism),
    Turned(Turned),
}

/// What a feature takes away
#[derive(Clone, Debug)]
pub(super) enum Removal {
    Pocket { prism: Prism, depth: Depth },
    Groove(Turned),
}

impl Tool {
    /// The shape as the work of one sketch. None for one that takes several features
    pub(super) fn of(shape: &Shape) -> Option<Self> {
        match shape {
            Shape::Prism(own) => Some(Self::Prism(own.clone())),
            Shape::Turned(own) => Some(Self::Turned(own.clone())),
            Shape::Primitive(own) => match own.as_prism() {
                Some(prism) => Some(Self::Prism(drawn_from_origin(&prism).unwrap_or(prism))),
                None => own.as_turned().map(Self::Turned),
            },
            Shape::Cut { .. }
            | Shape::Join(_)
            | Shape::Common(_)
            | Shape::Finished { .. }
            | Shape::Fixed { .. } => None,
        }
    }
}

/// The world axis that a direction runs along, with its sign
pub(super) fn world_axis(way: V3) -> Option<V3> {
    let axes = [v3(1.0, 0.0, 0.0), v3(0.0, 1.0, 0.0), v3(0.0, 0.0, 1.0)];
    let signed = axes.into_iter().flat_map(|axis| [axis, axis * -1.0]);
    signed.into_iter().find(|axis| (*axis - way).len() <= SAME)
}

/// The plane with this normal that has x and y along the world axes, where the origin of the world
/// is above its own one. Sizes in a sketch on it are then the coordinates of the model
fn world_plane(normal: V3, height: f64) -> Option<Plane> {
    let x = if normal.x == 0.0 {
        Direction::X
    } else {
        Direction::Y
    };
    Plane::new(normal * height, x, Direction::new(normal).ok()?).ok()
}

/// The same prism with its sketch on another plane, parallel to its own one or facing it. None
/// where a side would not run along an axis of the sketch any more
fn redrawn(prism: &Prism, plane: Plane) -> Option<Prism> {
    let along = |way: Direction| {
        let way = way.vector();
        let snapped = |x: f64| (x - x.round()).abs() <= SAME;
        let (x, y) = (way.dot(plane.x().vector()), way.dot(plane.y().vector()));
        (snapped(x) && snapped(y)).then(|| v2(x.round(), y.round()))
    };
    let map = Affine2 {
        x: along(prism.plane.x())?,
        y: along(prism.plane.y())?,
        origin: plane.to_local(prism.plane.origin()),
    };
    let faces = prism.plane.normal().vector().dot(plane.normal().vector());
    Some(Prism {
        drawing: Arc::new(prism.drawing.moved(map).ok()?),
        plane,
        height: if faces < 0.0 {
            -prism.height
        } else {
            prism.height
        },
    })
}

/// A prism at any place whose sketch has the coordinates of the model. None for one that is askew
fn drawn_from_origin(prism: &Prism) -> Option<Prism> {
    let normal = world_axis(prism.plane.normal().vector())?;
    let height = prism.plane.origin().dot(normal);
    redrawn(prism, world_plane(normal, height)?)
}

/// A tool that goes all the way through has no direction, so all of them can share one sketch on
/// top of the part
fn through(prism: &Prism, room: &[V3; 8]) -> Prism {
    let own = prism.plane.normal().vector();
    let top = |normal: V3| {
        let heights = room.iter().map(|p| p.dot(normal));
        heights.fold(f64::NEG_INFINITY, f64::max)
    };
    let shared = || {
        let axis = world_axis(own)?;
        // the sides on which FreeCAD has its own planes
        let normal = v3(axis.x.abs(), -axis.y.abs(), axis.z.abs());
        redrawn(prism, world_plane(normal, top(normal))?)
    };
    shared().unwrap_or_else(|| prism.clone())
}

/// An explicit through cut follows the stock. Infer that intent only for a tool that
/// extends beyond both faces, where neither end identifies a face of entry
fn pocket(prism: Prism, room: &[V3; 8], said: CutDepth) -> (Prism, Depth) {
    if said == CutDepth::Blind {
        let depth = Depth::Blind(prism.height);
        return (prism, depth);
    }
    if said == CutDepth::Through {
        if prism.passes(room) {
            return (through(&prism, room), Depth::Through { is_inferred: false });
        }
        // an inner face can have material behind it that the cutter must leave alone
        let reversed = prism.height > 0.;
        return (prism, Depth::OneSided { reversed });
    }
    let own = prism.plane;
    let up = own.normal().vector();
    let heights = room.iter().map(|&p| (p - own.origin()).dot(up));
    let [low, high] = heights.fold([f64::INFINITY, f64::NEG_INFINITY], |[low, high], at| {
        [low.min(at), high.max(at)]
    });
    let [from, to] = prism.span();
    if from < low - SAME && to > high + SAME {
        return (through(&prism, room), Depth::Through { is_inferred: true });
    }
    // a drill can start in air and end exactly on the far face. Remove the
    // approach distance, keeping a cutter drawn from a stock face at full length
    let prism = entering(prism, low, high);
    let depth = Depth::Blind(prism.height);
    (prism, depth)
}

fn entering(prism: Prism, low: f64, high: f64) -> Prism {
    let own = prism.plane;
    let up = own.normal().vector();
    let [from, to] = prism.span();
    let (start, height) = if high < -SAME && from < high {
        (high, from - high)
    } else if low > SAME && to > low {
        (low, to - low)
    } else if low < -SAME && high > SAME {
        // a cutter sketched inside the stock enters from the end it crosses
        if to >= high {
            (high, from - high)
        } else if from <= low {
            (low, to - low)
        } else {
            return prism;
        }
    } else {
        return prism;
    };
    match Plane::new(own.origin() + up * start, own.x(), own.normal()) {
        Ok(plane) => Prism {
            plane,
            height,
            ..prism
        },
        Err(_) => prism,
    }
}

/// What some tools take away, where holes of one step with the same depth are in one sketch
pub(super) fn removals(tools: Vec<Tool>, room: &[V3; 8], said: CutDepth) -> Vec<Removal> {
    let mut all: Vec<Removal> = Vec::with_capacity(tools.len());
    for tool in tools {
        let (prism, depth) = match tool {
            Tool::Turned(own) => {
                all.push(Removal::Groove(own));
                continue;
            }
            Tool::Prism(own) => pocket(own, room, said),
        };
        if !all.iter_mut().any(|own| own.take(&prism, depth)) {
            all.push(Removal::Pocket { prism, depth });
        }
    }
    all
}

impl Removal {
    /// Puts another tool into the same sketch, if it lies there and touches nothing
    fn take(&mut self, other: &Prism, by: Depth) -> bool {
        let Self::Pocket { prism, depth } = self else {
            return false;
        };
        let is_same_depth = match (*depth, by) {
            (Depth::Blind(a), Depth::Blind(b)) => (a - b).abs() <= SAME,
            _ => *depth == by,
        };
        if !is_same_depth || !are_same(prism.plane, other.plane) {
            return false;
        }
        match both(&prism.drawing, &other.drawing) {
            Some(drawing) => {
                prism.drawing = Arc::new(drawing);
                true
            }
            None => false,
        }
    }
}

fn are_same(a: Plane, b: Plane) -> bool {
    let is_near = |a: V3, b: V3| (a - b).len() <= SAME;
    is_near(a.origin(), b.origin())
        && is_near(a.x().vector(), b.x().vector())
        && is_near(a.normal().vector(), b.normal().vector())
}

/// Two drawings that stay clear of each other as one
fn both(a: &Drawing, b: &Drawing) -> Option<Drawing> {
    let is_clear = |a: Bounds2, b: Bounds2| {
        a.high().x + APART < b.low().x
            || b.high().x + APART < a.low().x
            || a.high().y + APART < b.low().y
            || b.high().y + APART < a.low().y
    };
    let own = b.bounds();
    let others = a.profiles().iter().map(|own| own.loops()[0].bounds());
    others
        .into_iter()
        .all(|other| is_clear(other, own))
        .then(|| a.join(b).ok())
        .flatten()
}
