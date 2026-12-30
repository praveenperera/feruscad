//! A solid as the kernel of Fusion stores it: numbered entities that point at each other, and in
//! `.smbh` files the changes that each step of the timeline made to them

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use eyre::{OptionExt, Result, bail, ensure, eyre};

use super::bytes::{Reader, Writer};
use super::spline;

const MAGIC: &[u8; 14] = b"ASM BinaryFile";

/// Where a use of an edge names the edge
pub const COEDGE_EDGE: usize = 6;
/// Where an edge names one of its uses
const EDGE_USE: usize = 7;
/// The place in a body of the tag that the tables of the design find it by
pub const BODY_TAG: usize = 1;
/// The place of the next free tag at the start of a history. All Fusion files that have been read
/// give one above the tags of their bodies
const HISTORY_FREE_TAG: usize = 3;

/// How many bytes a whole number takes
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    /// Four, as most files have it
    Four,
    /// Eight
    Eight,
}

impl Width {
    fn read(self, r: &mut Reader) -> Result<i64> {
        Ok(match self {
            Self::Four => r.u32()?.cast_signed().into(),
            Self::Eight => r.i64()?,
        })
    }

    fn write(self, out: &mut Writer, value: i64) -> Result<()> {
        match self {
            Self::Four => out.u32(i32::try_from(value)?.cast_unsigned()),
            Self::Eight => out.i64(value),
        };
        Ok(())
    }
}

/// One value of an entity
#[derive(Clone, Debug, PartialEq)]
pub enum Token {
    /// A whole number
    Int(i64),
    /// A number with a fraction
    Real(f64),
    /// A text with the width in bytes of its length
    Text(TextWidth, Vec<u8>),
    /// Yes or no
    Is(bool),
    /// Another entity by its number, or -1 for none
    Ref(i64),
    /// The last part of a name
    Name(String),
    /// An earlier part of a name, which names a base class
    Base(String),
    /// Starts a nested value
    Open,
    /// Ends a nested value
    Close,
    /// A place in cm
    Place([f64; 3]),
    /// A direction or a length along one
    Way([f64; 3]),
    /// A choice
    Choice(i64),
    /// A place on a surface
    Flat([f64; 2]),
    /// Any other value with its tag
    Other(u8, Vec<u8>),
}

/// How a text states its length
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextWidth {
    /// In one byte
    One,
    /// In two bytes
    Two,
    /// In a whole number
    Whole,
    /// In a whole number, for the literal texts of a newer tag
    Literal,
}

/// The values between two end marks
pub type Entity = Vec<Token>;

/// The start of a stream
#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    /// The size of its whole numbers
    pub width: Width,
    /// The version of the save format, where 23100 is 231.0
    pub version: u32,
    /// How many entities follow, or 0 where the writer did not say
    pub count: i64,
    /// The number of the first entity that another one owns
    pub first_owned: i64,
    /// Whether changes follow, and the revision of the save format
    pub flags: i64,
    /// The program, its version and the date
    pub texts: [String; 3],
    /// The scale and the two tolerances of the kernel
    pub scales: [f64; 3],
}

/// A whole stream
#[derive(Clone, Debug, PartialEq)]
pub struct Stream {
    /// Its start
    pub head: Head,
    /// Everything between end marks
    pub entities: Vec<Entity>,
}

impl Stream {
    /// Reads a stream
    pub fn read(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.starts_with(MAGIC), "not a kernel stream");
        let mut r = Reader::at(bytes, MAGIC.len());
        let width = match r.u8()? {
            b'4' => Width::Four,
            b'8' => Width::Eight,
            other => bail!("numbers of width {other:#x}"),
        };
        let version = r.u32()?;
        if width == Width::Eight {
            ensure!(r.u32()? == 0, "the start holds another value");
        }
        let (count, first_owned) = (width.read(&mut r)?, width.read(&mut r)?);
        let flags = width.read(&mut r)?;
        let mut text = || match token(&mut r, width)? {
            Some(Token::Text(TextWidth::One, text)) => Ok(String::from_utf8(text)?),
            other => bail!("{other:?} is no text"),
        };
        let texts = [text()?, text()?, text()?];
        let mut real = || match token(&mut r, width)? {
            Some(Token::Real(value)) => Ok(value),
            other => bail!("{other:?} is no number"),
        };
        let scales = [real()?, real()?, real()?];
        let head = Head {
            width,
            version,
            count,
            first_owned,
            flags,
            texts,
            scales,
        };

