//! The boundary of the finished part, and its kernel records
//!
//! Only upright prisms with rounded corners and round holes: enough for the plate, and no replacement for the engine

use std::f64::consts::{FRAC_PI_2, PI};

use color_eyre::eyre::{Result, bail, ensure};

use crate::{
    bytes::Writer,
    graph::{Graph, Operation},
    sab::{self, Token},
};

/// Version of the kernel's file format, which Inventor 2021 writes
const SAVE_FORMAT: u32 = 22600;
/// Millimetres in the unit of the kernel
const CM: f64 = 10.0;

/// One piece of an outline that runs counter-clockwise
#[derive(Clone, Copy, Debug, PartialEq)]
enum Piece {
    Line {
        from: [f64; 2],
        to: [f64; 2],
    },
    /// A quarter circle that starts at this angle
    Corner {
        center: [f64; 2],
        radius: f64,
        start: f64,
    },
}

/// An upright prism, all in millimetres
#[derive(Clone, Debug, PartialEq)]
pub struct Prism {
    outline: Vec<Piece>,
    holes: Vec<([f64; 2], f64)>,
    height: f64,
}

impl Prism {
    /// Works out the solid of a graph, and refuses histories that go beyond a plate
    pub fn of(graph: &Graph) -> Result<Self> {
        let [first, rest @ ..] = graph.features() else {
            bail!("the history is empty")
        };
        let Operation::Extrude { sketch, length } = first.operation else {
            bail!("the history must start with an extrusion")
        };
        let sketch = &graph.sketches()[sketch.0];
        let corners: Vec<_> = sketch
            .lines
            .iter()
            .map(|line| sketch.points[line.0.0])
            .collect();
        let ([x0, y0], [x1, y1]) = match corners[..] {
            [a, b, c, d] if a[1] == b[1] && b[0] == c[0] && c[1] == d[1] && d[0] == a[0] => (a, c),
            _ => bail!("{} is no upright rectangle", sketch.name),
        };
        ensure!(
            x0 < x1 && y0 < y1,
            "{} does not run counter-clockwise",
            sketch.name
        );
        let height = graph.parameter(length).value.mm();
        let (mut holes, mut round) = (Vec::new(), 0.0);
        for feature in rest {
            match &feature.operation {
                Operation::Hole {
                    sketch,
                    center,
                    diameter,
                } => {
                    let center = graph.sketches()[sketch.0].points[center.0];
                    holes.push((center, graph.parameter(*diameter).value.mm() / 2.0));
                }
                Operation::Fillet { edges, radius } => {
                    ensure!(
                        edges.len() == 4 && round == 0.0,
                        "only all four corners can be rounded, and once"
                    );
                    round = graph.parameter(*radius).value.mm();
                }
                Operation::Extrude { .. } => bail!("only one extrusion is supported"),
            }
        }
        ensure!(
            2.0 * round < (x1 - x0).min(y1 - y0),
            "the corners are too round"
        );
        for ([x, y], r) in &holes {
            let wall = (x - x0).min(x1 - x).min(y - y0).min(y1 - y);
            ensure!(*r < wall, "a hole breaks through the side");
        }
        let inner = [
            [x0 + round, y0 + round],
            [x1 - round, y0 + round],
            [x1 - round, y1 - round],
            [x0 + round, y1 - round],
        ];
        let outline = (0..4).flat_map(|side| {
            let start = (side as f64 - 1.0) * FRAC_PI_2;
            let out = [[0.0, -1.0], [1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]][side].map(|n| n * round);
            let shifted = |p: [f64; 2]| [p[0] + out[0], p[1] + out[1]];
            let line = Piece::Line {
                from: shifted(inner[side]),
                to: shifted(inner[(side + 1) % 4]),
            };
            let corner = (round > 0.0).then_some(Piece::Corner {
                center: inner[(side + 1) % 4],
                radius: round,
                start,
            });
            std::iter::once(line).chain(corner)
        });
        Ok(Self {
            outline: outline.collect(),
            holes,
            height,
        })
    }

