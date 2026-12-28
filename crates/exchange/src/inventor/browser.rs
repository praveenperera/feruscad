//! `PmBRx`: the tree that the user sees next to the part
//!
//! Each node leads to a record of the design through an outside reference, and has the number of that reference as its
//! own. The layout was read from the nodes of the control part. What a number is for is only known where its name says so,
//! and the nodes of the notebook and of the views are left out

use super::{
    bytes::{Id, Writer},
    class,
    design::{Operand, Shown},
    graph::Graph,
    origin::Item,
    records::{Arena, Drawn, Foreign, LIST, MAP, Ref, record_head, refs},
};

/// Name of the tree that a part starts with
const TREE: &str = "PmDefault";
/// Marks the list of nodes by number
pub const NUMBERED: u16 = 7;
const HIDDEN: u32 = 0x0400;
const ORIGIN: u32 = 0x0200;
const DRAWN: u32 = 0x4004;
const WORK: u32 = 4;

/// The tree while nodes are added
struct Tree {
    arena: Arena,
    /// Place of the segment with the design
    design: usize,
    /// All nodes by their numbers. The folder of a pattern goes by the pattern
    nodes: Vec<(u32, Ref)>,
    /// The next number for a node that leads to no record of the design
    spare: u32,
}

/// What a node starts with
#[derive(Clone, Copy)]
struct Head<'a> {
    name: &'a str,
    flags: u32,
    /// Which of its kind it is. Sketches and the marker at the end have no such number
    nth: Option<u32>,
    children: &'a [Ref],
    /// Whether it is no folder of bodies
    plain: bool,
}

impl Tree {
    /// Writes a node for a record of the design
    fn node(
        &mut self,
        class: Id,
        operand: Operand,
        head: &Head<'_>,
        tail: impl FnOnce(&mut Writer),
    ) -> Ref {
        let at = self.arena.reserve(class);
        let mut w = Writer::default();
        self.fields(&mut w, at, operand, head);
        tail(&mut w);
        self.arena.set(at, w);
        at
    }

    fn fields(&mut self, w: &mut Writer, at: Ref, operand: Operand, head: &Head<'_>) {
        let number = self.arena.outside(Foreign {
            segment: self.design,
            record: operand.record,
            class: operand.class,
            holder: class::NODES,
        });
        self.nodes.push((number, at));
        w.text(head.name).u32(head.flags);
        match head.nth {
            Some(nth) => w.u8(1).u32(nth).u16(0),
            None => w.u8(0).u32(0),
        };
        // the root has one byte more, which its own code puts here
        if at.number() == ROOT {
            w.u8(0);
        }
        w.u16(at.number() as u16);
        refs(w, LIST, head.children);
        w.u32(number).u32(0).u32(head.plain.into());
        shared(w, number);
    }
}

/// What all nodes have after their own numbers
fn shared(w: &mut Writer, number: u32) {
    w.u8(0).u32(1).u32(0).u32(0).u8(0);
    w.u32(number).u32(0).u8(0);
}

/// The root is reserved right after the four records around the tree
const ROOT: u32 = 5;

/// Writes the tree of a part
pub fn write(graph: &Graph, shown: &Shown, design: usize) -> Drawn {
    let mut arena = Arena::default();
    let [tree, nodes, open, owner, root] = [
        class::TREE,
        class::NODES,
        class::OPEN_NODES,
        class::TREE_OWNER,
        class::TREE_ROOT,
    ]
    .map(|class| arena.reserve(class));
    let mut t = Tree {
        arena,
        design,
        nodes: vec![],
        // after the nodes of all steps and sketches, and the thirteen that every part has
        spare: (graph.features().len() + shown.sketches.len()) as u32 + 14,
    };
    let mut kinds: Vec<(Id, u32)> = vec![];
    let mut history = vec![];
    for (feature, own) in graph.features().iter().zip(&shown.features) {
        let sketch = feature.operation.sketch().map(|sketch| {
            let head = Head {
                name: &graph.sketches()[sketch.0].name,
                flags: DRAWN,
                nth: None,
                children: &[],
                plain: true,
            };
            t.node(class::SKETCH_NODE, shown.sketches[sketch.0], &head, |_| {})
        });
        let kind = own.kind;
        let nth = kinds.iter().filter(|(other, _)| *other == kind).count() as u32 + 1;
        kinds.push((kind, nth));
        let children: Vec<_> = sketch.into_iter().collect();
        let head = Head {
            name: &feature.name,
            flags: 0,
            nth: Some(nth),
            children: &children,
            plain: true,
        };
        let tail = |w: &mut Writer| {
            w.put(&kind.0).u32(0).u32(0).i32(-1);
        };
        history.push(t.node(class::FEATURE_NODE, own.operand, &head, tail));
    }
    let folder = |flags, children| Head {
        name: "",
        flags,
        nth: None,
        children,
        plain: false,
    };
    let solid = Head {
        name: if history.is_empty() {
            "Imported solid"
        } else {
            "Solid1"
        },
        flags: HIDDEN,
        nth: Some(1),
        children: &history,
        plain: false,
    };
    let solid = [t.node(class::BODY_NODE, shown.body, &solid, |w| {
        w.u32(2).u32(0).u32(1);
    })];
    let [solids, surfaces] = shown.bodies;
    let solids = t.node(class::BODIES_NODE, solids, &folder(HIDDEN, &solid), |_| {});
    let surfaces = t.node(class::BODIES_NODE, surfaces, &folder(ORIGIN, &[]), |_| {});
    let items = Item::ALL.iter().zip(&shown.origin).map(|(item, own)| {
        let head = Head {
            name: item.name(),
            flags: WORK,
            nth: Some(0),
            children: &[],
            plain: true,
        };
        t.node(class::WORK_NODE, *own, &head, |w| {
            w.u32(item.kind()).u32(0).u32(0).u8(0);
        })
    });
    let items: Vec<_> = items.collect();
    let origin = Head {
        name: "Origin",
        flags: ORIGIN,
        nth: Some(0),
        children: &items,
        plain: true,
    };
    let origin = t.node(class::FOLDER_NODE, shown.folder, &origin, |_| {});
    let marker = Head {
        name: "",
        flags: 0,
        nth: None,
        children: &[],
        plain: true,
    };
    let end = t.node(class::END_NODE, shown.end, &marker, |_| {});

    let all = [vec![solids, surfaces, origin], history, vec![end]].concat();
    let mut w = Writer::default();
    w.u32(end.number());
    let head = Head {
        children: &all,
        ..marker
    };
    t.fields(&mut w, root, shown.root, &head);
    t.arena.set(root, w);

    let count = t.nodes.len();
    let mut w = record_head(tree);
    refs(&mut w, LIST, &[owner]);
    w.text(TREE).u32(t.spare);
    t.arena.set(tree, w);
    let mut w = record_head(nodes);
    w.u16(NUMBERED).u16(0x3000).len(count).u32(0).u32(0);
    for (number, node) in &t.nodes {
        w.u32(*number).u32(node.stored());
    }
    t.arena.set(nodes, w);
    let mut w = record_head(open);
    w.u16(MAP).u16(0x3000).u32(0).u8(1);
    t.arena.set(open, w);
    let mut w = record_head(owner);
    w.u32(tree.stored()).u32(root.stored()).text(TREE);
    w.u16(4).u16(0x3000).u32(0).u32(0).u16(0);
    t.arena.set(owner, w);
    t.arena.finish()
}
