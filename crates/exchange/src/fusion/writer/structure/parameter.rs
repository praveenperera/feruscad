//! One named size with its equation

use eyre::{OptionExt, Result, bail, ensure};

use super::bytes::{Reader, Writer};
use super::segment::Segment;

/// The type of a parameter
pub const PARAMETER: &str = "7A6A3D31-BE74-4E19-9115-20642944C2E4";

/// How the versions of the record differ
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    /// Version 7
    Seven,
    /// Version 8
    Eight,
    /// Version 10, with four more bytes at the start
    Wide,
}

impl Form {
    fn of(version: u32) -> Result<Self> {
        Ok(match version {
            7 => Self::Seven,
            8 => Self::Eight,
            10 => Self::Wide,
            other => bail!("parameters of version {other} are not read"),
        })
    }

    /// How many flag bytes follow the equation
    fn flags(self) -> usize {
        match self {
            Self::Seven => 9,
            Self::Eight => 10,
            Self::Wide => 11,
        }
    }
}

/// What a size counts
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// Lengths, which are stored in cm and shown in mm
    Length,
    /// Angles, which are stored in radians and shown in degrees
    Angle,
    /// Plain numbers
    Number,
}

impl Unit {
    fn text(self) -> &'static str {
        match self {
            Self::Length => "mm",
            Self::Angle => "deg",
            Self::Number => "",
        }
    }
}

/// A size of an item with the way it is computed
#[derive(Clone, Debug, PartialEq)]
pub struct Formula {
    /// The name that equations use, or nothing for one that the file makes up
    pub name: Option<String>,
    /// The words that a person would type, such as `Width / 2`
    pub equation: String,
    /// The value now, in cm or radians
    pub value: f64,
    /// What it counts
    pub unit: Unit,
}

/// A named size
#[derive(Clone, Debug, PartialEq)]
pub struct Parameter {
    form: Form,
    /// Whether a rule for sheet metal holds it
    flag: u8,
    /// A number that is the same for all parameters of one component
    pub family: u32,
    /// A note of the person who made it
    pub comment: String,
    /// Its place among the parameters
    pub ordinal: u32,
    /// The record that uses it, or nothing for one that a person made
    pub owner: Option<u64>,
    /// How it is computed, in the words of a person, such as `Width / 2`
    pub equation: String,
    flags: Vec<u8>,
    /// What it is for, such as `AlongDistance`
    pub role: String,
    /// Its value when it is a text
    text: String,
    /// The unit that it is shown in
    pub unit: String,
    /// Its name in equations
    pub name: String,
    /// Its value in cm or radians
    pub value: f64,
    /// The list that it is in
    pub collection: u64,
}

impl Parameter {
    /// Reads the parameter with a number
    pub fn read(segment: &Segment, id: u64) -> Result<Self> {
        let record = segment.get(id)?;
        let kind = segment.type_of(record);
        ensure!(kind.guid == PARAMETER, "record {id} is no parameter");
        let form = Form::of(kind.version)?;
        let mut r = Reader::new(&record.body);
        ensure!(r.take(10)? == [0; 10], "parameter {id} has another start");
        let flag = r.u8()?;
        if form == Form::Wide {
            ensure!(r.u32()? == 0, "parameter {id} has another start");
        }
        let family = r.u32()?;
        ensure!(r.u8()? == 0, "parameter {id} has another start");
        let read = Self {
            form,
            flag,
            family,
            comment: r.utf16()?,
            ordinal: r.u32()?,
            owner: r.reference()?,
            equation: r.utf16()?,
            flags: r.take(form.flags())?.to_vec(),
            role: r.utf16()?,
            text: r.utf16()?,
            unit: r.utf16()?,
            name: r.utf16()?,
            value: r.f64()?,
            collection: {
                ensure!(r.u8()? == 0, "parameter {id} has another end");
                r.reference()?.ok_or_eyre("a parameter is in no list")?
            },
        };
        ensure!(r.left() == 0, "bytes follow parameter {id}");
        ensure!(read.encode()? == record.body, "parameter {id} is not kept");
        Ok(read)
    }

    /// A parameter like this one, for another size
    pub fn like(&self, ordinal: u32, owner: u64, role: &str, size: &Formula) -> Self {
        Self {
            form: self.form,
            flag: 0,
            family: self.family,
            comment: String::new(),
            ordinal,
            owner: Some(owner),
            equation: size.equation.clone(),
            flags: vec![0; self.form.flags()],
            role: role.to_owned(),
            text: String::new(),
            unit: size.unit.text().to_owned(),
            name: size.name.clone().unwrap_or_else(|| format!("d{ordinal}")),
            value: size.value,
            collection: self.collection,
        }
    }

    /// The bytes of the record
    pub fn encode(&self) -> Result<Vec<u8>> {
        let mut out = Writer::default();
        out.zeros(10).u8(self.flag);
        if self.form == Form::Wide {
            out.u32(0);
        }
        out.u32(self.family)
            .u8(0)
            .utf16(&self.comment)?
            .u32(self.ordinal);
        match self.owner {
            Some(owner) => out.reference(owner),
            None => out.null(),
        };
        out.utf16(&self.equation)?
            .raw(&self.flags)
            .utf16(&self.role)?
            .utf16(&self.text)?;
        out.utf16(&self.unit)?
            .utf16(&self.name)?
            .f64(self.value)
            .u8(0)
            .reference(self.collection);
        Ok(out.0)
    }
}

/// Sets how named sizes are computed
pub fn set_equations(
    segment: &mut Segment,
    equation: impl Fn(&str) -> Option<String>,
) -> Result<()> {
    let ids: Vec<u64> = segment
        .all_of(PARAMETER)
        .into_iter()
        .map(|r| r.id)
        .collect();
    for id in ids {
        let mut parameter = Parameter::read(segment, id)?;
        if let Some(equation) = equation(&parameter.name) {
            parameter.equation = equation;
            segment.get_mut(id)?.body = parameter.encode()?;
        }
    }
    Ok(())
}

/// All sizes of a segment by their records
pub fn all(segment: &Segment) -> Result<Vec<(u64, Parameter)>> {
    let ids = segment.all_of(PARAMETER).into_iter().map(|r| r.id);
    ids.map(|id| Ok((id, Parameter::read(segment, id)?)))
        .collect()
}
