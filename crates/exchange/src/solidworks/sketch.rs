//! Writes a sketch feature

use eyre::{Result, bail, ensure};

use super::archive::{Archive, Object, Value};
use super::feature::{Head, Ids, Maker, Stamp, VERSION, head};
use super::ir::{Along, Curve, CurveId, Measure, PointId, Relation, Sketch};

/// Relation codes, the same as in the public `swConstraintType_e`
const DISTANCE: u32 = 1;
const HORIZONTAL: u32 = 4;
const VERTICAL: u32 = 5;
const PARALLEL: u32 = 7;
const PERPENDICULAR: u32 = 8;
const COINCIDENT: u32 = 9;
const EQUAL: u32 = 14;
const DIAMETER: u32 = 15;

/// The planes and the origin, which every part has
pub const FRONT: (u32, &str) = (2, "Front Plane");
pub const ORIGIN: (u32, &str) = (5, "Origin");
/// Half of the side that a plane is shown with, in metres
const HALF: f64 = 0.075;

/// What a sketch feature needs besides the sketch
#[derive(Debug, Clone, Copy)]
pub struct Place<'a> {
    /// The name in the tree
    pub name: &'a str,
    /// Its id and when it was made
    pub maker: Maker,
    /// When the planes and the origin of the part were made
    pub planes: Stamp,
    /// Reference plane of this profile
    pub support: u32,
    /// The number shared by the plane and its origin projection
    pub reference: u32,
}

/// Counts the driving constraints on each entity, which the file keeps with it
struct Use<'a> {
    sketch: &'a Sketch,
}

impl Use<'_> {
    fn point(&self, point: PointId) -> u16 {
        let relations = self
            .sketch
            .relations
            .iter()
            .filter(|relation| **relation == Relation::AtOrigin(point));
        let dimensions =
            self.sketch
                .dimensions
                .iter()
                .filter(|dimension| match dimension.measure {
                    Measure::Distance(from, to) | Measure::Offset(from, to, _) => {
                        from == point || to == point
                    }
                    Measure::Diameter(_) => false,
                });
        (relations.count() + dimensions.count()) as u16
    }

    fn curve(&self, curve: CurveId) -> u16 {
        let relations = self.sketch.relations.iter();
        let relations = relations.filter(|relation| relation.curves().contains(&Some(curve)));
        let dimensions = self.sketch.dimensions.iter();
        let dimensions = dimensions.filter(|d| d.measure == Measure::Diameter(curve));
        (relations.count() + dimensions.count()) as u16
    }

    fn origin(&self) -> u16 {
        let relations = self
            .sketch
            .relations
            .iter()
            .filter(|relation| matches!(relation, Relation::AtOrigin(_)));
        relations.count() as u16
    }
}

/// The lines and circles of a sketch count separately, and handles use these counts
struct Slots {
    lines: Vec<CurveId>,
    circles: Vec<CurveId>,
}

impl Slots {
    fn new(sketch: &Sketch) -> Self {
        let ids = |line: bool| {
            let curves = sketch.curves.iter().enumerate();
            curves
                .filter(|(_, c)| matches!(c, Curve::Line(..)) == line)
                .map(|(at, _)| CurveId(at))
                .collect()
        };
        Self {
            lines: ids(true),
            circles: ids(false),
        }
    }

    fn handle(&self, archive: &mut Archive, curve: CurveId) -> Result<()> {
        for (list, class) in [
            (&self.lines, "sgLineHandle"),
            (&self.circles, "sgArcHandle"),
        ] {
            if let Some(slot) = list.iter().position(|id| *id == curve) {
                handle(archive, class, slot);
                return Ok(());
            }
        }
        bail!("the sketch has no curve {}", curve.0)
    }
}

fn handle(archive: &mut Archive, class: &str, slot: usize) {
    archive.open(class);
    archive.u16(slot as u16);
    archive.words(&[u32::MAX, 0]);
}

