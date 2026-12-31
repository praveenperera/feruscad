// SPDX-License-Identifier: Apache-2.0
// Adapted from cadmpeg/cadmpeg @ 71c68fb86c24df517affbbd4332b94ee3fc9c56c (Apache-2.0)
// Modified for FerusCAD: `cadmpeg-codec-sldprt` finds the records of `assembly/mates.rs` and
// `assembly/mates/sides.rs` by their shape and reports what it can't read. This reader walks the
// object graph that FerusCAD writes, and refuses a byte that has another place or value

//! Reads the components, mates and equations of a written assembly back

use super::storage::{Allowance, Storage, TREE};
use super::{assembly, partition, xml};
use crate::relationships::{
    ReadAssembly, ReadComponent, ReadGeometry, ReadMate, ReadRule, ReadSide, RelationshipError,
    Sense, same_place,
};
use crate::solidworks::feature::{Face, VERSION};
use crate::solidworks::formula::{Formula, Key, Name, Operator, Term};
use crate::solidworks::verify;
use eyre::{OptionExt, Result, bail, ensure};
use feruscad_kernel::{Affine, Placement, Solid, V3, v3};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

const CONFIG: &str = "contents/config-0";
const RESOLVED: &str = "contents/config-0-resolvedfeatures";
const MATES: &str = "contents/config-0-mateslist";
const PARTITION: &str = "contents/config-0-partition";

const NONE: u32 = u32::MAX;
const FEATURE: u32 = 0x4000_0000;
const TEXT_MARK: [u8; 3] = [0xff, 0xfe, 0xff];
const CLASS_BIT: u16 = 0x8000;

pub(in crate::solidworks) fn read(
    bytes: &[u8],
    parts: &[(&str, &[u8])],
) -> Result<ReadAssembly, RelationshipError> {
    let read = document(bytes, parts);
    let (read, bodies) = read.map_err(|why| match why.downcast::<RelationshipError>() {
        Ok(why) => why,
        Err(why) => RelationshipError::Unreadable(format!("{why:#}")),
    })?;
    read.verified(|own| {
        let body = bodies.get(&own.document).cloned();
        body.ok_or_else(|| RelationshipError::Missing(own.document.clone()))
    })
}

/// The body of each part file by its name
type Bodies = BTreeMap<String, Arc<Solid>>;