    /// Volume in cubic millimetres from the exact shapes
    pub fn volume(&self) -> f64 {
        let area: f64 = self
            .outline
            .iter()
            .map(|piece| match *piece {
                Piece::Line { from, to } => (from[0] * to[1] - to[0] * from[1]) / 2.0,
                Piece::Corner {
                    center: [x, y],
                    radius,
                    start,
                } => {
                    let (from, to) = (start, start + FRAC_PI_2);
                    let sweep =
                        radius * (x * (to.sin() - from.sin()) - y * (to.cos() - from.cos()));
                    (radius * radius * FRAC_PI_2 + sweep) / 2.0
                }
            })
            .sum();
        let holes: f64 = self
            .holes
            .iter()
            .map(|(_, radius)| PI * radius * radius)
            .sum();
        (area - holes) * self.height
    }

    /// The whole kernel stream with one body
    pub fn stream(&self, body_key: i32) -> Vec<u8> {
        let mut records = Records::default();
        let [body, lump, shell] = [records.reserve(), records.reserve(), records.reserve()];
        let count = self.outline.len();
        let ring =
            |records: &mut Records| (0..count).map(|_| records.reserve()).collect::<Vec<_>>();
        // for each corner between two pieces: its vertex below and above, and the upright edge
        let vertices = [ring(&mut records), ring(&mut records)];
        let edges = [ring(&mut records), ring(&mut records)];
        let uprights = ring(&mut records);
        // each edge is used by the flat face and by the side
        let flat_uses = [ring(&mut records), ring(&mut records)];
        let side_uses = [ring(&mut records), ring(&mut records)];
        let upright_uses = [ring(&mut records), ring(&mut records)];
        let flats = [records.reserve(), records.reserve()];
        let sides = ring(&mut records);
        let z = [0.0, self.height];
        let next = |index: usize| (index + 1) % count;
        let before = |index: usize| (index + count - 1) % count;
        let mut faces: Vec<i32> = [flats.to_vec(), sides.clone()].concat();
        let bores: Vec<_> = self.holes.iter().map(|_| records.reserve()).collect();
        faces.extend(&bores);
        let next_face = |face: i32| {
            let at = faces
                .iter()
                .position(|other| *other == face)
                .expect("every face is listed");
            faces.get(at + 1).copied().unwrap_or(NONE)
        };

        for (level, z) in z.into_iter().enumerate() {
            for (index, piece) in self.outline.iter().enumerate() {
                let [x, y] = piece.from();
                let point = records.add("point", None, vec![position([x, y, z])]);
                let vertex = vec![
                    Token::Ref(uprights[index]),
                    Token::Long(level as i32),
                    Token::Ref(point),
                ];
                records.set(vertices[level][index], "vertex", None, vertex);
                let (curve, from, to) = piece.curve(z, &mut records);
                let uses = flat_uses[level][index];
                let ends = [vertices[level][index], vertices[level][next(index)]];
                records.edge(edges[level][index], ends, [from, to], uses, curve);
                // the outline runs counter-clockwise from above, so the lower face uses it backwards
                let (after, prior) = if level == 1 {
                    (next(index), before(index))
                } else {
                    (before(index), next(index))
                };
                let uses = &flat_uses[level];
                let partner = side_uses[level][index];
                records.coedge(
                    uses[index],
                    [uses[after], uses[prior], partner],
                    edges[level][index],
                    level == 0,
                    flats[level] + LOOPS,
                );
                let (on, off) = (upright_uses[0][next(index)], upright_uses[1][index]);
                let around = if level == 0 { [on, off] } else { [off, on] };
                let links = [around[0], around[1], flat_uses[level][index]];
                records.coedge(
                    side_uses[level][index],
                    links,
                    edges[level][index],
                    level == 1,
                    sides[index] + LOOPS,
                );
            }
        }
        for (index, piece) in self.outline.iter().enumerate() {
            let [x, y] = piece.from();
            let curve = records.add(
                "straight",
                Some("curve"),
                vec![
                    position([x, y, 0.0]),
                    Token::Vector([0.0, 0.0, 1.0]),
                    off(),
                    off(),
                ],
            );
            let ends = [vertices[0][index], vertices[1][index]];
            records.edge(
                uprights[index],
                ends,
                [0.0, self.height / CM],
                upright_uses[0][index],
                curve,
            );
            // up at the end of the piece before, and down at the start of this one
            let ([up, down], side) = (
                [upright_uses[0][index], upright_uses[1][index]],
                before(index),
            );
            records.coedge(
                up,
                [side_uses[1][side], side_uses[0][side], down],
                uprights[index],
                false,
                sides[side] + LOOPS,
            );
            records.coedge(
                down,
                [side_uses[0][index], side_uses[1][index], up],
                uprights[index],
                true,
                sides[index] + LOOPS,
            );
        }
        records.link_loops();
        for (level, z) in z.into_iter().enumerate() {
            let normal = [0.0, 0.0, if level == 0 { -1.0 } else { 1.0 }];
            let surface = records.plane([0.0, 0.0, z], normal, [1.0, 0.0, 0.0]);
            let holes: Vec<_> = bores.iter().map(|_| records.reserve()).collect();
            let outer = records.add_loop(holes.first().copied(), flat_uses[level][0], flats[level]);
            for (index, ((center, radius), bore)) in self.holes.iter().zip(&bores).enumerate() {
                let vertex = records.reserve();
                let edge = records.reserve();
                let point = records.add(
                    "point",
                    None,
                    vec![position([center[0] - radius, center[1], z])],
                );
                records.set(
                    vertex,
                    "vertex",
                    None,
                    vec![Token::Ref(edge), Token::Long(0), Token::Ref(point)],
                );
                let curve = records.circle([center[0], center[1], z], *radius);
                let [flat, round] = [records.reserve(), records.reserve()];
                records.edge(edge, [vertex; 2], [-PI, PI], flat, curve);
                let reversed = level == 1;
                records.coedge(flat, [flat, flat, round], edge, reversed, holes[index]);
                let bore_loop = records.bore_loop(*bore, round);
                records.coedge(round, [round, round, flat], edge, !reversed, bore_loop);
                records.set_loop(
                    holes[index],
                    holes.get(index + 1).copied(),
                    flat,
                    flats[level],
                );
            }
            records.face(
                flats[level],
                next_face(flats[level]),
                outer,
                shell,
                surface,
                false,
            );
        }
        for (index, piece) in self.outline.iter().enumerate() {
            let surface = piece.surface(&mut records);
            let bound = records.add_loop(None, side_uses[0][index], sides[index]);
            records.face(
                sides[index],
                next_face(sides[index]),
                bound,
                shell,
                surface,
                false,
            );
        }
        for ((center, radius), bore) in self.holes.iter().zip(&bores) {
            let surface = records.cylinder([center[0], center[1], 0.0], *radius, *radius);
            let first = records.first_bore_loop(*bore);
            records.face(*bore, next_face(*bore), first, shell, surface, true);
        }
        records.set_keyed(
            body,
            "body",
            body_key,
            vec![Token::Ref(lump), Token::Ref(NONE), Token::Ref(NONE)],
        );
        records.set(
            lump,
            "lump",
            None,
            vec![Token::Ref(NONE), Token::Ref(shell), Token::Ref(body)],
        );
        let parts = [NONE, NONE, faces[0], NONE, lump].map(Token::Ref).to_vec();
        records.set(shell, "shell", None, parts);
        records.finish(1)
    }
}