/// Writes a sketch feature and gives out ids for its dimensions
pub fn write(
    archive: &mut Archive,
    ids: &mut Ids,
    sketch: &Sketch,
    place: Place<'_>,
) -> Result<Object> {
    ensure!(!sketch.curves.is_empty(), "the sketch is empty");
    let slots = Slots::new(sketch);
    ensure!(
        slots.lines.is_empty() || slots.circles.is_empty(),
        "lines and circles together are not supported"
    );
    let uses = Use { sketch };
    let anchored = uses.origin() > 0;
    ensure!(anchored, "the sketch is not tied to the origin");

    let object = archive.open("moProfileFeature_c");
    let Maker { id, stamp } = place.maker;
    head(
        archive,
        &Head {
            name: place.name,
            family: Head::SKETCH,
            id,
            parents: &[],
            stamp,
        },
    );
    archive.zeros(10);

    archive.open("sgSketch");
    points(archive, sketch, &slots, &uses, place)?;
    curves(archive, sketch, &slots, &uses);
    dimensions(archive, ids, sketch, &slots)?;
    relations(archive, sketch, &slots)?;
    settings(archive, 4);
    regions(archive, sketch, &slots)?;

    plane(archive, place.planes, place.reference, false, place.support);
    Ok(object)
}

/// The ten bytes before a record: is it external, its chain and its id
fn record(archive: &mut Archive, external: bool, chain: u32, id: u32) {
    archive.u16(u16::from(external));
    archive.u32(chain);
    archive.u32(id);
    attribute(archive, 3);
}

fn points(
    archive: &mut Archive,
    sketch: &Sketch,
    slots: &Slots,
    uses: &Use<'_>,
    place: Place<'_>,
) -> Result<()> {
    archive.u32(sketch.points.len() as u32 + 1);
    for (at, place) in sketch.points.iter().enumerate() {
        let point = PointId(at);
        record(archive, false, 0, at as u32 + 1);
        archive.u16(uses.point(point));
        // the seam of a circle can still turn around its centre, so it is never fully defined
        let seam = sketch
            .curves
            .iter()
            .any(|curve| matches!(curve, Curve::Circle { start, .. } if *start == point));
        locus(archive, seam, false);
        archive.u16(0);
        selector(archive);
        archive.u16(0x1e);
        archive.f64s(place.map(|value| value.metres()));

        let on = |curve: &Curve| match curve {
            Curve::Line(a, b) => *a == point || *b == point,
            Curve::Circle { start, .. } => *start == point,
        };
        let curves = sketch
            .curves
            .iter()
            .enumerate()
            .filter(|(_, curve)| on(curve))
            .map(|(at, _)| CurveId(at));
        let curves: Vec<CurveId> = curves.collect();
        let centred = sketch.curves.iter();
        let centred = centred
            .filter(|curve| matches!(curve, Curve::Circle { centre, .. } if *centre == point))
            .count();
        match (curves.first(), curves.get(1), centred) {
            (Some(a), Some(b), 0) => {
                archive.u16(0);
                archive.u16(2);
                slots.handle(archive, *a)?;
                slots.handle(archive, *b)?;
                archive.u16(0);
            }
            // a full circle starts and ends at the same point, with one handle for both
            (Some(circle), None, 0) if slots.circles.contains(circle) => {
                archive.u16(2);
                archive.u16(2);
                slots.handle(archive, *circle)?;
                archive.zeros(4);
            }
            (None, None, centred @ 1..) => {
                archive.u16(0);
                archive.u16(centred as u16);
                archive.zeros(4);
                archive.u16(centred as u16);
            }
            // a point on no curve, which only relations and dimensions hold
            (None, None, 0) => archive.zeros(10),
            _ => bail!("point {at} does not close the profile"),
        }
        archive.u32((-2i32) as u32);
        archive.zeros(36);
    }

    record(archive, true, 0, sketch.points.len() as u32 + 1);
    archive.u16(uses.origin());
    locus(archive, false, false);
    archive.open("sgExtEnt_c");
    archive.open("moSketchExtRef_w");
    archive.open("moCompSketchEntHandle_c");
    archive.open("moUnitComponent_c");
    archive.u16(2);
    archive.zeros(13);
    archive.u32(10_001);
    archive.zeros(24);
    archive.unset(16);
    archive.zeros(20);
    archive.u32(ORIGIN.0);
    archive.u32(place.planes.unix());
    handle(archive, "sgPointHandle", 0);
    archive.u32(1);
    archive.zeros(8);
    archive.u32(place.reference);
    archive.zeros(12);
    archive.words(&[(-12_345i32) as u32; 3]);
    archive.u32(0);
    archive.u32(VERSION.number);
    archive.zeros(14);
    archive.open("moPointBackedUpData_c");
    archive.zeros(30);
    archive.text("Point1@Origin");
    selector(archive);
    archive.u16(0x1e);
    archive.f64s([0.0; 2]);
    archive.u16(6);
    archive.zeros(8);
    archive.u32((-2i32) as u32);
    archive.zeros(36);
    Ok(())
}