fn document(bytes: &[u8], parts: &[(&str, &[u8])]) -> Result<(ReadAssembly, Bodies)> {
    let mut allowance = Allowance::new(128 << 20);
    let mut file = Storage::open(bytes)?.ok_or_eyre("not a SOLIDWORKS document")?;
    let tree = file.read(TREE, &mut allowance)?;
    let config = file.read(CONFIG, &mut allowance)?;
    let resolved = file.read(RESOLVED, &mut allowance)?;
    let list = file.read(MATES, &mut allowance)?;

    let (name, copies) = components(&config)?;
    listed(&tree, &copies)?;
    let mut faces = BTreeMap::new();
    let mut bodies = Bodies::new();
    for copy in &copies {
        if faces.contains_key(&copy.document) {
            continue;
        }
        let part = parts.iter().find(|(name, _)| *name == copy.document);
        let (_, part) = part.ok_or_else(|| eyre::eyre!("missing part {}", copy.document))?;
        let mut part = Storage::open(part)?.ok_or_eyre("not a SOLIDWORKS part")?;
        let partition = part.read(PARTITION, &mut allowance)?;
        let mut model = partition::read(&partition, &mut allowance)?;
        let (Some(body), true) = (model.bodies.pop(), model.bodies.is_empty()) else {
            bail!("{} needs one body", copy.document)
        };
        bodies.insert(copy.document.clone(), Arc::new(body.solid));
        let mut sections = partition.as_slice();
        faces.insert(
            copy.document.clone(),
            verify::section(&mut sections, "partition")?,
        );
    }

    let equations = equations(&config)?;
    let mut declared = classes(&config);
    declared.extend(classes(&resolved));
    let mut mates = Vec::new();
    let mut seen = BTreeSet::new();
    for saved in mate_list(&list, declared)? {
        ensure!(seen.insert(saved.name.clone()), "two mates {}", saved.name);
        let sides = saved.sides.map(|side| -> Result<ReadSide> {
            let component = copies.iter().position(|own| own.id == side.component);
            let component = component.ok_or_eyre("a mate names an unknown component")?;
            let copy = &copies[component];
            ensure!(
                side.instance == format!("{}@{name}", copy.name),
                "a mate side names another component than {}",
                copy.name
            );
            ensure!(
                same_place(side.place, copy.place),
                "a mate side has another place than {}",
                copy.name
            );
            ensure!(
                has_face(&faces[&copy.document], &side.face)?,
                "{} has no face {}",
                copy.document,
                side.face
            );
            Ok(ReadSide {
                component,
                geometry: side.geometry,
            })
        });
        let [moves, stays] = sides;
        let equation = match saved.rule {
            ReadRule::Distance(_) => Some(Name::Gap(saved.name.clone())),
            ReadRule::Angle(_) => Some(Name::Turn(saved.name.clone())),
            ReadRule::Coincident | ReadRule::Concentric => None,
        };
        let equation = equation.and_then(|name| {
            let mut own = equations.iter();
            own.find(|own| own.name == name.to_string())
        });
        if let (Some(equation), ReadRule::Distance(value) | ReadRule::Angle(value)) =
            (equation, saved.rule)
        {
            ensure!(
                (equation.value - value).abs() < 1e-8,
                "{} doesn't have the value of its equation",
                saved.name
            );
        }
        mates.push(ReadMate {
            name: saved.name,
            rule: saved.rule,
            sense: saved.sense,
            sides: [stays?, moves?],
            expression: equation.map(|own| own.formula.text()),
        });
    }
    for own in equations.iter().filter(|own| own.name.contains('@')) {
        ensure!(
            mates
                .iter()
                .any(|mate| own.name == format!("D1@{}", mate.name)),
            "an equation sets {} of a missing mate",
            own.name
        );
    }
    let parameters = equations.into_iter();
    let parameters = parameters.filter(|own| !own.name.contains('@'));
    let read = ReadAssembly {
        components: copies
            .into_iter()
            .map(|own| ReadComponent {
                name: own.name,
                document: own.document,
                place: own.place,
                grounded: false,
            })
            .collect(),
        mates,
        parameters: parameters.map(|own| (own.name, own.value)).collect(),
    };
    Ok((read, bodies))
}

/// A component of the configuration
struct Copy {
    id: u32,
    name: String,
    document: String,
    place: Placement,
}

/// A cursor over an MFC archive, which numbers its classes and objects
struct Graph<'a> {
    data: &'a [u8],
    at: usize,
    next: u32,
    /// Where this stream starts to count
    base: u32,
    bound: BTreeMap<u32, String>,
    /// Classes that an earlier stream of the same count declares
    earlier: BTreeSet<String>,
}

