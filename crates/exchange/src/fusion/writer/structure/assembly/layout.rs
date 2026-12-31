//! What each kind of record holds, field by field
//!
//! `layouts.txt` states the fields of all kinds that a part can have. A record is read by them from
//! its first byte to its last one, so only a field that names a record can give the number of one.
//! A record that does not fit is an error

mod source;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::LazyLock;

use eyre::{OptionExt, Result, WrapErr, bail, ensure, eyre};

use super::super::bytes::{Reader, Writer};
use super::super::segment::{HEADER, Record, Segment};

static LAYOUTS: LazyLock<Result<Layouts>> =
    LazyLock::new(|| Layouts::parse(include_str!("layouts.txt")));

/// A kind of record that has a layout
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Kind(usize);

/// What the records of a kind belong to
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The file, which has them once under the same numbers as all other files
    Design,
    /// The component of the whole design alone
    Root,
    /// Any component
    Component,
    /// The steps and lists of a design with several components
    Assembly,
}

/// One value of a record
#[derive(Clone, Debug)]
enum Form {
    Zeros(usize),
    Flag,
    Byte,
    Word,
    Long,
    Half,
    Real,
    Ascii,
    Text,
    /// The key of the record itself
    Own {
        is_optional: bool,
    },
    Reference {
        to: BTreeSet<Kind>,
        is_optional: bool,
    },
    Number(BTreeSet<Kind>),
    NumberText(BTreeSet<Kind>),
    Step,
    /// The token of a face or a body with the steps that made it
    Maker,
    Across,
    Header,
    Many(Vec<Field>),
    Unless(Vec<Field>),
    Properties(BTreeMap<&'static str, Vec<Field>>),
    Named(BTreeMap<&'static str, Vec<Field>>),
}

#[derive(Clone, Debug)]
struct Field {
    label: Option<&'static str>,
    form: Form,
}

/// All records of a kind
#[derive(Clone, Debug)]
struct Layout {
    name: &'static str,
    place: Place,
    /// Nothing for a kind that is only named by others
    fields: Vec<Field>,
}

/// The layouts of all kinds
#[derive(Clone, Debug)]
struct Layouts {
    all: Vec<Layout>,
    /// The kinds by their type and its version
    kinds: BTreeMap<(&'static str, u32), Kind>,
}

impl Layouts {
    fn of(&self, kind: Kind) -> &Layout {
        &self.all[kind.0]
    }
}

/// A design with the layouts of its records
#[derive(Clone, Debug)]
pub struct Design<'a> {
    layouts: &'static Layouts,
    segment: &'a Segment,
    records: BTreeMap<u64, &'a Record>,
}

impl<'a> Design<'a> {
    /// Finds all records of a design
    pub fn of(segment: &'a Segment) -> Result<Self> {
        let layouts = LAYOUTS.as_ref().map_err(|error| eyre!("{error:#}"))?;
        let records = segment.records().iter().map(|own| (own.id, own)).collect();
        Ok(Self {
            layouts,
            segment,
            records,
        })
    }

    /// The record with a number
    pub fn record(&self, id: u64) -> Result<&'a Record> {
        let found = self.records.get(&id).copied();
        found.ok_or_eyre(format!("there is no record {id}"))
    }

    fn kind(&self, id: u64) -> Result<Kind> {
        let own = self.segment.type_of(self.record(id)?);
        let found = self.layouts.kinds.get(&(own.guid.as_str(), own.version));
        found.copied().ok_or_else(|| {
            let (guid, version) = (&own.guid, own.version);
            eyre!("record {id} is a {guid} in version {version}, which has no layout")
        })
    }

    fn layout(&self, id: u64) -> Result<&'static Layout> {
        Ok(self.layouts.of(self.kind(id)?))
    }