fn curves(archive: &mut Archive, sketch: &Sketch, slots: &Slots, uses: &Use<'_>) {
    archive.u32(slots.lines.len() as u32);
    if slots.lines.is_empty() {
        archive.zeros(8);
        archive.u32(slots.circles.len() as u32);
    }
    for (at, curve) in sketch.curves.iter().enumerate() {
        // the curves come in the order of the profile, so a chain can use the numbers of the records
        let id = at as u32 + 1;
        record(archive, false, id, id);
        archive.u16(uses.curve(CurveId(at)));
        locus(archive, false, true);
        archive.u16(0);
        selector(archive);
        let (from, to) = match curve {
            Curve::Line(from, to) => (from, to),
            Curve::Circle { start, .. } => (start, start),
        };
        archive.u16(from.0 as u16);
        archive.u16(to.0 as u16);
        archive.u32(1);
        archive.f64s([-1.0]);
        match curve {
            Curve::Line(..) => archive.u16(0),
            Curve::Circle { centre, .. } => {
                archive.u32(1);
                archive.u16(centre.0 as u16);
                archive.words(&[(-2i32) as u32; 4]);
            }
        }
    }
    archive.zeros(if slots.lines.is_empty() { 32 } else { 44 });
}

fn dimensions(archive: &mut Archive, ids: &mut Ids, sketch: &Sketch, slots: &Slots) -> Result<()> {
    let named = || {
        sketch
            .dimensions
            .iter()
            .enumerate()
            .map(|(at, dimension)| (format!("D{}", at + 1), *dimension))
    };
    let round: Vec<_> = named()
        .filter(|(_, d)| matches!(d.measure, Measure::Diameter(_)))
        .collect();
    archive.u16(round.len() as u16);
    for (name, dimension) in round {
        let Measure::Diameter(curve) = dimension.measure else {
            continue;
        };
        archive.open("sgCircleDim");
        parameter(
            archive,
            &name,
            dimension.value.metres(),
            ids.take(),
            DIAMETER,
        );
        slots.handle(archive, curve)?;
        archive.open("sgEntHandle");
        archive.u16(0x777f);
        archive.words(&[(-2i32) as u32, u32::MAX]);
        archive.u16(0);
        archive.zeros(10);
        archive.f64s([1.0]);
        archive.zeros(16);
    }

    let straight: Vec<_> = named()
        .filter(|(_, d)| !matches!(d.measure, Measure::Diameter(_)))
        .collect();
    archive.u16(straight.len() as u16);
    for (name, dimension) in straight {
        let (class, from, to) = match dimension.measure {
            Measure::Distance(from, to) => ("sgPntPntDist", from, to),
            Measure::Offset(from, to, Along::X) => ("sgPntPntHorDist", from, to),
            Measure::Offset(from, to, Along::Y) => ("sgPntPntVertDist", from, to),
            Measure::Diameter(_) => unreachable!("diameters have a separate group"),
        };
        archive.open(class);
        parameter(
            archive,
            &name,
            dimension.value.metres(),
            ids.take(),
            DISTANCE,
        );
        handle(archive, "sgPointHandle", from.0);
        handle(archive, "sgPointHandle", to.0);
        for _ in 0..3 {
            archive.u16(1);
        }
        archive.zeros(28);
    }
    archive.zeros(4);
    Ok(())
}

fn parameter(archive: &mut Archive, name: &str, metres: f64, id: u32, kind: u32) {
    archive.zeros(4);
    archive.parameter(name, Value::Metres(metres), id);
    archive.u32(kind);
    archive.u16(2);
    archive.u32(0);
    archive.u16(0);
}

/// The operands of a relation between two entities
enum Pair {
    Curves(CurveId, CurveId),
    /// The projected origin and a point
    Origin(PointId),
}

