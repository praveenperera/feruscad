//! Writes a sketch feature
//!
//! The order of the fields follows `docs/formats/sldprt.md` of the cadmpeg project (CC-BY-4.0). The fixed bytes come from
//! the CC0 parts in `seeds`

use eyre::{Result, bail, ensure};

use crate::archive::{Archive, Object};
use crate::feature::{Head, Ids, Maker, Stamp, VERSION, head};
use crate::ir::{Along, Anchor, Curve, CurveId, Dimension, Measure, PointId, Relation, Sketch};

/// The front plane and the origin, which every part has
const FRONT_PLANE: u32 = 2;
const ORIGIN: u32 = 5;
/// Relation codes, the same as in the public `swConstraintType_e`
const DISTANCE: u32 = 1;
const HORIZONTAL: u32 = 4;
const VERTICAL: u32 = 5;
const COINCIDENT: u32 = 9;
const DIAMETER: u32 = 15;

/// What a sketch feature needs besides the sketch
#[derive(Debug, Clone, Copy)]
pub struct Place<'a> {
    /// The name in the tree
    pub name: &'a str,
    /// Its id and when it was made
    pub maker: Maker,
    /// When the planes and the origin of the part were made
    pub planes: Stamp,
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
                    Measure::Distance(from, to, _) => from == Anchor::Point(point) || to == point,
                    Measure::Diameter(_) => false,
                });
        (relations.count() + dimensions.count()) as u16
    }

    fn curve(&self, curve: CurveId) -> u16 {
        let relations = self.sketch.relations.iter();
        let relations = relations
            .filter(|r| **r == Relation::Horizontal(curve) || **r == Relation::Vertical(curve));
        let dimensions = self
            .sketch
            .dimensions
            .iter()
            .filter(|d| d.measure == Measure::Diameter(curve));
        (relations.count() + dimensions.count()) as u16
    }

    fn origin(&self) -> u16 {
        let relations = self
            .sketch
            .relations
            .iter()
            .filter(|relation| matches!(relation, Relation::AtOrigin(_)));
        let dimensions = self.sketch.dimensions.iter();
        let dimensions =
            dimensions.filter(|d| matches!(d.measure, Measure::Distance(Anchor::Origin, ..)));
        (relations.count() + dimensions.count()) as u16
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
    archive.raw("ff*4 0*4");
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
    archive.raw("0*17");

    let body = archive.open("sgSketch");
    points(archive, sketch, &slots, &uses, place.planes)?;
    curves(archive, sketch, &slots, &uses);
    let shown = dimensions(archive, ids, sketch, &slots)?;
    relations(archive, sketch, &slots)?;
    displays(archive, body, sketch, &shown)?;
    settings(archive, sketch, &slots);
    regions(archive, sketch, &slots)?;

    archive.raw("03 0*3 01 0*10 a0 86 01 0*5");
    archive.open("moCompRefPlane_c");
    archive.open("moUnitComponent_c");
    archive.raw("02 0*42 ff*16 0*20");
    archive.u32(FRONT_PLANE);
    archive.u32(place.planes.unix());
    archive.raw("0*2 03 0*34 f0 3f 0*3 04 0*3 ff*4 0*4");
    archive.u32(VERSION.revision);
    archive.raw("01 0*11");
    Ok(object)
}

/// The ten bytes before a record: is it external, its chain and its id
fn record(archive: &mut Archive, external: bool, chain: u32, id: u32) {
    archive.u16(u16::from(external));
    archive.u32(chain);
    archive.u32(id);
    archive.raw("ff ff 1f 0 03 ff*8 0*2 80 bf");
}

