// SPDX-License-Identifier: Apache-2.0
// Adapted from cadmpeg/cadmpeg @ 71c68fb86c24df517affbbd4332b94ee3fc9c56c (Apache-2.0)
// Modified for FerusCAD: follows the record layouts of `cadmpeg-codec-inventor` in
// `assembly/constraints.rs` and `assembly/segment_records.rs` for save version 25 only, and refuses
// a document where that reader would skip a record

//! Reads the components, constraints and parameters of a written assembly back

use super::assembly::{self, DocumentId};
use super::storage::{self, Allowance, File};
use crate::inventor::assembly::{GROUNDED, number, sign};
use crate::inventor::bytes::{Id, Reader};
use crate::inventor::document::{Container, Segment};
use crate::inventor::parameters::Operator;
use crate::inventor::rse::bulk::Record;
use crate::inventor::{class, package};
use crate::relationships::{
    ReadAssembly, ReadComponent, ReadGeometry, ReadMate, ReadRule, ReadSide, RelationshipError,
    Sense,
};
use crate::{Format, Inventory};
use eyre::{OptionExt, Result, bail, ensure};
use feruscad_kernel::{Solid, V3, v3};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

const DESIGN: &str = "AmDcSegmentType";
const GRAPHICS: &str = "AmGRxSegmentType";
/// How deep an equation can nest
const DEEPEST: usize = 64;

pub(in crate::inventor) fn read(
    bytes: &[u8],
    parts: &[(&str, &[u8])],
) -> Result<ReadAssembly, RelationshipError> {
    let read = document(bytes, parts);
    let read = read.map_err(|why| RelationshipError::Unreadable(format!("{why:#}")))?;
    let mut bodies = BTreeMap::new();
    for (name, part) in parts {
        let body = body(name, part);
        let body = body.map_err(|why| RelationshipError::Unreadable(format!("{name}: {why:#}")))?;
        bodies.insert(*name, body);
    }
    read.verified(|own| {
        let body = bodies.get(own.document.as_str()).cloned();
        body.ok_or_else(|| RelationshipError::Missing(own.document.clone()))
    })
}

/// The only body of a part file
fn body(name: &str, part: &[u8]) -> Result<Arc<Solid>> {
    let mut allowance = Allowance::new(128 << 20);
    let mut inventory = Inventory::new(name, Format::Ipt, Some(10.));
    let (_, file) = storage::read(
        part,
        &mut allowance,
        &mut inventory,
        name,
        Format::Ipt,
        None,
    )?;
    let File::Part(mut bodies) = file else {
        bail!("not a part")
    };
    let (Some(body), true) = (bodies.pop(), bodies.is_empty()) else {
        bail!("a part needs one body")
    };
    Ok(body.solid)
}

fn document(bytes: &[u8], parts: &[(&str, &[u8])]) -> Result<ReadAssembly> {
    let file = Container::read(bytes)?;
    let root = file.items.iter().find(|own| own.path == "/");
    ensure!(
        root.is_some_and(|own| own.class == package::Kind::Assembly.class()),
        "not an Inventor assembly"
    );
    let segments = file.segments()?;
    let [design] = segments
        .iter()
        .filter(|own| own.kind == DESIGN)
        .collect::<Vec<_>>()[..]
    else {
        bail!("expected one design segment")
    };
    let mut names = BTreeSet::new();
    let [graphics] = segments
        .iter()
        .filter(|own| own.kind == GRAPHICS)
        .collect::<Vec<_>>()[..]
    else {
        bail!("expected one graphics segment")
    };
    let mut components = linked(&file, graphics, parts)?;
    let design = Design::new(design)?;
    let occurrences = design.occurrences()?;
    ensure!(
        occurrences.len() == components.len(),
        "{} components have a design record and {} are linked",
        occurrences.len(),
        components.len()
    );
    for (index, component) in components.iter_mut().enumerate() {
        ensure!(
            names.insert(component.name.clone()),
            "two components {}",
            component.name
        );
        let occurrence = occurrences.get(&(index as u32 + 1));
        component.grounded = occurrence
            .ok_or_eyre("missing component record")?
            .is_grounded;
    }
    let (mates, holders) = design.constraints(&occurrences, &components)?;
    let mut parameters = Vec::new();
    for (at, name) in &design.parameters {
        let (value, text) = design.parameter(*at)?;
        if !holders.contains(at) {
            parameters.push((name.clone(), value.shown()));
        }
        ensure!(!text.is_empty(), "{name} has no equation");
    }
    Ok(ReadAssembly {
        components,
        mates,
        parameters,
    })
}

