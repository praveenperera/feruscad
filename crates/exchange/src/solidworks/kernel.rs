//! The saved solid: a kernel partition with one mark after each step
//!
//! The stream holds two transmissions. The first is the partition: every record of the solid as it is now. The second
//! goes back from there. For each mark it states the records that its step removed, the names of those that the step
//! made, and the older form of those that it changed. A record keeps its number at every mark, because it is numbered
//! by what it stands for and not by its place
//!

use std::collections::BTreeMap;
use std::io::Write;

use eyre::{Result, ensure};
use flate2::{Compression, write::ZlibEncoder};

use super::solid::{Edge, EdgeId, Face, FaceId, Line, Solid, Surface, Vector, VertexId};

const SCHEMA: &str = "SCH_1300000_13006";
/// The bytes that open each section, a constant of the container
pub(super) const SECTION: [u8; 16] = [
    0x23, 0x1d, 0xd5, 0x71, 0xda, 0x81, 0x48, 0xa2, 0xa8, 0x58, 0x98, 0xb2, 0x1b, 0x89, 0xef, 0x99,
];
/// An empty frame, which ends a section
const LAST_FRAME: [u8; 8] = [0; 8];
const TERMINATOR: [u8; 4] = [0, 1, 0, 1];
/// Follows each pointer in the second transmission
const PRESENT: u8 = 1;
/// The kernel's number for a value that is not set
const UNSET: f64 = -3.14158e13;
/// Pointers from here on take two halves
const HALF: u32 = 32_767;
/// The size box of a body and its length precision, both in metres
const SIZE_BOX: f64 = 1000.0;
pub const PRECISION: f64 = 1e-8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
enum Kind {
    Partition = 3,
    Mark = 4,
    Body = 12,
    Shell = 13,
    Face = 14,
    Loop = 15,
    Edge = 16,
    Fin = 17,
    Vertex = 18,
    Region = 19,
    Point = 29,
    Line = 30,
    Circle = 31,
    Plane = 50,
    Cylinder = 51,
    List = 70,
    ListBlock = 74,
    Identifier = 79,
    Definition = 80,
    Attribute = 81,
    Integers = 82,
    World = 101,
}

/// The two attributes that tie the solid to the feature tree
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Family {
    /// The name of a face: the feature and curve that made it
    Face,
    /// The last feature that changed a body
    Modifier,
}

impl Family {
    const ALL: [Self; 2] = [Self::Face, Self::Modifier];

    fn name(self) -> &'static str {
        match self {
            Self::Face => "FACE_ID_2001",
            Self::Modifier => "LAST_BODY_MODIFYING_FEATURE_ID",
        }
    }

    // 9 is a pointer field and 1 an integer field
    fn fields(self) -> &'static [u8] {
        match self {
            Self::Face => &[9, 9, 1, 1],
            Self::Modifier => &[9, 1],
        }
    }
}

/// What a record stands for. Its number follows from this at every mark
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    World,
    Definition(Family),
    Identifier(Family),
    Body,
    /// The space outside, then the material
    Region(bool),
    Shell(bool),
    Attributes,
    AttributeBlock,
    Modifier,
    ModifierValue,
    Face(FaceId),
    Surface(FaceId),
    Loop(FaceId, usize),
    Name(FaceId),
    NameValue(FaceId),
    Edge(EdgeId),
    Curve(EdgeId),
    Fin(EdgeId, bool),
    Vertex(VertexId),
    Point(VertexId),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Field {
    To(Option<Key>),
    Whole(u32),
    Real(f64),
    Byte(u8),
}

/// One record at one mark
#[derive(Debug, Clone, PartialEq)]
struct Record {
    kind: Kind,
    /// The length of a record that ends in a list
    length: Option<u32>,
    fields: Vec<Field>,
}