fn points(
    archive: &mut Archive,
    sketch: &Sketch,
    slots: &Slots,
    uses: &Use<'_>,
    planes: Stamp,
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
        archive.raw("0*4");
        archive.raw(if seam { "05 0 01 0" } else { "04 0 02 0" });
        archive.raw("01 0*5 80 bf 0*2 04 0*16 f0 3f 0*8 1e 0");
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
                archive.raw("0*2 02 0");
                slots.handle(archive, *a)?;
                slots.handle(archive, *b)?;
                archive.u16(0);
            }
            // a full circle starts and ends at the same point, with one handle for both
            (Some(circle), None, 0) if slots.circles.contains(circle) => {
                archive.raw("02 0 02 0");
                slots.handle(archive, *circle)?;
                archive.raw("0*4");
            }
            (None, None, centred @ 1..) => {
                archive.u16(0);
                archive.u16(centred as u16);
                archive.raw("0*4");
                archive.u16(centred as u16);
            }
            _ => bail!("point {at} does not close the profile"),
        }
        archive.raw("fe ff*3 0*36");
    }

    record(archive, true, 0, sketch.points.len() as u32 + 1);
    archive.u16(uses.origin());
    archive.raw("0*4 04 0 02 0 01 0*5 80 bf");
    archive.open("sgExtEnt_c");
    archive.open("moSketchExtRef_w");
    archive.open("moCompSketchEntHandle_c");
    archive.open("moUnitComponent_c");
    archive.raw("02 0*14 11 27 0*26 ff*16 0*20");
    archive.u32(ORIGIN);
    archive.u32(planes.unix());
    handle(archive, "sgPointHandle", 0);
    archive.raw("01 0*11");
    archive.u32(VERSION.revision);
    archive.raw("0*12 c7 cf ff ff c7 cf ff ff c7 cf ff ff 0*4");
    archive.u32(VERSION.number);
    archive.raw("0*14");
    archive.open("moPointBackedUpData_c");
    archive.raw("0*30");
    archive.text("Point1@Origin");
    archive.raw("04 0*16 f0 3f 0*8 1e 0*17 06 0*9 fe ff*3 0*36");
    Ok(())
}

fn curves(archive: &mut Archive, sketch: &Sketch, slots: &Slots, uses: &Use<'_>) {
    archive.u32(slots.lines.len() as u32);
    if slots.lines.is_empty() {
        archive.raw("0*8");
        archive.u32(slots.circles.len() as u32);
    }
    for (at, curve) in sketch.curves.iter().enumerate() {
        // the curves come in the order of the profile, so a chain can use the numbers of the records
        let id = at as u32 + 1;
        record(archive, false, id, id);
        archive.u16(uses.curve(CurveId(at)));
        archive.raw("0*4 04 0 02 0 01 0 01 0*3 80 bf 0*2 04 0*16 f0 3f 0*8");
        let (from, to) = match curve {
            Curve::Line(from, to) => (from, to),
            Curve::Circle { start, .. } => (start, start),
        };
        archive.u16(from.0 as u16);
        archive.u16(to.0 as u16);
        archive.raw("01 0*9 f0 bf");
        match curve {
            Curve::Line(..) => archive.raw("0*2"),
            Curve::Circle { centre, .. } => {
                archive.raw("01 0*3");
                archive.u16(centre.0 as u16);
                archive.raw("fe ff*3 fe ff*3 fe ff*3 fe ff*3");
            }
        }
    }
    archive.raw(if slots.lines.is_empty() {
        "0*32"
    } else {
        "0*44"
    });
}

/// A dimension with its slot among the dimensions of its kind
struct Shown {
    dimension: Dimension,
    slot: u16,
}

fn dimensions(
    archive: &mut Archive,
    ids: &mut Ids,
    sketch: &Sketch,
    slots: &Slots,
) -> Result<Vec<Shown>> {
    let named = || {
        sketch
            .dimensions
            .iter()
            .enumerate()
            .map(|(at, dimension)| (format!("D{}", at + 1), *dimension))
    };
    let origin = sketch.points.len();
    let mut shown = Vec::new();

    let round: Vec<_> = named()
        .filter(|(_, d)| matches!(d.measure, Measure::Diameter(_)))
        .collect();
    archive.u16(round.len() as u16);
    for (slot, (name, dimension)) in round.iter().enumerate() {
        let Measure::Diameter(curve) = dimension.measure else {
            continue;
        };
        archive.open("sgCircleDim");
        parameter(
            archive,
            name,
            dimension.value.metres(),
            ids.take(),
            DIAMETER,
        );
        slots.handle(archive, curve)?;
        archive.open("sgEntHandle");
        archive.raw("7f 77 fe ff*7 0*18 f0 3f 0*16");
        shown.push(Shown {
            dimension: *dimension,
            slot: slot as u16,
        });
    }

    let straight: Vec<_> = named()
        .filter(|(_, d)| matches!(d.measure, Measure::Distance(..)))
        .collect();
    archive.u16(straight.len() as u16);
    for (slot, (name, dimension)) in straight.iter().enumerate() {
        let Measure::Distance(from, to, along) = dimension.measure else {
            continue;
        };
        archive.open(match along {
            Along::LineX | Along::LineY => "sgPntPntDist",
            Along::X => "sgPntPntHorDist",
            Along::Y => "sgPntPntVertDist",
        });
        parameter(
            archive,
            name,
            dimension.value.metres(),
            ids.take(),
            DISTANCE,
        );
        let from = match from {
            Anchor::Origin => origin,
            Anchor::Point(point) => point.0,
        };
        handle(archive, "sgPointHandle", from);
        handle(archive, "sgPointHandle", to.0);
        archive.raw("01 0 01 0 01 0*29");
        shown.push(Shown {
            dimension: *dimension,
            slot: slot as u16,
        });
    }
    archive.raw("0*4");
    Ok(shown)
}