/// The files and places from the link stream and the graphics, with the identity of each file
fn linked(
    file: &Container,
    graphics: &Segment,
    parts: &[(&str, &[u8])],
) -> Result<Vec<ReadComponent>> {
    let links = file.stream("/UFRxDoc").ok_or_eyre("missing links")?;
    let records = graphics.bulk.records.iter();
    let places: Vec<u8> = records.flat_map(|own| own.payload.clone()).collect();
    let found = assembly::read(links, &places, &HashSet::new(), &mut Vec::new())?;
    let mut components = Vec::with_capacity(found.len());
    for (index, own) in found.into_iter().enumerate() {
        let name = own.label.strip_suffix(&format!("[{}]", index + 1));
        let name = name.ok_or_eyre("the components aren't numbered in order")?;
        let part = parts
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(&own.member));
        let (document, part) = part.ok_or_else(|| eyre::eyre!("missing part {}", own.member))?;
        let id = own.document_id.ok_or_eyre("a link has no document ID")?;
        let saved = crate::inventor::assembly::identity(part)?;
        id.verify(DocumentId::from_bytes(saved.document.0), document)?;
        components.push(ReadComponent {
            name: name.to_owned(),
            document: (*document).to_owned(),
            place: own.local,
            grounded: false,
        });
    }
    Ok(components)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    Length,
    Angle,
    Plain,
}

/// A value in mm, radians or a plain number
#[derive(Clone, Copy, Debug)]
struct Value {
    unit: Unit,
    value: f64,
}

impl Value {
    fn shown(self) -> f64 {
        match self.unit {
            Unit::Angle => self.value.to_degrees(),
            Unit::Length | Unit::Plain => self.value,
        }
    }
}

struct Occurrence {
    state: u32,
    is_grounded: bool,
}

/// The records of the design segment, which refer to each other by their place
struct Design<'a> {
    rows: &'a [Record],
    /// Record numbers and names in stored order
    parameters: Vec<(u32, String)>,
}

impl<'a> Design<'a> {
    fn new(segment: &'a Segment) -> Result<Self> {
        ensure!(
            segment.meta.version() == package::VERSION,
            "unknown version of the design segment"
        );
        let mut design = Self {
            rows: &segment.bulk.records,
            parameters: Vec::new(),
        };
        let mut names = BTreeSet::new();
        for (at, row) in design.all(class::PARAMETER) {
            let mut r = Reader::new(&row.payload);
            stamped(&mut r, at)?;
            let name = text(&mut r)?;
            ensure!(names.insert(name.clone()), "two parameters {name}");
            design.parameters.push((at, name));
        }
        Ok(design)
    }

    fn all(&self, class: Id) -> Vec<(u32, &'a Record)> {
        let rows = (1..).zip(self.rows);
        rows.filter(|(_, row)| row.id == class).collect()
    }

    fn get(&self, reference: u32) -> Result<(u32, &'a Record)> {
        let at = reference & 0x7fff_ffff;
        let row = (at as usize)
            .checked_sub(1)
            .and_then(|at| self.rows.get(at));
        Ok((at, row.ok_or_eyre("a reference leads nowhere")?))
    }

    /// The record behind a reference, which needs this class
    fn of(&self, reference: u32, class: Id) -> Result<(u32, Reader<'a>)> {
        let (at, row) = self.get(reference)?;
        ensure!(row.id == class, "record {at} has another class");
        Ok((at, Reader::new(&row.payload)))
    }