impl<'a> Graph<'a> {
    fn new(data: &'a [u8], base: u32, earlier: BTreeSet<String>) -> Self {
        Self {
            data,
            at: 0,
            next: base,
            base,
            bound: BTreeMap::new(),
            earlier,
        }
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(count).ok_or_eyre("short record")?;
        let taken = self.data.get(self.at..end).ok_or_eyre("short record")?;
        self.at = end;
        Ok(taken)
    }

    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into()?))
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }

    fn f64(&mut self) -> Result<f64> {
        let value = f64::from_le_bytes(self.take(8)?.try_into()?);
        ensure!(value.is_finite(), "a number isn't finite");
        Ok(value)
    }

    fn vector(&mut self) -> Result<V3> {
        Ok(v3(self.f64()?, self.f64()?, self.f64()?))
    }

    /// Bytes that this writer always leaves at zero
    fn zeros(&mut self, count: usize) -> Result<()> {
        let at = self.at;
        let empty = self.take(count)?.iter().all(|byte| *byte == 0);
        ensure!(empty, "unexpected data at {at}");
        Ok(())
    }

    fn words(&mut self, wanted: &[u32]) -> Result<()> {
        for wanted in wanted {
            let at = self.at;
            let found = self.u32()?;
            ensure!(found == *wanted, "{found} at {at} in place of {wanted}");
        }
        Ok(())
    }

    fn text(&mut self) -> Result<String> {
        let at = self.at;
        ensure!(self.take(3)? == TEXT_MARK, "missing text at {at}");
        let len = usize::from(self.take(1)?[0]);
        ensure!(len < 255, "a text is too long");
        let units = self.take(2 * len)?.as_chunks().0.iter();
        let units: Vec<_> = units.map(|own| u16::from_le_bytes(*own)).collect();
        Ok(String::from_utf16(&units)?)
    }

    fn blank(&mut self, count: usize) -> Result<()> {
        for _ in 0..count {
            let text = self.text()?;
            ensure!(text.is_empty(), "unexpected text {text}");
        }
        Ok(())
    }

    /// Opens an object of one of these classes, and gives its place among them and its number
    fn open(&mut self, classes: &[&str]) -> Result<(usize, u32)> {
        let at = self.at;
        let known = |name: &str| classes.iter().position(|class| *class == name);
        let token = self.u16()?;
        let class = if token == u16::MAX {
            ensure!(self.u16()? == 1, "bad class version at {at}");
            let len = usize::from(self.u16()?);
            let name = std::str::from_utf8(self.take(len)?)?.to_owned();
            let class = known(&name);
            ensure!(
                !self.earlier.contains(&name) && !self.bound.values().any(|own| *own == name),
                "{name} is declared twice"
            );
            let number = self.count();
            self.bound.insert(number, name);
            class
        } else {
            ensure!(token & CLASS_BIT != 0, "no object at {at}");
            let number = u32::from(token & !CLASS_BIT);
            if let Some(name) = self.bound.get(&number) {
                known(name)
            } else {
                ensure!(number < self.base, "undeclared class {number} at {at}");
                let bound: Vec<_> = self.bound.values().collect();
                let mut free = classes.iter().enumerate().filter(|(_, class)| {
                    self.earlier.contains(**class) && !bound.iter().any(|own| own == *class)
                });
                let found = free.next().filter(|_| free.next().is_none());
                let (class, name) = found.ok_or_eyre("ambiguous class")?;
                self.bound.insert(number, (*name).to_owned());
                Some(class)
            }
        };
        let class =
            class.ok_or_else(|| eyre::eyre!("expected {} at {at}", classes.join(" or ")))?;
        Ok((class, self.count()))
    }

    fn count(&mut self) -> u32 {
        self.next += 1;
        self.next - 1
    }

    fn named(&mut self) -> Result<(String, [u32; 4])> {
        self.open(&["moNodeName_c"])?;
        let name = self.text()?;
        let words = [self.u32()?, self.u32()?, self.u32()?, self.u32()?];
        self.blank(1)?;
        Ok((name, words))
    }

    /// The name and the number of a feature without parents
    fn head(&mut self) -> Result<(String, u32)> {
        let (name, [_, family, id, _]) = self.named()?;
        ensure!(family == FEATURE, "{name} is no feature");
        // a suppressed mate has a flag among these
        self.zeros(20)?;
        self.words(&[VERSION.revision])?;
        self.zeros(5)?;
        ensure!(self.u32()? == VERSION.number, "{name} has another schema");
        // dates, colours and the time, which say nothing about a mate
        self.take(94)?;
        Ok((name, id))
    }

    fn placement(&mut self) -> Result<Placement> {
        let (x, y, z) = match self.take(1)?[0] {
            0 => (v3(1., 0., 0.), v3(0., 1., 0.), v3(0., 0., 1.)),
            1 => (self.vector()?, self.vector()?, self.vector()?),
            flag => bail!("unknown placement flag {flag}"),
        };
        let origin = self.vector()? * 1000.;
        ensure!(self.f64()? == 1., "a placement changes the size");
        self.zeros(1)?;
        Ok(Placement::new(Affine { x, y, z, origin })?)
    }
}

