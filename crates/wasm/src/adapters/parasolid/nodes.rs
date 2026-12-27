//! The records of a file and how they point at each other

use crate::adapters::parasolid::geometry::{Curve, Surface};
use crate::adapters::parasolid::look::Name;
use crate::adapters::parasolid::records::{Index, Kind, Mark, Records, Schema};
use crate::adapters::parasolid::solid::{DraftFace, Ends, FaceId, Solid, Use};
use crate::adapters::parasolid::{binary, text};
use feruscad_kernel::trig::sin_cos;
use tags::{Definitions, Tag, Tags, part_header};
use thiserror::Error;

/// Records of one kind that have numbers in a row
#[derive(Clone, Copy)]
struct Run {
    first: usize,
    count: usize,
}

impl Run {
    fn at(self, i: usize) -> Index {
        debug_assert!(i < self.count);
        Index::new(self.first + i).expect("`Transmission::from_part` refuses more records")
    }

    /// The first one, if any
    fn head(self) -> Index {
        if self.count > 0 {
            self.at(0)
        } else {
            Index::NONE
        }
    }

    fn next(self, i: usize) -> Index {
        if i + 1 < self.count {
            self.at(i + 1)
        } else {
            Index::NONE
        }
    }

    fn previous(self, i: usize) -> Index {
        if i > 0 { self.at(i - 1) } else { Index::NONE }
    }
}

/// Gives out the numbers of records
struct Numbers(usize);

impl Numbers {
    fn run(&mut self, count: usize) -> Run {
        let first = self.0;
        self.0 += count;
        Run { first, count }
    }
}

/// A solid with a number for each of its records
struct Layout<'a> {
    solid: &'a Solid,
    /// Always one
    body: Run,
    /// The space outside, the material, and then each hollow
    regions: Run,
    /// The material's side of each shell
    inner: Run,
    /// The other side of each
    outer: Run,
    faces: Run,
    surfaces: Run,
    loops: Run,
    edges: Run,
    curves: Run,
    /// The forward and the backward side of each edge
    fins: Run,
    surface_data: Vec<Run>,
    curve_data: Vec<Run>,
    vertices: Run,
    points: Run,
    /// The name of the body and the colors of its faces
    tags: Tags<'a>,
}

/// Records for one body, a list of bodies or an assembly, unverified by a licensed Parasolid kernel
///
/// The records are the same whether they become text or bytes
#[derive(Clone, Debug, PartialEq)]
pub struct Transmission {
    records: Records,
    schema: Schema,
}

/// Why solids cannot go into a file
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum Refusal {
    /// The format has no empty part
    #[error("there is no solid to write")]
    Empty,
    /// Too many records or more than 64 nested placements
    #[error("the transmission exceeds the record or nesting limit")]
    TooLarge,
    /// Only the newer schema has names with characters outside of ASCII
    #[error("the older schema has no name with characters outside of ASCII")]
    WideName,
}

impl Transmission {
    /// The text of an `.x_t` file, unverified by a licensed Parasolid kernel
    pub fn text(&self) -> String {
        text::encode(&self.records, self.schema)
    }

    /// The bytes of an `.x_b` file, unverified by a licensed Parasolid kernel
    pub fn binary(&self) -> Vec<u8> {
        binary::encode(&self.records, self.schema)
    }
}

/// A count of records, which are fewer than there are numbers
fn whole(count: usize) -> u32 {
    u32::try_from(count).expect("`Transmission::from_part` refuses more records")
}

