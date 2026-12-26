//! Turns a feature graph into the design records of a part, in the layout of segment version 25 (Inventor 2021)
//!
//! Only records and fields that public notes describe are written. A reference to a class that nobody has described
//! stays null, and [`crate::part`] lists what is missing for that reason

use std::f64::consts::PI;

use crate::{
    assembly::matrix,
    bytes::{Id, Writer},
    class,
    graph::{Feature, Graph, Operation, ParameterId, PointId, Relation, Sketch, SweptEdge},
    records::{ARRAY, Amount, Arena, CM, LIST, MAP, Records, Ref, record_head, refs},
    solid,
};

const EXTRUSION: Id = Id::hex("3111a90cd0118b83000819b00524dc09");
const HOLE: Id = Id::hex("1a7d751fd2119c54a00020803603c8c9");
const FILLET: Id = Id::hex("dc15f7f1d1114205000830b00524dc09");

/// Version of the edge names, which the kernel streams repeat
pub const NAMING: u32 = 43;
/// Number of the only body
pub const BODY_KEY: i32 = 1;

/// The finished design records, and what other segments need to know of them
pub struct Design {
    /// Records of the design segment
    pub records: Vec<(Id, Vec<u8>)>,
    /// Number that the body record goes by in the solid's segment
    pub body_source: u32,
}

/// Writes all records of a graph
pub fn write(graph: &Graph, document: Id, brep_segment: &str) -> Design {
    let mut arena = Arena::default();
    let [root, root_label, table, body] =
        [class::ROOT, class::LABEL, class::TABLE, class::BODY].map(|class| arena.reserve(class));
    let out = Records::new(arena, table);
    let mut d = Drafter {
        graph,
        out,
        body,
        sketches: Vec::new(),
        extrusions: Vec::new(),
    };

    for parameter in graph.parameters() {
        d.out
            .parameter(&parameter.name, Amount::Length(parameter.value.mm()));
    }
    for sketch in graph.sketches() {
        let placed = d.sketch(sketch);
        d.sketches.push(placed);
    }
    let mut history = Vec::new();
    for feature in graph.features() {
        let (sketch, at) = d.feature(feature);
        history.extend(sketch);
        history.push(at);
    }
    let (end, end_label) = (
        d.out.arena.reserve(class::END),
        d.out.arena.reserve(class::LABEL),
    );
    let mut w = d.out.head(end, end_label, 0x2200);
    w.i32(-1);
    d.out.arena.set(end, w);
    d.out.label(end_label, end, &[], "", None);
    history.push(end);
    d.out.label(root_label, root, &history, "", None);

    let mut w = d.out.head(body, Ref::NULL, 0x0003_0200);
    // the first external entry of the metadata, which leads to the body in the segment of the solid
    w.i32(-1).i32(-1).u32(1);
    d.out.arena.set(body, w);

    let mut w = Writer::default();
    w.u32(0)
        .u16(root.number() as u16)
        .u32(root_label.stored())
        .u32(0x40)
        .put(&document.0)
        .text("FerusCAD trial");
    refs(&mut w, LIST, &[]);
    for value in 0..15 {
        w.u32(match value {
            3 | 9 => table.stored(),
            14 => body.stored(),
            _ => 0,
        });
    }
    w.text(brep_segment).f64(1.0).u32(0);
    d.out.arena.set(root, w);
    Design {
        records: d.out.finish(root),
        body_source: body.number(),
    }
}

struct Placed {
    sketch: Ref,
    transform: Ref,
    direction: Ref,
    points: Vec<Ref>,
    /// Numbers of the lines that the outline in the kernel repeats
    line_names: Vec<i32>,
}

struct Drafter<'a> {
    graph: &'a Graph,
    out: Records,
    body: Ref,
    sketches: Vec<Placed>,
    /// Record of each feature by its place in the history
    extrusions: Vec<Ref>,
}

