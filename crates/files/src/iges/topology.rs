//! Shared edge and vertex lists and oriented uses of them

mod cone;
use cone::cone_tip;
use feruscad_kernel::{
    Axis, CornerNumber, Direction, EdgeCurve, EdgeNumber, EdgeUse, FaceNumber, Id, Surface, Table,
    TrimmedBody, TrimmedEdge, TrimmedSurface, V3, v3,
};

use super::{
    Body, Frame, IgesReport, IgesWriteError,
    geometry::is_circle,
    records::{De, Entity, File},
};
use crate::step::flat::axes;

#[derive(Clone, Copy)]
enum Member {
    Edge(EdgeUse),
    Pole(CornerNumber),
}

impl Member {
    fn turned(self) -> Self {
        match self {
            Self::Edge(u) => Self::Edge(u.turned()),
            pole => pole,
        }
    }
}

#[derive(Clone, Copy)]
struct Side {
    member: Member,
    uv: Option<([f64; 2], [f64; 2])>,
}

fn edge(shape: &mut TrimmedBody, from: CornerNumber, to: CornerNumber, curve: EdgeCurve) -> Member {
    let edge = shape.edges.push(TrimmedEdge {
        from,
        to,
        curve,
        reversed: false,
    });
    Member::Edge(EdgeUse {
        edge,
        forward: true,
    })
}

// both uses of a seam share a 3D edge, but occupy opposite sides of the parameter rectangle
fn rectangle(
    bottom: Member,
    right: Member,
    top: Member,
    left: Member,
    limits: Option<[f64; 2]>,
) -> Vec<Side> {
    let corners = limits.map(|[low, high]| [[0.0, low], [360.0, low], [360.0, high], [0.0, high]]);
    [bottom, right, top, left]
        .into_iter()
        .enumerate()
        .map(|(i, member)| {
            let member = if i >= 2 { member.turned() } else { member };
            Side {
                member,
                uv: corners.map(|c| (c[i], c[(i + 1) % 4])),
            }
        })
        .collect()
}

// generated loops follow the surface normal. The kernel's outlines follow
// the material normal, which is reversed on the inside of a bore
enum Boundary {
    Outlines,
    Seam(Vec<Side>),
    Tip {
        rim: usize,
        pole: CornerNumber,
        seam: Member,
    },
}

struct Rim {
    member: Member,
    corner: CornerNumber,
    point: V3,
    height: f64,
    level: bool,
}

// the seam can start anywhere on an isolated closed conic. Other edges may
// pin that vertex (for example a meridian of a neighboring sphere)
fn band(
    b: &mut TrimmedBody,
    face: FaceNumber,
    axis: Axis,
    radius: Option<f64>,
) -> Option<(Frame, Vec<Side>)> {
    let z = axis.direction.vector();
    let [lower, upper] = b.faces[face].outlines.as_slice() else {
        return None;
    };
    let ([lower], [upper]) = (lower.as_slice(), upper.as_slice()) else {
        return None;
    };
    let rims = [lower, upper].map(|u| {
        let corner = b.edges[u.edge].from;
        let pinned = b
            .edges
            .numbered()
            .any(|(id, e)| id != u.edge && [e.from, e.to].contains(&corner));
        (u, pinned)
    });
    let x = rims.into_iter().find(|&(_, pinned)| pinned).map_or_else(
        || axes(z).0,
        |(u, _)| {
            z.cross(b.corners[b.edges[u.edge].from] - axis.through)
                .cross(z)
                .unit()
        },
    );
    let rim = |(u, pinned): (&EdgeUse, bool)| {
        let e = &b.edges[u.edge];
        let EdgeCurve::Ellipse { center, x: a, y: c } = e.curve else {
            return None;
        };
        let corner = e.from;
        if corner != e.to {
            return None;
        }
        let n = a.cross(c).unit();
        let level = n.cross(z).len() < 1e-10;
        let (point, height) = if let Some(r) = radius {
            let foot = axis.through + x * r;
            let h = n.dot(center - foot) / n.dot(z);
            (foot + z * h, h)
        } else if level {
            let p = center + x * a.len();
            (p, (p - axis.through).dot(z))
        } else {
            return None;
        };
        // two fixed corners on different meridians must keep their separate loops
        let point = if pinned {
            let fixed = b.corners[corner];
            if fixed.distance_to(point) > 1e-7 {
                return None;
            }
            fixed
        } else {
            point
        };
        let d = point - center;
        let u0 = d.dot(a) / (a.dot(a));
        let v0 = d.dot(c) / (c.dot(c));
        if !point.is_in_reach() || (u0 * u0 + v0 * v0 - 1.0).abs() > 1e-9 {
            return None;
        }
        let member = Member::Edge(EdgeUse {
            edge: u.edge,
            forward: n.dot(z) > 0.0,
        });
        Some(Rim {
            member,
            corner,
            point,
            height,
            level,
        })
    };
    let [Some(mut low), Some(mut high)] = rims.map(rim) else {
        return None;
    };
    if high.height < low.height {
        std::mem::swap(&mut low, &mut high);
    }
    b.corners[low.corner] = low.point;
    b.corners[high.corner] = high.point;
    let seam = edge(b, low.corner, high.corner, EdgeCurve::Line);
    let mut wire = rectangle(
        low.member,
        seam,
        high.member,
        seam,
        radius.map(|_| [low.height, high.height]),
    );
    // the projection of an oblique ellipse is a sinusoid, not a line
    if !low.level {
        wire[0].uv = None;
    }
    if !high.level {
        wire[2].uv = None;
    }
    Some((Frame { x, z }, wire))
}