    /// Each component by its number
    fn occurrences(&self) -> Result<BTreeMap<u32, Occurrence>> {
        let mut found = BTreeMap::new();
        for (at, row) in self.all(class::ASSEMBLY_OCCURRENCE) {
            let mut r = Reader::new(&row.payload);
            stamped(&mut r, at)?;
            ensure!(list(&mut r)?.is_empty(), "an occurrence has a relation");
            let number = r.u32()?;
            let [state] = list(&mut r)?[..] else {
                bail!("a component has no single state")
            };
            ensure!(
                r.u32()? == 0
                    && r.u16()? == 0x0200
                    && r.u32()? == number
                    && text(&mut r)? == "DCx"
                    && r.u16()? == 1,
                "component {number} has another number"
            );
            r.finish()?;
            let (state, mut r) = self.of(state, class::OCCURRENCE_STATE)?;
            let flags = stamped(&mut r, state)?.flags;
            r.finish()?;
            ensure!(
                flags & !GROUNDED == 0,
                "component {number} has unknown flags"
            );
            let occurrence = Occurrence {
                state,
                is_grounded: flags == GROUNDED,
            };
            ensure!(
                found.insert(number, occurrence).is_none(),
                "two components {number}"
            );
        }
        Ok(found)
    }

    /// The number of the component that a copy of geometry comes from
    fn context(&self, reference: u32) -> Result<u32> {
        let (at, mut r) = self.of(reference, class::CONTEXT)?;
        start(&mut r, at)?;
        ensure!(r.take(6)? == [0; 6] && r.u32()? == 4, "unknown context");
        ensure!(text(&mut r)? == "DCx", "unknown context path");
        let path = text(&mut r)?;
        ensure!(r.u16()? == 1, "nested context");
        let number = r.u32()?;
        ensure!(
            path == number.to_string() && r.u32()? == 0 && r.u32()? == 0,
            "a context has two components"
        );
        ensure!(list(&mut r)?.is_empty() && r.u8()? == 1, "unknown context");
        r.finish()?;
        Ok(number)
    }

    /// The geometry of a side, in the coordinates of its part
    fn geometry(&self, reference: u32) -> Result<(u32, ReadGeometry)> {
        let (at, row) = self.get(reference)?;
        let mut r = Reader::new(&row.payload);
        stamped(&mut r, at)?;
        ensure!(r.u32()? == 0, "a copy has a form");
        let context = self.context(r.u32()?)?;
        ensure!(r.u32()? == 0 && r.u32()? == 0, "a copy has another source");
        let geometry = match row.id {
            class::PLANE => {
                ensure!(r.u32()? == 0, "a plane has unknown data");
                let (through, u, v) = (vector(&mut r)?, vector(&mut r)?, vector(&mut r)?);
                ensure!(
                    is_unit(u) && is_unit(v) && u.dot(v).abs() < 1e-9,
                    "bad plane"
                );
                ReadGeometry::Plane {
                    through: through * 10.,
                    normal: u.cross(v),
                }
            }
            class::AXIS => {
                ensure!(list(&mut r)?.is_empty(), "an axis has unknown data");
                let (through, direction) = (vector(&mut r)?, vector(&mut r)?);
                ensure!(is_unit(direction) && r.u8()? == 0, "bad axis");
                ReadGeometry::Axis {
                    through: through * 10.,
                    direction,
                }
            }
            class::DIRECTION => {
                let normal = vector(&mut r)?;
                ensure!(is_unit(normal), "bad direction");
                ReadGeometry::Normal(normal)
            }
            _ => bail!("a side has unknown geometry"),
        };
        r.finish()?;
        Ok((context, geometry))
    }