    /// The name of the kind of a record
    pub fn name(&self, id: u64) -> Result<&'static str> {
        Ok(self.layout(id)?.name)
    }

    /// What a record belongs to
    pub fn place(&self, id: u64) -> Result<Place> {
        Ok(self.layout(id)?.place)
    }

    /// The only one of some records that is of a kind
    pub fn only_of(&self, ids: impl IntoIterator<Item = u64>, name: &str) -> Result<u64> {
        let mut found = Vec::new();
        for id in ids {
            if self.name(id)? == name {
                found.push(id);
            }
        }
        match found.as_slice() {
            &[one] => Ok(one),
            all => bail!("{} records of kind {name} and not one", all.len()),
        }
    }

    /// The only record of a kind
    pub fn only(&self, name: &str) -> Result<u64> {
        self.only_of(self.all_named(name)?, name)
    }

    /// The only record of a kind that a design can lack
    pub fn only_if_any(&self, name: &str) -> Result<Option<u64>> {
        let all = self.all_named(name)?;
        if all.is_empty() {
            return Ok(None);
        }
        self.only_of(all, name).map(Some)
    }

    /// All records of a kind
    pub fn all_named(&self, name: &str) -> Result<Vec<u64>> {
        let mut kinds = self.layouts.kinds.iter();
        let kind = kinds.find(|(_, kind)| self.layouts.of(**kind).name == name);
        let (&(guid, _), _) = kind.ok_or_eyre(format!("there is no kind {name}"))?;
        let all = self.records.values();
        let own = all.filter(|record| self.segment.type_of(record).guid == guid);
        Ok(own.map(|record| record.id).collect())
    }

    /// Reads a record by its layout
    pub fn read(&self, id: u64) -> Result<Read<'a>> {
        self.read_as(self.record(id)?)
    }

    /// Reads a form that a record of the design has or gets
    fn read_as<'r>(&self, record: &'r Record) -> Result<Read<'r>> {
        let (id, layout) = (record.id, self.layout(record.id)?);
        ensure!(
            !layout.fields.is_empty(),
            "no layout tells what the {} {id} holds",
            layout.name
        );
        let mut walk = Walk {
            design: self,
            record,
            r: Reader::new(&record.body),
            found: Vec::new(),
            has_second: false,
        };
        let done = walk.fields(&layout.fields).and_then(|()| walk.end());
        done.wrap_err_with(|| {
            let at = walk.r.position();
            format!("the {} {id} has another form at byte {at}", layout.name)
        })?;
        Ok(Read {
            record,
            found: walk.found,
        })
    }

    /// The numbers of all records
    pub fn ids(&self) -> impl Iterator<Item = u64> {
        self.records.keys().copied()
    }

    /// Checks all records that have fields, and with them that nothing names a missing record
    pub fn check(&self) -> Result<()> {
        for &id in self.records.keys() {
            if !self.layout(id)?.fields.is_empty() {
                self.read(id)?;
            }
        }
        Ok(())
    }
}

/// A value that code asks for or that changes with the numbers of records and steps
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// A reference, or a null one
    Reference(Option<u64>),
    /// The number of a record alone
    Number(u64),
    /// The number of a record as a text
    NumberText(u64),
    /// The key of the record itself
    Own,
    /// The lasting number of a step
    Step(u64),
    /// The same as an ASCII text
    StepToken(u64),
    /// The number of a record in another segment
    Across(u64),
    /// A number that is none of a record
    Long(u64),
    /// The same with four bytes
    Word(u32),
    /// A text
    Text(String),
    /// A count and what it counts
    Many,
}

/// A value with its place in a record
#[derive(Clone, Debug)]
pub struct Found {
    label: Option<&'static str>,
    /// The bytes that hold it
    pub at: Range<usize>,
    pub value: Value,
}

/// The values of a record
#[derive(Clone, Debug)]
pub struct Read<'a> {
    record: &'a Record,
    found: Vec<Found>,
}