/// The name of the assembly and its components
fn components(config: &[u8]) -> Result<(String, Vec<Copy>)> {
    let mut a = Graph::new(config, 2, BTreeSet::new());
    a.open(&["moAssembly_c"])?;
    a.u32()?;
    a.words(&[0, VERSION.number])?;
    let (name, _) = a.named()?;
    a.words(&[1])?;
    let count = a.u16()?;
    let mut texts: BTreeMap<u32, String> = BTreeMap::new();
    let mut ids = BTreeSet::new();
    let mut copies = Vec::with_capacity(count.into());
    for _ in 0..count {
        let (_, object) = a.open(&["moReference_c"])?;
        let (name, id) = a.head()?;
        ensure!(ids.insert(id), "two components have the number {id}");
        let place = a.placement()?;
        ensure!(a.text()? == "Default", "{name} has another configuration");
        a.open(&["moExtFeature_c"])?;
        let mut file = |a: &mut Graph<'_>| -> Result<String> {
            let token = a.u16()?;
            if token & CLASS_BIT == 0 {
                let shared = texts.get(&u32::from(token));
                return Ok(shared.ok_or_eyre("unknown shared name")?.clone());
            }
            a.at -= 2;
            let (_, number) = a.open(&["moCStringHandle_c"])?;
            let text = a.text()?;
            texts.insert(number, text.clone());
            Ok(text)
        };
        let (document, title) = (file(&mut a)?, file(&mut a)?);
        ensure!(
            document.strip_suffix(".SLDPRT") == Some(title.as_str()),
            "{name} has two titles"
        );
        a.take(1 + 2 + 4)?;
        a.blank(3)?;
        a.zeros(1)?;
        a.blank(1)?;
        a.take(4)?;
        a.zeros(5)?;
        a.open(&["moCStringHandle_c"])?;
        ensure!(a.text()? == name, "{name} has another instance name");
        ensure!(
            u32::from(a.u16()?) == object,
            "{name} refers to another record"
        );
        a.words(&[NONE, 0])?;
        a.blank(2)?;
        a.zeros(36)?;
        a.words(&[NONE])?;
        copies.push(Copy {
            id,
            name,
            document,
            place,
        });
    }
    Ok((name, copies))
}

/// The component list for other readers has to show the same components
fn listed(tree: &[u8], copies: &[Copy]) -> Result<()> {
    let links = assembly::tree(tree)?.root.links;
    let nodes = xml::parse(tree, "swSolidWorks")?;
    let references: Vec<_> = nodes
        .iter()
        .filter(|own| own.tag == "swReference")
        .collect();
    ensure!(
        links.len() == copies.len() && references.len() == copies.len(),
        "the component list has another length"
    );
    for ((copy, link), reference) in copies.iter().zip(&links).zip(references) {
        let name = reference.require("swName")?;
        let number = reference.require("swReferenceNumber")?;
        ensure!(
            format!("{name}-{number}") == copy.name
                && link.member.eq_ignore_ascii_case(&copy.document)
                && same_place(link.place, copy.place),
            "the component list differs for {}",
            copy.name
        );
    }
    Ok(())
}

struct SavedMate {
    name: String,
    rule: ReadRule,
    sense: Sense,
    /// The one that moves and then the one that stays
    sides: [SavedSide; 2],
}

struct SavedSide {
    component: u32,
    instance: String,
    face: String,
    place: Placement,
    geometry: ReadGeometry,
}

fn mate_list(list: &[u8], earlier: BTreeSet<String>) -> Result<Vec<SavedMate>> {
    let mut header = Graph::new(list, 0, BTreeSet::new());
    let base = header.u32()?;
    let count = header.u16()?;
    let mut a = Graph::new(list, base, earlier);
    a.at = header.at;
    let mut mates = Vec::with_capacity(count.into());
    for _ in 0..count {
        mates.push(mate(&mut a)?);
    }
    ensure!(a.at == list.len(), "data after the last mate");
    Ok(mates)
}

