//! `PmResult`: which steps made the solid, in which state of it, and the box around the part and around each sketch
//!
//! The solid itself is not repeated here. The control part has the same lists for its nineteen steps, and every number
//! below follows from the design. Words that only have one value there are written as they are

use super::{
    bytes::{Id, Writer},
    class,
    design::Shown,
    graph::{Body, Graph, Operation, SketchId},
    part::NAMING,
    records::{Arena, CM, Drawn, LIST, MAP, Ref, record_head},
};

/// Marks the lists of the first record
const RESULT: u16 = 4;
/// First word of the first record. It has only been seen with this value
const FORM: u32 = 98;

/// Starts one of the lists of the first record
fn list(w: &mut Writer, count: usize, meaning: u32) {
    w.u16(RESULT).u16(0x3000).len(count);
    if count > 0 {
        w.u32(meaning);
    }
}

fn corners(w: &mut Writer, limits: [[f64; 3]; 2]) {
    for value in limits.iter().flatten() {
        w.f64(value / CM + 0.0);
    }
}

/// The box around the drawn curves of a sketch
fn around(graph: &Graph, of: SketchId) -> [[f64; 3]; 2] {
    let (sketch, z) = (&graph.sketches()[of.0], graph.level(of));
    let points = sketch.points.iter().map(|at| (*at, 0.0));
    let circles = sketch.circles.iter();
    let circles = circles.map(|it| (sketch.points[it.center.0], graph.mm(it.radius)));
    let start = [
        [f64::INFINITY, f64::INFINITY, z],
        [f64::NEG_INFINITY, f64::NEG_INFINITY, z],
    ];
    points
        .chain(circles)
        .fold(start, |[low, high], ([x, y], r)| {
            [
                [low[0].min(x - r), low[1].min(y - r), z],
                [high[0].max(x + r), high[1].max(y + r), z],
            ]
        })
}

/// Writes the results of a part
pub fn write(graph: &Graph, limits: [[f64; 3]; 2], shown: &Shown) -> Drawn {
    let mut arena = Arena::default();
    let [results, carrier, history] =
        [class::RESULTS, class::KERNEL, class::HISTORY].map(|class| arena.reserve(class));
    let features: Vec<_> = shown.features.iter().map(|it| it.operand.record).collect();

    let mut w = record_head(results);
    w.u32(FORM);
    list(&mut w, 1, 0x101);
    w.u32(carrier.number());
    list(&mut w, features.len(), 0);
    features.iter().for_each(|feature| {
        w.u32(*feature);
    });
    w.u32(1).u32(2);
    list(&mut w, 0, 0);
    corners(&mut w, limits);
    list(&mut w, features.len(), 0x102);
    for (feature, number) in graph.features().iter().zip(&features) {
        let adds = matches!(
            feature.operation,
            Operation::Extrude {
                body: Body::New(_) | Body::Join(_),
                ..
            }
        );
        w.u32(*number).u32(adds.into());
    }
    list(&mut w, shown.sketches.len(), 0x103);
    for (at, sketch) in shown.sketches.iter().enumerate() {
        w.u32(sketch.record).u16(1).u16(1);
        corners(&mut w, around(graph, SketchId(at)));
    }
    w.u32(0);
    list(&mut w, 0, 0);
    w.u16(MAP).u16(0x3000).u32(0);
    list(&mut w, 1, 0x104);
    w.u32(carrier.number()).u32(0);
    list(&mut w, features.len(), 0);
    features.iter().for_each(|feature| {
        w.u32(*feature);
    });
    w.u32(features.first().copied().unwrap_or(0));
    list(&mut w, 0, 0);
    w.u8(1);
    list(&mut w, 0, 0);
    w.u8(1);
    arena.set(results, w);

    let mut w = record_head(carrier);
    w.u32(0).u32(NAMING).u32(0).u8(1).i32(-1).u8(0);
    w.u32(history.stored()).len(2 * features.len());
    arena.set(carrier, w);
    stages(&mut arena, history, carrier, &features);
    arena.finish()
}

/// The states of the results. Each step has an empty one and then one with its mark, and their numbers are not those of
/// the solid
fn stages(arena: &mut Arena, history: Ref, carrier: Ref, features: &[u32]) {
    let older: Vec<_> = (1..=2 * features.len() as i32)
        .map(|state| (state, arena.reserve(class::STATE)))
        .collect();
    let current = arena.reserve(class::STATE);
    let mut w = record_head(history);
    w.u32(0).u32(carrier.stored());
    w.u16(LIST).u16(0x3000).len(older.len());
    if !older.is_empty() {
        w.len(older.len()).u32(0);
    }
    for (state, _) in &older {
        w.i32(*state);
    }
    w.u16(MAP).u16(0x3000).len(older.len()).u32(0).u32(0);
    for (state, record) in &older {
        w.i32(*state).u32(record.number());
    }
    w.u32(current.number());
    arena.set(history, w);

    let marked = features.iter().flat_map(|feature| [None, Some(*feature)]);
    let marked = marked.chain([None]);
    let states = older.into_iter().chain([(-1, current)]);
    for (index, ((state, record), feature)) in states.zip(marked).enumerate() {
        let marks = feature.map_or_else(Vec::new, |feature| {
            mark(arena, history, record, index == 1, feature)
        });
        let mut w = Writer::default();
        w.u32(history.stored()).i32(state);
        w.u16(LIST).u16(0x3000).len(marks.len());
        if !marks.is_empty() {
            w.len(marks.len()).u32(0);
        }
        for mark in marks {
            w.u32(mark.number());
        }
        arena.set(record, w);
    }
}

/// What came to be in a state. The first step has all seven kinds, and each later one only the last
fn mark(arena: &mut Arena, history: Ref, state: Ref, is_first: bool, feature: u32) -> Vec<Ref> {
    type Rest = fn(&mut Writer, u32);
    const KINDS: [(Id, u32, Rest); 7] = [
        (class::MARKS[0], 0x1004, |w, _| {
            w.u8(0).u8(1);
        }),
        (class::MARKS[1], 0x4004, |w, _| {
            w.u8(0).u8(1);
        }),
        (class::MARKS[2], 0x0100_0004, |w, _| {
            w.u8(0).u8(1);
        }),
        (class::MARKS[3], 0x2004, |w, _| {
            w.u32(2);
        }),
        (class::STEP_MARK, 0x8004, |w, feature| {
            w.u32(2).u32(feature);
        }),
        (class::MARKS[4], 0x0080_0004, |w, feature| {
            w.u32(2).u32(0).u32(feature);
        }),
        (class::MARKS[5], 0x0008_0004, |w, _| {
            w.u32(2).u8(0).u8(1);
        }),
    ];
    let wanted = KINDS
        .iter()
        .filter(|kind| is_first || kind.0 == class::STEP_MARK);
    wanted
        .map(|(class, code, rest)| {
            let at = arena.reserve(*class);
            let mut w = Writer::default();
            w.u32(history.stored()).u32(state.number()).u32(*code);
            // the first record holds what these belong to
            w.u32(1 | 1 << 31);
            rest(&mut w, feature);
            arena.set(at, w);
            at
        })
        .collect()
}