fn relations(archive: &mut Archive, sketch: &Sketch, slots: &Slots) -> Result<()> {
    let row = |archive: &mut Archive, code: u32| {
        archive.zeros(8);
        archive.unset(4);
        archive.zeros(16);
        archive.u32(code);
        archive.u32(2);
        archive.u16(0);
        archive.u32(0xfffe);
    };
    let (mut single, mut pairs) = (Vec::new(), Vec::new());
    for relation in &sketch.relations {
        match *relation {
            Relation::Horizontal(line) => single.push((HORIZONTAL, line)),
            Relation::Vertical(line) => single.push((VERTICAL, line)),
            Relation::Parallel(a, b) => pairs.push((PARALLEL, Pair::Curves(a, b))),
            Relation::Perpendicular(a, b) => pairs.push((PERPENDICULAR, Pair::Curves(a, b))),
            Relation::Equal(a, b) => pairs.push((EQUAL, Pair::Curves(a, b))),
            Relation::AtOrigin(point) => pairs.push((COINCIDENT, Pair::Origin(point))),
        }
    }
    archive.u16(single.len() as u16);
    for (code, line) in single {
        row(archive, code);
        slots.handle(archive, line)?;
    }
    // no source says how the groups divide the relations with two operands, so they are all in the second one
    archive.u16(pairs.len() as u16);
    for (code, pair) in pairs {
        row(archive, code);
        match pair {
            Pair::Curves(a, b) => {
                slots.handle(archive, a)?;
                slots.handle(archive, b)?;
            }
            Pair::Origin(point) => {
                handle(archive, "sgPointHandle", sketch.points.len());
                handle(archive, "sgPointHandle", point.0);
            }
        }
        archive.zeros(8);
        archive.unset(8);
        archive.zeros(24);
    }
    // six more groups, for relations that this writer doesn't have
    archive.zeros(12);
    Ok(())
}

fn regions(archive: &mut Archive, sketch: &Sketch, slots: &Slots) -> Result<()> {
    // each region is a loop: all the lines together, or one circle
    let last = sketch.curves.len() - 1;
    let loops: Vec<Vec<CurveId>> = if slots.lines.is_empty() {
        slots.circles.iter().map(|circle| vec![*circle]).collect()
    } else {
        vec![std::iter::once(last).chain(0..last).map(CurveId).collect()]
    };
    archive.open("suObList");
    archive.u16(loops.len() as u16);
    for curves in &loops {
        archive.open("moSketchRegion_c");
        archive.open("suObList");
        archive.u16(curves.len() as u16);
        for curve in curves {
            slots.handle(archive, *curve)?;
        }
    }
    archive.zeros(30);
    archive.u32(loops.len() as u32);
    archive.u32(loops.len() as u32);
    for (at, curves) in loops.iter().enumerate().rev() {
        archive.open("moSketchChain_c");
        archive.u16(curves.len() as u16);
        let mut numbers: Vec<u32> = curves.iter().map(|curve| curve.0 as u32 + 1).collect();
        numbers.sort_unstable();
        numbers.into_iter().for_each(|number| archive.u32(number));
        archive.u16(1);
        archive.u32(at as u32);
        archive.words(&[6, u32::MAX, 0, 0, 5, 5]);
        archive.text("");
        archive.u16(0);
        archive.unset(4);
        archive.zeros(20);
    }
    Ok(())
}

fn attribute(a: &mut Archive, kind: u8) {
    a.u16(u16::MAX);
    a.u16(31);
    a.byte(kind);
    a.unset(8);
    a.u32((-1f32).to_bits());
}

fn locus(a: &mut Archive, seam: bool, curve: bool) {
    a.u32(0);
    let (group, state) = if seam { (5, 1) } else { (4, 2) };
    a.u16(group);
    a.u16(state);
    a.u16(1);
    a.u16(u16::from(curve));
    a.u32((-1f32).to_bits());
}

fn selector(a: &mut Archive) {
    a.u16(4);
    a.zeros(9);
    a.f64s([1.0, 0.0]);
}

fn settings(a: &mut Archive, kind: u32) {
    a.open("suObList");
    a.u16(0);
    a.zeros(12);
    a.zeros(76);
    a.text("");
    a.zeros(42);
    a.words(&[kind, u32::from(kind == 4), 0]);
    a.zeros(24);
}