impl<'a> Layout<'a> {
    fn new(solid: &'a Solid, name: Option<&'a Name>, body: Run, numbers: &mut Numbers) -> Self {
        let d = solid.parts();
        let shells = solid.shells().count();
        let loops = d.faces.iter().map(loops_of).sum();
        let tips: usize = d.faces.iter().map(|f| f.tips.len()).sum();
        let (regions, inner) = (numbers.run(1 + shells), numbers.run(shells));
        let (outer, faces) = (numbers.run(shells), numbers.run(d.faces.len()));
        Self {
            solid,
            body,
            regions,
            inner,
            outer,
            faces,
            surfaces: numbers.run(d.faces.len()),
            loops: numbers.run(loops),
            edges: numbers.run(d.edges.len()),
            curves: numbers.run(d.edges.len()),
            vertices: numbers.run(d.vertices.len()),
            points: numbers.run(d.vertices.len()),
            fins: numbers.run(2 * d.edges.len() + tips),
            surface_data: d
                .faces
                .iter()
                .map(|f| {
                    numbers.run(if matches!(f.surface, Surface::Spline(_)) {
                        6
                    } else {
                        0
                    })
                })
                .collect(),
            curve_data: d
                .edges
                .iter()
                .map(|e| {
                    numbers.run(if matches!(e.curve, Curve::Spline(_)) {
                        4
                    } else {
                        0
                    })
                })
                .collect(),
            tags: {
                let name = name.map(|n| (body.head(), Tag::Name(n)));
                let colors = d.faces.iter().enumerate();
                let colors = colors.filter_map(|(i, f)| Some((faces.at(i), Tag::Color(f.color?))));
                Tags::new(name.into_iter().chain(colors).collect(), numbers)
            },
        }
    }

    /// The record of the side of an edge
    fn fin(&self, u: Use) -> Index {
        self.fins.at(side(u))
    }

