//! Finished surfaces in the text form of Open CASCADE, which FreeCAD keeps shapes in
//!
//! Parts of a shape precede it and are numbered from the end of the list

mod exact;

use std::collections::HashMap;
use std::f64::consts::TAU;
use std::fmt::Write;

use feruscad_kernel::{Affine, Placement, PointId, Solid, Table, V2, V3, v3};

use crate::StepWriteError;
use crate::history::sketch::{Element, Sketched, Spot};
use crate::step::flat::{Anchor, FlatBody, FlatFace, axes, steps_of};

/// Open CASCADE's confusion distance is the lower bound even for coincident points
fn tolerance(gap: f64) -> f64 {
    1e-7 + gap * 1.1
}

/// A shape in the list, with whether it is used the other way around
#[derive(Clone, Copy)]
struct Used {
    number: usize,
    is_reversed: bool,
}

#[derive(Default)]
struct Shapes {
    gap: f64,
    pcurves: Vec<String>,
    curves: String,
    curve_count: usize,
    surfaces: String,
    surface_count: usize,
    /// Each shape: what comes before its parts, the parts, and nothing after them
    all: Vec<(String, Vec<Used>)>,
}

impl Shapes {
    fn add(&mut self, head: String, parts: Vec<Used>) -> Used {
        self.all.push((head, parts));
        Used {
            number: self.all.len(),
            is_reversed: false,
        }
    }

    fn compound(&mut self, parts: Vec<Used>) -> Used {
        self.add("Co\n\n1100000\n".into(), parts)
    }

    fn corner(&mut self, at: V3) -> Used {
        let V3 { x, y, z } = at;
        let head = format!(
            "Ve\n{:?}\n{x:?} {y:?} {z:?}\n0 0\n\n0101101\n",
            tolerance(self.gap)
        );
        self.add(head, Vec::new())
    }

    fn line(&mut self, [from, to]: [V3; 2], corners: [Used; 2]) -> Used {
        let way = to - from;
        let V3 { x, y, z } = way.unit();
        let curve = format!(
            "1 {:?} {:?} {:?} {x:?} {y:?} {z:?} ",
            from.x, from.y, from.z
        );
        self.edge(&curve, [0.0, way.len()], corners)
    }

    /// The part of a curve between two of its numbers
    fn edge(&mut self, curve: &str, [low, high]: [f64; 2], corners: [Used; 2]) -> Used {
        self.curves.push_str(curve);
        self.curves.push('\n');
        self.curve_count += 1;
        let curve = self.curve_count;
        let head = format!(
            "Ed\n {:?} 1 1 0\n1  {curve} 0 {low:?} {high:?}\n0\n\n0101000\n",
            tolerance(self.gap)
        );
        let [from, to] = corners;
        self.add(head, vec![from, to.reversed()])
    }

    fn plane(&mut self, through: V3, outward: V3) -> usize {
        let (x, y) = axes(outward);
        let _ = write!(self.surfaces, "1");
        for V3 { x, y, z } in [through, outward, x, y] {
            let _ = write!(self.surfaces, " {x:?} {y:?} {z:?}");
        }
        self.surfaces.push_str(" \n");
        self.surface_count += 1;
        self.surface_count
    }

    /// The whole text around one last shape
    fn text(&self, last: Used, place: Placement) -> String {
        let count = self.all.len();
        // OCCT loses the next table when a real token exceeds 30 bytes, so use short exponent notation
        let mut out = String::from("CASCADE Topology V1, (c) Matra-Datavision\n");
        let Affine { x, y, z, origin } = place.map();
        let _ = writeln!(out, "Locations 1\n1");
        let rows = [
            [x.x, y.x, z.x, origin.x],
            [x.y, y.y, z.y, origin.y],
            [x.z, y.z, z.z, origin.z],
        ];
        for [x, y, z, origin] in rows {
            let _ = writeln!(out, "{x:?} {y:?} {z:?} {origin:?} ");
        }
        let _ = writeln!(out, "Curve2ds {}", self.pcurves.len());
        for p in &self.pcurves {
            let _ = writeln!(out, "{p}");
        }
        let _ = write!(out, "Curves {}\n{}", self.curve_count, self.curves);
        let _ = writeln!(out, "Polygon3D 0\nPolygonOnTriangulations 0");
        let _ = write!(out, "Surfaces {}\n{}", self.surface_count, self.surfaces);
        let _ = writeln!(out, "Triangulations 0\n\nTShapes {count}");
        for (head, parts) in &self.all {
            out.push_str(head);
            for part in parts {
                let _ = write!(out, "{} ", part.shown(count, 0));
            }
            out.push_str("*\n");
        }
        let at = usize::from(place != Placement::STILL);
        let _ = write!(out, "\n{} ", last.shown(count, at));
        out
    }
}

impl Used {
    fn reversed(self) -> Self {
        Self {
            is_reversed: !self.is_reversed,
            ..self
        }
    }

    /// Its name in the file, with the number of a place or 0
    fn shown(self, count: usize, at: usize) -> String {
        let sign = if self.is_reversed { '-' } else { '+' };
        format!("{sign}{} {at}", count + 1 - self.number)
    }
}

/// Collects the shapes of one body
struct Writer<'a> {
    points: &'a Table<PointId, V3>,
    shapes: &'a mut Shapes,
    corners: HashMap<PointId, Used>,
    /// Each edge under both of its corners, in the direction of its line
    edges: HashMap<(PointId, PointId), Used>,
}