impl Body {
    fn boundaries(&mut self) -> Result<Table<FaceNumber, Boundary>, IgesWriteError> {
        let b = &mut self.shape;
        // a tip must clear its holes before a neighboring band fixes the shared corner
        let mut borders: Table<FaceNumber, _> = b.faces.ids().map(|_| Boundary::Outlines).collect();
        for face in b.faces.ids() {
            if let TrimmedSurface::Plain(Surface::Cone { axis, hollow, .. }) = b.faces[face].surface
                && let Some((frame, boundary)) = cone_tip(b, face, axis, hollow)?
            {
                self.frames.insert(face, frame);
                borders[face] = boundary;
            }
        }
        for face in self.shape.faces.ids() {
            if matches!(borders[face], Boundary::Outlines) {
                borders[face] = self.boundary(face)?;
            }
        }
        Ok(borders)
    }

    fn boundary(&mut self, face: FaceNumber) -> Result<Boundary, IgesWriteError> {
        let b = &mut self.shape;
        let f = &b.faces[face];
        let seam = match f.surface {
            TrimmedSurface::Plain(
                s @ (Surface::Cylinder { axis, .. } | Surface::Cone { axis, .. }),
            ) if f.outlines.len() == 2 => {
                let radius = match s {
                    Surface::Cylinder { radius, .. } => Some(radius),
                    _ => None,
                };
                let Some((frame, wire)) = band(b, face, axis, radius) else {
                    return Ok(Boundary::Outlines);
                };
                self.frames.insert(face, frame);
                wire
            }
            TrimmedSurface::Plain(Surface::Sphere { center, radius, .. })
                if f.outlines.is_empty() =>
            {
                let (x, z) = (Direction::X.vector(), Direction::Z.vector());
                self.frames.insert(face, Frame { x, z });
                let a = b.corners.push(center - z * radius);
                let c = b.corners.push(center + z * radius);
                let seam = edge(
                    b,
                    a,
                    c,
                    EdgeCurve::Ellipse {
                        center,
                        x: x * radius,
                        y: z * radius,
                    },
                );
                rectangle(
                    Member::Pole(a),
                    seam,
                    Member::Pole(c),
                    seam,
                    Some([-90.0, 90.0]),
                )
            }
            TrimmedSurface::Plain(Surface::Torus {
                axis,
                ring_radius,
                tube_radius,
                ..
            }) if f.outlines.is_empty() => {
                let z = axis.direction.vector();
                let (x, y) = axes(z);
                let center = axis.through;
                let outer = ring_radius + tube_radius;
                let a = b.corners.push(center + x * outer);
                let ring = edge(
                    b,
                    a,
                    a,
                    EdgeCurve::Ellipse {
                        center,
                        x: x * outer,
                        y: y * outer,
                    },
                );
                let tube = edge(
                    b,
                    a,
                    a,
                    EdgeCurve::Ellipse {
                        center: center + x * ring_radius,
                        x: x * tube_radius,
                        y: z * tube_radius,
                    },
                );
                rectangle(ring, tube, ring, tube, None)
            }
            _ if f.outlines.is_empty() => return Err(IgesWriteError::Boundary),
            _ => return Ok(Boundary::Outlines),
        };
        Ok(Boundary::Seam(seam))
    }
}

struct Lists {
    vertices: De,
    edges: De,
    second: Table<EdgeNumber, Option<EdgeNumber>>,
}

// split after choosing seam corners so both faces share the new vertex
fn split_conics(b: &mut TrimmedBody) -> Table<EdgeNumber, Option<EdgeNumber>> {
    let mut second = Table::filled(b.edges.len(), None);
    for id in b.edges.ids() {
        let e = &mut b.edges[id];
        let point = match e.curve {
            // IGES 104 requires distinct endpoints
            EdgeCurve::Ellipse { center, x, y } if e.from == e.to && !is_circle(x, y) => {
                center + (center - b.corners[e.from])
            }
            // readers project a wide hyperbola more accurately in two
            // pieces, each on one side of the hyperbola's vertex
            EdgeCurve::Hyperbola { center, x, y } => {
                let [a, b] = [e.from, e.to].map(|p| (b.corners[p] - center).dot(y.unit()));
                if a.min(b) >= -1e-6 || a.max(b) <= 1e-6 {
                    continue;
                }
                center + x
            }
            _ => continue,
        };
        let corner = b.corners.push(point);
        let mut other = e.clone();
        e.to = corner;
        other.from = corner;
        second[id] = Some(b.edges.push(other));
    }
    second
}