/// The closed outline of a sketch as a body of wires, which a feature names as its profile
pub fn wire_stream(
    corners: &[[f64; 2]],
    body_key: i32,
    curve_names: &[i32],
    naming: i32,
) -> Vec<u8> {
    let mut records = Records::default();
    let [body, wire] = [records.reserve(), records.reserve()];
    let count = corners.len();
    let ring = |records: &mut Records| (0..count).map(|_| records.reserve()).collect::<Vec<_>>();
    let (vertices, edges, uses) = (ring(&mut records), ring(&mut records), ring(&mut records));
    for (index, [x, y]) in corners.iter().copied().enumerate() {
        let next = (index + 1) % count;
        let point = records.add("point", None, vec![position([x, y, 0.0])]);
        records.set(
            vertices[index],
            "vertex",
            None,
            vec![Token::Ref(edges[index]), Token::Long(0), Token::Ref(point)],
        );
        let (curve, from, to) = Piece::Line {
            from: [x, y],
            to: corners[next],
        }
        .curve(0.0, &mut records);
        records.edge(
            edges[index],
            [vertices[index], vertices[next]],
            [from, to],
            uses[index],
            curve,
        );
        let links = [uses[next], uses[(index + count - 1) % count], NONE];
        records.coedge(uses[index], links, edges[index], false, wire);
        records.name_edge(edges[index], naming, curve_names[index]);
    }
    let parts = vec![
        Token::Ref(NONE),
        Token::Ref(uses[0]),
        Token::Ref(body),
        Token::Ref(NONE),
        off(),
    ];
    records.set(wire, "wire", None, parts);
    records.set_keyed(
        body,
        "body",
        body_key,
        vec![Token::Ref(NONE), Token::Ref(wire), Token::Ref(NONE)],
    );
    records.finish(1)
}