impl Writer<'_> {
    fn corner(&mut self, p: PointId) -> Used {
        let at = self.points[p];
        let shapes = &mut *self.shapes;
        *self.corners.entry(p).or_insert_with(|| shapes.corner(at))
    }

    fn edge(&mut self, from: PointId, to: PointId) -> Used {
        if let Some(known) = self.edges.get(&(from, to)) {
            return *known;
        }
        let corners = [self.corner(from), self.corner(to)];
        let ends = [from, to].map(|p| self.points[p]);
        let made = self.shapes.line(ends, corners);
        self.edges.insert((from, to), made);
        self.edges.insert((to, from), made.reversed());
        made
    }

    fn face(&mut self, face: &FlatFace) -> Used {
        let mut wires = Vec::with_capacity(1 + face.holes.len());
        for walk in [&face.outline].into_iter().chain(&face.holes) {
            let sides = steps_of(walk).map(|(from, to)| self.edge(from, to));
            let sides = sides.collect();
            wires.push(self.shapes.add("Wi\n\n0101100\n".into(), sides));
        }
        let through = match face.at {
            Anchor::Corner(p) => self.points[p],
            Anchor::Place(at) => at,
        };
        let plane = self.shapes.plane(through, face.outward);
        let head = format!(
            "Fa\n0  {:?} {plane} 0\n\n0111000\n",
            tolerance(self.shapes.gap)
        );
        self.shapes.add(head, wires)
    }

    fn shell(&mut self, faces: &[FlatFace]) -> Used {
        let faces = faces.iter().map(|own| self.face(own)).collect();
        self.shapes.add("Sh\n\n0101100\n".into(), faces)
    }
}

/// A finished surface and the number of its curved faces
#[derive(Clone, Debug)]
pub(super) struct Surface {
    pub(super) text: String,
    pub(super) face_count: usize,
    pub(super) curved: usize,
}

/// The surface of a solid with recovered surfaces in one shape
///
/// A solid of several bodies is a compound of them. Fails with the place of a wall that is too thin
/// for a CAD program
pub(super) fn surface_of(solid: &Solid) -> Result<Surface, StepWriteError> {
    let mut shapes = Shapes::default();
    let mut bodies = Vec::new();
    let mut curved = 0;
    for body in solid.bodies()? {
        let flat = FlatBody::plain(&body)?;
        if let Some(recovered) = crate::step::recovered(&body, solid.face_count())?
            && let Some(plan) = exact::Plan::of(recovered)
        {
            curved += plan.curved;
            bodies.push(plan.write(&mut shapes));
            continue;
        }
        // a joined plane can miss its corners by more than a single triangle does
        shapes.gap = flat
            .hollows
            .iter()
            .chain([&flat.outside])
            .flatten()
            .map(|face| {
                let anchor = match face.at {
                    Anchor::Corner(p) => flat.points[p],
                    Anchor::Place(at) => at,
                };
                face.holes
                    .iter()
                    .chain([&face.outline])
                    .flatten()
                    .map(|&p| (flat.points[p] - anchor).dot(face.outward).abs())
                    .fold(0., f64::max)
            })
            .fold(0., f64::max);
        let mut writer = Writer {
            points: &flat.points,
            shapes: &mut shapes,
            corners: HashMap::new(),
            edges: HashMap::new(),
        };
        let shells = [&flat.outside].into_iter().chain(&flat.hollows);
        let shells = shells.map(|own| writer.shell(own)).collect();
        bodies.push(shapes.add("So\n\n1100000\n".into(), shells));
    }
    let root = match bodies.as_slice() {
        [only] => *only,
        _ => shapes.compound(bodies),
    };
    Ok(Surface {
        text: shapes.text(root, Placement::STILL),
        face_count: shapes.surface_count,
        curved,
    })
}

/// The curves of a sketch at its place
///
/// FreeCAD solves a sketch again that comes without its curves, and then forgets where it goes
pub(super) fn text_of_sketch(sketched: &Sketched, place: Placement) -> String {
    let mut shapes = Shapes::default();
    let flat = |at: V2| v3(at.x, at.y, 0.0);
    let mut edges = Vec::with_capacity(sketched.elements.len());
    for own in &sketched.elements {
        let element = &own.element;
        let ends = [Spot::Start, Spot::End].map(|spot| flat(element.place(spot)));
        let mut corners = || ends.map(|at| shapes.corner(at));
        edges.push(match element {
            Element::Line { .. } => {
                let corners = corners();
                shapes.line(ends, corners)
            }
            Element::Circle { center, radius } => {
                let corner = shapes.corner(flat(*center) + v3(*radius, 0.0, 0.0));
                shapes.edge(&circle(*center, *radius), [0.0, TAU], [corner, corner])
            }
            Element::Arc {
                center,
                radius,
                from,
                to,
            } => {
                let corners = corners();
                shapes.edge(&circle(*center, *radius), [*from, *to], corners)
            }
            Element::Spline(spline) => {
                let corners = corners();
                let (degree, poles, knots) = (spline.degree, &spline.poles, &spline.knots);
                let mut curve = format!("7 1 0  {degree} {} {} ", poles.len(), knots.len());
                // writing to a String never fails
                for (at, weight) in poles {
                    let _ = write!(curve, " {:?} {:?} 0 {weight:?} ", at.x, at.y);
                }
                for (at, count) in knots {
                    let _ = write!(curve, " {at:?} {count}");
                }
                let range = [knots[0].0, knots[knots.len() - 1].0];
                shapes.edge(&curve, range, corners)
            }
        });
    }
    let root = shapes.compound(edges);
    shapes.text(root, place)
}

fn circle(center: V2, radius: f64) -> String {
    let V2 { x, y } = center;
    format!("2 {x:?} {y:?} 0 0 0 1 1 0 0 0 1 0 {radius:?}")
}