    /// All constraints, and the parameters that belong to them alone
    fn constraints(
        &self,
        occurrences: &BTreeMap<u32, Occurrence>,
        components: &[ReadComponent],
    ) -> Result<(Vec<ReadMate>, BTreeSet<u32>)> {
        let [(group, row)] = self.all(class::CONSTRAINTS)[..] else {
            bail!("expected one list of constraints")
        };
        let mut r = Reader::new(&row.payload);
        head(&mut r, group)?;
        ensure!(
            r.u32()? == u32::MAX && r.u32()? == 0,
            "unknown list of constraints"
        );
        let listed = list(&mut r)?;
        ensure!(
            list(&mut r)?.is_empty() && list(&mut r)?.is_empty(),
            "unknown constraint lists"
        );
        r.finish()?;
        ensure!(
            listed.len() == self.all(class::CONSTRAINT).len(),
            "a constraint is missing from the list"
        );
        let mut mates = Vec::with_capacity(listed.len());
        let mut holders = BTreeSet::new();
        let mut names = BTreeSet::new();
        for (index, reference) in listed.into_iter().enumerate() {
            let (at, mut r) = self.of(reference, class::CONSTRAINT)?;
            let label = head(&mut r, at)?.next;
            ensure!(r.u32()? == u32::MAX, "a constraint has a stamp");
            ensure!(
                r.u32()? & 0x7fff_ffff == group,
                "constraint in another group"
            );
            let kind = r.u8()?;
            let [stays, moves] = list(&mut r)?[..] else {
                bail!("a constraint needs two sides")
            };
            let [holder] = list(&mut r)?[..] else {
                bail!("a constraint needs one parameter")
            };
            ensure!(
                r.u8()? == 0 && r.u32()? as usize == index + 1 && r.u32()? == 0 && r.u8()? == 3,
                "a constraint is off or has another number"
            );
            r.finish()?;
            let name = self.label(label, at)?;
            ensure!(names.insert(name.clone()), "two constraints {name}");

            let side = |reference| -> Result<ReadSide> {
                let (at, mut r) = self.of(reference, class::SIDE)?;
                start(&mut r, at)?;
                let state = r.u32()? & 0x7fff_ffff;
                let (number, geometry) = self.geometry(r.u32()?)?;
                ensure!(r.u32()? == 0, "a side has unknown data");
                r.finish()?;
                ensure!(
                    occurrences
                        .get(&number)
                        .is_some_and(|own| own.state == state),
                    "a side of {name} belongs to two components"
                );
                let component = number as usize - 1;
                let place = components
                    .get(component)
                    .ok_or_eyre("unknown component")?
                    .place;
                Ok(ReadSide {
                    component,
                    geometry: geometry.placed(place),
                })
            };
            let sides = [side(stays)?, side(moves)?];

            let (at, mut r) = self.of(holder, class::HOLDER)?;
            start(&mut r, at)?;
            let role = r.u8()?;
            ensure!(r.u8()? == 0, "a constraint has a limit");
            let size = r.u32()? & 0x7fff_ffff;
            ensure!(r.u32()? == 0, "a parameter holder has unknown data");
            r.finish()?;
            holders.insert(size);
            let (value, expression) = self.parameter(size)?;
            let is_constant = !self.reads_parameter(size)?;
            let (rule, sense) = rule(kind, role, value, is_constant, &sides)?;
            mates.push(ReadMate {
                name,
                rule,
                sense,
                sides,
                expression: (!is_constant).then_some(expression),
            });
        }
        Ok((mates, holders))
    }

    fn label(&self, reference: u32, owner: u32) -> Result<String> {
        let (at, mut r) = self.of(reference, class::LABEL)?;
        start(&mut r, at)?;
        ensure!(r.take(8)? == [0; 8], "bad label");
        ensure!(
            r.u32()? & 0x7fff_ffff == owner,
            "a label names something else"
        );
        ensure!(r.take(8)? == [0; 8], "bad label");
        ensure!(r.u32()? == owner, "a label names something else");
        ensure!(list(&mut r)?.is_empty(), "a constraint has parts");
        let name = text(&mut r)?;
        ensure!(!name.is_empty() && r.take(16)? == [0; 16], "bad label");
        r.finish()?;
        Ok(name)
    }

    /// The saved value of a parameter, after its equation gave the same one
    fn parameter(&self, at: u32) -> Result<(Value, String)> {
        let (unit, formula, saved) = self.stored(at)?;
        let (value, text) = self.formula(formula, 0)?;
        ensure!(
            value.unit == unit && (value.value - saved).abs() < 1e-9 * saved.abs().max(1.),
            "a parameter doesn't have the value of its equation"
        );
        Ok((value, text))
    }

