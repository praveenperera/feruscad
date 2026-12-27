//! Writes DXF files

mod frame;
mod groups;

use std::f64::consts::{PI, TAU};

use feruscad_kernel::{
    Curve, CurveKind, Path, V2,
    trig::{atan2, tan},
};

use crate::blueprint::{Blueprint, LinePurpose, Purpose, Shape};

use frame::{File, LayerRow};
use groups::Groups;

/// Largest turn of one arc in a polyline. The number for its bend grows without limit up to a whole
/// turn, and other programs round it
const MOST_BEND: f64 = 1.5 * PI;

/// Writes a drawing as a text DXF file of AutoCAD 2000 in millimeters
///
/// A circle is a `CIRCLE`, and an ellipse is an `ELLIPSE`. Other outlines of lines and arcs are one
/// closed `LWPOLYLINE` each, so that no program has to join them. An outline with Beziers or parts
/// of ellipses is a row of `LINE`, `ARC`, `ELLIPSE` and `SPLINE` entities that end where the next
/// one starts, as no polyline can hold them. Nothing is replaced with short lines
///
/// Coordinates are those of the drawing, rounded to nine decimals. The same drawing always gives the
/// same text
pub fn write_dxf(print: &Blueprint) -> String {
    let strokes = print.strokes();
    let layers = strokes.iter().map(|s| LayerRow {
        name: s.name,
        color: color(s.purpose),
        is_printed: s.purpose != Purpose::Lines(LinePurpose::Construction),
    });
    let mut pen = Pen {
        out: Groups::default(),
        next_handle: frame::first_entity(strokes.len()),
        layer: "",
    };
    for part in &strokes {
        pen.layer = part.name.as_str();
        for shape in &part.shapes {
            pen.shape(shape);
        }
    }
    File {
        title: print.title(),
        bounds: print.bounds(),
        layers: layers.collect(),
        entities: pen.out,
        next_handle: pen.next_handle,
    }
    .into_text()
}

/// Numbers of the colors that all programs share
fn color(purpose: Purpose) -> u8 {
    const RED: u8 = 1;
    const GREEN: u8 = 3;
    const BLUE: u8 = 5;
    // black on a light page, and white on a dark one
    const BLACK: u8 = 7;
    const GRAY: u8 = 8;
    match purpose {
        Purpose::Outline | Purpose::Lines(LinePurpose::Cut) => RED,
        Purpose::Hole => BLUE,
        Purpose::Lines(LinePurpose::Engrave) => BLACK,
        Purpose::Lines(LinePurpose::Fold) => GREEN,
        Purpose::Lines(LinePurpose::Construction) => GRAY,
    }
}

struct Pen<'a> {
    out: Groups,
    next_handle: u32,
    layer: &'a str,
}