        let (mut entities, mut own, mut depth) = (Vec::new(), Vec::new(), 0_usize);
        while r.left() > 0 {
            match token(&mut r, width)? {
                Some(value) => {
                    match value {
                        Token::Open => depth += 1,
                        Token::Close => {
                            depth = depth
                                .checked_sub(1)
                                .ok_or_eyre("a nested value never starts")?;
                        }
                        _ => {}
                    }
                    own.push(value);
                }
                None => {
                    ensure!(depth == 0, "a nested value never ends");
                    entities.push(std::mem::take(&mut own));
                }
            }
        }
        entities.push(own);
        Ok(Self { head, entities })
    }

    /// Writes the stream in the form that Fusion opens, or fails when a record has no such form
    pub fn write(mut self) -> Result<Vec<u8>> {
        self.normalize_for_fusion();
        spline::share(&mut self.entities);
        self.link_edges_to_uses()?;
        self.free_a_tag()?;
        for entity in &self.entities {
            check_entity(entity)?;
        }
        let Head {
            width,
            version,
            count,
            first_owned,
            flags,
            texts,
            scales,
        } = &self.head;
        let mut out = Writer::default();
        out.raw(MAGIC)
            .u8(if *width == Width::Eight { b'8' } else { b'4' })
            .u32(*version);
        if *width == Width::Eight {
            out.zeros(4);
        }
        for number in [*count, *first_owned, *flags] {
            width.write(&mut out, number)?;
        }
        for text in texts {
            put(
                &mut out,
                *width,
                &Token::Text(TextWidth::One, text.clone().into_bytes()),
            )?;
        }
        for &scale in scales {
            put(&mut out, *width, &Token::Real(scale))?;
        }
        for (number, entity) in self.entities.iter().enumerate() {
            if number > 0 {
                out.u8(0x11);
            }
            for value in entity {
                put(&mut out, *width, value)?;
            }
        }
        Ok(out.0)
    }

    /// Where the changes start, or the end mark of a stream without them
    pub fn active(&self) -> usize {
        // a stream of one solid that no timeline made ends with a lone mark of a state
        let ends = [
            "Begin-of-ASM-History-Data-history_stream",
            "delta_state",
            "End-of-ASM-data",
        ];
        let mut names = self.entities.iter().map(|e| name(e));
        names
            .position(|n| ends.contains(&n.as_str()))
            .unwrap_or(self.entities.len())
    }

    /// Adds entities to what the only step of a history made. A stream without a history stays as it is
    pub fn tell_made(&mut self, added: Range<usize>) -> Result<()> {
        let mut steps = self.entities.iter_mut();
        let Some((step, rows)) = steps.find_map(|entity| {
            let is_state = name(entity) == "delta_state";
            let rows = is_state.then(|| changes(entity).map_or(0, |rows| rows.len()))?;
            (rows > 0).then_some((entity, rows))
        }) else {
            return Ok(());
        };
        let end = step.len() - values(step).len() + FIRST_CHANGE + CHANGE * rows;
        let mut made = Vec::with_capacity(CHANGE * added.len());
        for place in added {
            made.extend([
                Token::Int(1),
                Token::Ref(-1),
                Token::Ref(i64::try_from(place)?),
            ]);
        }
        step.splice(end..end, made);
        Ok(())
    }

    /// Points each edge that names no use of itself at the first one. All edges in Fusion files name
    /// one, and the kernel follows it from a curved edge to the faces beside it
    pub fn link_edges_to_uses(&mut self) -> Result<()> {
        let end = self.active();
        let active = &mut self.entities[..end];
        let mut uses = BTreeMap::new();
        for (place, entity) in active.iter().enumerate() {
            if name(entity).ends_with("coedge") {
                let Some(Token::Ref(edge)) = values(entity).get(COEDGE_EDGE) else {
                    bail!("coedge {place} names no edge");
                };
                uses.entry(usize::try_from(*edge)?)
                    .or_insert(i64::try_from(place)?);
            }
        }
        for (edge, first) in uses {
            let entity = active.get_mut(edge).ok_or_eyre("a loose reference")?;
            let names = entity.len() - values(entity).len();
            match entity.get_mut(names + EDGE_USE) {
                Some(Token::Ref(own)) if *own < 0 => *own = first,
                Some(Token::Ref(_)) => {}
                other => bail!("edge {edge} has {other:?} instead of its use"),
            }
        }
        Ok(())
    }

    /// The entities of each state by their numbers, from the last state to the first
    ///
    /// The entities of the last state have their places as numbers. The ones that only earlier states
    /// have are numbered after them, in the order in which they follow the states
    pub fn states(&self) -> Result<Vec<BTreeMap<usize, &[Token]>>> {
        let active = self.active();
        let is_state = |entity: &&Entity| name(entity) == "delta_state";
        let mut steps: Vec<_> = self.entities.iter().filter(is_state).collect();
        steps.sort_by_key(|step| std::cmp::Reverse(state_number(step)));
        let first_old = self.entities.iter().rposition(|entity| is_state(&entity));
        let old = first_old.map_or(&[][..], |last| &self.entities[last + 1..]);
        let old = |number: usize| {
            let entity = number.checked_sub(active).and_then(|place| old.get(place));
            let entity = entity.ok_or_eyre("a state names no earlier entity")?;
            Ok::<_, eyre::Report>(&entity[history_section_prefix_len(entity)..])
        };
        let mut now: BTreeMap<usize, &[Token]> = self.entities[..active]
            .iter()
            .map(Vec::as_slice)
            .enumerate()
            .collect();
        let mut states = vec![now.clone()];
        for step in steps {
            let changes = changes(step)?;
            if changes.is_empty() {
                continue;
            }
            for change in changes {
                match change {
                    [None, None] => bail!("an empty change"),
                    [None, Some(made)] => {
                        now.remove(&made);
                    }
                    [Some(before), Some(changed)] => {
                        now.insert(changed, old(before)?);
                    }
                    [Some(before), None] => {
                        now.insert(before, old(before)?);
                    }
                }
            }
            states.push(now.clone());
        }
        Ok(states)
    }

    /// Fails unless each edge of the solid and of its earlier states names a use of itself
    pub fn check_edges_name_uses(&self) -> Result<()> {
        for (back, state) in self.states()?.into_iter().enumerate() {
            for (number, edge) in state.iter().filter(|(_, own)| name(own) == "edge") {
                let place = || format!("edge {number} of the state {back} before the last");
                let Some(Token::Ref(first)) = values(edge).get(EDGE_USE) else {
                    bail!("{} has no place for its use", place());
                };
                let first = usize::try_from(*first)
                    .ok()
                    .and_then(|first| state.get(&first))
                    .filter(|entity| name(entity) == "coedge")
                    .ok_or_else(|| eyre!("{} names no use", place()))?;
                ensure!(
                    values(first).get(COEDGE_EDGE) == Some(&Token::Ref((*number).try_into()?)),
                    "{} names a use of another edge",
                    place()
                );
            }
        }
        Ok(())
    }

    /// Fails unless the bodies have tags of their own, and the history gives the next free one
    ///
    /// Fusion looks bodies up by their tags in the history. One that is not there leaves the file
    /// without a body until it is computed again
    pub fn check_body_tags(&self) -> Result<()> {
        let mut seen = BTreeSet::new();
        for entity in &self.entities[..self.active()] {
            if let Some(tag) = body_tag(entity)? {
                ensure!(seen.insert(tag), "two bodies have the tag {tag}");
            }
        }
        let (Some(head), Some(newest)) = (self.history_head(), self.newest_tag()?) else {
            return Ok(());
        };
        let Some(Token::Int(free)) = values(&self.entities[head]).get(HISTORY_FREE_TAG) else {
            bail!("the history gives no free tag");
        };
        ensure!(
            newest < *free,
            "a body has the tag {newest}, and the history gives {free} as the next free one"
        );
        Ok(())
    }

    /// Raises the next free tag of the history above the tags of all bodies
    fn free_a_tag(&mut self) -> Result<()> {
        let (Some(head), Some(newest)) = (self.history_head(), self.newest_tag()?) else {
            return Ok(());
        };
        let entity = &mut self.entities[head];
        let names = entity.len() - values(entity).len();
        let Some(Token::Int(free)) = entity.get_mut(names + HISTORY_FREE_TAG) else {
            bail!("the history gives no free tag");
        };
        *free = (*free).max(newest + 1);
        Ok(())
    }

    fn history_head(&self) -> Option<usize> {
        let mut entities = self.entities.iter();
        entities.position(|entity| name(entity).ends_with("history_stream"))
    }

    /// The highest tag of a body now or in an earlier state
    fn newest_tag(&self) -> Result<Option<i64>> {
        let mut newest = None;
        for entity in &self.entities {
            newest = newest.max(body_tag(&entity[history_section_prefix_len(entity)..])?);
        }
        Ok(newest)
    }

    /// Normalizes ASM 231+ records emitted by `cadmpeg-codec-f3d` to match native Autodesk Fusion
    /// `.smb`/`.smbh` streams so `SMIRestore::execute_restore` loads them without corruption errors
    fn normalize_for_fusion(&mut self) {
        self.join_history_end();
        for entity in &mut self.entities {
            normalize_entity(entity);
        }
    }

    // the mark that ends a history is the start of the record after it. Fusion reads an end byte
    // between them as an empty record and calls the file corrupt
    fn join_history_end(&mut self) {
        let is_alone = |e: &Entity| history_section_prefix_len(e) == e.len() && !e.is_empty();
        if let Some(at) = self.entities.iter().position(is_alone)
            && at + 1 < self.entities.len()
        {
            let next = self.entities.remove(at + 1);
            self.entities[at].extend(next);
        }
    }
}