impl Record {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            length: None,
            fields: Vec::new(),
        }
    }

    fn open(kind: Kind, length: usize) -> Self {
        Self {
            length: Some(length as u32),
            ..Self::new(kind)
        }
    }

    fn to(mut self, key: impl Into<Option<Key>>) -> Self {
        self.fields.push(Field::To(key.into()));
        self
    }

    fn none(mut self, count: usize) -> Self {
        let empty = std::iter::repeat_n(Field::To(None), count);
        self.fields.extend(empty);
        self
    }

    fn whole(mut self, value: u32) -> Self {
        self.fields.push(Field::Whole(value));
        self
    }

    fn real(mut self, value: f64) -> Self {
        self.fields.push(Field::Real(value));
        self
    }

    fn vector(self, [x, y, z]: Vector) -> Self {
        self.real(x).real(y).real(z)
    }

    fn byte(mut self, value: u8) -> Self {
        self.fields.push(Field::Byte(value));
        self
    }

    fn bytes(mut self, values: impl IntoIterator<Item = u8>) -> Self {
        self.fields.extend(values.into_iter().map(Field::Byte));
        self
    }

    fn sense(self, forward: bool) -> Self {
        self.byte(if forward { b'+' } else { b'-' })
    }
}

type State = BTreeMap<Key, Record>;

/// The tree's names for what the solid holds
pub trait Names {
    /// The integers that name a face
    fn face(&self, face: FaceId) -> Vec<u32>;
    /// The feature of a step
    fn feature(&self, step: usize) -> u32;
}

/// Gives each key one number for the whole stream
#[derive(Default)]
struct Numbers {
    records: BTreeMap<Key, u32>,
    ids: BTreeMap<Key, u32>,
}

impl Numbers {
    /// The number of a record that others name, which counts from 1 in its body
    fn id(&mut self, key: Key) -> u32 {
        let next = self.ids.len() as u32 + 1;
        *self.ids.entry(key).or_insert(next)
    }

    fn highest_id(&self) -> u32 {
        self.ids.len() as u32
    }

    fn cover(&mut self, state: &State) {
        for key in state.keys() {
            let next = self.records.len() as u32 + 1;
            self.records.entry(*key).or_insert(next);
        }
    }
}

/// Writes the solids after each step as one stream. The first is the state before any step and must be empty
pub fn partition(solids: &[Option<Solid>], names: &impl Names) -> Result<Vec<u8>> {
    ensure!(
        solids.first().is_some_and(Option::is_none) && solids.iter().skip(1).all(Option::is_some),
        "only the state before the first step has no solid"
    );
    let marks = solids.len() as u32;
    let mut numbers = Numbers::default();
    // later states first, so that the current solid has the low numbers
    let mut states: Vec<State> = solids
        .iter()
        .enumerate()
        .rev()
        .map(|(step, solid)| state(solid.as_ref(), step, marks - 1, names, &mut numbers))
        .collect();
    let highest = numbers.highest_id();
    for state in &mut states {
        // the count covers every record that the body ever had
        if let Some(Field::Whole(id)) = state
            .get_mut(&Key::Body)
            .and_then(|body| body.fields.first_mut())
        {
            *id = highest;
        }
        numbers.cover(state);
    }
    let mut out = Vec::new();
    for transmission in [current(&states[0], &numbers), changes(&states, &numbers)] {
        section(&mut out, &transmission)?;
    }
    Ok(out)
}

/// The first transmission
fn current(state: &State, numbers: &Numbers) -> Vec<u8> {
    let mut out = header("partition");
    write_all(&mut out, state.iter(), numbers, false);
    out.extend(TERMINATOR);
    out
}