impl Pen<'_> {
    /// Begins an entity in the model
    fn begin(&mut self, kind: &str, class: &str) {
        self.out.text(0, kind);
        self.out.handle(5, self.next_handle);
        self.next_handle += 1;
        self.out.handle(330, frame::MODEL);
        self.out.text(100, "AcDbEntity");
        self.out.name(8, self.layer);
        self.out.text(100, class);
    }

    fn shape(&mut self, shape: &Shape) {
        match shape {
            Shape::Circle { center, radius } => self.circle(*center, *radius),
            Shape::Ellipse { arc, .. } => self.curves(&[*arc]),
            Shape::Closed(l) if is_bendy(l.curves()) => self.polyline(l.curves(), true),
            Shape::Closed(l) => self.curves(l.curves()),
            Shape::Open(p) if is_row(p) => self.polyline(p.curves(), false),
            Shape::Open(p) => self.curves(p.curves()),
        }
    }

    fn circle(&mut self, center: V2, radius: f64) {
        self.begin("CIRCLE", "AcDbCircle");
        self.out.point(10, center);
        self.out.length(40, radius);
    }

    /// Lines and arcs as one entity
    fn polyline(&mut self, curves: &[Curve], is_closed: bool) {
        let mut stops: Vec<(V2, f64)> = Vec::with_capacity(curves.len() + 1);
        for curve in curves {
            match curve.on_main_axes() {
                Curve::Arc { sweep, .. } => {
                    let count = (sweep.abs() / MOST_BEND).ceil().max(1.0);
                    let bend = tan(sweep / count / 4.0);
                    let places = (0..count as u32).map(|i| curve.at(f64::from(i) / count));
                    stops.extend(places.map(|p| (p, bend)));
                }
                _ => stops.push((curve.from_point(), 0.0)),
            }
        }
        if !is_closed && let Some(last) = curves.last() {
            stops.push((last.to_point(), 0.0));
        }
        self.begin("LWPOLYLINE", "AcDbPolyline");
        self.out.count(90, stops.len());
        self.out.count(70, usize::from(is_closed));
        self.out.length(43, 0.0);
        for (at, bend) in stops {
            self.out.flat_point(10, at);
            if bend != 0.0 {
                self.out.ratio(42, bend);
            }
        }
    }

    /// Every curve as an entity of its own, apart from Beziers in a row, which are one spline
    fn curves(&mut self, curves: &[Curve]) {
        let is_bezier = |c: &Curve| c.kind() == CurveKind::Bezier;
        for row in curves.chunk_by(|a, b| is_bezier(a) && is_bezier(b)) {
            match row[0] {
                Curve::Line { from, to } => {
                    self.begin("LINE", "AcDbLine");
                    self.out.point(10, from);
                    self.out.point(11, to);
                }
                Curve::Bezier { from, .. } => self.spline(from, row),
                arc @ Curve::Arc { from, to, .. } if arc.kind() == CurveKind::Circle => {
                    self.arc(arc, from, to);
                }
                arc @ Curve::Arc { .. } => self.ellipse(arc),
            }
        }
    }

    /// A part of a circle, whose angles always go counterclockwise
    fn arc(&mut self, arc: Curve, from: V2, to: V2) {
        let Curve::Arc {
            center, u, sweep, ..
        } = arc.on_main_axes()
        else {
            unreachable!("an arc stays an arc on other axes");
        };
        // a full turn can also occur inside a path with Beziers
        if arc.is_whole_turn() {
            return self.circle(center, u.len());
        }
        let (first, last) = if sweep < 0.0 { (to, from) } else { (from, to) };
        let angle = |p: V2| {
            let d = p - center;
            atan2(d.y, d.x) * 180.0 / PI
        };
        self.begin("ARC", "AcDbCircle");
        self.out.point(10, center);
        self.out.length(40, u.len());
        self.out.text(100, "AcDbArc");
        self.out.turn(50, angle(first), 360.0);
        self.out.turn(51, angle(last), 360.0);
    }

    /// An ellipse or a part of one, from its long axis counterclockwise
    fn ellipse(&mut self, arc: Curve) {
        let Curve::Arc {
            center,
            u,
            v,
            start,
            sweep,
            ..
        } = arc.on_main_axes()
        else {
            unreachable!("an arc stays an arc on other axes");
        };
        self.begin("ELLIPSE", "AcDbEllipse");
        self.out.point(10, center);
        self.out.point(11, u);
        self.out.upward();
        self.out.ratio(40, (v.len() / u.len()).min(1.0));
        if arc.is_whole_turn() {
            self.out.ratio(41, 0.0);
            self.out.ratio(42, TAU);
        } else {
            let ends = [start, start + sweep];
            self.out.turn(41, ends[0].min(ends[1]), TAU);
            self.out.turn(42, ends[0].max(ends[1]), TAU);
        }
    }

    /// Beziers in a row as one cubic spline, whose knots are so close that it is still each of them
    fn spline(&mut self, start: V2, beziers: &[Curve]) {
        let mut points = vec![start];
        for curve in beziers {
            if let Curve::Bezier { a, b, to, .. } = *curve {
                points.extend([a, b, to]);
            }
        }
        self.begin("SPLINE", "AcDbSpline");
        self.out.upward();
        // a spline in a plane
        self.out.count(70, 8);
        self.out.count(71, 3);
        self.out.count(72, points.len() + 4);
        self.out.count(73, points.len());
        self.out.count(74, 0);
        // one more at both ends, and three where two Beziers meet
        let last = beziers.len();
        let knots = (0..=last).flat_map(|k| {
            let is_end = k == 0 || k == last;
            vec![k; if is_end { 4 } else { 3 }]
        });
        for k in knots {
            self.out.length(40, k as f64);
        }
        for p in points {
            self.out.point(10, p);
        }
    }
}

/// Whether a polyline can hold all of the curves
fn is_bendy(curves: &[Curve]) -> bool {
    let is_fine = |c: &Curve| matches!(c.kind(), CurveKind::Line | CurveKind::Circle);
    curves.iter().all(is_fine)
}

/// A single line or arc is better as what it is
fn is_row(path: &Path) -> bool {
    path.curves().len() > 1 && is_bendy(path.curves())
}