fn check_entity(entity: &[Token]) -> Result<()> {
    let start = history_section_prefix_len(entity);
    ensure!(
        start == 0 || entity.len() > start,
        "the end of the history is its own record"
    );
    // a spline is a nested construction in all Fusion files, and never a bare list of poles
    let bare = match &entity[start..] {
        [Token::Base(sub), Token::Name(kind), rest @ ..] => match (sub.as_str(), kind.as_str()) {
            ("intcurve", "curve") => Some(("curve", rest)),
            ("spline", "surface") => Some(("surface", rest)),
            _ => None,
        },
        _ => None,
    };
    if let Some((kind, rest)) = bare {
        ensure!(
            rest.contains(&Token::Open),
            "Fusion cannot open the stored form of a free-form {kind}, use STEP for this part"
        );
    }
    Ok(())
}

/// The construction that Fusion stores around the poles of an edge that no feature made
fn exact_curve(poles: impl IntoIterator<Item = Token>) -> Entity {
    let name = |text: &str| Token::Name(text.to_owned());
    let mut curve = vec![
        Token::Open,
        name("exact_int_cur"),
        Token::Int(23100),
        Token::Choice(0),
    ];
    curve.extend(poles);
    // the fit tolerance of an exact curve, then no surfaces and no curves on them
    curve.push(Token::Real(0.0));
    curve.extend(["null_surface", "null_surface", "nullbs", "nullbs"].map(name));
    curve.extend([const { Token::Is(false) }; 2]);
    curve.extend([const { Token::Int(0) }; 4]);
    // the descending range means that none was recorded
    curve.extend([
        Token::Is(true),
        Token::Real(1.0),
        Token::Is(true),
        Token::Real(0.0),
    ]);
    curve.extend([const { Token::Choice(0) }; 2]);
    curve.push(Token::Close);
    curve.extend([const { Token::Is(false) }; 2]);
    curve
}

