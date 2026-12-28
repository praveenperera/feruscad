//! Exact trimmed geometry in the four-byte ShapeManager SAB dialect
use super::{
    part::BODY_KEY,
    records::CM,
    sab::{
        self, Token,
        Token::{Base, Bool, Double, End, Long, Name, Position, Ref, Text, Vector},
    },
};
use eyre::{OptionExt, Result, bail, ensure};
use feruscad_kernel::{Bounds, EdgeCurve, Id, Placement, Plane, Surface, TrimmedSurface, V3, v3};
use std::f64::consts::{PI, TAU};

type Limits = [[f64; 3]; 2];
pub struct Kernel {
    pub stream: Vec<u8>,
    pub faces: Vec<Limits>,
    pub edges: Vec<Limits>,
    pub bounds: Limits,
}
fn xyz(p: V3) -> [f64; 3] {
    [p.x, p.y, p.z]
}
fn limits(b: Bounds) -> Limits {
    [xyz(b.low), xyz(b.high)]
}
fn position(p: V3) -> Token {
    Position(xyz(p * (1. / CM)))
}
fn vector(p: V3) -> Token {
    Vector(xyz(p))
}
const NULL: Token = Ref(-1);
const OFF: Token = Bool(false);

// row zero belongs to the ASM header. Reserve rows before linking cycles
#[derive(Default)]
struct Rows(Vec<Vec<Token>>);
impl Rows {
    fn reserve(&mut self) -> i32 {
        self.0.push(vec![]);
        self.0.len() as i32
    }
    fn many(&mut self, count: usize) -> Vec<i32> {
        (0..count).map(|_| self.reserve()).collect()
    }
    fn set(&mut self, row: i32, kind: &str, key: i32, fields: impl IntoIterator<Item = Token>) {
        let r = &mut self.0[row as usize - 1];
        assert!(r.is_empty());
        if let Some((base, name)) = kind.split_once('-') {
            r.extend([Base(base.into()), Name(name.into())]);
        } else {
            r.push(Name(kind.into()));
        }
        r.extend([NULL, Long(key), NULL]);
        r.extend(fields);
        r.push(End);
    }
    fn surface(&mut self, row: i32, surface: &TrimmedSurface, place: Placement) -> Result<bool> {
        match *surface {
            TrimmedSurface::Plain(Surface::Flat { through, outward }) => {
                let x = Plane::facing(through, outward)?.x();
                self.set(
                    row,
                    "plane-surface",
                    -1,
                    [
                        position(place.point(through)),
                        vector(place.direction(outward).vector()),
                        vector(place.direction(x).vector()),
                        OFF,
                        OFF,
                        OFF,
                        OFF,
                        OFF,
                    ],
                );
                Ok(false)
            }
            TrimmedSurface::Plain(Surface::Torus {
                axis,
                ring_radius,
                tube_radius,
                hollow,
            }) => {
                ensure!(
                    ring_radius > tube_radius && tube_radius > 0.,
                    "self-intersecting torus"
                );
                let x = Plane::facing(axis.through, axis.direction)?.x();
                self.set(
                    row,
                    "torus-surface",
                    -1,
                    [
                        position(place.point(axis.through)),
                        vector(place.direction(axis.direction).vector()),
                        Double(ring_radius / CM),
                        Double(tube_radius / CM),
                        vector(place.direction(x).vector()),
                        OFF,
                        OFF,
                        OFF,
                        OFF,
                        OFF,
                    ],
                );
                Ok(hollow)
            }
            TrimmedSurface::Plain(Surface::Cylinder {
                axis,
                radius,
                hollow,
            }) => {
                self.cone(row, place, axis, radius, 0.)?;
                Ok(hollow)
            }
            TrimmedSurface::Plain(Surface::Cone {
                mut axis,
                degrees,
                hollow,
            }) => {
                // the kernel stores the apex, SAB needs a nonzero reference circle
                let (sin, cos) = feruscad_trig::sin_cos_degrees(degrees);
                ensure!(sin > 0. && cos > 0., "invalid cone angle");
                axis.through = axis.through + axis.direction.vector() * (cos / sin);
                self.cone(row, place, axis, 1., degrees)?;
                Ok(hollow)
            }
            _ => bail!("unsupported surface including splines, no faceting"),
        }
    }
    fn cone(
        &mut self,
        row: i32,
        place: Placement,
        axis: feruscad_kernel::Axis,
        radius: f64,
        degrees: f64,
    ) -> Result<()> {
        let x = Plane::facing(axis.through, axis.direction)?.x();
        let (sin, cos) = feruscad_trig::sin_cos_degrees(degrees);
        self.set(
            row,
            "cone-surface",
            -1,
            [
                position(place.point(axis.through)),
                vector(place.direction(axis.direction).vector()),
                vector(place.direction(x).vector() * (radius / CM)),
                Double(1.),
                OFF,
                OFF,
                Double(sin),
                Double(cos),
                Double(radius / CM),
                OFF,
                OFF,
                OFF,
                OFF,
                OFF,
            ],
        );
        Ok(())
    }
    // a collapsed cone boundary has one vertex and no curve or second coedge
    fn tip(&mut self, ring: i32, face: i32, key: i32, tip: V3) {
        let [coedge, edge, vertex, point] = std::array::from_fn(|_| self.reserve());
        self.set(ring, "loop", -1, [NULL, Ref(coedge), Ref(face)]);
        self.set(
            coedge,
            "coedge",
            -1,
            [
                Ref(coedge),
                Ref(coedge),
                Ref(coedge),
                Ref(edge),
                OFF,
                Ref(ring),
                Long(0),
                NULL,
            ],
        );
        self.set(
            edge,
            "edge",
            key,
            [
                Ref(vertex),
                Double(0.),
                Ref(vertex),
                Double(0.),
                Ref(coedge),
                NULL,
                OFF,
                Text("unknown".into()),
            ],
        );
        self.set(vertex, "vertex", -1, [Ref(edge), Long(0), Ref(point)]);
        self.set(point, "point", -1, [position(tip)]);
    }
    fn curve(
        &mut self,
        row: i32,
        from: V3,
        to: V3,
        curve: &EdgeCurve,
        reversed: bool,
        place: Placement,
    ) -> Result<(f64, f64, Bounds)> {
        let mut bounds = Bounds {
            low: from.low(to),
            high: from.high(to),
        };
        match *curve {
            EdgeCurve::Line => {
                let delta = to - from;
                ensure!(delta.len() > 0., "collapsed line");
                self.set(
                    row,
                    "straight-curve",
                    -1,
                    [position(from), vector(delta.unit()), OFF, OFF],
                );
                Ok((0., delta.len() / CM, bounds))
            }
            EdgeCurve::Ellipse { center, x, y } => {
                let center = place.point(center);
                let x = place.map().vector(x);
                // choose an axis that traverses the trimmed arc from its first vertex
                let y = place.map().vector(if reversed { -y } else { y });
                let (x_len, y_len) = (x.len(), y.len());
                ensure!(
                    x_len.is_finite() && y_len.is_finite() && x_len > 0. && y_len > 0.,
                    "degenerate ellipse axis"
                );
                // rotation rounding can push a circle's y/x slightly above 1, and ASM requires major >= minor
                let (major, minor, ratio) = if (y_len - x_len).abs() <= 1e-12 * x_len.max(y_len) {
                    (x, y, 1.)
                } else if y_len > x_len {
                    // keep the same curve orientation and normal (y x -x == x x y)
                    (y, -x, (x_len / y_len).min(1.))
                } else {
                    (x, y, (y_len / x_len).min(1.))
                };
                let normal = major.cross(minor).unit();
                let parameter = |p: V3| {
                    feruscad_trig::atan2(
                        (p - center).dot(minor) / minor.dot(minor),
                        (p - center).dot(major) / major.dot(major),
                    )
                };
                let start = parameter(from);
                let mut end = parameter(to);
                if end <= start {
                    end += TAU;
                }
                for (a, b) in xyz(major).into_iter().zip(xyz(minor)) {
                    for t in [feruscad_trig::atan2(b, a), feruscad_trig::atan2(b, a) + PI] {
                        let t = start + (t - start).rem_euclid(TAU);
                        if t < end {
                            let p = center
                                + major * feruscad_trig::cos(t)
                                + minor * feruscad_trig::sin(t);
                            bounds = bounds.join(Bounds { low: p, high: p });
                        }
                    }
                }
                self.set(
                    row,
                    "ellipse-curve",
                    -1,
                    [
                        position(center),
                        vector(normal),
                        vector(major * (1. / CM)),
                        Double(ratio),
                        OFF,
                        OFF,
                    ],
                );
                Ok((start, end, bounds))
            }
            _ => bail!("unsupported curve including splines, no faceting"),
        }
    }
}