fn mate(a: &mut Graph<'_>) -> Result<SavedMate> {
    const CLASSES: [&str; 4] = [
        "moMateConcentric",
        "moMateCoincident",
        "moMateDistanceDim_c",
        "moMatePlanarAngleDim_c",
    ];
    let (class, _) = a.open(&CLASSES)?;
    let (name, _) = a.head()?;
    a.zeros(16)?;
    let sense = match a.u16()? {
        1 => Sense::Aligned,
        2 => Sense::Opposed,
        other => bail!("{name} has the alignment {other}"),
    };
    ensure!(a.take(1)?[0] == 1, "{name} has an unknown flag");
    a.zeros(2)?;
    a.words(&[2])?;
    a.words(&[0])?;
    let first = side(a)?;
    a.words(&[1])?;
    let second = side(a)?;
    a.zeros(16)?;
    a.blank(2)?;
    let rule = match class {
        0 => {
            // free to turn
            a.words(&[0, NONE])?;
            ReadRule::Concentric
        }
        1 => ReadRule::Coincident,
        2 => {
            let metres = dimension(a, true)?;
            a.words(&[0x0001_0001, 3, 3, 0])?;
            ReadRule::Distance(metres * 1000.)
        }
        _ => {
            let radians = dimension(a, false)?;
            a.words(&[24, 1])?;
            a.zeros(14)?;
            ensure!((a.f64()?, a.f64()?) == (1., -1.), "{name} has another tail");
            ReadRule::Angle(radians.to_degrees())
        }
    };
    Ok(SavedMate {
        name,
        rule,
        sense,
        sides: [first, second],
    })
}

fn side(a: &mut Graph<'_>) -> Result<SavedSide> {
    let (wrapper, _) = a.open(&["moPlaneRef_w", "moCylinderRef_w"])?;
    let is_flat = wrapper == 0;
    a.open(&[if is_flat {
        "moCompRefPlane_c"
    } else {
        "moCompRefCylinder_c"
    }])?;
    a.open(&["moUnitComponent_c"])?;
    ensure!(a.u16()? == 2, "bad component version");
    a.zeros(41)?;
    let component = a.u32()?;
    let entity = a.u32()?;
    a.words(&[NONE, NONE, 1])?;
    a.open(&["moFacetedData_c"])?;
    a.zeros(2)?;
    a.words(&[entity, NONE, NONE, NONE, 0, component, NONE, 0])?;
    let face = a.text()?;
    a.words(&[1])?;
    let instance = a.text()?;
    a.words(&[0, 1])?;
    let place = a.placement()?;
    a.words(&[0, VERSION.number, NONE])?;
    a.take(4)?;
    let geometry = if is_flat {
        plane(a)?
    } else {
        cylinder(a, entity)?
    };
    Ok(SavedSide {
        component,
        instance,
        face,
        place,
        geometry,
    })
}

/// The fields of reference geometry up to its shape
fn geometry_head(a: &mut Graph<'_>, kind: u32) -> Result<()> {
    let (name, id) = a.head()?;
    ensure!(
        name.is_empty() && id == NONE,
        "geometry of a mate has a name"
    );
    a.take(34 + 2 + 18 + 4 + 54 + 24)?;
    a.words(&[kind])?;
    a.zeros(10)
}