fn normalize_entity(entity: &mut Entity) {
    let start = history_section_prefix_len(entity);
    let body = &mut entity[start..];
    match body {
        [Token::Name(kind), Token::Text(..)] if kind == "asmheader" => {
            entity.splice(start + 1..start + 1, [Token::Ref(-1), Token::Int(-1)]);
        }
        [Token::Name(kind), ..] if kind == "region" => {
            *kind = "lump".to_owned();
        }
        [
            Token::Base(sub),
            Token::Name(kind),
            Token::Ref(_),
            Token::Int(_),
            Token::Ref(_),
            Token::Place(_),
            Token::Way(_),
            Token::Way(_),
            Token::Is(_),
        ] if sub == "plane" && kind == "surface" => {
            entity.extend([
                Token::Is(false),
                Token::Is(false),
                Token::Is(false),
                Token::Is(false),
            ]);
        }
        [
            Token::Base(sub),
            Token::Name(kind),
            Token::Ref(_),
            Token::Int(_),
            Token::Ref(_),
            Token::Place(_),
            Token::Way(_),
        ] if sub == "straight" && kind == "curve" => {
            entity.extend([Token::Is(false), Token::Is(false)]);
        }
        [
            Token::Base(sub),
            Token::Name(kind),
            Token::Ref(_),
            Token::Int(_),
            Token::Ref(_),
            Token::Place(_),
            Token::Way(_),
            Token::Way(_),
            Token::Real(_),
        ] if sub == "ellipse" && kind == "curve" => {
            entity.extend([Token::Is(false), Token::Is(false)]);
        }
        [
            Token::Base(sub),
            Token::Name(kind),
            Token::Ref(_),
            Token::Int(_),
            Token::Ref(_),
            Token::Is(_),
            Token::Name(form),
            ..,
        ] if sub == "intcurve" && kind == "curve" && ["nubs", "nurbs"].contains(&form.as_str()) => {
            let poles = entity.split_off(start + 6);
            entity.extend(exact_curve(poles));
        }
        _ => {}
    }
}