impl Lists {
    fn expand(&self, side: Side) -> impl Iterator<Item = Side> + Clone {
        let mut pair = [Some(side), None];
        if let Member::Edge(u) = side.member
            && let Some(edge) = self.second[u.edge]
        {
            pair[1] = Some(Side {
                member: Member::Edge(EdgeUse { edge, ..u }),
                uv: None,
            });
            if !u.forward {
                pair.reverse();
            }
        }
        pair.into_iter().flatten()
    }
}

impl File {
    fn lists(&mut self, b: &mut TrimmedBody) -> Result<Lists, IgesWriteError> {
        let second = split_conics(b);
        let mut v = Entity::new(502, 1);
        v.add(b.corners.len());
        for &p in &b.corners {
            v.xyz(p);
        }
        let vertices = self.put(v)?;
        let mut e = Entity::new(504, 1);
        e.add(b.edges.len());
        for edge in &b.edges {
            let (a, c) = (edge.from, edge.to);
            e.add(self.curve(&edge.curve, b.corners[a], b.corners[c])?);
            for p in [a, c] {
                e.add(vertices);
                e.add(p.row() + 1);
            }
        }
        Ok(Lists {
            vertices,
            edges: self.put(e)?,
            second,
        })
    }

    fn wire(
        &mut self,
        lists: &Lists,
        sides: impl Iterator<Item = Side> + Clone,
    ) -> Result<De, IgesWriteError> {
        let mut e = Entity::new(508, 1);
        let sides = sides.flat_map(|s| lists.expand(s));
        e.add(sides.clone().count());
        for side in sides {
            match side.member {
                Member::Pole(p) => {
                    e.add(1);
                    e.add(lists.vertices);
                    e.ints([p.row() + 1, 1]);
                }
                Member::Edge(u) => {
                    e.add(0);
                    e.add(lists.edges);
                    e.ints([u.edge.row() + 1, usize::from(u.forward)]);
                }
            }
            if let Some(([x, y], [u, v])) = side.uv {
                e.ints([1, 0]);
                let mut line = Entity::parameter_line();
                line.xyz(v3(x, y, 0.));
                line.xyz(v3(u, v, 0.));
                e.add(self.put(line)?);
            } else {
                e.add(0);
            }
        }
        self.put(e)
    }

    pub(super) fn body(
        &mut self,
        body: &mut Body,
        name: &str,
        report: &mut IgesReport,
    ) -> Result<(), IgesWriteError> {
        let boundaries = body.boundaries()?;
        let lists = self.lists(&mut body.shape)?;
        let mut msbo = Entity::new(186, 0);
        for (index, faces) in body.shells.iter().enumerate() {
            let mut shell = Entity::new(514, 1);
            shell.add(faces.len());
            for &f in faces {
                let face = &body.shape.faces[f];
                let (surface, outward) =
                    self.surface(&face.surface, body.frames.get(&f).copied())?;
                let mut e = Entity::new(510, 1);
                e.add(surface);
                match &boundaries[f] {
                    Boundary::Seam(wire) => {
                        e.ints([1, 1]);
                        e.add(self.wire(&lists, wire.iter().copied())?);
                    }
                    boundary => {
                        let outer = face.outlines.len() == 1
                            || matches!(face.surface, TrimmedSurface::Plain(Surface::Flat { .. }))
                            || matches!(boundary, Boundary::Tip { .. });
                        e.ints([face.outlines.len(), usize::from(outer)]);
                        if let Boundary::Tip { rim, pole, seam } = *boundary {
                            let members = [Member::Pole(pole), seam]
                                .into_iter()
                                .chain(face.outlines[rim].iter().copied().map(Member::Edge))
                                .chain([seam.turned()]);
                            e.add(
                                self.wire(&lists, members.map(|member| Side { member, uv: None }))?,
                            );
                        }
                        for (i, wire) in face.outlines.iter().enumerate() {
                            if matches!(boundary,Boundary::Tip{rim,..} if *rim==i) {
                                continue;
                            }
                            let side = |u| Side {
                                member: Member::Edge(u),
                                uv: None,
                            };
                            let edges = wire.iter().copied();
                            e.add(if outward {
                                self.wire(&lists, edges.map(side))?
                            } else {
                                self.wire(&lists, edges.rev().map(EdgeUse::turned).map(side))?
                            });
                        }
                    }
                }
                e.color = body.colors[f].map(|rgb| self.color(rgb)).transpose()?;
                shell.add(self.put(e)?);
                shell.add(usize::from(outward));
                report.faces += 1;
                match face.surface {
                    TrimmedSurface::Spline { .. } => report.splines += 1,
                    _ => report.analytic += 1,
                }
            }
            msbo.add(self.put(shell)?);
            // the faces of a void already point into the cavity
            msbo.add(1);
            if index == 0 {
                msbo.add(body.shells.len() - 1);
            }
        }
        if let Some(Some(rgb)) = body.colors.iter().next()
            && body.colors.iter().all(|c| *c == Some(*rgb))
        {
            msbo.color = Some(self.color(*rgb)?);
        }
        msbo.named(name, self.name(name)?);
        self.put(msbo)?;
        report.solids += 1;
        report.max_fit_error = report.max_fit_error.max(body.fit);
        Ok(())
    }
}