fn plane(a: &mut Graph<'_>) -> Result<ReadGeometry> {
    a.open(&["moRefPlane_c"])?;
    geometry_head(a, 5)?;
    a.open(&["moFaceRefPlnData_c"])?;
    let through = a.vector()?;
    let normal = a.vector()?;
    let [x, y, z] = match a.take(1)?[0] {
        0 => [v3(1., 0., 0.), v3(0., 1., 0.), v3(0., 0., 1.)],
        1 => [a.vector()?, a.vector()?, a.vector()?],
        flag => bail!("unknown frame flag {flag}"),
    };
    let [along, across, out] = [v3(x.x, y.x, z.x), v3(x.y, y.y, z.y), v3(x.z, y.z, z.z)];
    Placement::new(Affine {
        x: along,
        y: across,
        z: out,
        origin: v3(0., 0., 0.),
    })?;
    let shift = a.vector()?;
    let wanted = v3(along.dot(through), across.dot(through), out.dot(through));
    ensure!(
        (out - normal).len() < 1e-9 && (shift + wanted).len() < 1e-9 && a.f64()? == 1.,
        "a plane differs from its frame"
    );
    a.zeros(1)?;
    a.take(32)?;
    a.zeros(6)?;
    a.words(&[(-4i32) as u32; 2])?;
    a.zeros(1)?;
    a.words(&[1])?;
    a.zeros(12)?;
    a.zeros(2)?;
    Ok(ReadGeometry::Plane {
        through: through * 1000.,
        normal,
    })
}

fn cylinder(a: &mut Graph<'_>, entity: u32) -> Result<ReadGeometry> {
    a.open(&["moRefCylinder_c"])?;
    geometry_head(a, 0)?;
    let (through, direction, radius) = (a.vector()?, a.vector()?, a.f64()?);
    a.words(&[1, 0, entity])?;
    a.zeros(12)?;
    a.words(&[(-12_345i32) as u32; 3])?;
    a.words(&[0, VERSION.number])?;
    a.zeros(44)?;
    ensure!(
        (a.vector()?, a.vector()?, a.f64()?) == (through, direction, radius) && radius > 0.,
        "a cylinder has two shapes"
    );
    a.zeros(2)?;
    ensure!(
        (direction.len() - 1.).abs() < 1e-9,
        "an axis has no direction"
    );
    Ok(ReadGeometry::Axis {
        through: through * 1000.,
        direction,
    })
}

/// The value of a mate, in metres or radians
fn dimension(a: &mut Graph<'_>, is_length: bool) -> Result<f64> {
    let [display, class, parameter] = if is_length {
        [
            "moDisplayDistanceDim_c",
            "ParallelPlaneDistanceDim_c",
            "moLengthParameter_c",
        ]
    } else {
        ["moDisplayAngularDim_c", "AngleDim_c", "moAngleParameter_c"]
    };
    a.open(&[display])?;
    a.zeros(151)?;
    a.words(&[1])?;
    let id = a.u32()?;
    a.zeros(261)?;
    a.blank(1)?;
    a.zeros(132)?;
    a.open(&["moFeatureDimHandle_c"])?;
    a.zeros(42)?;
    a.take(16)?;
    a.zeros(35)?;
    a.take(4)?;
    a.zeros(6)?;
    a.open(&[class])?;
    a.words(&[1])?;
    a.open(&[parameter])?;
    let (name, words) = a.named()?;
    ensure!(
        name == "D1" && words == [0, FEATURE, NONE, 0],
        "a mate has no dimension D1"
    );
    a.zeros(2)?;
    let value = a.f64()?;
    a.zeros(3)?;
    a.words(&[id])?;
    a.zeros(16)?;
    a.zeros(84)?;
    a.blank(4)?;
    a.zeros(262)?;
    a.blank(1)?;
    a.zeros(40)?;
    a.blank(1)?;
    a.open(&["moFavoriteHandle_c"])?;
    for (zeros, texts) in [(206, 4), (92, 2), (12, 1), (40, 1)] {
        a.zeros(zeros)?;
        a.blank(texts)?;
    }
    a.zeros(50)?;
    Ok(value)
}