/// The second transmission, from the current mark back to the first one
fn changes(states: &[State], numbers: &Numbers) -> Vec<u8> {
    let mut out = header("deltas");
    let last = states.len() as u32 - 1;
    let partition = numbers.records.len() as u32 + 1;
    let place = |mark: u32| partition + 1 + mark;
    kind(&mut out, Kind::Partition);
    pointer(&mut out, partition);
    pointer(&mut out, place(last));
    out.extend(last.to_be_bytes());
    for (at, now) in states.iter().enumerate() {
        let mark = last - at as u32;
        let empty = State::new();
        let before = states.get(at + 1).unwrap_or(&empty);
        let made = now.iter().filter(|(key, _)| !before.contains_key(key));
        let made: Vec<_> = if at + 1 < states.len() {
            made.collect()
        } else {
            Vec::new()
        };
        let removed: Vec<_> = before
            .iter()
            .filter(|(key, _)| !now.contains_key(key))
            .collect();
        let older = before.iter();
        let older: Vec<_> = older
            .filter(|(key, record)| now.get(key).is_some_and(|new| new != *record))
            .collect();

        kind(&mut out, Kind::Mark);
        pointer(&mut out, place(mark));
        for link in [
            mark.checked_sub(1).map(place),
            (mark < last).then(|| place(mark + 1)),
            None,
            None,
        ] {
            pointer(&mut out, link.unwrap_or(0));
        }
        for count in [made.len(), removed.len(), older.len(), mark as usize] {
            out.extend((count as u32).to_be_bytes());
        }
        // the change goes back from this mark
        out.push(0);
        out.extend(mark.to_be_bytes());
        if at + 1 == states.len() {
            // nothing comes before the first mark, so it has no change to state
            out.extend(TERMINATOR);
            break;
        }
        write_all(&mut out, removed, numbers, true);
        out.extend(TERMINATOR);
        for (key, record) in made {
            pointer(&mut out, numbers.records[key]);
            kind(&mut out, record.kind);
        }
        pointer(&mut out, 0);
        out.extend((older.len() as u32).to_be_bytes());
        write_all(&mut out, older, numbers, true);
        out.extend(TERMINATOR);
    }
    out
}

pub(super) fn header(what: &str) -> Vec<u8> {
    let description = format!(": TRANSMIT FILE ({what}) created by modeller version 1300000");
    let mut out = b"PS\0\0".to_vec();
    // the first length has two bytes and the second has four
    out.extend((description.len() as u16).to_be_bytes());
    out.extend(description.as_bytes());
    out.extend((SCHEMA.len() as u32).to_be_bytes());
    out.extend(SCHEMA.as_bytes());
    // no user fields
    out.extend(0_u32.to_be_bytes());
    out
}

/// Adds one compressed section, whose length counts everything after it
fn section(out: &mut Vec<u8>, bytes: &[u8]) -> Result<()> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes)?;
    let packed = encoder.finish()?;
    let sizes = [bytes.len(), packed.len()].map(u32::try_from);
    let length = u32::try_from(SECTION.len() + 8 + packed.len() + LAST_FRAME.len())?;
    out.extend(length.to_le_bytes());
    out.extend(SECTION);
    for size in sizes {
        out.extend(size?.to_le_bytes());
    }
    out.extend(packed);
    out.extend(LAST_FRAME);
    Ok(())
}

fn kind(out: &mut Vec<u8>, kind: Kind) {
    out.extend((kind as u16).to_be_bytes());
}

/// One more than the number, or below zero one more than its rest with the quotient behind it
fn pointer(out: &mut Vec<u8>, to: u32) {
    if to < HALF {
        out.extend((to as i16 + 1).to_be_bytes());
    } else {
        out.extend((-((to % HALF) as i16) - 1).to_be_bytes());
        out.extend(((to / HALF) as i16).to_be_bytes());
    }
}

fn write_all<'a>(
    out: &mut Vec<u8>,
    records: impl IntoIterator<Item = (&'a Key, &'a Record)>,
    numbers: &Numbers,
    marked: bool,
) {
    for (key, record) in records {
        kind(out, record.kind);
        if let Some(length) = record.length {
            out.extend(length.to_be_bytes());
        }
        pointer(out, numbers.records[key]);
        for field in &record.fields {
            match field {
                Field::To(to) => {
                    pointer(out, to.map_or(0, |key| numbers.records[&key]));
                    if marked {
                        out.push(PRESENT);
                    }
                }
                Field::Whole(value) => out.extend(value.to_be_bytes()),
                Field::Real(value) => out.extend(value.to_be_bytes()),
                Field::Byte(value) => out.push(*value),
            }
        }
    }
}

/// Every record at the mark after `step`
fn state(
    solid: Option<&Solid>,
    step: usize,
    last: u32,
    names: &impl Names,
    numbers: &mut Numbers,
) -> State {
    let mut state = State::new();
    let world = Record::new(Kind::World)
        .none(2)
        .to(solid.map(|_| Key::Body))
        .none(4)
        .byte(1)
        .to(Key::Definition(Family::Face))
        .whole(last)
        .whole(step as u32);
    state.insert(Key::World, world);
    for (at, family) in Family::ALL.into_iter().enumerate() {
        definition(&mut state, family, Family::ALL.get(at + 1).copied());
    }
    if let Some(solid) = solid {
        Builder {
            solid,
            numbers,
            state: &mut state,
        }
        .write(names, names.feature(step));
    }
    state
}