fn parameter(archive: &mut Archive, name: &str, metres: f64, id: u32, kind: u32) {
    archive.raw("0*4");
    archive.open("moLengthParameter_c");
    archive.open("moNodeName_c");
    archive.text(name);
    archive.raw("0*7 40 ff*4 0*4");
    archive.text("");
    archive.raw("0*2");
    archive.f64s([metres]);
    archive.raw("0*3");
    archive.u32(id);
    archive.raw("0*16");
    archive.u32(kind);
    archive.raw("02 0*7");
}

fn relations(archive: &mut Archive, sketch: &Sketch, slots: &Slots) -> Result<()> {
    let row = |archive: &mut Archive, code: u32| {
        archive.raw("0*8 ff*4 0*16");
        archive.u32(code);
        archive.raw("02 0*5 fe ff 0*2");
    };
    let on_line = |relation: &Relation| match relation {
        Relation::Horizontal(curve) => Some((HORIZONTAL, *curve)),
        Relation::Vertical(curve) => Some((VERTICAL, *curve)),
        Relation::AtOrigin(_) => None,
    };
    let lines: Vec<_> = sketch.relations.iter().filter_map(on_line).collect();
    archive.u16(lines.len() as u16);
    for (code, curve) in lines {
        row(archive, code);
        slots.handle(archive, curve)?;
    }

    let points = sketch
        .relations
        .iter()
        .filter_map(|relation| match relation {
            Relation::AtOrigin(point) => Some(*point),
            _ => None,
        });
    let points: Vec<_> = points.collect();
    archive.u16(points.len() as u16);
    for point in points {
        row(archive, COINCIDENT);
        handle(archive, "sgPointHandle", sketch.points.len());
        handle(archive, "sgPointHandle", point.0);
        archive.raw("0*8 ff*8 0*24");
    }
    // six more groups, for relations that this writer doesn't have
    archive.raw("0*12");
    Ok(())
}

/// The fixed part of a displayed dimension, up to its label
pub fn display(archive: &mut Archive, class: &str, number: u32) {
    archive.open(class);
    archive.raw("0*16 ff ff 0*2 03 ff*4 0*6 80 bf 0*4");
    archive.u32(number);
    archive.raw("0*6");
    archive.u32(VERSION.number);
    archive.raw(
        "0*4 80 0 08 0*90 f0 3f 0 01 0*3 c8 0*28 f0 bf 0*4 01 0*7 80 bf 0*4 01 0*7 80 bf 0*12 ff*8 0*4 01 0*11 80 bf \
         0*16 04 0*99 02 0*17 f0 3f 0*22 f0 3f 0*8",
    );
    archive.text("");
}

/// The end of a displayed dimension, after the label and the kind
pub const DISPLAY_END: &str =
    "0*39 f0 3f 0*16 8d ed b5 a0 f7 c6 b0 3e 8d ed b5 a0 f7 c6 b0 3e 0*24 f0 3f 0*4 01 0*3";
/// The start of the object that ties a display to its dimension
pub const DISPLAY_HANDLE: &str = "0*42 ff*16 0*35 ff*4 0*6";

/// The value that a display shows, with its style
pub fn shown_value(archive: &mut Archive, style: &'static str, metres: f64) {
    archive.raw(style);
    archive.text("");
    archive.raw("0*4 ff*4");
    archive.f64s([metres]);
    archive.raw("08 0*3 10 0*3 01 0*3 01 0*3");
    archive.f64s([metres]);
    archive.text("");
}

/// The font and unit style of a displayed dimension, up to its last text
pub fn favourite(archive: &mut Archive, kind: &'static str, end: &'static str) {
    archive.open("moFavoriteHandle_c");
    archive.raw("0*4 ff*4 0*10 f0 bf 01 0 01 0 fd");
    archive.raw(kind);
    archive.raw("e2 e0 0*42 39 c0 01 0*11 f0 3f 0*30 f0 3f 0*30 f0 3f 01 0*37 f0 3f 0*14 f0 3f");
    for _ in 0..4 {
        archive.text("");
    }
    archive.raw("0*4 ff*4 0*10 75 4a 0f 0*19 01 0*3 01 0*11 01 0*35");
    archive.text("");
    archive.text("");
    archive.raw("ff*4 0*8");
    archive.text("");
    archive.raw("0*40");
    archive.text("");
    archive.raw(end);
}

