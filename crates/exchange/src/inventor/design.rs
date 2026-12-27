//! Design links for a single imported solid with no feature tree
use super::{
    bytes::{Id, Writer},
    class,
    origin::{self, Item},
    records::{Arena, Drawn, Foreign, LIST, Records, Ref, record_head, refs},
};

/// The finished design records, and what other segments need to know of them
pub struct Design {
    /// Records of the design segment
    pub drawn: Drawn,
    /// Number that the body record goes by in the solid's segment
    pub body_source: u32,
    /// What the browser shows
    pub shown: Shown,
}

/// A record by its own number and its class, as other segments name it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Operand {
    /// Its own number
    pub record: u32,
    /// Its class
    pub class: Id,
}

/// The records of the design that the browser shows
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The record above all others
    pub root: Operand,
    /// The end of the history
    pub end: Operand,
    /// The solid
    pub body: Operand,
    /// The folders of solid bodies and of surfaces
    pub bodies: [Operand; 2],
    /// The folder of the origin
    pub folder: Operand,
    /// All in that folder
    pub origin: [Operand; 7],
}

pub fn write(document: Id, brep_segment: &str, solid: Foreign) -> Design {
    let mut arena = Arena::default();
    let [root, root_label, table, body] =
        [class::ROOT, class::LABEL, class::TABLE, class::BODY].map(|class| arena.reserve(class));
    let names = arena.reserve(class::NAME_TABLE);
    let mut w = record_head(names);
    w.u32(0).u32(0).u32(0);
    arena.set(names, w);
    let mut out = Records::new(arena, table);
    let bodies = [
        ("Solid Bodies", 0, vec![body]),
        ("Surface Bodies", 1, vec![]),
    ];
    let bodies = bodies.map(|(name, kind, items)| {
        group(&mut out, class::BODY_GROUP, name, &items, |w| {
            w.u16(kind);
        })
    });
    let origin = origin::write(&mut out);
    let folder = group(&mut out, class::GROUP, "Origin", &origin, |_| {});

    let mut history = [bodies.to_vec(), vec![folder]].concat();
    let (end, end_label) = (
        out.arena.reserve(class::END),
        out.arena.reserve(class::LABEL),
    );
    let mut w = out.head(end, end_label, 0x2200);
    w.i32(-1);
    out.arena.set(end, w);
    out.label(end_label, end, &[], "", None);
    history.push(end);
    out.label(root_label, root, &history, "", None);

    let mut w = out.head(body, Ref::NULL, 0x0003_0200);
    // an entry of the metadata leads to the body in the segment of the solid
    let solid = out.arena.outside(solid);
    w.i32(-1).i32(-1).u32(solid);
    out.arena.set(body, w);

    let mut w = Writer::default();
    w.u32(0)
        .u16(root.number() as u16)
        .u32(root_label.stored())
        .u32(0x40)
        .put(&document.0)
        .text("FerusCAD");
    refs(&mut w, LIST, &[]);
    for value in 0..15 {
        w.u32(match value {
            3 | 9 => table.stored(),
            4 => names.stored(),
            14 => body.stored(),
            _ => 0,
        });
    }
    w.text(brep_segment).f64(1.0).u32(0);
    out.arena.set(root, w);
    let operand = |class| {
        move |at: Ref| Operand {
            record: at.number(),
            class,
        }
    };
    let shown = Shown {
        root: operand(class::ROOT)(root),
        end: operand(class::END)(end),
        body: operand(class::BODY)(body),
        bodies: bodies.map(operand(class::BODY_GROUP)),
        folder: operand(class::GROUP)(folder),
        origin: std::array::from_fn(|at| operand(Item::ALL[at].class())(origin[at])),
    };
    Design {
        shown,
        drawn: out.finish(root),
        body_source: body.number(),
    }
}

fn group(
    out: &mut Records,
    class: Id,
    name: &str,
    items: &[Ref],
    rest: impl FnOnce(&mut Writer),
) -> Ref {
    let [at, label] = [class, class::LABEL].map(|class| out.arena.reserve(class));
    let mut w = out.head(at, label, 0x200);
    rest(&mut w);
    out.arena.set(at, w);
    out.label(label, at, items, name, None);
    at
}