impl Piece {
    fn from(&self) -> [f64; 2] {
        match *self {
            Self::Line { from, .. } => from,
            Self::Corner {
                center: [x, y],
                radius,
                start,
            } => [x + radius * start.cos(), y + radius * start.sin()],
        }
    }

    /// Its curve at a height, and the parameters of both ends
    fn curve(&self, z: f64, records: &mut Records) -> (i32, f64, f64) {
        match *self {
            Self::Line { from, to } => {
                let length = (to[0] - from[0]).hypot(to[1] - from[1]);
                let along = [(to[0] - from[0]) / length, (to[1] - from[1]) / length, 0.0];
                let base = position([from[0], from[1], z]);
                (
                    records.add(
                        "straight",
                        Some("curve"),
                        vec![base, Token::Vector(along), off(), off()],
                    ),
                    0.0,
                    length / CM,
                )
            }
            Self::Corner {
                center: [x, y],
                radius,
                start,
            } => (records.circle([x, y, z], radius), start, start + FRAC_PI_2),
        }
    }

    fn surface(&self, records: &mut Records) -> i32 {
        match *self {
            Self::Line { from, to } => {
                let length = (to[0] - from[0]).hypot(to[1] - from[1]);
                let along = [(to[0] - from[0]) / length, (to[1] - from[1]) / length, 0.0];
                records.plane([from[0], from[1], 0.0], [along[1], -along[0], 0.0], along)
            }
            Self::Corner {
                center: [x, y],
                radius,
                ..
            } => records.cylinder([x, y, 0.0], radius, radius),
        }
    }
}

const NONE: i32 = -1;
/// A loop has the number of its face plus this until the face is written, as faces come before their loops
const LOOPS: i32 = 1 << 24;

fn position(mm: [f64; 3]) -> Token {
    Token::Position(mm.map(|value| value / CM))
}

const fn off() -> Token {
    Token::Bool(false)
}

/// Kernel records by number. The number zero is the header
#[derive(Default)]
struct Records {
    records: Vec<Option<Vec<Token>>>,
    loops: Vec<(i32, i32)>,
    bore_loops: Vec<(i32, i32)>,
}

impl Records {
    fn reserve(&mut self) -> i32 {
        self.records.push(None);
        self.records.len() as i32
    }

    fn put(
        &mut self,
        at: i32,
        class: &str,
        base: Option<&str>,
        attribute: i32,
        key: i32,
        rest: Vec<Token>,
    ) {
        let name = match base {
            Some(base) => vec![Token::Base(class.into()), Token::Name(base.into())],
            None => vec![Token::Name(class.into())],
        };
        let head = [Token::Ref(attribute), Token::Long(key), Token::Ref(NONE)];
        let record = name.into_iter().chain(head).chain(rest).collect();
        let old = self.records[at as usize - 1].replace(record);
        assert!(old.is_none(), "record {at} is written twice");
    }