    /// A record that others can name, with its number among all of its body, which counts from 1, and
    /// its attribute
    ///
    /// Only the body itself and the sides of edges have no such number. The body comes before all
    /// others, and the sides come after them
    fn entity<'s>(&self, out: &'s mut Records, kind: Kind, own: Index) -> &'s mut Records {
        let id = 1 + own.number() - self.regions.head().number();
        out.start(kind, own).int(id).pointer(self.tags.of(own))
    }

    fn write(&self, out: &mut Records, reference: Index, definitions: &Definitions) {
        self.body(out, reference);
        self.spaces(out);
        self.faces(out);
        self.edges(out);
        self.vertices(out);
        self.tags
            .write(out, self.body.head(), self.highest(), definitions);
    }

    /// The highest number of an entity of the shape
    fn highest(&self) -> u32 {
        whole(self.fins.first - self.regions.first)
    }

    fn body(&self, out: &mut Records, reference: Index) {
        let own = self.body.head();
        out.start(Kind::Body, own);
        part_header(out, own, self.highest(), reference, &self.tags, 4);
        // a solid, without nominal geometry
        out.byte(1).byte(1);
        out.pointer(self.inner.head());
        out.pointer(self.surfaces.head());
        out.pointer(self.curves.head());
        out.pointer(self.points.head());
        out.pointer(self.regions.head());
        out.pointer(self.edges.head());
        out.pointer(self.vertices.head());
    }

    /// The regions and shells. The material is on the back of every face, and what is outside or in
    /// a hollow on its front
    fn spaces(&self, out: &mut Records) {
        let first: Vec<FaceId> = self.solid.shells().map(|s| s[0]).collect();
        // region 1 is the material, region 0 the outside and any other the hollow of a shell
        let around = |shell: usize| if shell == 0 { 0 } else { shell + 1 };
        for r in 0..self.regions.count {
            let (shell, mark) = match r {
                0 => (self.outer.at(0), Mark::Void),
                1 => (self.inner.at(0), Mark::Solid),
                hollow => (self.outer.at(hollow - 1), Mark::Void),
            };
            self.entity(out, Kind::Region, self.regions.at(r))
                .pointer(self.body.head())
                .pointer(self.regions.next(r))
                .pointer(self.regions.previous(r))
                .pointer(shell)
                .mark(mark);
        }
        for (s, &face) in first.iter().enumerate() {
            let face = self.faces.at(face.0);
            self.entity(out, Kind::Shell, self.inner.at(s))
                .pointer(self.body.head())
                .pointer(self.inner.next(s))
                .pointer(face)
                .none(2)
                .pointer(self.regions.at(1))
                .none(1);
            self.entity(out, Kind::Shell, self.outer.at(s))
                .none(5)
                .pointer(self.regions.at(around(s)))
                .pointer(face);
        }
    }

    fn faces(&self, out: &mut Records) {
        let d = self.solid.parts();
        let mut place = vec![(0, Index::NONE, Index::NONE); d.faces.len()];
        for (s, shell) in self.solid.shells().enumerate() {
            for (i, f) in shell.iter().enumerate() {
                let at = |i: usize| shell.get(i).map_or(Index::NONE, |f| self.faces.at(f.0));
                let previous = i.checked_sub(1).map_or(Index::NONE, at);
                place[f.0] = (s, at(i + 1), previous);
            }
        }
        let mut loops = 0;
        // the sides of all edges come first, and then one for each tip
        let mut tips = 2 * d.edges.len();
        for (i, face) in d.faces.iter().enumerate() {
            let (shell, next, previous) = place[i];
            let own = Run {
                first: self.loops.first + loops,
                count: loops_of(face),
            };
            loops += own.count;
            let record = self.faces.at(i);
            self.entity(out, Kind::Face, record)
                .unset()
                .pointer(next)
                .pointer(previous)
                .pointer(own.head())
                .pointer(self.inner.at(shell))
                .pointer(self.surfaces.at(i))
                .mark(Mark::sense(face.outward))
                .none(2)
                .pointer(next)
                .pointer(previous)
                .pointer(self.outer.at(shell));
            self.surface(out, i, &face.surface);
            for (l, around) in face.loops.iter().enumerate() {
                self.entity(out, Kind::Loop, own.at(l))
                    .pointer(self.fin(around[0]))
                    .pointer(record)
                    .pointer(own.next(l));
            }
            for (t, &tip) in face.tips.iter().enumerate() {
                let l = face.loops.len() + t;
                let fin = self.fins.at(tips);
                tips += 1;
                self.entity(out, Kind::Loop, own.at(l))
                    .pointer(fin)
                    .pointer(record)
                    .pointer(own.next(l));
                // it follows itself, and has a corner in place of an edge
                out.start(Kind::Fin, fin)
                    .none(1)
                    .pointer(own.at(l))
                    .pointer(fin)
                    .pointer(fin)
                    .pointer(self.vertices.at(tip.0))
                    .none(4)
                    .mark(Mark::Forward);
            }
        }
    }

    fn surface(&self, out: &mut Records, i: usize, surface: &Surface) {
        let kind = match surface {
            Surface::Spline(_) => Kind::BSurface,
            Surface::Plane { .. } => Kind::Plane,
            Surface::Cylinder { .. } => Kind::Cylinder,
            Surface::Cone { .. } => Kind::Cone,
            Surface::Sphere { .. } => Kind::Sphere,
            Surface::Torus { .. } => Kind::Torus,
        };
        self.entity(out, kind, self.surfaces.at(i))
            .pointer(self.faces.at(i))
            .pointer(self.surfaces.next(i))
            .pointer(self.surfaces.previous(i))
            .none(1)
            .mark(Mark::Forward);
        match *surface {
            Surface::Spline(ref s) => self.surface_data[i].surface(out, s),
            Surface::Plane { through, normal, x } => {
                out.vector(through).vector(normal.vector());
                out.vector(x.vector());
            }
            Surface::Cylinder {
                through,
                axis,
                x,
                radius,
            } => {
                out.vector(through).vector(axis.vector());
                out.real(radius).vector(x.vector());
            }
            Surface::Cone {
                through,
                axis,
                x,
                radius,
                half_angle,
            } => {
                out.vector(through).vector(axis.vector()).real(radius);
                let (sin, cos) = sin_cos(half_angle);
                out.real(sin).real(cos);
                out.vector(x.vector());
            }
            Surface::Sphere {
                centre,
                axis,
                x,
                radius,
            } => {
                out.vector(centre).real(radius);
                out.vector(axis.vector()).vector(x.vector());
            }
            Surface::Torus {
                centre,
                axis,
                x,
                major,
                minor,
            } => {
                out.vector(centre).vector(axis.vector());
                out.real(major).real(minor).vector(x.vector());
            }
        }
    }

    fn edges(&self, out: &mut Records) {
        let d = self.solid.parts();
        // the loop of each side of an edge, with the sides after and before it
        let mut around = vec![[Index::NONE; 3]; 2 * d.edges.len()];
        // the tips of a face take loop numbers after its other loops
        let all = d.faces.iter().flat_map(|f| {
            let tips = f.tips.iter().map(|_| &[][..]);
            f.loops.iter().map(Vec::as_slice).chain(tips)
        });
        for (l, uses) in all.enumerate() {
            for (i, &u) in uses.iter().enumerate() {
                let next = uses[(i + 1) % uses.len()];
                let previous = uses[(i + uses.len() - 1) % uses.len()];
                around[side(u)] = [self.loops.at(l), self.fin(next), self.fin(previous)];
            }
        }
        // the next side of an edge that ends at the same corner
        let mut last = vec![Index::NONE; d.vertices.len()];
        for (i, e) in d.edges.iter().enumerate() {
            self.entity(out, Kind::Edge, self.edges.at(i))
                .unset()
                .pointer(self.fins.at(2 * i))
                .pointer(self.edges.previous(i))
                .pointer(self.edges.next(i))
                .pointer(self.curves.at(i))
                .none(2)
                .pointer(self.body.head());
            self.curve(out, i, &e.curve, e.with_curve);
            let ends = match e.ends {
                Ends::Ring => [None, None],
                Ends::Between(from, to) => [Some(to), Some(from)],
            };
            for (s, end) in ends.into_iter().enumerate() {
                let own = self.fins.at(2 * i + s);
                let (vertex, at_vertex) = end.map_or((Index::NONE, Index::NONE), |v| {
                    (
                        self.vertices.at(v.0),
                        std::mem::replace(&mut last[v.0], own),
                    )
                });
                out.start(Kind::Fin, own).none(1);
                for to in around[2 * i + s] {
                    out.pointer(to);
                }
                out.pointer(vertex)
                    .pointer(self.fins.at(2 * i + 1 - s))
                    .pointer(self.edges.at(i))
                    .none(1)
                    .pointer(at_vertex)
                    .mark(Mark::sense(s == 0));
            }
        }
    }

    fn curve(&self, out: &mut Records, i: usize, curve: &Curve, with_curve: bool) {
        let kind = match curve {
            Curve::Spline(_) => Kind::BCurve,
            Curve::Line { .. } => Kind::Line,
            Curve::Circle { .. } => Kind::Circle,
            Curve::Ellipse { .. } => Kind::Ellipse,
        };
        self.entity(out, kind, self.curves.at(i))
            .pointer(self.edges.at(i))
            .pointer(self.curves.next(i))
            .pointer(self.curves.previous(i))
            .none(1)
            .mark(Mark::sense(with_curve));
        match *curve {
            Curve::Spline(ref s) => self.curve_data[i].curve(out, s),
            Curve::Line { through, along } => {
                out.vector(through).vector(along.vector());
            }
            Curve::Circle {
                centre,
                normal,
                x,
                radius,
            } => {
                out.vector(centre).vector(normal.vector());
                out.vector(x.vector()).real(radius);
            }
            Curve::Ellipse {
                centre,
                normal,
                x,
                major,
                minor,
            } => {
                out.vector(centre).vector(normal.vector());
                out.vector(x.vector()).real(major).real(minor);
            }
        }
    }

    fn vertices(&self, out: &mut Records) {
        let d = self.solid.parts();
        // the last side of an edge that `edges` put at each corner starts its chain
        let mut head = vec![Index::NONE; d.vertices.len()];
        for (i, e) in d.edges.iter().enumerate() {
            if let Ends::Between(from, to) = e.ends {
                head[to.0] = self.fins.at(2 * i);
                head[from.0] = self.fins.at(2 * i + 1);
            }
        }
        for (t, tip) in d.faces.iter().flat_map(|f| &f.tips).enumerate() {
            head[tip.0] = self.fins.at(2 * d.edges.len() + t);
        }
        debug_assert!(head.iter().all(|&fin| fin != Index::NONE));
        for (i, &at) in d.vertices.iter().enumerate() {
            self.entity(out, Kind::Vertex, self.vertices.at(i))
                .pointer(head[i])
                .pointer(self.vertices.previous(i))
                .pointer(self.vertices.next(i))
                .pointer(self.points.at(i))
                .unset()
                .pointer(self.body.head());
            self.entity(out, Kind::Point, self.points.at(i))
                .pointer(self.vertices.at(i))
                .pointer(self.points.next(i))
                .pointer(self.points.previous(i))
                .vector(at);
        }
    }
}

fn loops_of(face: &DraftFace) -> usize {
    face.loops.len() + face.tips.len()
}

/// The place of a side of an edge among all sides
fn side(u: Use) -> usize {
    2 * u.edge.0 + usize::from(!u.forward)
}

mod assemblies;
mod splines;
mod tags;
pub use assemblies::{Instance, Part, Transform};