/// The new form of a value
#[derive(Clone, Copy, Debug)]
pub enum New<'a> {
    Reference(Option<u64>),
    /// References after their count
    List(&'a [u64]),
    Word(u32),
    Long(u64),
    Text(&'a str),
}

/// The values of a record after a change, and where its second header stands in them
pub type Changed = (Vec<u8>, Option<usize>);

impl Read<'_> {
    /// All values that change with the numbers of records and steps
    pub fn found(&self) -> &[Found] {
        &self.found
    }

    fn one(&self, label: &str) -> Result<&Found> {
        let mut all = self.found.iter().filter(|own| own.label == Some(label));
        let one = all
            .next()
            .ok_or_else(|| eyre!("record {} has no {label}", self.record.id))?;
        ensure!(
            all.next().is_none(),
            "record {} has several of {label}",
            self.record.id
        );
        Ok(one)
    }

    /// Whether the record has a field
    pub fn has(&self, label: &str) -> bool {
        self.found.iter().any(|own| own.label == Some(label))
    }

    /// Where a field starts
    pub fn start(&self, label: &str) -> Result<usize> {
        Ok(self.one(label)?.at.start)
    }

    /// The record that a field names, if it names one
    pub fn optional(&self, label: &str) -> Result<Option<u64>> {
        match self.one(label)?.value {
            Value::Reference(id) => Ok(id),
            _ => bail!("{label} is no reference"),
        }
    }

    /// The record that a field names
    pub fn link(&self, label: &str) -> Result<u64> {
        let id = self.optional(label)?;
        id.ok_or_else(|| eyre!("{label} of record {} names nothing", self.record.id))
    }

    /// The records that a list refers to
    pub fn links(&self, label: &str) -> Result<Vec<u64>> {
        let list = self.one(label)?;
        ensure!(list.value == Value::Many, "{label} is no list");
        let within = |own: &&Found| list.at.start < own.at.start && own.at.end <= list.at.end;
        let links = self.found.iter().filter(within);
        let links = links.filter_map(|own| match own.value {
            Value::Reference(id) => id,
            _ => None,
        });
        Ok(links.collect())
    }

    /// A text
    pub fn text(&self, label: &str) -> Result<&str> {
        match &self.one(label)?.value {
            Value::Text(text) => Ok(text),
            _ => bail!("{label} is no text"),
        }
    }

    /// A number with four bytes
    pub fn word(&self, label: &str) -> Result<u32> {
        match self.one(label)?.value {
            Value::Word(word) => Ok(word),
            _ => bail!("{label} is no number"),
        }
    }

    /// All records that this one names
    pub fn names(&self) -> impl Iterator<Item = u64> {
        self.found.iter().filter_map(|own| match own.value {
            Value::Reference(id) => id,
            Value::Number(id) | Value::NumberText(id) => Some(id),
            _ => None,
        })
    }

    /// The record with other values in some fields
    pub fn with(&self, new: &[(&str, New)]) -> Result<Changed> {
        let mut changes = Vec::with_capacity(new.len());
        for (label, new) in new {
            let own = self.one(label)?;
            let mut out = Writer::default();
            match (&own.value, new) {
                (Value::Reference(_), New::Reference(Some(id))) => out.reference(*id),
                (Value::Reference(_), New::Reference(None)) => out.null(),
                (Value::Many, New::List(ids)) => {
                    out.count(ids.len())?;
                    for &id in *ids {
                        out.reference(id);
                    }
                    &mut out
                }
                (Value::Word(_), New::Word(word)) => out.u32(*word),
                (Value::Long(_) | Value::Across(_), New::Long(long)) => out.u64(*long),
                (Value::Text(_), New::Text(text)) => out.utf16(text)?,
                (old, new) => bail!("{label} is {old:?} and cannot be {new:?}"),
            };
            changes.push((own.at.clone(), out.0));
        }
        self.changed(changes)
    }

    /// The record with other bytes in some places
    pub fn changed(&self, mut changes: Vec<(Range<usize>, Vec<u8>)>) -> Result<Changed> {
        changes.sort_by_key(|(at, _)| at.start);
        let old = &self.record.body;
        let mut second = self.record.paired;
        let mut body = Vec::with_capacity(old.len());
        let mut done = 0;
        for (at, new) in changes {
            let before = old.get(done..at.start);
            let before = before.ok_or_eyre("two changes of a record meet")?;
            body.extend(before);
            if self.record.paired.is_some_and(|header| header >= at.end) {
                second = second.map(|header| header - at.len() + new.len());
            }
            body.extend(new);
            done = at.end;
        }
        body.extend(&old[done..]);
        Ok((body, second))
    }
}