fn definition(state: &mut State, family: Family, next: Option<Family>) {
    let name = family.name();
    let identifier = Record::open(Kind::Identifier, name.len()).bytes(name.bytes());
    state.insert(Key::Identifier(family), identifier);
    let fields = family.fields();
    let record = Record::open(Kind::Definition, fields.len())
        .to(next.map(Key::Definition))
        .to(Key::Identifier(family))
        // any two distinct numbers
        .whole(9000 + family as u32)
        .bytes([0; 8])
        .none(1)
        // no source we may use orders the owners, so the first twelve kinds are all allowed
        .bytes((0..14).map(|owner| u8::from(owner < 12)))
        .bytes(fields.iter().copied());
    state.insert(Key::Definition(family), record);
}

struct Builder<'a> {
    solid: &'a Solid,
    numbers: &'a mut Numbers,
    state: &'a mut State,
}

/// The neighbours of `at` in a list, before and after
fn beside<T: Copy>(list: &[T], at: usize) -> [Option<T>; 2] {
    let before = at.checked_sub(1).and_then(|at| list.get(at));
    [before, list.get(at + 1)].map(|item| item.copied())
}

impl Builder<'_> {
    /// Starts a record that others can name
    fn entity(&mut self, kind: Kind, key: Key, attributes: Option<Key>) -> Record {
        Record::new(kind).whole(self.numbers.id(key)).to(attributes)
    }

    fn put(&mut self, key: Key, record: Record) {
        self.state.insert(key, record);
    }

    fn write(mut self, names: &impl Names, feature: u32) {
        self.body(feature);
        self.spaces();
        let solid = self.solid;
        let faces: Vec<FaceId> = solid.faces.iter().map(|face| face.id).collect();
        for (at, face) in solid.faces.iter().enumerate() {
            let [before, after] = beside(&faces, at);
            self.face(face, before, after);
            self.name(face.id, before, after, &names.face(face.id));
        }
        self.edges();
        self.vertices();
    }

    fn body(&mut self, feature: u32) {
        let first = self.solid.faces[0].id;
        let edge = self.solid.edges[0].id;
        let vertex = self.solid.vertices[0].0;
        let body = Record::new(Kind::Body)
            // `partition` replaces this with the highest number
            .whole(0)
            .to(Key::Modifier)
            .to(Key::Attributes)
            .none(4)
            .real(SIZE_BOX)
            .real(PRECISION)
            .none(3)
            .byte(1)
            .to(Key::World)
            // a solid, without nominal geometry
            .byte(1)
            .byte(1)
            .to(Key::Shell(true))
            .to(Key::Surface(first))
            .to(Key::Curve(edge))
            .to(Key::Point(vertex))
            .to(Key::Region(false))
            .to(Key::Edge(edge))
            .to(Key::Vertex(vertex));
        self.put(Key::Body, body);

        // one chain for each family
        let list = Record::new(Kind::List)
            .whole(0)
            .to(Key::Body)
            .none(2)
            .whole(4)
            .whole(2)
            .whole(20)
            .whole(0)
            .to(Key::AttributeBlock)
            .to(Key::AttributeBlock)
            .whole(1)
            .byte(0);
        self.put(Key::Attributes, list);
        let block = Record::open(Kind::ListBlock, 20)
            .whole(2)
            .none(1)
            .to(Key::Name(first))
            .to(Key::Modifier)
            .none(18);
        self.put(Key::AttributeBlock, block);

        let id = self.numbers.id(Key::Modifier);
        let modifier = Record::open(Kind::Attribute, 2)
            .whole(id)
            .to(Key::Definition(Family::Modifier))
            .to(Key::Body)
            .none(4)
            .none(1)
            .to(Key::ModifierValue);
        self.put(Key::Modifier, modifier);
        let value = Record::open(Kind::Integers, 1).whole(feature);
        self.put(Key::ModifierValue, value);
    }

    /// The material is on the back of every face and the space outside on its front
    fn spaces(&mut self) {
        let first = Key::Face(self.solid.faces[0].id);
        for solid in [false, true] {
            let other = |wanted: bool| (solid != wanted).then_some(Key::Region(wanted));
            let region = self
                .entity(Kind::Region, Key::Region(solid), None)
                .to(Key::Body)
                .to(other(true))
                .to(other(false))
                .to(Key::Shell(solid))
                .byte(if solid { b'S' } else { b'V' });
            self.put(Key::Region(solid), region);
        }
        let inner = self
            .entity(Kind::Shell, Key::Shell(true), None)
            .to(Key::Body)
            .none(1)
            .to(first)
            .none(2)
            .to(Key::Region(true))
            .none(1);
        self.put(Key::Shell(true), inner);
        let outer = self
            .entity(Kind::Shell, Key::Shell(false), None)
            .none(5)
            .to(Key::Region(false))
            .to(first);
        self.put(Key::Shell(false), outer);
    }

    fn face(&mut self, face: &Face, before: Option<FaceId>, after: Option<FaceId>) {
        let own = Key::Face(face.id);
        let [previous, next] = [before, after].map(|face| face.map(Key::Face));
        let outward = match face.surface {
            Surface::Plane { .. } => true,
            Surface::Cylinder { outward, .. } => outward,
        };
        let record = self
            .entity(Kind::Face, own, Some(Key::Name(face.id)))
            .real(UNSET)
            .to(next)
            .to(previous)
            .to(Key::Loop(face.id, 0))
            .to(Key::Shell(true))
            .to(Key::Surface(face.id))
            .sense(outward)
            .none(2)
            .to(next)
            .to(previous)
            .to(Key::Shell(false));
        self.put(own, record);

        let key = Key::Surface(face.id);
        let kind = match face.surface {
            Surface::Plane { .. } => Kind::Plane,
            Surface::Cylinder { .. } => Kind::Cylinder,
        };
        let record = self
            .entity(kind, key, None)
            .to(own)
            .to(after.map(Key::Surface))
            .to(before.map(Key::Surface))
            .none(1)
            .sense(true);
        let record = match face.surface {
            Surface::Plane { through, normal, x } => {
                record.vector(through).vector(normal).vector(x)
            }
            Surface::Cylinder {
                through,
                axis,
                x,
                radius,
                ..
            } => record.vector(through).vector(axis).real(radius).vector(x),
        };
        self.put(key, record);

        for (at, uses) in face.loops.iter().enumerate() {
            let key = Key::Loop(face.id, at);
            let next = (at + 1 < face.loops.len()).then_some(Key::Loop(face.id, at + 1));
            let record = self
                .entity(Kind::Loop, key, None)
                .to(Key::Fin(uses[0].edge, uses[0].forward))
                .to(own)
                .to(next);
            self.put(key, record);
        }
    }

    fn name(
        &mut self,
        face: FaceId,
        before: Option<FaceId>,
        after: Option<FaceId>,
        integers: &[u32],
    ) {
        let key = Key::Name(face);
        let id = self.numbers.id(key);
        let record = Record::open(Kind::Attribute, 4)
            .whole(id)
            .to(Key::Definition(Family::Face))
            .to(Key::Face(face))
            .none(2)
            .to(after.map(Key::Name))
            .to(before.map(Key::Name))
            .none(2)
            .to(Key::NameValue(face))
            .none(1);
        self.put(key, record);
        let value = integers.iter().fold(
            Record::open(Kind::Integers, integers.len()),
            |record, value| record.whole(*value),
        );
        self.put(Key::NameValue(face), value);
    }

    fn edges(&mut self) {
        let solid = self.solid;
        // the loop of each side of an edge, with the sides after and before it
        let mut around = BTreeMap::new();
        for face in &solid.faces {
            for (at, uses) in face.loops.iter().enumerate() {
                for place in 0..uses.len() {
                    let fin = |place: usize| {
                        let u = uses[place % uses.len()];
                        Key::Fin(u.edge, u.forward)
                    };
                    let links = [
                        Key::Loop(face.id, at),
                        fin(place + 1),
                        fin(place + uses.len() - 1),
                    ];
                    around.insert(fin(place), links);
                }
            }
        }
        let ids: Vec<EdgeId> = solid.edges.iter().map(|edge| edge.id).collect();
        let mut last = BTreeMap::new();
        for (at, edge) in solid.edges.iter().enumerate() {
            let [before, after] = beside(&ids, at);
            let own = Key::Edge(edge.id);
            let record = self
                .entity(Kind::Edge, own, None)
                .real(UNSET)
                .to(Key::Fin(edge.id, true))
                .to(before.map(Key::Edge))
                .to(after.map(Key::Edge))
                .to(Key::Curve(edge.id))
                .none(2)
                .to(Key::Body);
            self.put(own, record);
            self.curve(edge, before, after);
            for forward in [true, false] {
                let fin = Key::Fin(edge.id, forward);
                let end = edge.ends.map(|[from, to]| if forward { to } else { from });
                let [circuit, next, previous] = around[&fin];
                let record = Record::new(Kind::Fin)
                    .none(1)
                    .to(circuit)
                    .to(next)
                    .to(previous)
                    .to(end.map(Key::Vertex))
                    .to(Key::Fin(edge.id, !forward))
                    .to(own)
                    .none(1)
                    .to(end.and_then(|end| last.insert(end, fin)))
                    .sense(forward);
                self.put(fin, record);
            }
        }
        // the side that was put last at a corner starts its chain
        let ids: Vec<VertexId> = solid.vertices.iter().map(|(id, _)| *id).collect();
        for (at, id) in ids.iter().enumerate() {
            let [before, after] = beside(&ids, at);
            let record = self
                .entity(Kind::Vertex, Key::Vertex(*id), None)
                .to(last.get(id).copied())
                .to(before.map(Key::Vertex))
                .to(after.map(Key::Vertex))
                .to(Key::Point(*id))
                .real(UNSET)
                .to(Key::Body);
            self.put(Key::Vertex(*id), record);
        }
    }

    fn curve(&mut self, edge: &Edge, before: Option<EdgeId>, after: Option<EdgeId>) {
        let key = Key::Curve(edge.id);
        let kind = match edge.line {
            Line::Straight { .. } => Kind::Line,
            Line::Circle { .. } => Kind::Circle,
        };
        let record = self
            .entity(kind, key, None)
            .to(Key::Edge(edge.id))
            .to(after.map(Key::Curve))
            .to(before.map(Key::Curve))
            .none(1)
            .sense(true);
        let record = match edge.line {
            Line::Straight { through, along } => record.vector(through).vector(along),
            Line::Circle {
                centre,
                normal,
                x,
                radius,
            } => record.vector(centre).vector(normal).vector(x).real(radius),
        };
        self.put(key, record);
    }

    fn vertices(&mut self) {
        let solid = self.solid;
        let ids: Vec<VertexId> = solid.vertices.iter().map(|(id, _)| *id).collect();
        for (at, (id, point)) in solid.vertices.iter().enumerate() {
            let [before, after] = beside(&ids, at);
            let key = Key::Point(*id);
            let record = self
                .entity(Kind::Point, key, None)
                .to(Key::Vertex(*id))
                .to(after.map(Key::Point))
                .to(before.map(Key::Point))
                .vector(*point);
            self.put(key, record);
        }
    }
}

/// Embed the shared neutral transmission without the standalone text preamble
pub(super) fn fixed(xb: &[u8]) -> Result<Vec<u8>> {
    use eyre::OptionExt;
    let at = xb
        .windows(4)
        .position(|p| p == b"PS\0\0")
        .ok_or_eyre("missing XB header")?;
    let xb = &xb[at..];
    let n = u16::from_be_bytes(xb.get(4..6).ok_or_eyre("short XB header")?.try_into()?) as usize;
    let mut current = header("partition");
    let data = xb.get(6 + n..).ok_or_eyre("short XB transmission")?;
    let schema = &current[current.len() - SCHEMA.len() - 8..];
    current.extend_from_slice(
        data.strip_prefix(schema)
            .ok_or_eyre("unexpected XB schema or user fields")?,
    );
    let mut out = Vec::new();
    section(&mut out, &current)?;
    section(&mut out, &changes(&[State::new()], &Numbers::default()))?;
    Ok(out)
}