    fn stored(&self, at: u32) -> Result<(Unit, u32, f64)> {
        let (at, mut r) = self.of(at, class::PARAMETER)?;
        stamped(&mut r, at)?;
        text(&mut r)?;
        ensure!(r.u32()? == 0, "a parameter has unknown data");
        let unit = self.unit(r.u32()?)?;
        let formula = r.u32()?;
        let (value, model) = (real(&mut r)?, real(&mut r)?);
        ensure!(value == model, "a parameter has two values");
        ensure!(
            r.take(4)? == [0, 0, 0xff, 0xff],
            "a parameter has unknown data"
        );
        r.finish()?;
        let scale = if unit == Unit::Length { 10. } else { 1. };
        Ok((unit, formula, value * scale))
    }

    fn unit(&self, reference: u32) -> Result<Unit> {
        let (at, mut r) = self.of(reference, class::UNIT)?;
        start(&mut r, at)?;
        let one = [3, 0, 0, 0x30, 1, 0, 0, 0, 0, 0, 0, 0];
        ensure!(r.take(12)? == one, "unknown kind of unit");
        let (base, row) = self.get(r.u32()?)?;
        let none = [3, 0, 0, 0x30, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        ensure!(r.take(13)? == none, "unknown kind of unit");
        r.finish()?;
        let unit = match row.id {
            class::LENGTH | class::METRE => Unit::Length,
            class::ANGLE | class::DEGREE => Unit::Angle,
            class::UNITLESS => Unit::Plain,
            _ => bail!("unknown unit"),
        };
        let mut r = Reader::new(&row.payload);
        start(&mut r, base)?;
        let (magnitude, power) = (real(&mut r)?, real(&mut r)?);
        let expected = if row.id == class::METRE { 0.001 } else { 1. };
        ensure!(
            magnitude == expected && power == 1.,
            "a unit has another size"
        );
        r.finish()?;
        Ok(unit)
    }

    /// Whether an equation reads another parameter
    fn reads_parameter(&self, at: u32) -> Result<bool> {
        let mut pending = vec![self.stored(at)?.1];
        while let Some(at) = pending.pop() {
            let (at, row) = self.get(at)?;
            let mut r = Reader::new(&row.payload);
            start(&mut r, at)?;
            r.take(4)?;
            match row.id {
                class::NUMBER => {}
                class::SAME_AS => return Ok(true),
                class::NEGATIVE | class::BRACKETS => pending.push(r.u32()?),
                _ => pending.extend([r.u32()?, r.u32()?]),
            }
        }
        Ok(false)
    }

    /// Works out the records of an equation and writes it as text
    fn formula(&self, reference: u32, depth: usize) -> Result<(Value, String)> {
        ensure!(depth < DEEPEST, "an equation nests too deep");
        let (at, row) = self.get(reference)?;
        let mut r = Reader::new(&row.payload);
        start(&mut r, at)?;
        let unit = self.unit(r.u32()?)?;
        let inner = |r: &mut Reader<'_>| self.formula(r.u32()?, depth + 1);
        let found = match row.id {
            class::NUMBER => {
                let stored = real(&mut r)?;
                ensure!(r.take(6)? == [0; 6], "a number has unknown data");
                let value = if unit == Unit::Length {
                    stored * 10.
                } else {
                    stored
                };
                let value = Value { unit, value };
                let symbol = match unit {
                    Unit::Length => "mm",
                    Unit::Angle => "deg",
                    Unit::Plain => "ul",
                };
                (value, format!("{} {symbol}", number(value.shown())))
            }
            class::SAME_AS => {
                let at = r.u32()? & 0x7fff_ffff;
                let name = self.parameters.iter().find(|(own, _)| *own == at);
                let (_, name) = name.ok_or_eyre("an equation reads a missing parameter")?;
                let (unit, _, value) = self.stored(at)?;
                (Value { unit, value }, name.clone())
            }
            class::NEGATIVE => {
                let (own, text) = inner(&mut r)?;
                let value = Value {
                    value: -own.value,
                    ..own
                };
                (value, format!("-{text}"))
            }
            class::BRACKETS => {
                let (own, text) = inner(&mut r)?;
                (own, format!("({text})"))
            }
            class => {
                let operator = match class {
                    class::PLUS => Operator::Plus,
                    class::MINUS => Operator::Minus,
                    class::TIMES => Operator::Times,
                    class::OVER => Operator::Over,
                    _ => bail!("unknown equation record"),
                };
                let ((a, left), (b, right)) = (inner(&mut r)?, inner(&mut r)?);
                let value = match operator {
                    Operator::Plus => a.value + b.value,
                    Operator::Minus => a.value - b.value,
                    Operator::Times => a.value * b.value,
                    Operator::Over => a.value / b.value,
                };
                let text = format!("{left} {} {right}", sign(operator));
                (Value { unit, value }, text)
            }
        };
        r.finish()?;
        ensure!(found.0.unit == unit, "an equation has another unit");
        Ok(found)
    }
}

/// The rule that a constraint kind stands for with this geometry
fn rule(
    kind: u8,
    role: u8,
    value: Value,
    is_constant: bool,
    sides: &[ReadSide; 2],
) -> Result<(ReadRule, Sense)> {
    let is_angle = kind == 3;
    ensure!(
        (role, value.unit)
            == if is_angle {
                (4, Unit::Angle)
            } else {
                (3, Unit::Length)
            },
        "a constraint has the parameter of another kind"
    );
    let [stays, moves] = sides.each_ref().map(|side| side.geometry);
    Ok(match (kind, stays, moves) {
        (1, ReadGeometry::Axis { direction: a, .. }, ReadGeometry::Axis { direction: b, .. }) => {
            ensure!(value.value == 0. && is_constant, "axes with an offset");
            (ReadRule::Concentric, Sense::of(a, b))
        }
        (1 | 2, ReadGeometry::Plane { .. }, ReadGeometry::Plane { .. }) => {
            let sense = if kind == 1 {
                Sense::Opposed
            } else {
                Sense::Aligned
            };
            let rule = if value.value == 0. && is_constant {
                ReadRule::Coincident
            } else {
                ReadRule::Distance(value.value)
            };
            (rule, sense)
        }
        (3, ReadGeometry::Normal(_), ReadGeometry::Normal(_)) => {
            (ReadRule::Angle(value.shown()), Sense::Aligned)
        }
        _ => bail!("unknown constraint kind {kind}"),
    })
}

struct Head {
    next: u32,
    flags: u32,
}

/// The bytes that every record starts with
fn start(r: &mut Reader<'_>, at: u32) -> Result<()> {
    ensure!(
        r.u32()? == 0 && u32::from(r.u16()?) == at & 0xffff,
        "record {at} has another number"
    );
    Ok(())
}

fn head(r: &mut Reader<'_>, at: u32) -> Result<Head> {
    start(r, at)?;
    let (next, flags) = (r.u32()?, r.u32()?);
    r.take(4)?;
    ensure!(r.u32()? == at, "record {at} has another number");
    Ok(Head { next, flags })
}

/// The head of a record that has two empty stamps
fn stamped(r: &mut Reader<'_>, at: u32) -> Result<Head> {
    let found = head(r, at)?;
    ensure!(r.take(8)? == [0xff; 8], "record {at} has a stamp");
    Ok(found)
}

fn list(r: &mut Reader<'_>) -> Result<Vec<u32>> {
    ensure!(r.u16()? == 2 && r.u16()? == 0x3000, "missing list");
    let count = r.count()?;
    if count == 0 {
        return Ok(Vec::new());
    }
    ensure!(
        r.count()? == count && r.u32()? == 0,
        "a list has two lengths"
    );
    ensure!(count <= 16384, "a list is too long");
    (0..count).map(|_| r.u32()).collect()
}

fn text(r: &mut Reader<'_>) -> Result<String> {
    Ok(String::from_utf16(&r.utf16()?)?)
}

fn real(r: &mut Reader<'_>) -> Result<f64> {
    let value = f64::from_le_bytes(r.array()?);
    ensure!(value.is_finite(), "a number isn't finite");
    Ok(value)
}

fn vector(r: &mut Reader<'_>) -> Result<V3> {
    Ok(v3(real(r)?, real(r)?, real(r)?))
}

fn is_unit(v: V3) -> bool {
    (v.len() - 1.).abs() < 1e-9
}