/// Gives fields of a record new values, and checks that the record still has its form
pub fn set(segment: &mut Segment, id: u64, new: &[(&str, New)]) -> Result<()> {
    let design = Design::of(segment)?;
    let (body, paired) = design.read(id)?.with(new)?;
    let kind = design.record(id)?.kind;
    let record = Record {
        id,
        kind,
        body,
        paired,
    };
    design.read_as(&record)?;
    *segment.get_mut(id)? = record;
    Ok(())
}

struct Walk<'r, 'd> {
    design: &'d Design<'d>,
    record: &'r Record,
    r: Reader<'r>,
    found: Vec<Found>,
    has_second: bool,
}

impl Walk<'_, '_> {
    fn fields(&mut self, fields: &[Field]) -> Result<()> {
        fields.iter().try_for_each(|field| self.field(field))
    }

    fn end(&self) -> Result<()> {
        ensure!(self.r.left() == 0, "{} bytes are left", self.r.left());
        ensure!(
            self.has_second == self.record.paired.is_some(),
            "the second header is at another place"
        );
        Ok(())
    }

    fn field(&mut self, field: &Field) -> Result<()> {
        let from = self.r.position();
        let place = self.found.len();
        let Some(value) = self.value(&field.form)? else {
            return Ok(());
        };
        let is_plain = matches!(
            value,
            Value::Long(_) | Value::Word(_) | Value::Text(_) | Value::Across(_) | Value::Many
        );
        if is_plain && field.label.is_none() {
            return Ok(());
        }
        let at = match value {
            Value::Across(_) => from + 1..from + 1 + 8,
            _ => from..self.r.position(),
        };
        let label = field.label;
        self.found.insert(place, Found { label, at, value });
        Ok(())
    }

