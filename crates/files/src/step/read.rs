//! Reads STEP files of other programs

mod book;
mod colors;
mod curves;
mod drawing;
mod fault;
mod frame;
mod groups;
mod links;
mod loose;
mod model;
mod scan;
mod splines;
mod surfaces;
mod tree;
mod units;

use std::collections::HashMap;
use std::sync::Mutex;

use feruscad_kernel::{Bounds, Tolerance, TrimmedBody, TrimmedErrorKind, in_parallel};

pub use fault::StepFault;
pub use model::{
    Incomplete, LostBody, ReadBody, ReferenceKind, StepBody, StepCopy, StepMissing, StepModel,
    StepReference, StepRepair, StepShape, WholeStep,
};

use crate::error::{ImportError, ImportErrorKind::Empty};
use book::Book;
use colors::FacePaint;
use drawing::{Drawing, Drawn};
use tree::{Contents, Leaf};

/// The farthest that an edge may be from the surface of a face beside it, in mm
///
/// In the bodies of makers that were looked at, edges miss by less than 0.00001 mm, or by far more
/// when a corner is wrong. The corners of the solid lie on the edges, so more would bend its faces
pub const MOST_EDGE_GAP: f64 = 0.05;

/// Corners of a file that are this close are one, in mm, when its faces do not hang together
/// otherwise
const SEW: f64 = 1e-5;

// bound both the drawings waiting for triangulation and the solids being built at once
const BATCH: usize = if cfg!(target_arch = "wasm32") { 1 } else { 4 };

/// Reads a STEP file: AP203, AP214 and AP242, in any unit
///
/// Reads bodies with flat, cylindrical, conical, spherical, ring and spline faces, and with those
/// that a circle, an ellipse or a spline leaves behind when it is turned or pulled. With them come
/// the assembly, names, body colors and face overrides. [`StepShape::lost_face_colors`] counts
/// face styles that could not be applied. A plain face keeps its exact surface, so a
/// bore of 22 mm is 22 mm wide for everything that measures. A body with any other face is listed
/// with a [`StepFault`], and points and lines beside the bodies are [`StepReference`]s
///
/// The reader takes records in file order and builds up to four independent bodies at a time on
/// native targets. WebAssembly builds one at a time. Both return bodies and faults in assembly order
///
/// Fails when the file itself is damaged, and with [`Empty`] when it has no body
pub fn read_step(data: &[u8], tolerance: Tolerance) -> Result<StepModel, ImportError> {
    let book = Book::read(data)?;
    let Contents { leaves, references } = book.contents()?;
    if leaves.is_empty() {
        return Err(Empty.into());
    }
    let colors = book.colors();
    let mut models: HashMap<_, Vec<usize>> = HashMap::new();
    let mut bodies = Vec::with_capacity(leaves.len());
    // reading consumes the book's shared limits in file order
    let mut pending = leaves.into_iter().enumerate().map(|(i, leaf)| {
        if let Some(model) = leaf.model {
            models.entry(model).or_default().push(i);
        }
        let drawn = leaf
            .units
            .map(|units| Drawing::of(&book, leaf.id, units, &colors))
            .ok_or_else(|| StepFault::Damaged(book.no_unit(leaf.id)));
        Pending { leaf, drawn }
    });
    let mut batch = Vec::with_capacity(BATCH);
    while pending.len() > 0 {
        batch.extend(
            pending
                .by_ref()
                .take(BATCH)
                .map(|item| Mutex::new(Some(item))),
        );
        bodies.extend(in_parallel(&batch, |slot| {
            // in_parallel borrows its input, but sewing takes ownership of the drawing
            let item = slot.lock().unwrap().take().expect("one worker per body");
            item.finish(tolerance)
        }));
        batch.clear();
    }
    // one surface of a model inside another one is a hollow or a body of its own, and nothing tells
    // which
    for shells in models.values() {
        for i in nested(shells, &bodies) {
            bodies[i].shape = Err(StepFault::Nested);
        }
    }
    let unit = bodies[0]
        .unit
        .filter(|&scale| bodies.iter().all(|b| b.unit == Some(scale)));
    Ok(StepModel {
        bodies,
        references,
        unit,
    })
}

/// The bodies that lie in another one of the same model, or around one
fn nested(shells: &[usize], bodies: &[StepBody]) -> Vec<usize> {
    let span = |&i: &usize| Some((i, bodies[i].span?));
    let mut boxes: Vec<(usize, Bounds)> = shells.iter().filter_map(span).collect();
    boxes.sort_by(|(_, a), (_, b)| a.low.x.total_cmp(&b.low.x));
    let mut out = Vec::new();
    for (at, &(i, a)) in boxes.iter().enumerate() {
        // a box that starts behind the end of this one is neither in it nor around it
        let near = boxes[at + 1..]
            .iter()
            .take_while(|(_, b)| b.low.x <= a.high.x);
        for &(j, b) in near {
            if a.holds(b) || b.holds(a) {
                out.extend([i, j]);
            }
        }
    }
    out
}

/// A body that needs no further access to the book
struct Pending {
    leaf: Leaf,
    drawn: Result<Drawn, StepFault>,
}

impl Pending {
    fn finish(self, tolerance: Tolerance) -> StepBody {
        let leaf = self.leaf;
        let span = self.drawn.as_ref().ok().and_then(|d| d.span);
        let shape = self
            .drawn
            .and_then(|drawn| match leaf.fault.or(drawn.fault) {
                Some(fault) => Err(fault),
                None => solid_of(drawn.body, tolerance, drawn.paint),
            });
        StepBody {
            unit: leaf.units.map(|u| u.scale),
            name: leaf.name,
            definition: leaf.definition,
            copies: leaf.copies,
            unplaced: leaf.unplaced,
            shape,
            span,
        }
    }
}

fn solid_of(
    mut body: TrimmedBody,
    tolerance: Tolerance,
    paint: FacePaint,
) -> Result<StepShape, StepFault> {
    use TrimmedErrorKind::{BrokenOutline, OpenEdge};
    let mut repair = StepRepair::None;
    let mut off = body.off(tolerance);
    // some files give each face its own corners and edges
    if off.is_err_and(|e| matches!(e.kind, OpenEdge | BrokenOutline { .. })) {
        repair = StepRepair::Sewn;
        body = body.sewn(SEW);
        off = body.off(tolerance);
    }
    // and some have a face whose outline runs against all its neighbors
    if off.is_err_and(|e| e.kind == OpenEdge) {
        repair = StepRepair::SewnAndReoriented;
        body = body.with_outlines_agreeing();
        off = body.off(tolerance);
    }
    let off = off.map_err(StepFault::Broken)?;
    if off > MOST_EDGE_GAP {
        return Err(StepFault::Apart { gap: off });
    }
    let (painted, lost_face_colors) = paint.apply(&body, tolerance).map_err(StepFault::Broken)?;
    Ok(StepShape {
        painted,
        lost_face_colors,
        off,
        repair,
    })
}