fn history_section_prefix_len(entity: &[Token]) -> usize {
    match entity {
        [
            Token::Base(a),
            Token::Base(b),
            Token::Base(c),
            Token::Base(d),
            Token::Name(e),
            ..,
        ] if a == "End" && b == "of" && c == "ASM" && d == "History" && e == "Section" => 5,
        _ => 0,
    }
}

fn state_number(step: &[Token]) -> Option<i64> {
    match values(step).first() {
        Some(Token::Int(number)) => Some(*number),
        _ => None,
    }
}

/// Where the first change stands in a step, and how many values each one has
const FIRST_CHANGE: usize = 12;
const CHANGE: usize = 3;

/// What a step did: the number of what it changed or took away, and of what it changed or made
fn changes(step: &[Token]) -> Result<Vec<[Option<usize>; 2]>> {
    let number = |token: &Token| match token {
        Token::Ref(number) => Ok(usize::try_from(*number).ok()),
        other => bail!("a state has {other:?} instead of an entity"),
    };
    let rows = values(step).get(FIRST_CHANGE..).unwrap_or_default();
    let rows = rows.chunks(CHANGE);
    rows.take_while(|row| row.first() == Some(&Token::Int(1)))
        .map(|row| match row {
            [_, before, after] => Ok([number(before)?, number(after)?]),
            _ => bail!("a state ends within a change"),
        })
        .collect()
}

/// The tag by which the tables of the design find a body in the history, if this is a body with one.
/// Bodies that no timeline made can do without, which files from Fusion state as -1
pub fn body_tag(entity: &[Token]) -> Result<Option<i64>> {
    if name(entity) != "body" {
        return Ok(None);
    }
    match values(entity).get(BODY_TAG) {
        Some(Token::Int(-1)) => Ok(None),
        Some(Token::Int(tag)) => {
            ensure!(*tag >= 0, "a body has the tag {tag}");
            Ok(Some(*tag))
        }
        other => bail!("a body has {other:?} instead of a tag"),
    }
}