    fn value(&mut self, form: &Form) -> Result<Option<Value>> {
        match form {
            Form::Zeros(count) => {
                let own = self.r.take(*count)?;
                ensure!(
                    own.iter().all(|&byte| byte == 0),
                    "blank bytes hold {own:?}"
                );
            }
            Form::Flag => {
                self.flag()?;
            }
            Form::Byte => {
                self.r.u8()?;
            }
            Form::Half => {
                let own = f32::from_bits(self.r.u32()?);
                ensure!(own.is_finite(), "{own} is no number");
            }
            Form::Real => {
                let own = self.r.f64()?;
                ensure!(own.is_finite(), "{own} is no number");
            }
            Form::Ascii => {
                self.r.ascii()?;
            }
            Form::Word => return Ok(Some(Value::Word(self.r.u32()?))),
            Form::Long => return Ok(Some(Value::Long(self.r.u64()?))),
            Form::Text => return Ok(Some(Value::Text(self.text()?))),
            Form::Own { is_optional } => {
                let text = self.r.utf16()?;
                if *is_optional && text.is_empty() {
                    return Ok(None);
                }
                ensure!(text == key(self.record.id), "{text:?} is not its own key");
                return Ok(Some(Value::Own));
            }
            Form::Reference { to, is_optional } => {
                let id = self.r.reference()?;
                match id {
                    Some(id) => self.target(id, to)?,
                    None => ensure!(*is_optional, "a reference names nothing"),
                }
                return Ok(Some(Value::Reference(id)));
            }
            Form::Number(to) => {
                let id = self.r.u64()?;
                self.target(id, to)?;
                return Ok(Some(Value::Number(id)));
            }
            Form::NumberText(to) => {
                let text = self.r.utf16()?;
                let id = text.parse();
                let id = id.wrap_err_with(|| format!("{text:?} is no number of a record"))?;
                self.target(id, to)?;
                return Ok(Some(Value::NumberText(id)));
            }
            Form::Step => return Ok(Some(Value::Step(self.r.u64()?))),
            Form::Maker => self.maker()?,
            Form::Across => {
                ensure!(self.r.u8()? == 1, "a reference to another segment is null");
                let id = self.r.u64()?;
                ensure!(self.r.take(2)? == [0, 1], "{id} is in the same segment");
                self.r.u32()?;
                return Ok(Some(Value::Across(id)));
            }
            Form::Header => {
                ensure!(
                    self.record.paired == Some(self.r.position()),
                    "the second header is at another place"
                );
                self.r.take(HEADER)?;
                self.has_second = true;
            }
            Form::Many(fields) => {
                for _ in 0..self.r.count(1)? {
                    self.fields(fields)?;
                }
                return Ok(Some(Value::Many));
            }
            Form::Unless(fields) => {
                if !self.flag()? {
                    self.fields(fields)?;
                }
            }
            Form::Properties(known) => {
                if self.flag()? {
                    for _ in 0..self.r.count(1)? {
                        let fields = self.named(known)?;
                        self.r.ascii()?;
                        self.fields(fields)?;
                    }
                }
            }
            Form::Named(known) => {
                let fields = self.named(known)?;
                self.fields(fields)?;
            }
        }
        Ok(None)
    }

    fn flag(&mut self) -> Result<bool> {
        match self.r.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            other => bail!("{other} is no flag"),
        }
    }

    fn text(&mut self) -> Result<String> {
        let text = self.r.utf16()?;
        let id = text.strip_prefix(KEY).and_then(|id| id.parse().ok());
        ensure!(
            id.is_none_or(|id| !self.design.records.contains_key(&id)),
            "the text {text} names a record"
        );
        Ok(text)
    }

    fn named<'k>(&mut self, known: &'k BTreeMap<&'static str, Vec<Field>>) -> Result<&'k [Field]> {
        let name = self.r.ascii()?;
        let fields = known.get(name.as_str());
        Ok(fields.ok_or_eyre(format!("no layout tells what {name} holds"))?)
    }

    fn target(&self, id: u64, to: &BTreeSet<Kind>) -> Result<()> {
        let kind = self.design.kind(id)?;
        ensure!(
            to.contains(&kind),
            "no layout lets it name the {} {id}",
            self.design.layouts.of(kind).name
        );
        Ok(())
    }

    /// The token of a body is the number of its step, and no steps follow
    fn maker(&mut self) -> Result<()> {
        let from = self.r.position();
        let token = self.r.ascii()?;
        let end = self.r.position();
        self.r.u32()?;
        let steps = self.r.count(8)?;
        if steps == 0 {
            let step = token.parse();
            let step = step.wrap_err_with(|| format!("{token:?} is no number of a step"))?;
            self.note(from..end, Value::StepToken(step));
            ensure!(self.r.take(4)? == [0; 4], "a body has more than a step");
        }
        for _ in 0..steps {
            let from = self.r.position();
            let step = Value::Step(self.r.u64()?);
            self.note(from..self.r.position(), step);
        }
        Ok(())
    }

    fn note(&mut self, at: Range<usize>, value: Value) {
        self.found.push(Found {
            label: None,
            at,
            value,
        });
    }
}

/// What the key of a record starts with
const KEY: &str = "0_";

/// The text by which the table of components finds a record
pub fn key(id: u64) -> String {
    format!("{KEY}{id}")
}

#[cfg(test)]
pub mod test_support;
#[cfg(test)]
mod tests;
