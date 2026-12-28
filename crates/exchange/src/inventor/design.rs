//! Turns a feature graph into the design records of a part, in the layout of segment version 25 (Inventor 2021)

use std::f64::consts::{FRAC_PI_4, PI};

use eyre::Result;

use super::{
    bytes::{Id, Writer},
    class,
    graph::{
        Body, CircleId, Feature, FeatureId, Graph, LineId, Operation, PointId, Reach, Region,
        Relation, Ring, Sketch, SketchId, SweptEdge, Travel,
    },
    kernel::{self, Chosen, Sources},
    names::{Names, numbers},
    origin::{self, Item},
    parameters::ParameterId,
    part::NAMING,
    records::{
        ARRAY, Amount, Arena, CM, Drawn, Foreign, LIST, MAP, Records, Ref, record_head, refs,
    },
};

const EXTRUSION: Id = Id::hex("3111a90cd0118b83000819b00524dc09");
const HOLE: Id = Id::hex("1a7d751fd2119c54a00020803603c8c9");
const FILLET: Id = Id::hex("dc15f7f1d1114205000830b00524dc09");
const CHAMFER: Id = Id::hex("3f7100f9d2118b6f6000f0a89dccefb0");

/// Design records before the part has a document identifier
pub struct Design {
    drawn: Drawn,
    document: std::ops::Range<usize>,
    /// Number that the body record goes by in the solid's segment
    pub body_source: u32,
    /// Numbers that the names in the solid repeat
    pub sources: Sources,
    /// What the browser shows
    pub shown: Shown,
}

impl Design {
    /// Canonical records for the content digest, with the document field blank
    pub fn records(&self) -> &[(Id, Vec<u8>)] {
        &self.drawn.records
    }

    /// Bind the root to the same identifier as the database and property sets
    pub fn finish(mut self, document: Id) -> Drawn {
        let root = self.shown.root.record as usize - 1;
        self.drawn.records[root].1[self.document].copy_from_slice(&document.0);
        self.drawn
    }
}

/// A record by its own number and its class, as other segments name it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Operand {
    /// Its own number
    pub record: u32,
    /// Its class
    pub class: Id,
}

/// A step as the browser names it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShownFeature {
    /// Its record
    pub operand: Operand,
    /// The class that its label has
    pub kind: Id,
}

/// The records of the design that the browser shows
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The record above all others
    pub root: Operand,
    /// All sketches
    pub sketches: Vec<Operand>,
    /// All steps
    pub features: Vec<ShownFeature>,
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

/// Marks a line that only helps
const CONSTRUCTION: u32 = 0x8_0000;