    fn set(&mut self, at: i32, class: &str, base: Option<&str>, rest: Vec<Token>) {
        self.put(at, class, base, NONE, NONE, rest);
    }

    fn set_keyed(&mut self, at: i32, class: &str, key: i32, rest: Vec<Token>) {
        self.put(at, class, None, NONE, key, rest);
    }

    fn add(&mut self, class: &str, base: Option<&str>, rest: Vec<Token>) -> i32 {
        let at = self.reserve();
        self.set(at, class, base, rest);
        at
    }

    fn edge(
        &mut self,
        at: i32,
        [from, to]: [i32; 2],
        [start, end]: [f64; 2],
        uses: i32,
        curve: i32,
    ) {
        let rest = vec![
            Token::Ref(from),
            Token::Double(start),
            Token::Ref(to),
            Token::Double(end),
            Token::Ref(uses),
            Token::Ref(curve),
            off(),
            Token::Text("unknown".into()),
        ];
        self.set(at, "edge", None, rest);
    }

    fn coedge(
        &mut self,
        at: i32,
        [next, before, partner]: [i32; 3],
        edge: i32,
        reversed: bool,
        owner: i32,
    ) {
        let rest = vec![
            Token::Ref(next),
            Token::Ref(before),
            Token::Ref(partner),
            Token::Ref(edge),
            Token::Bool(reversed),
            Token::Ref(owner),
            Token::Long(0),
            Token::Ref(NONE),
        ];
        self.set(at, "coedge", None, rest);
    }

    fn plane(&mut self, origin: [f64; 3], normal: [f64; 3], u: [f64; 3]) -> i32 {
        let rest = vec![
            position(origin),
            Token::Vector(normal),
            Token::Vector(u),
            off(),
            off(),
            off(),
            off(),
            off(),
        ];
        self.add("plane", Some("surface"), rest)
    }

    fn cylinder(&mut self, origin: [f64; 3], radius: f64, scale: f64) -> i32 {
        let head = [
            position(origin),
            Token::Vector([0.0, 0.0, 1.0]),
            Token::Vector([radius / CM, 0.0, 0.0]),
        ];
        let shape = [
            Token::Double(1.0),
            off(),
            off(),
            Token::Double(0.0),
            Token::Double(1.0),
            Token::Double(scale / CM),
        ];
        self.add(
            "cone",
            Some("surface"),
            head.into_iter()
                .chain(shape)
                .chain([off(), off(), off(), off(), off()])
                .collect(),
        )
    }

    fn circle(&mut self, center: [f64; 3], radius: f64) -> i32 {
        let head = vec![
            position(center),
            Token::Vector([0.0, 0.0, 1.0]),
            Token::Vector([radius / CM, 0.0, 0.0]),
        ];
        self.add(
            "ellipse",
            Some("curve"),
            head.into_iter()
                .chain([Token::Double(1.0), off(), off()])
                .collect(),
        )
    }

    fn face(&mut self, at: i32, next: i32, bound: i32, shell: i32, surface: i32, reversed: bool) {
        let refs = [next, bound, shell, NONE, surface].map(Token::Ref);
        self.set(
            at,
            "face",
            None,
            refs.into_iter()
                .chain([Token::Bool(reversed), off()])
                .collect(),
        );
    }

    fn set_loop(&mut self, at: i32, next: Option<i32>, first: i32, face: i32) {
        self.set(
            at,
            "loop",
            None,
            [next.unwrap_or(NONE), first, face].map(Token::Ref).to_vec(),
        );
    }

    /// Makes the loop that the uses of this face were promised
    fn add_loop(&mut self, next: Option<i32>, first: i32, face: i32) -> i32 {
        let at = self
            .loops
            .iter()
            .find(|(owner, _)| *owner == face)
            .expect("the loop was reserved")
            .1;
        self.set_loop(at, next, first, face);
        at
    }