/// Favourite kinds of lengths and of radii
pub const LENGTH_KIND: &str = "41";
/// The kind of a radius or diameter
pub const RADIUS_KIND: &str = "43";

fn displays(archive: &mut Archive, body: Object, sketch: &Sketch, shown: &[Shown]) -> Result<()> {
    archive.open("suObList");
    archive.u16(shown.len() as u16);
    for (at, Shown { dimension, slot }) in shown.iter().enumerate() {
        let value = dimension.value.metres();
        let number = at as u32 + 10;
        let tie = |archive: &mut Archive, class: &str, text: &str| {
            archive.open(class);
            archive.raw(DISPLAY_HANDLE);
            archive.refer(body);
            archive.u16(*slot);
            archive.raw("0*2 01 0 01 0*3");
            for text in [text, "", "", ""] {
                archive.text(text);
            }
        };
        match dimension.measure {
            Measure::Diameter(_) => {
                let label = [value, value / 2.0];
                let far = (label[0] * label[0] + label[1] * label[1]).sqrt();
                let direction = label.map(|part| part / far);
                display(archive, "moDisplayRadialDim_c", number);
                archive.f64s([label[0], label[1], 0.0]);
                archive.raw("11");
                archive.raw(DISPLAY_END);
                tie(archive, "moSkDimHandleRadial_c", "<MOD-DIAM>");
                archive.f64s([direction[0], direction[1], 0.0, 1.5, far, value, -1.0]);
                archive.raw("0*130 04 0 02 0 02 0 02 0");
                archive.f64s(direction);
                shown_value(archive, "0*36 02 0 02 0 27 04 0 80 0*8", value);
                favourite(archive, RADIUS_KIND, "86 0 38 0*103");
                archive.text("");
                archive.raw("0*14");
            }
            Measure::Distance(from, to, along) => {
                let upright = matches!(along, Along::LineY | Along::Y);
                let axis = usize::from(upright);
                let near = match from {
                    Anchor::Origin => [0.0; 2],
                    Anchor::Point(point) => sketch.at(point)?.map(|v| v.metres()),
                };
                let far = sketch.at(to)?.map(|v| v.metres());
                ensure!(
                    (far[axis] - near[axis]).abs() == value,
                    "a dimension doesn't agree with the solved points"
                );
                let gap = 0.015;
                let mut label = [-gap; 3];
                label[2] = 0.0;
                label[axis] = (near[axis] + far[axis]) / 2.0;
                display(archive, "moDisplayDistanceDim_c", number);
                archive.f64s(label);
                archive.raw("12");
                archive.raw(DISPLAY_END);
                tie(archive, "moSkDimHandleValG2_c", "");
                let direction = if upright { [0.0, 1.0] } else { [1.0, 0.0] };
                archive.f64s([-direction[1], -direction[0], 0.0, 0.5, gap]);
                archive.f64s([0.0, -1.0]);
                for end in [near, near, far, far] {
                    archive.f64s([end[0], end[1], 0.0]);
                }
                archive.raw("0*34 04 0 02 0 02 0 02 0");
                archive.f64s(direction);
                shown_value(archive, "0*36 02 0 02 0 67 04 0 80 0*8", value);
                favourite(archive, LENGTH_KIND, "0*50");
            }
        }
    }
    archive.raw("0*12");
    Ok(())
}

fn settings(archive: &mut Archive, sketch: &Sketch, slots: &Slots) {
    archive.raw("02 0 01 0");
    // the next free number of each kind: curves, points, lines, circles
    let next = [
        sketch.curves.len(),
        sketch.points.len() + 1,
        slots.lines.len(),
        slots.circles.len(),
    ];
    for count in next {
        archive.u32(count as u32 + 1);
    }
    for _ in 0..9 {
        archive.u32(1);
    }
    archive.raw("01 0*7 01 0*11");
    archive.text("");
    archive.raw("ff ff 0*2 80 bf ff*4 01 0*3 ff*4 0*24 06 0*3 01 0*31");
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
    archive.raw("0*30");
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
        archive.raw("06 0*3 ff*4 0*8 05 0*3 05 0*3");
        archive.text("");
        archive.raw("0*2 ff*4 0*20");
    }
    Ok(())
}