/// Writes all records of a graph
pub fn write(graph: &Graph, brep_segment: &str, solid: Foreign) -> Result<Design> {
    let mut arena = Arena::default();
    let [root, root_label, table, body] =
        [class::ROOT, class::LABEL, class::TABLE, class::BODY].map(|class| arena.reserve(class));
    let names = Names::new(&mut arena);
    let mut out = Records::new(arena, table, &graph.reserved);
    let sizes = out.equations(graph.parameters());
    let mut d = Drafter {
        graph,
        out,
        body,
        sizes,
        names,
        sketches: Vec::new(),
        features: vec![],
        profiles: 0,
        sources: Sources {
            features: vec![],
            chosen: vec![],
        },
    };
    let bodies = [
        ("Solid Bodies", 0, vec![d.body]),
        ("Surface Bodies", 1, vec![]),
    ];
    let bodies = bodies.map(|(name, kind, items)| {
        d.group(class::BODY_GROUP, name, &items, |w| {
            w.u16(kind);
        })
    });
    let origin = origin::write(&mut d.out);
    let folder = d.group(class::GROUP, "Origin", &origin, |_| {});

    for (at, sketch) in graph.sketches().iter().enumerate() {
        let placed = d.sketch(SketchId(at), sketch);
        d.sketches.push(placed);
    }
    let mut history = [bodies.to_vec(), vec![folder]].concat();
    for feature in graph.features() {
        let (sketch, at) = d.feature(feature)?;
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
    // an entry of the metadata leads to the body in the segment of the solid
    let solid = d.out.arena.outside(solid);
    w.i32(-1).i32(-1).u32(solid);
    d.out.arena.set(body, w);

    let mut w = Writer::default();
    w.u32(0)
        .u16(root.number() as u16)
        .u32(root_label.stored())
        .u32(0x40);
    let document = w.reserve_id();
    w.text("FerusCAD");
    refs(&mut w, LIST, &[]);
    for value in 0..15 {
        w.u32(match value {
            3 | 9 => table.stored(),
            4 => d.names.table().stored(),
            14 => body.stored(),
            _ => 0,
        });
    }
    w.text(brep_segment).f64(1.0).u32(0);
    d.out.arena.set(root, w);
    d.names.finish(&mut d.out);
    let operand = |class| {
        move |at: Ref| Operand {
            record: at.number(),
            class,
        }
    };
    let steps = d.features.iter().zip(graph.features()).map(|(at, step)| {
        let (class, kind) = kind(&step.operation);
        ShownFeature {
            operand: operand(class)(*at),
            kind,
        }
    });
    let shown = Shown {
        root: operand(class::ROOT)(root),
        sketches: d
            .sketches
            .iter()
            .map(|it| operand(class::SKETCH)(it.sketch))
            .collect(),
        features: steps.collect(),
        end: operand(class::END)(end),
        body: operand(class::BODY)(body),
        bodies: bodies.map(operand(class::BODY_GROUP)),
        folder: operand(class::GROUP)(folder),
        origin: std::array::from_fn(|at| operand(Item::ALL[at].class())(origin[at])),
    };
    Ok(Design {
        document,
        shown,
        drawn: d.out.finish(root),
        body_source: body.number(),
        sources: d.sources,
    })
}

/// Class of the record of a step, and the class that its label and its node name
const fn kind(operation: &Operation) -> (Id, Id) {
    match operation {
        Operation::Extrude { .. } => (class::FEATURE, EXTRUSION),
        Operation::Hole { .. } => (class::FEATURE, HOLE),
        Operation::Fillet { .. } => (class::FEATURE, FILLET),
        Operation::Chamfer { .. } => (class::FEATURE, CHAMFER),
    }
}

struct Placed {
    sketch: Ref,
    transform: Ref,
    direction: Ref,
    points: Vec<Ref>,
}

struct Drafter<'a> {
    graph: &'a Graph,
    out: Records,
    body: Ref,
    /// The parameters of the graph
    sizes: Vec<Ref>,
    names: Names,
    sketches: Vec<Placed>,
    /// The records of all features up to here
    features: Vec<Ref>,
    /// How many outlines have a body of their own
    profiles: i32,
    /// What the solid repeats, for each feature up to here
    sources: Sources,
}