    /// Gives every promised loop its number
    fn link_loops(&mut self) {
        let mut faces: Vec<i32> = self
            .owners()
            .filter(|owner| *owner >= LOOPS)
            .map(|owner| owner - LOOPS)
            .collect();
        faces.sort_unstable();
        faces.dedup();
        for face in faces {
            let at = self.reserve();
            self.loops.push((face, at));
        }
        let loops = self.loops.clone();
        for record in self.records.iter_mut().flatten() {
            for token in record {
                if let Token::Ref(value) = token
                    && *value >= LOOPS
                {
                    let face = *value - LOOPS;
                    *value = loops
                        .iter()
                        .find(|(owner, _)| *owner == face)
                        .expect("all were just added")
                        .1;
                }
            }
        }
    }

    fn owners(&self) -> impl Iterator<Item = i32> {
        self.records
            .iter()
            .flatten()
            .flatten()
            .filter_map(|token| match token {
                Token::Ref(value) => Some(*value),
                _ => None,
            })
    }

    /// A bore has one loop at each end. The first one waits for the number of the second
    fn bore_loop(&mut self, bore: i32, uses: i32) -> i32 {
        let earlier = self
            .bore_loops
            .iter()
            .find(|(owner, _)| *owner == bore)
            .map(|(_, at)| *at);
        let at = self.reserve();
        self.set_loop(at, earlier, uses, bore);
        self.bore_loops.push((bore, at));
        at
    }

    fn first_bore_loop(&self, bore: i32) -> i32 {
        self.bore_loops
            .iter()
            .rev()
            .find(|(owner, _)| *owner == bore)
            .map_or(NONE, |(_, at)| *at)
    }

    fn name_edge(&mut self, edge: i32, naming: i32, curve: i32) {
        let at = self.reserve();
        let bases = [
            "NMx_Generated_Brep_tag",
            "NMx_Brep_Name_tag",
            "NMx_Brep_tag",
            "NamingMatching",
        ];
        let head = [
            Token::Ref(NONE),
            Token::Long(-1),
            Token::Ref(NONE),
            Token::Ref(NONE),
            Token::Ref(edge),
        ];
        let numbers = [naming, 0, curve, 0, 2].map(Token::Long);
        let name = bases.map(|base| Token::Base(base.into()));
        let record = name
            .into_iter()
            .chain([Token::Name("attrib".into())])
            .chain(head)
            .chain(numbers)
            .collect();
        self.records[at as usize - 1] = Some(record);
        if let Some(record) = &mut self.records[edge as usize - 1] {
            record[1] = Token::Ref(at);
        }
    }

    fn finish(self, bodies: u32) -> Vec<u8> {
        let mut head = Writer::default();
        // record count, which may stay unwritten, then the number of the first record that belongs to a body
        head.put(sab::MAGIC)
            .u32(SAVE_FORMAT)
            .u32(0)
            .u32(bodies + 1)
            .u32(4);
        let version = "226.0.3.65535";
        let mut tokens = vec![
            Token::Text("FerusCAD".into()),
            Token::Text(format!("ASM {version} NT")),
            Token::Text("Thu Jan 01 00:00:00 1970".into()),
            Token::Double(CM),
            Token::Double(1e-6),
            Token::Double(1e-10),
            Token::Name("asmheader".into()),
            Token::Ref(NONE),
            Token::Long(-1),
            Token::Text(version.into()),
            Token::End,
        ];
        for (index, record) in self.records.into_iter().enumerate() {
            tokens
                .extend(record.unwrap_or_else(|| panic!("record {} was never written", index + 1)));
            tokens.push(Token::End);
        }
        tokens.extend(["End", "of", "ASM"].map(|word| Token::Base(word.into())));
        tokens.push(Token::Name("data".into()));
        head.put(&sab::write(&tokens));
        head.into_bytes()
    }
}