/// The values of an entity after its name
pub fn values(entity: &[Token]) -> &[Token] {
    let names = entity
        .iter()
        .take_while(|t| matches!(t, Token::Name(_) | Token::Base(_)));
    &entity[names.count()..]
}

/// The name of an entity, with its base classes from the most derived one on
pub fn name(entity: &[Token]) -> String {
    let parts = entity.iter().map_while(|t| match t {
        Token::Name(part) | Token::Base(part) => Some(part.as_str()),
        _ => None,
    });
    parts.collect::<Vec<_>>().join("-")
}

/// The next value, or nothing for an end mark
fn token(r: &mut Reader, width: Width) -> Result<Option<Token>> {
    let at = r.position();
    let three = |r: &mut Reader| Ok::<_, eyre::Report>([r.f64()?, r.f64()?, r.f64()?]);
    let long = |r: &mut Reader| Ok::<_, eyre::Report>(usize::try_from(width.read(r)?)?);
    Ok(Some(match r.u8()? {
        tag @ 0x02 => Token::Other(tag, r.take(1)?.to_vec()),
        tag @ 0x03 => Token::Other(tag, r.take(2)?.to_vec()),
        0x04 => Token::Int(width.read(r)?),
        tag @ 0x05 => Token::Other(tag, r.take(4)?.to_vec()),
        0x06 => Token::Real(r.f64()?),
        0x07 => {
            let count = r.u8()?.into();
            Token::Text(TextWidth::One, r.take(count)?.to_vec())
        }
        0x08 => {
            let count = u16::from_le_bytes([r.u8()?, r.u8()?]).into();
            Token::Text(TextWidth::Two, r.take(count)?.to_vec())
        }
        0x09 => {
            let count = long(r)?;
            Token::Text(TextWidth::Whole, r.take(count)?.to_vec())
        }
        0x0a => Token::Is(true),
        0x0b => Token::Is(false),
        0x0c => Token::Ref(width.read(r)?),
        tag @ (0x0d | 0x0e) => {
            let count = r.u8()?.into();
            let text = String::from_utf8(r.take(count)?.to_vec())?;
            if tag == 0x0d {
                Token::Name(text)
            } else {
                Token::Base(text)
            }
        }
        0x0f => Token::Open,
        0x10 => Token::Close,
        0x11 => return Ok(None),
        0x12 => {
            let count = long(r)?;
            Token::Text(TextWidth::Literal, r.take(count)?.to_vec())
        }
        0x13 => Token::Place(three(r)?),
        0x14 => Token::Way(three(r)?),
        0x15 => Token::Choice(width.read(r)?),
        0x16 => Token::Flat([r.f64()?, r.f64()?]),
        tag @ 0x17 => Token::Other(tag, r.take(8)?.to_vec()),
        tag => bail!("no value starts with {tag:#x} at {at}"),
    }))
}