impl Drafter<'_> {
    fn sketch(&mut self, sketch: &Sketch) -> Placed {
        let [transform, direction] = [
            self.out.add(class::TRANSFORM, 0x0102_0200, |w| {
                matrix(w, [0.0, 0.0, sketch.z])
            }),
            self.out.add(class::DIRECTION, 0x0002_0200, |w| {
                w.u32(0).f64(0.0).u32(0).f64(0.0).f64(0.0).f64(1.0);
            }),
        ];
        let (at, label) = (
            self.out.arena.reserve(class::SKETCH),
            self.out.arena.reserve(class::LABEL),
        );
        let points: Vec<_> = sketch
            .points
            .iter()
            .map(|_| self.out.arena.reserve(class::POINT))
            .collect();
        let lines: Vec<_> = sketch
            .lines
            .iter()
            .map(|_| self.out.arena.reserve(class::LINE))
            .collect();
        let mut name = 0;
        for (index, [x, y]) in sketch.points.iter().enumerate() {
            let link = self.entity_link(points[index], &mut name, 1);
            let ends = |line: &(PointId, PointId)| line.0.0 == index || line.1.0 == index;
            let ends: Vec<_> = sketch
                .lines
                .iter()
                .zip(&lines)
                .filter(|(line, _)| ends(line))
                .map(|(_, at)| *at)
                .collect();
            let mut w = self.out.head(points[index], link, 0x0003_0202);
            w.i32(-1)
                .i32(-1)
                .u32(0)
                .u32(at.stored())
                .f64(x / CM)
                .f64(y / CM);
            refs(&mut w, LIST, &ends);
            // no centre of anything, then a state and two more lists that are empty in simple sketches
            refs(&mut w, LIST, &[]);
            w.u32(0);
            refs(&mut w, LIST, &[]);
            refs(&mut w, LIST, &[]);
            self.out.arena.set(points[index], w);
        }
        let mut line_names = Vec::new();
        for (index, (from, to)) in sketch.lines.iter().enumerate() {
            let link = self.entity_link(lines[index], &mut name, 2);
            line_names.push(name);
            let ([x0, y0], [x1, y1]) = (sketch.points[from.0], sketch.points[to.0]);
            let length = (x1 - x0).hypot(y1 - y0);
            let mut w = self.out.head(lines[index], link, 0x0002_0202);
            w.i32(-1).i32(-1).u32(0).u32(at.stored());
            refs(&mut w, LIST, &[points[from.0], points[to.0]]);
            w.u32(1).u32(0);
            refs(&mut w, LIST, &[]);
            refs(&mut w, LIST, &[]);
            w.f64((x0 + x1) / 2.0 / CM)
                .f64((y0 + y1) / 2.0 / CM)
                .f64((x1 - x0) / length)
                .f64((y1 - y0) / length);
            self.out.arena.set(lines[index], w);
        }
        let relations: Vec<_> = sketch
            .relations
            .iter()
            .map(|relation| self.relation(*relation, &points, &lines))
            .collect();
        let mut w = self.out.head(at, label, 0x0002_4000);
        w.i32(-1).len(points.len());
        refs(&mut w, ARRAY, &[points.clone(), lines, relations].concat());
        w.u32(transform.stored())
            .u32(direction.stored())
            .u32(0)
            .u32(0);
        refs(&mut w, LIST, &[]);
        self.out.arena.set(at, w);
        self.out.label(label, at, &[], &sketch.name, None);
        Placed {
            sketch: at,
            transform,
            direction,
            points,
            line_names,
        }
    }

    fn entity_link(&mut self, owner: Ref, name: &mut i32, kind: u32) -> Ref {
        *name += 1;
        let at = self.out.arena.reserve(class::ENTITY_LINK);
        let mut w = record_head(at);
        w.u32(0)
            .u32(0)
            .u32(owner.stored())
            .u32(0)
            .u32(0)
            .u32(0)
            .i32(*name)
            .u32(kind);
        self.out.arena.set(at, w);
        at
    }

    fn relation(&mut self, relation: Relation, points: &[Ref], lines: &[Ref]) -> Ref {
        let class = match relation {
            Relation::Fixed(_) => class::FIX,
            Relation::Coincident(..) => class::COINCIDENT,
            Relation::Horizontal(_) => class::HORIZONTAL,
            Relation::Vertical(_) => class::VERTICAL,
            Relation::Distance(..) => class::DISTANCE,
            Relation::Across(..) => class::ACROSS,
            Relation::Up(..) => class::UP,
        };
        let at = self.out.arena.reserve(class);
        let point = |id: PointId| points[id.0].stored();
        let driven = match relation {
            Relation::Distance(.., by) => self.out.given(by.0),
            _ => Ref::NULL,
        };
        let mut w = self.out.head(at, Ref::NULL, 0x0042_0800);
        w.i32(-1).u32(0);
        // hints for the solver, which are optional
        for _ in 0..2 {
            w.u16(MAP).u16(0x3000).u32(0);
        }
        w.u32(driven.stored());
        match relation {
            Relation::Fixed(a) => {
                w.u32(point(a));
            }
            Relation::Coincident(a, b) => {
                w.u32(point(a)).u32(point(b));
            }
            Relation::Horizontal(line) | Relation::Vertical(line) => {
                w.u32(lines[line.0].stored()).u8(0);
            }
            Relation::Distance(a, b, _) => {
                w.u32(0).u32(point(a)).u32(point(b));
                for value in [0.0, 0.0, f64::MAX, 0.0, f64::MAX, 0.0] {
                    w.f64(value);
                }
            }
            Relation::Across(a, b, by) | Relation::Up(a, b, by) => {
                w.u32(point(a))
                    .u32(point(b))
                    .u32(self.out.given(by.0).stored())
                    .u32(0)
                    .u32(0)
                    .u32(0)
                    .u32(0);
            }
        }
        self.out.arena.set(at, w);
        at
    }

    /// Writes a feature and tells which sketch it consumes
    fn feature(&mut self, feature: &Feature) -> (Option<Ref>, Ref) {
        let (at, label) = (
            self.out.arena.reserve(class::FEATURE),
            self.out.arena.reserve(class::LABEL),
        );
        self.extrusions.push(at);
        let (kind, outline, sketch, slots) = match &feature.operation {
            Operation::Extrude { sketch, length } => (
                EXTRUSION,
                0,
                Some(self.sketches[sketch.0].sketch),
                self.extrusion(sketch.0, *length),
            ),
            Operation::Hole {
                sketch,
                center,
                diameter,
            } => (
                HOLE,
                3,
                Some(self.sketches[sketch.0].sketch),
                self.hole(sketch.0, *center, *diameter),
            ),
            Operation::Fillet { edges, radius } => (FILLET, 1, None, self.fillet(edges, *radius)),
        };
        let mut w = self.out.head(at, label, 0x6200);
        w.i32(-1).u32(outline);
        refs(&mut w, LIST, &slots);
        w.u32(0);
        self.out.arena.set(at, w);
        self.out
            .label(label, at, sketch.as_slice(), &feature.name, Some(kind));
        (sketch, at)
    }

    fn shown_dimensions(&mut self, parameters: &[Ref]) -> Ref {
        let shown: Vec<_> = parameters
            .iter()
            .map(|parameter| {
                let at = self.out.arena.reserve(class::FEATURE_DIMENSION);
                let mut w = Writer::default();
                w.u32(3).u16(at.number() as u16);
                refs(&mut w, LIST, &[]);
                w.put(&[0; 5]).u32(parameter.stored());
                self.out.arena.set(at, w);
                at
            })
            .collect();
        self.out
            .add(class::FEATURE_DIMENSIONS, 0x200, |w| refs(w, LIST, &shown))
    }

    fn result(&mut self) -> Ref {
        let body = self.body;
        self.out.add(class::BODIES, 0, |w| refs(w, LIST, &[body]))
    }

    fn extrusion(&mut self, sketch: usize, length: ParameterId) -> Vec<Ref> {
        let drawn = &self.graph.sketches()[sketch];
        let corners: Vec<_> = drawn
            .lines
            .iter()
            .map(|line| drawn.points[line.0.0])
            .collect();
        let key = 2 + sketch as i32;
        let stream = solid::wire_stream(
            &corners,
            key,
            &self.sketches[sketch].line_names,
            NAMING as i32,
        );
        let kernel = self.out.arena.reserve(class::KERNEL);
        self.out.arena.set(kernel, carrier(kernel, &stream));

        let (profile, link) = (
            self.out.arena.reserve(class::PROFILE),
            self.out.arena.reserve(class::KERNEL_LINK),
        );
        // the highest bit says that a region starts here
        let mut w = self.out.head(profile, Ref::NULL, 0xa100_4200);
        w.i32(-1).i32(-1).u32(link.stored()).u8(0);
        self.out.arena.set(profile, w);
        let mut w = record_head(link);
        w.u32(profile.number())
            .u8(0)
            .u32(kernel.stored())
            .i32(key)
            .u32(NAMING);
        self.out.arena.set(link, w);

        let length = self.out.given(length.0);
        let taper = self.out.implied(Amount::Angle(0.0));
        let patch = self
            .out
            .add(class::PATCH, 0x200, |w| refs(w, LIST, &[profile]));
        let mut slots = vec![Ref::NULL; 31];
        slots[0] = self.out.choice(class::PART_OPERATION, 5, 1);
        slots[1] = patch;
        slots[2] = self.sketches[sketch].direction;
        slots[3] = self.out.flag(false);
        slots[4] = length;
        slots[5] = taper;
        slots[6] = self.out.choice(class::EXTENT, 12, 1);
        slots[7] = self.out.flag(false);
        slots[15] = self.shown_dimensions(&[length, taper]);
        slots[20] = self.out.flag(false);
        slots[21] = self.out.choice(class::EXTRUSION_CHOICE, 4, 0);
        slots[22] = self.out.flag(true);
        slots[23] = patch;
        slots[26] = self.result();
        slots
    }

    fn hole(&mut self, sketch: usize, center: PointId, diameter: ParameterId) -> Vec<Ref> {
        let center = self.sketches[sketch].points[center.0];
        let diameter = self.out.given(diameter.0);
        let mut slots = vec![Ref::NULL; 28];
        slots[0] = self.out.choice(class::HOLE_FORM, 3, 0);
        slots[1] = diameter;
        // sizes of recesses and of the drill point, which a plain hole keeps although it has none
        slots[2] = self.out.implied(Amount::Length(10.0));
        slots[3] = self.out.implied(Amount::Length(15.0));
        slots[4] = self.out.implied(Amount::Length(2.0));
        slots[5] = self.out.implied(Amount::Angle(PI / 2.0));
        slots[6] = self.out.implied(Amount::Angle(118.0_f64.to_radians()));
        slots[7] = self
            .out
            .add(class::CENTERS, 0x200, |w| refs(w, LIST, &[center]));
        slots[8] = self.sketches[sketch].transform;
        slots[9] = self.out.choice(class::EXTENT, 12, 5);
        slots[16] = self.sketches[sketch].direction;
        slots[17] = self.out.flag(false);
        slots[19] = self.shown_dimensions(&[diameter]);
        slots[24] = self.result();
        slots
    }

    fn fillet(&mut self, edges: &[SweptEdge], radius: ParameterId) -> Vec<Ref> {
        let radius = self.out.given(radius.0);
        let items: Vec<_> = edges
            .iter()
            .enumerate()
            .map(|(index, edge)| {
                let (item, name) = (
                    self.out.arena.reserve(class::EDGE),
                    self.out.arena.reserve(class::EDGE_NAME),
                );
                let mut w = self.out.head(item, Ref::NULL, 0);
                w.i32(-1)
                    .i32(-1)
                    .u16(LIST)
                    .u16(0x3000)
                    .u32(1)
                    .u32(1)
                    .u32(0)
                    .u32(name.number())
                    .i32(-1)
                    .u32(0);
                self.out.arena.set(item, w);
                let mut w = self.out.head(name, Ref::NULL, 0x200);
                w.i32(-1)
                    .u8(1)
                    .u8(5)
                    .u32(self.body.stored())
                    .u32(self.body.number())
                    .u32(0)
                    .u32(self.body.number());
                w.u16(ARRAY)
                    .u16(0x3000)
                    .u32(1)
                    .u32(0)
                    .u32(self.extrusions[edge.feature.0].number());
                w.u16(ARRAY)
                    .u16(0x3000)
                    .u32(0)
                    .u8(0)
                    .u32(item.stored())
                    .u32(0)
                    .len(index + 1);
                self.out.arena.set(name, w);
                item
            })
            .collect();
        let edges = self.out.arena.reserve(class::EDGES);
        let mut w = self.out.head(edges, Ref::NULL, 0);
        w.i32(4).i32(-1);
        refs(&mut w, LIST, &items);
        self.out.arena.set(edges, w);
        let choice = self.out.add(class::EDGE_CHOICE, 0x0002_0200, |w| {
            w.u32(4).u32(0);
        });
        let smooth = self.out.flag(false);
        let set = self.out.add(class::EDGE_SET, 0, |w| {
            w.u32(edges.stored())
                .u32(radius.stored())
                .u32(choice.stored())
                .u32(smooth.stored())
                .u32(0);
        });
        let mut slots = vec![Ref::NULL; 17];
        slots[0] = self.out.add(class::EDGE_SETS, 0, |w| refs(w, LIST, &[set]));
        for slot in &mut slots[2..=5] {
            *slot = self.out.flag(true);
        }
        slots[7] = self.shown_dimensions(&[radius]);
        slots[8] = self.out.flag(false);
        slots[11] = self.out.choice(class::FILLET_FORM, 2, 0);
        slots[15] = self.result();
        slots
    }
}

/// A kernel stream in the envelope of its record
pub fn carrier(at: Ref, stream: &[u8]) -> Writer {
    let mut w = record_head(at);
    w.u32(0)
        .u32(NAMING)
        .put(stream)
        .u32(at.stored())
        .u8(1)
        .i32(-1)
        .u8(0)
        .u32(0)
        .u32(u32::MAX);
    w
}