/// Encode a connected solid at its resolved world placement
pub fn encode(source: &crate::ExactBody, place: Placement) -> Result<Kernel> {
    let b = source.boundary();
    let mut rows = Rows::default();
    let [body, lump, shell] = std::array::from_fn(|_| rows.reserve());
    let faces = rows.many(b.faces.len());
    let edges = rows.many(b.edges.len());
    let vertices = rows.many(b.corners.len());
    let uses: Vec<_> = edges
        .iter()
        .map(|_| [rows.reserve(), rows.reserve()])
        .collect();
    let mut incident = vec![None; vertices.len()];
    let mut edge_bounds = Vec::new();
    let mut face_bounds = Vec::new();
    let mut bounds = Bounds::NONE;
    rows.set(body, "body", BODY_KEY, [Ref(lump), NULL, NULL]);
    rows.set(lump, "lump", -1, [NULL, Ref(shell), Ref(body)]);
    rows.set(
        shell,
        "shell",
        -1,
        [NULL, NULL, Ref(faces[0]), NULL, Ref(lump)],
    );
    for (i, e) in b.edges.iter().enumerate() {
        let curve = rows.reserve();
        let (a, z, box_mm) = rows.curve(
            curve,
            place.point(b.corners[e.from]),
            place.point(b.corners[e.to]),
            &e.curve,
            e.reversed,
            place,
        )?;
        edge_bounds.push(box_mm);
        let [from, to] = [e.from.row(), e.to.row()];
        incident[from] = Some((edges[i], 0));
        incident[to] = Some((edges[i], 1));
        rows.set(
            edges[i],
            "edge",
            (2 + faces.len() + i) as i32,
            [
                Ref(vertices[from]),
                Double(a),
                Ref(vertices[to]),
                Double(z),
                Ref(uses[i][0]),
                Ref(curve),
                OFF,
                Text("unknown".into()),
            ],
        );
    }
    for (i, p) in b.corners.iter().enumerate() {
        let (edge, side) = incident[i].ok_or_eyre("isolated vertex")?;
        let point = rows.reserve();
        rows.set(
            vertices[i],
            "vertex",
            -1,
            [Ref(edge), Long(side), Ref(point)],
        );
        rows.set(point, "point", -1, [position(place.point(*p))]);
    }
    let next = |list: &[i32], i: usize| Ref(list.get(i + 1).copied().unwrap_or(-1));
    for (i, f) in b.faces.iter().enumerate() {
        let surface = rows.reserve();
        let reversed = rows.surface(surface, &f.surface, place)?;
        let tip = source.point_loops().get(&i);
        let loops = rows.many(f.outlines.len() + usize::from(tip.is_some()));
        ensure!(!loops.is_empty(), "untrimmed face");
        rows.set(
            faces[i],
            "face",
            i as i32 + 2,
            [
                next(&faces, i),
                Ref(loops[0]),
                Ref(shell),
                NULL,
                Ref(surface),
                Bool(reversed),
                OFF,
            ],
        );
        let mut span = Bounds::NONE;
        // the tube can bulge beyond both trim rings. Enclose the whole
        // carrier in world coordinates, including the tube radius
        if let TrimmedSurface::Plain(Surface::Torus {
            axis,
            ring_radius,
            tube_radius,
            ..
        }) = f.surface
        {
            let center = place.point(axis.through);
            let direction = place.direction(axis.direction).vector();
            let [x, y, z] =
                xyz(direction).map(|d| ring_radius * (1. - d * d).max(0.).sqrt() + tube_radius);
            let radius = v3(x, y, z);
            span = Bounds {
                low: center - radius,
                high: center + radius,
            };
        }
        for (j, ring) in f.outlines.iter().enumerate() {
            let ids: Vec<_> = ring
                .iter()
                .map(|u| uses[u.edge.row()][usize::from(!u.forward)])
                .collect();
            let n = ids.len();
            rows.set(
                loops[j],
                "loop",
                -1,
                [next(&loops, j), Ref(ids[0]), Ref(faces[i])],
            );
            for (k, u) in ring.iter().enumerate() {
                let e = u.edge.row();
                let side = usize::from(!u.forward);
                span = span.join(edge_bounds[e]);
                rows.set(
                    ids[k],
                    "coedge",
                    -1,
                    [
                        Ref(ids[(k + 1) % n]),
                        Ref(ids[(k + n - 1) % n]),
                        Ref(uses[e][1 - side]),
                        Ref(edges[e]),
                        Bool(!u.forward),
                        Ref(loops[j]),
                        Long(0),
                        NULL,
                    ],
                );
            }
        }
        if let Some(tip) = tip {
            let p = place.point(*tip);
            rows.tip(
                loops[f.outlines.len()],
                faces[i],
                (2 + faces.len() + edge_bounds.len()) as i32,
                p,
            );
            let point = Bounds { low: p, high: p };
            edge_bounds.push(point);
            span = span.join(point);
        }
        face_bounds.push(limits(span));
        bounds = bounds.join(span);
    }
    let tokens = rows.0.into_iter().flatten().collect::<Vec<_>>();
    Ok(Kernel {
        stream: sab::file(&tokens, 4),
        bounds: limits(bounds),
        faces: face_bounds,
        edges: edge_bounds.into_iter().map(limits).collect(),
    })
}