impl Drafter<'_> {
    fn sketch(&mut self, id: SketchId, sketch: &Sketch) -> Placed {
        let level = self.graph.level(id);
        let [transform, direction] = [
            self.out.add(class::TRANSFORM, 0x0102_0200, |w| {
                // diagonal entries are one, the other entries except z translation are zero
                w.u16(0x8421).u16(if level == 0. { 0x7bde } else { 0x73de });
                if level != 0. {
                    w.f64(level / CM);
                }
            }),
            self.direction([0.0, 0.0, 1.0]),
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
        let circles: Vec<_> = sketch
            .circles
            .iter()
            .map(|_| self.out.arena.reserve(class::CIRCLE))
            .collect();
        for (index, [x, y]) in sketch.points.iter().enumerate() {
            let link = self.entity_link(points[index], sketch.point_name(PointId(index)), 1);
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
            let around = sketch.circles.iter().zip(&circles);
            let around = around.filter(|(circle, _)| circle.center.0 == index);
            // the circles around it, then a state and two more lists that are empty in simple sketches
            refs(&mut w, LIST, &around.map(|(_, at)| *at).collect::<Vec<_>>());
            w.u32(0);
            refs(&mut w, LIST, &[]);
            refs(&mut w, LIST, &[]);
            self.out.arena.set(points[index], w);
        }
        for (index, (from, to)) in sketch.lines.iter().enumerate() {
            let name = sketch.line_name(LineId(index));
            let link = self.entity_link(lines[index], name, 2);
            let ([x0, y0], [x1, y1]) = (sketch.points[from.0], sketch.points[to.0]);
            let length = feruscad_trig::hypot(x1 - x0, y1 - y0);
            let mut w = self.out.head(lines[index], link, 0x0002_0202);
            // a line that no outline has is there to help, and must not split the area that an outline takes
            let helps = !self.graph.outlines(id, LineId(index));
            w.i32(-1).i32(-1).u32(if helps { CONSTRUCTION } else { 0 });
            w.u32(at.stored());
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
        for (index, circle) in sketch.circles.iter().enumerate() {
            let link = self.entity_link(circles[index], sketch.circle_name(CircleId(index)), 2);
            let mut w = self.out.head(circles[index], link, 0x0002_0202);
            w.i32(-1).i32(-1).u32(0).u32(at.stored());
            // a whole circle keeps the places of its two ends, and has nothing in them
            w.u16(LIST).u16(0x3000).u32(2).u32(2).u32(0).u32(0).u32(0);
            w.u32(1).u32(0);
            refs(&mut w, LIST, &[]);
            refs(&mut w, LIST, &[]);
            w.u32(points[circle.center.0].stored())
                .f64(self.graph.mm(circle.radius) / CM)
                .u8(1);
            self.out.arena.set(circles[index], w);
        }
        let mut relations: Vec<_> = sketch
            .relations
            .iter()
            .map(|relation| self.relation(*relation, &points, &lines))
            .collect();
        for (circle, at) in sketch.circles.iter().zip(&circles) {
            relations.push(self.radius(*at, circle.radius));
        }
        let mut w = self.out.head(at, label, 0x0002_4000);
        w.i32(-1).len(points.len());
        refs(
            &mut w,
            ARRAY,
            &[points.clone(), lines, circles, relations].concat(),
        );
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
        }
    }

    /// Adds a folder of the history
    fn group(
        &mut self,
        class: Id,
        name: &str,
        items: &[Ref],
        rest: impl FnOnce(&mut Writer),
    ) -> Ref {
        let [at, label] = [class, class::LABEL].map(|class| self.out.arena.reserve(class));
        let mut w = self.out.head(at, label, 0x200);
        rest(&mut w);
        self.out.arena.set(at, w);
        self.out.label(label, at, items, name, None);
        at
    }

    fn direction(&mut self, [x, y, z]: [f64; 3]) -> Ref {
        self.out.add(class::DIRECTION, 0x0002_0200, |w| {
            w.u32(0).f64(0.0).u32(0).f64(x).f64(y).f64(z);
        })
    }

    /// Starts a constraint with the parameter that drives it
    fn constraint(&mut self, class: Id, driven: Ref) -> (Ref, Writer) {
        let at = self.out.arena.reserve(class);
        let mut w = self.out.head(at, Ref::NULL, 0x0042_0800);
        w.i32(-1).u32(0);
        // hints for the solver, which are optional
        for _ in 0..2 {
            w.u16(MAP).u16(0x3000).u32(0);
        }
        w.u32(driven.stored());
        (at, w)
    }

    fn radius(&mut self, circle: Ref, by: ParameterId) -> Ref {
        let (at, mut w) = self.constraint(class::RADIUS, self.size(by));
        w.u32(0).u32(circle.stored());
        w.u32(0).u32(0).u32(0).u32(0);
        self.out.arena.set(at, w);
        at
    }

    fn entity_link(&mut self, owner: Ref, name: u32, kind: u32) -> Ref {
        let at = self.out.arena.reserve(class::ENTITY_LINK);
        let mut w = record_head(at);
        w.u32(0)
            .u32(0)
            .u32(owner.stored())
            .u32(0)
            .u32(0)
            .u32(0)
            .u32(name)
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
            Relation::Level(..) => class::LEVEL,
            Relation::Plumb(..) => class::PLUMB,
            Relation::On(..) => class::COINCIDENT,
            Relation::Equal(..) => class::EQUAL,
            Relation::Angle(..) => class::ANGLE_BETWEEN,
        };
        let point = |id: PointId| points[id.0].stored();
        let driven = match relation {
            Relation::Distance(.., by) | Relation::Angle(.., by) => self.size(by),
            _ => Ref::NULL,
        };
        let (at, mut w) = self.constraint(class, driven);
        match relation {
            Relation::Fixed(a) => {
                w.u32(point(a));
            }
            Relation::Coincident(a, b) | Relation::Level(a, b) | Relation::Plumb(a, b) => {
                w.u32(point(a)).u32(point(b));
            }
            Relation::On(a, line) => {
                w.u32(point(a)).u32(lines[line.0].stored());
            }
            Relation::Equal(a, b) => {
                w.u32(lines[a.0].stored()).u32(lines[b.0].stored());
            }
            Relation::Angle(a, b, _) => {
                w.u32(0).u32(lines[a.0].stored()).u32(lines[b.0].stored());
                // where the number is drawn, and that it counts from the first line to the second
                w.f64(0.0).f64(0.0).u16(0);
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
                    .u32(self.size(by).stored())
                    .u32(0)
                    .u32(0)
                    .u32(0)
                    .u32(0);
            }
        }
        self.out.arena.set(at, w);
        at
    }

    fn size(&self, id: ParameterId) -> Ref {
        self.sizes[id.0]
    }

    /// Writes a feature and tells which sketch it consumes
    fn feature(&mut self, feature: &Feature) -> Result<(Option<Ref>, Ref)> {
        let (at, label) = (
            self.out.arena.reserve(class::FEATURE),
            self.out.arena.reserve(class::LABEL),
        );
        self.numbered(at);
        let (kind, outline, sketch, slots) = match &feature.operation {
            Operation::Extrude {
                sketch,
                region,
                travel,
                body,
            } => (
                EXTRUSION,
                0,
                Some(self.sketches[sketch.0].sketch),
                self.extrusion(*sketch, region, *travel, *body)?,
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
            Operation::Fillet { edges, radius } => (FILLET, 1, None, self.fillet(edges, *radius)?),
            Operation::Chamfer { edges, size } => (CHAMFER, 2, None, self.chamfer(edges, *size)?),
        };
        let mut w = self.out.head(at, label, 0x6200);
        w.i32(-1).u32(outline);
        refs(&mut w, LIST, &slots);
        w.u32(0);
        self.out.arena.set(at, w);
        self.out
            .label(label, at, sketch.as_slice(), &feature.name, Some(kind));
        Ok((sketch, at))
    }

    /// Lists the record of the next feature
    fn numbered(&mut self, at: Ref) {
        self.features.push(at);
        self.sources.features.push(at.number());
        self.sources.chosen.push(vec![]);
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

    /// One closed curve of a sketch as a kernel body, and the choice of it
    fn profile(&mut self, sketch: SketchId, ring: &Ring, is_outer: bool) -> Result<Ref> {
        let drawn = &self.graph.sketches()[sketch.0];
        let names: Vec<_> = match ring {
            Ring::Lines(lines) => lines
                .iter()
                .map(|side| drawn.line_name(side.line))
                .collect(),
            Ring::Circle(circle) => vec![drawn.circle_name(*circle)],
        };
        // the solid has the first number
        self.profiles += 1;
        let key = super::part::BODY_KEY + self.profiles;
        let stream = kernel::wire(self.graph, sketch, ring, key, &names)?;
        let kernel = self.out.arena.reserve(class::KERNEL);
        self.out.arena.set(kernel, carrier(kernel, &stream, None));

        let (profile, link) = (
            self.out.arena.reserve(class::PROFILE),
            self.out.arena.reserve(class::KERNEL_LINK),
        );
        // the highest bit says that a region starts here. Without it, the outline is a hole in that region
        let flags = if is_outer { 0xa100_4200 } else { 0x2100_4200 };
        let mut w = self.out.head(profile, Ref::NULL, flags);
        w.i32(-1).i32(-1).u32(link.stored()).u8(0);
        self.out.arena.set(profile, w);
        let mut w = record_head(link);
        w.u32(profile.number())
            .u8(0)
            .u32(kernel.stored())
            .i32(key)
            .u32(NAMING);
        self.out.arena.set(link, w);
        Ok(profile)
    }

    fn extrusion(
        &mut self,
        sketch: SketchId,
        region: &Region,
        travel: Travel,
        body: Body,
    ) -> Result<Vec<Ref>> {
        let mut profiles = vec![];
        for (at, ring) in region.rings().enumerate() {
            profiles.push(self.profile(sketch, ring, at == 0)?);
        }
        // what goes through everything still keeps a length for the day when it no longer does
        let length = match body.length() {
            Some(length) => self.size(length),
            None => self.out.implied(Amount::Length(10.0)),
        };
        let taper = self.out.implied(Amount::Angle(0.0));
        let patch = self
            .out
            .add(class::PATCH, 0x200, |w| refs(w, LIST, &profiles));
        let mut slots = vec![Ref::NULL; 31];
        slots[0] = self.out.choice(
            class::PART_OPERATION,
            5,
            match body {
                Body::New(_) => 1,
                Body::Cut(_) => 2,
                Body::Join(_) => 3,
            },
        );
        slots[1] = patch;
        slots[2] = self.sketches[sketch.0].direction;
        slots[3] = self.out.flag(travel == Travel::Down);
        slots[4] = length;
        slots[5] = taper;
        let through = matches!(body, Body::Cut(Reach::Through));
        slots[6] = self
            .out
            .choice(class::EXTENT, 12, if through { 5 } else { 1 });
        slots[7] = self.out.flag(false);
        slots[15] = self.shown_dimensions(&[length, taper]);
        slots[20] = self.out.flag(false);
        slots[21] = self.out.choice(class::EXTRUSION_CHOICE, 4, 0);
        slots[22] = self.out.flag(true);
        slots[23] = patch;
        slots[26] = self.result();
        Ok(slots)
    }

    fn hole(&mut self, sketch: usize, center: PointId, diameter: ParameterId) -> Vec<Ref> {
        let center = self.sketches[sketch].points[center.0];
        let diameter = self.size(diameter);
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
        // it drills the way that its sketch looks, and not against it
        slots[17] = self.out.flag(true);
        slots[19] = self.shown_dimensions(&[diameter]);
        slots[24] = self.result();
        slots
    }

    /// A list of chosen edges, with the first of its two stamps
    fn edges(&mut self, edges: &[SweptEdge], stamp: i32) -> Result<Ref> {
        let mut items = vec![];
        for edge in edges {
            items.push(self.selector(*edge)?);
        }
        let at = self.out.arena.reserve(class::EDGES);
        let mut w = self.out.head(at, Ref::NULL, 0);
        w.i32(stamp).i32(-1);
        refs(&mut w, LIST, &items);
        self.out.arena.set(at, w);
        Ok(at)
    }

    fn chamfer(&mut self, edges: &[SweptEdge], size: ParameterId) -> Result<Vec<Ref>> {
        let edges = self.edges(edges, -1)?;
        let size = self.size(size);
        let mut slots = vec![Ref::NULL; 13];
        slots[0] = edges;
        slots[2] = size;
        // the other length and the angle of the other forms, which one with equal lengths keeps too
        slots[3] = self.out.implied(Amount::Length(2.0));
        slots[4] = self.out.add(class::CHAMFER_FORM, 0x0002_0200, |w| {
            w.u16(2).u16(0).u32(0);
        });
        slots[5] = self.out.flag(true);
        slots[6] = self.out.flag(true);
        slots[8] = self.shown_dimensions(&[size]);
        slots[9] = self.out.flag(true);
        slots[10] = self.out.implied(Amount::Angle(FRAC_PI_4));
        slots[11] = self.result();
        Ok(slots)
    }

    fn fillet(&mut self, edges: &[SweptEdge], radius: ParameterId) -> Result<Vec<Ref>> {
        let edges = self.edges(edges, 4)?;
        let radius = self.size(radius);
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
        Ok(slots)
    }

    /// Adds the choice of one edge, which leads to its name and not to its place in the solid
    fn selector(&mut self, edge: SweptEdge) -> Result<Ref> {
        let FeatureId(maker) = edge.feature;
        let source = self.sources.features[maker];
        let lines = edge.lines;
        let Operation::Extrude {
            sketch: SketchId(sketch),
            ..
        } = self.graph.features()[maker].operation
        else {
            unreachable!("only extrusions have corners")
        };
        let sketch = &self.graph.sketches()[sketch];
        let lines = lines.map(|line| sketch.line_name(line));
        let table = self.names.table();
        let key = self
            .names
            .upright(&mut self.out, source, sketch.point_name(edge.corner), lines);

        let (item, selector) = (
            self.out.arena.reserve(class::EDGE),
            self.out.arena.reserve(class::EDGE_NAME),
        );
        let mut w = self.out.head(item, Ref::NULL, 0);
        w.i32(-1).i32(-1);
        numbers(&mut w, LIST, &[selector.number()]);
        w.i32(-1).u32(0);
        self.out.arena.set(item, w);
        let body = self.body;
        let mut w = self.out.head(selector, Ref::NULL, 0x200);
        w.i32(-1).u8(1).u8(5);
        w.u32(body.stored())
            .u32(body.number())
            .u32(0)
            .u32(body.number());
        w.u16(ARRAY).u16(0x3000).u32(1).u32(0).u32(source);
        w.u16(ARRAY).u16(0x3000).u32(0).u8(0);
        w.u32(item.stored()).u32(table.stored()).u32(key);
        self.out.arena.set(selector, w);
        let chosen = self
            .sources
            .chosen
            .last_mut()
            .expect("the feature was just listed");
        chosen.push(Chosen {
            source: selector.number(),
            edge,
            key,
        });
        Ok(item)
    }
}

/// A kernel stream in the envelope of its record. A stream with a history says which state it is in, and names the record
/// that lists the others
pub fn carrier(at: Ref, stream: &[u8], history: Option<(i32, Ref)>) -> Writer {
    let (state, history) = history.unwrap_or((-1, Ref::NULL));
    let mut w = record_head(at);
    w.u32(0)
        .u32(NAMING)
        .put(stream)
        .u32(at.stored())
        .u8(1)
        .i32(state)
        .u8(0)
        .u32(history.stored())
        .u32(u32::MAX);
    w
}