fn plane(a: &mut Archive, stamp: Stamp, reference: u32, origin: bool, support: u32) {
    a.u32(3);
    a.byte(1);
    a.zeros(10);
    a.u32(100_000);
    a.zeros(4);
    a.open("moCompRefPlane_c");
    super::feature::unit(a, 0, 0);
    a.words(&[support, stamp.unix()]);
    a.u16(0);
    a.u16(3);
    a.u16(0);
    a.byte(0);
    a.f64s([0.0, 0.0, 0.0, 1.0]);
    a.zeros(3);
    let kind = if origin { -7i32 } else { -1 };
    a.words(&[4, kind as u32, 0, reference, u32::from(!origin)]);
    a.zeros(8);
}

/// What a reference plane stands for
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Datum {
    /// The front plane of a document
    Front,
    /// The plane of a level face through this point, in metres
    Face([f64; 3]),
    /// The plane of any face, with its outward normal and a direction in it. Both have the length 1
    Turned {
        through: [f64; 3],
        normal: [f64; 3],
        x: [f64; 3],
    },
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn cross([a, b, c]: [f64; 3], [x, y, z]: [f64; 3]) -> [f64; 3] {
    [b * z - c * y, c * x - a * z, a * y - b * x]
}

/// The fields of all reference geometry up to its shape. A plane has the kind 5, and the notes name no others
pub fn geometry_head(a: &mut Archive, owner: &Head<'_>, kind: u32) {
    head(a, owner);
    a.zeros(34);
    a.u16(1);
    a.zeros(18);
    a.u32(1);
    a.zeros(54);
    a.f64s([-HALF, HALF, 0.0]);
    a.u32(kind);
    a.zeros(10);
}

/// Writes a plane and then its data object
pub fn reference_plane(a: &mut Archive, owner: &Head<'_>, datum: Datum) {
    a.open("moRefPlane_c");
    geometry_head(a, owner, 5);
    const UP: [f64; 3] = [0.0, 0.0, 1.0];
    const ALONG: [f64; 3] = [1.0, 0.0, 0.0];
    let (through, normal, along) = match datum {
        Datum::Front => ([0.0; 3], UP, ALONG),
        Datum::Face(point) => (point, UP, ALONG),
        Datum::Turned { through, normal, x } => (through, normal, x),
    };
    a.open(match datum {
        Datum::Front => "moDefaultRefPlnData_c",
        Datum::Face(..) | Datum::Turned { .. } => "moFaceRefPlnData_c",
    });
    a.f64s(through);
    // the frame takes a point of the document to the plane, so its origin is the point against the axes of the plane
    a.f64s(normal);
    let axes = [along, cross(normal, along), normal];
    if (normal, along) == (UP, ALONG) {
        a.byte(0);
    } else {
        a.byte(1);
        for row in 0..3 {
            a.f64s(axes.map(|axis| axis[row] + 0.0));
        }
    }
    a.f64s(axes.map(|axis| 0.0 - dot(axis, through)));
    a.f64s([1.0]);
    a.byte(0);
    a.f64s([HALF, -HALF, HALF, -HALF]);
    a.zeros(6);
    a.words(&[(-4i32) as u32; 2]);
    a.byte(0);
    if datum == Datum::Front {
        a.zeros(24);
    }
    a.u32(1);
    a.zeros(12);
}

/// Writes the front plane and the origin
pub fn reference_geometry(a: &mut Archive, stamp: Stamp, reference: u32) {
    let reference_head = |(id, name)| Head {
        name,
        id,
        stamp,
        parents: &[],
        family: 0xc000_0000,
    };
    reference_plane(a, &reference_head(FRONT), Datum::Front);

    a.open("moOriginProfileFeature_c");
    head(a, &reference_head(ORIGIN));
    a.zeros(10);
    a.open("sgSketch");
    a.u32(1);
    a.u16(0);
    a.u16(1);
    a.u16(0);
    a.u32(1);
    attribute(a, 1);
    a.u16(1);
    locus(a, false, false);
    a.u16(0);
    selector(a);
    a.u16(31);
    a.f64s([0.0; 2]);
    a.u16(1);
    a.zeros(8);
    a.u32((-2i32) as u32);
    a.zeros(46);
    a.zeros(46);
    a.u16(1);
    a.zeros(8);
    a.unset(4);
    a.zeros(16);
    a.words(&[17, 2]);
    a.u16(0);
    a.u32(0xfffe);
    handle(a, "sgPointHandle", 0);
    a.zeros(14);
    settings(a, 1);
    a.u16(0);
    a.zeros(38);
    plane(a, stamp, reference, true, FRONT.0);
}