fn put(out: &mut Writer, width: Width, value: &Token) -> Result<()> {
    let long = |out: &mut Writer, tag: u8, value: i64| width.write(out.u8(tag), value);
    match value {
        Token::Int(v) => return long(out, 0x04, *v),
        Token::Real(v) => out.u8(0x06).f64(*v),
        Token::Text(TextWidth::One, text) => out.u8(0x07).u8(u8::try_from(text.len())?).raw(text),
        Token::Text(TextWidth::Two, text) => out
            .u8(0x08)
            .raw(&u16::try_from(text.len())?.to_le_bytes())
            .raw(text),
        Token::Text(TextWidth::Whole, text) => {
            long(out, 0x09, i64::try_from(text.len())?)?;
            out.raw(text)
        }
        Token::Text(TextWidth::Literal, text) => {
            long(out, 0x12, i64::try_from(text.len())?)?;
            out.raw(text)
        }
        Token::Is(true) => out.u8(0x0a),
        Token::Is(false) => out.u8(0x0b),
        Token::Ref(v) => return long(out, 0x0c, *v),
        Token::Name(text) => out
            .u8(0x0d)
            .u8(u8::try_from(text.len())?)
            .raw(text.as_bytes()),
        Token::Base(text) => out
            .u8(0x0e)
            .u8(u8::try_from(text.len())?)
            .raw(text.as_bytes()),
        Token::Open => out.u8(0x0f),
        Token::Close => out.u8(0x10),
        Token::Place(v) => out.u8(0x13).f64(v[0]).f64(v[1]).f64(v[2]),
        Token::Way(v) => out.u8(0x14).f64(v[0]).f64(v[1]).f64(v[2]),
        Token::Choice(v) => return long(out, 0x15, *v),
        Token::Flat(v) => out.u8(0x16).f64(v[0]).f64(v[1]),
        Token::Other(tag, bytes) => out.u8(*tag).raw(bytes),
    };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_for_fusion_repairs_asm_header_lump_and_unbounded_geometry() {
        let mut stream = Stream {
            head: Head {
                width: Width::Eight,
                version: 23100,
                count: 0,
                first_owned: 2,
                flags: 3,
                texts: [
                    "Autodesk Neutron".into(),
                    "ASM 231.6.3.65535 OSX".into(),
                    "Thu Jan  1 00:00:00 1970".into(),
                ],
                scales: [10.0, 1e-6, 1e-10],
            },
            entities: vec![
                vec![
                    Token::Name("asmheader".into()),
                    Token::Text(TextWidth::One, b"231.6.3.65535".to_vec()),
                ],
                vec![
                    Token::Name("region".into()),
                    Token::Ref(-1),
                    Token::Int(-1),
                    Token::Ref(-1),
                    Token::Ref(-1),
                    Token::Ref(3),
                    Token::Ref(1),
                ],
                vec![
                    Token::Base("plane".into()),
                    Token::Name("surface".into()),
                    Token::Ref(-1),
                    Token::Int(-1),
                    Token::Ref(-1),
                    Token::Place([0.0; 3]),
                    Token::Way([0.0, 0.0, 1.0]),
                    Token::Way([1.0, 0.0, 0.0]),
                    Token::Is(false),
                ],
                vec![
                    Token::Base("straight".into()),
                    Token::Name("curve".into()),
                    Token::Ref(-1),
                    Token::Int(-1),
                    Token::Ref(-1),
                    Token::Place([0.0; 3]),
                    Token::Way([1.0, 0.0, 0.0]),
                ],
                vec![
                    Token::Base("ellipse".into()),
                    Token::Name("curve".into()),
                    Token::Ref(-1),
                    Token::Int(-1),
                    Token::Ref(-1),
                    Token::Place([0.0; 3]),
                    Token::Way([0.0, 0.0, 1.0]),
                    Token::Way([1.0, 0.0, 0.0]),
                    Token::Real(1.0),
                ],
                vec![
                    Token::Base("End".into()),
                    Token::Base("of".into()),
                    Token::Base("ASM".into()),
                    Token::Base("History".into()),
                    Token::Name("Section".into()),
                ],
                vec![
                    Token::Base("plane".into()),
                    Token::Name("surface".into()),
                    Token::Ref(-1),
                    Token::Int(-1),
                    Token::Ref(-1),
                    Token::Place([0.0; 3]),
                    Token::Way([0.0, 0.0, 1.0]),
                    Token::Way([1.0, 0.0, 0.0]),
                    Token::Is(false),
                ],
                vec![
                    Token::Base("intcurve".into()),
                    Token::Name("curve".into()),
                    Token::Ref(-1),
                    Token::Int(-1),
                    Token::Ref(-1),
                    Token::Is(false),
                    Token::Name("nubs".into()),
                    Token::Int(1),
                ],
            ],
        };

        stream.normalize_for_fusion();
        let once = stream.entities.clone();
        stream.normalize_for_fusion();
        assert_eq!(stream.entities, once, "normalization must be idempotent");

        assert_eq!(
            stream.entities[0],
            vec![
                Token::Name("asmheader".into()),
                Token::Ref(-1),
                Token::Int(-1),
                Token::Text(TextWidth::One, b"231.6.3.65535".to_vec()),
            ]
        );
        assert_eq!(stream.entities[1][0], Token::Name("lump".into()));
        assert_eq!(stream.entities[2].len(), 13);
        assert_eq!(stream.entities[2][9..], [const { Token::Is(false) }; 4]);
        assert_eq!(stream.entities[3].len(), 9);
        assert_eq!(stream.entities[3][7..], [const { Token::Is(false) }; 2]);
        assert_eq!(stream.entities[4].len(), 11);
        assert_eq!(stream.entities[4][9..], [const { Token::Is(false) }; 2]);
        assert_eq!(stream.entities[5].len(), 18);
        assert_eq!(stream.entities[5][14..], [const { Token::Is(false) }; 4]);
        assert_eq!(stream.entities.len(), 7, "the mark joins the next record");
        assert_eq!(
            stream.entities[6][6..],
            exact_curve([Token::Name("nubs".into()), Token::Int(1)])
        );
    }

    #[test]
    fn a_history_gives_a_tag_that_no_body_has() {
        let body = |tag: i64| {
            vec![
                Token::Name("body".into()),
                Token::Ref(-1),
                Token::Int(tag),
                Token::Ref(-1),
            ]
        };
        let stream = |tags: [i64; 2], free: i64| {
            let mut history = ["Begin", "of", "ASM", "History"]
                .map(|part| Token::Base(part.into()))
                .to_vec();
            history.push(Token::Name("Data".into()));
            history.push(Token::Name("history_stream".into()));
            history.extend([4, 4, 0, free].map(Token::Int));
            Stream {
                head: Head {
                    width: Width::Eight,
                    version: 23100,
                    count: 0,
                    first_owned: 3,
                    flags: 3,
                    texts: [String::new(), String::new(), String::new()],
                    scales: [10.0, 1e-6, 1e-10],
                },
                entities: vec![body(tags[0]), body(tags[1]), history],
            }
        };
        stream([1, 0], 2).check_body_tags().unwrap();
        stream([-1, 0], 1).check_body_tags().unwrap();
        for free in [0, 1, 2, 9] {
            let written = stream([1, 0], free).write().unwrap();
            Stream::read(&written).unwrap().check_body_tags().unwrap();
        }
        for (tags, free, reason) in [
            ([1, 0], 1, "gives 1 as the next free one"),
            ([1, 1], 2, "two bodies have the tag 1"),
            ([0, -2], 1, "a body has the tag -2"),
        ] {
            let error = stream(tags, free).check_body_tags().unwrap_err();
            assert!(error.to_string().contains(reason), "{error}");
        }
    }

    #[test]
    fn writer_refuses_records_that_fusion_calls_corrupt() {
        let mark = ["End", "of", "ASM", "History"].map(|part| Token::Base(part.into()));
        let mut lone_mark = mark.to_vec();
        lone_mark.push(Token::Name("Section".into()));
        let bare_surface = vec![
            Token::Base("spline".into()),
            Token::Name("surface".into()),
            Token::Ref(-1),
            Token::Int(-1),
            Token::Ref(-1),
            Token::Is(false),
            Token::Name("nubs".into()),
        ];
        for (entity, reason) in [(lone_mark, "its own record"), (bare_surface, "use STEP")] {
            let stream = Stream {
                head: Head {
                    width: Width::Eight,
                    version: 23100,
                    count: 0,
                    first_owned: 2,
                    flags: 3,
                    texts: [String::new(), String::new(), String::new()],
                    scales: [10.0, 1e-6, 1e-10],
                },
                entities: vec![entity],
            };
            let error = stream.write().unwrap_err().to_string();
            assert!(error.contains(reason), "{error}");
        }
    }
}