/// Every class name that a stream declares
fn classes(data: &[u8]) -> BTreeSet<String> {
    let marks = data.windows(4).enumerate();
    let marks = marks.filter(|(_, own)| *own == [0xff, 0xff, 1, 0]);
    let names = marks.filter_map(|(at, _)| {
        let len = data.get(at + 4..at + 6)?;
        let len = usize::from(u16::from_le_bytes([len[0], len[1]]));
        let name = std::str::from_utf8(data.get(at + 6..at + 6 + len)?).ok()?;
        let is_name = len > 3
            && name
                .bytes()
                .all(|own| own.is_ascii_alphanumeric() || own == b'_');
        is_name.then(|| name.to_owned())
    });
    names.collect()
}

struct Equation {
    name: String,
    formula: Formula,
    value: f64,
}

/// The lines of the equation manager in stored order, which is also the order of their dependencies
fn equations(config: &[u8]) -> Result<Vec<Equation>> {
    let mut found: Vec<Equation> = Vec::new();
    let marks = config.windows(3).enumerate();
    for (at, _) in marks.filter(|(_, own)| *own == TEXT_MARK) {
        let mut line = Graph::new(config, 0, BTreeSet::new());
        line.at = at;
        let Ok(line) = line.text() else { continue };
        let Some((name, right)) = line.split_once(" = ") else {
            continue;
        };
        let name = name.strip_prefix('"').and_then(|own| own.strip_suffix('"'));
        let name = name.ok_or_eyre("an equation sets no name")?;
        ensure!(
            !found.iter().any(|own| own.name == name),
            "two equations set {name}"
        );
        let formula = formula(right)?;
        let value = formula.value(|read| {
            let read = read.to_string();
            let own = found.iter().find(|own| own.name == read);
            Ok(own
                .ok_or_else(|| eyre::eyre!("{name} reads the missing {read}"))?
                .value)
        })?;
        found.push(Equation {
            name: name.to_owned(),
            formula,
            value,
        });
    }
    Ok(found)
}

fn formula(text: &str) -> Result<Formula> {
    let term = |text: &str| -> Result<Term> {
        if let Some(name) = text.strip_prefix('"') {
            let name: Key = name.strip_suffix('"').ok_or_eyre("open quote")?.parse()?;
            return Ok(Term::Of(Name::Parameter(name)));
        }
        Ok(if let Some(length) = text.strip_suffix("mm") {
            Term::Length(length.parse()?)
        } else if let Some(angle) = text.strip_suffix("deg") {
            Term::Angle(angle.parse()?)
        } else {
            Term::Number(text.parse()?)
        })
    };
    let mut words = text.split(' ');
    let mut formula = Formula::from(term(words.next().ok_or_eyre("empty equation")?)?);
    while let Some(sign) = words.next() {
        let operator = match sign {
            "+" => Operator::Plus,
            "-" => Operator::Minus,
            "*" => Operator::Times,
            "/" => Operator::Over,
            _ => bail!("unknown operator {sign}"),
        };
        formula = formula.then(operator, term(words.next().ok_or_eyre("missing operand")?)?);
    }
    Ok(formula)
}

/// Whether the saved solid has a face with the name that a mate uses
fn has_face(partition: &[u8], text: &str) -> Result<bool> {
    let mut words = text
        .strip_suffix(',')
        .ok_or_eyre("cut face name")?
        .split(',');
    let class = Face::number(words.next().ok_or_eyre("empty face name")?);
    let class = class.ok_or_else(|| eyre::eyre!("unknown face class in {text}"))?;
    let words = words.map(|word| word.parse::<i32>().map(|own| (own as u32).to_be_bytes()));
    let words: Vec<_> = words.collect::<Result<_, _>>()?;
    let (feature, own) = words
        .split_first()
        .ok_or_eyre("face name without a feature")?;
    // the solid also stores the time of the feature, which the text leaves out
    let count = (4 + own.len() as u32).to_be_bytes();
    let own = own.concat();
    Ok(partition.windows(24 + own.len()).any(|record| {
        record.starts_with(&[0, 82])
            && record[2..6] == count
            && record[8..12] == class.to_be_bytes()
            && record[12..16] == *feature
            && record[20..24] == [0; 4]
            && record[24..] == own
    }))
}
