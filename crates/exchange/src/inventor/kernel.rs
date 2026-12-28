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
    Ok(build(source, place)?.finish(vec![]))
}

fn build(source: &crate::ExactBody, place: Placement) -> Result<Stage> {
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
    Ok(Stage {
        rows,
        edge_ids: edges,
        face_ids: faces,
        bounds: limits(bounds),
        faces: face_bounds,
        edges: edge_bounds.into_iter().map(limits).collect(),
    })
}

use super::{
    graph::{Graph, Operation, Ring, SketchId, SweptEdge, Travel},
    part::NAMING,
};

pub struct Sources {
    pub features: Vec<u32>,
    pub chosen: Vec<Vec<Chosen>>,
}
pub struct Chosen {
    pub source: u32,
    pub key: u32,
    pub edge: SweptEdge,
}

struct Stage {
    rows: Rows,
    edge_ids: Vec<i32>,
    face_ids: Vec<i32>,
    faces: Vec<Limits>,
    edges: Vec<Limits>,
    bounds: Limits,
}

impl Stage {
    fn finish(self, prior: Vec<Vec<Vec<Token>>>) -> Kernel {
        let stream = if prior.is_empty() {
            sab::file(&self.rows.0.into_iter().flatten().collect::<Vec<_>>(), 4)
        } else {
            sab::history(self.rows.0, prior)
        };
        Kernel {
            stream,
            faces: self.faces,
            edges: self.edges,
            bounds: self.bounds,
        }
    }
}

impl Rows {
    fn attribute(&mut self, owner: i32, class: &[&str], values: &[i32]) {
        let tag = self.reserve();
        let previous = std::mem::replace(&mut self.0[owner as usize - 1][1], Ref(tag));
        if let Ref(n) = previous
            && n > 0
        {
            let record = &mut self.0[n as usize - 1];
            let start = record
                .iter()
                .position(|v| matches!(v, Ref(_)))
                .expect("attribute head");
            record[start + 3] = Ref(tag);
        }
        let mut row = sab::words(class);
        row.extend([
            NULL,
            Long(-1),
            previous,
            NULL,
            Ref(owner),
            Long(NAMING as i32),
        ]);
        row.extend(values.iter().copied().map(Long));
        row.push(End);
        self.0[tag as usize - 1] = row;
    }
}

/// Locate selectors on the last solid that still contains their edges
pub fn timeline(
    graph: &Graph,
    sources: &Sources,
    before: &[&crate::ExactBody],
    last: &crate::ExactBody,
) -> Result<Kernel> {
    let mut prior = Vec::new();
    if !graph.fixed_base {
        prior.push(Vec::new());
    }
    let skip = usize::from(!graph.fixed_base);
    ensure!(
        before.len() + skip == graph.features.len(),
        "missing history state"
    );
    let mut labels = Vec::new();
    for (index, body) in before.iter().enumerate() {
        let mut stage = build(body, Placement::STILL)?;
        if let Some(at) = (index + skip).checked_sub(1) {
            labels = stage.bind(body, graph, sources, at, &labels)?;
        }
        let choices = &sources.chosen[index + skip];
        for choice in choices {
            let edge = choice.edge;
            let maker = edge.feature.0;
            let sketch = graph.features[maker]
                .operation
                .sketch()
                .ok_or_eyre("edge without sketch")?;
            let drawing = &graph.sketches[sketch.0];
            let [x, y] = drawing.points[edge.corner.0];
            let trim = body.boundary();
            let mut found = trim.edges.iter().enumerate().filter(|(_, e)| {
                matches!(e.curve, EdgeCurve::Line)
                    && [e.from, e.to].iter().all(|&id| {
                        let p = trim.corners[id];
                        (p.x - x).abs() < 1e-6 && (p.y - y).abs() < 1e-6
                    })
            });
            let (i, _) = found.next().ok_or_eyre("missing named upright edge")?;
            ensure!(found.next().is_none(), "split upright edge");
            let owner = stage.edge_ids[i];
            stage.rows.attribute(
                owner,
                SWEEP,
                &[
                    1,
                    sources.features[maker] as i32,
                    -1,
                    drawing.point_name(edge.corner) as i32,
                    0,
                    18,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                ],
            );
            stage.rows.attribute(
                owner,
                &["NMx_Matched_Entity", "NamingMatching", "attrib"],
                &[1, choice.source as i32, -1, choice.key as i32, 0],
            );
        }
        prior.push(stage.rows.0);
    }
    let mut stage = build(last, Placement::STILL)?;
    stage.bind(last, graph, sources, graph.features.len() - 1, &labels)?;
    Ok(stage.finish(prior))
}

/// A closed sketch profile uses the same curves as the finished solid
pub fn wire(graph: &Graph, id: SketchId, ring: &Ring, key: i32, names: &[u32]) -> Result<Vec<u8>> {
    let mut rows = Rows::default();
    let [body, wire] = [rows.reserve(), rows.reserve()];
    let n = names.len();
    let [vertices, edges, uses] = std::array::from_fn(|_| rows.many(n));
    rows.set(body, "body", key, [NULL, Ref(wire), NULL]);
    rows.set(wire, "wire", -1, [NULL, Ref(uses[0]), Ref(body), NULL, OFF]);
    let sketch = &graph.sketches[id.0];
    let point = |p: super::graph::PointId| {
        let [x, y] = sketch.points[p.0];
        v3(x, y, sketch.z)
    };
    for i in 0..n {
        let (from, to, curve) = match ring {
            Ring::Lines(lines) => {
                let (a, b) = sketch.lines[lines[i].0];
                (point(a), point(b), EdgeCurve::Line)
            }
            Ring::Circle(c) => {
                let circle = &sketch.circles[c.0];
                let center = point(circle.center);
                let r = graph.mm(circle.radius);
                let x = v3(r, 0., 0.);
                (
                    center + x,
                    center + x,
                    EdgeCurve::Ellipse {
                        center,
                        x,
                        y: v3(0., r, 0.),
                    },
                )
            }
        };
        let [p, c] = [rows.reserve(), rows.reserve()];
        let (start, end, _) = rows.curve(c, from, to, &curve, false, Placement::STILL)?;
        let next = (i + 1) % n;
        rows.set(vertices[i], "vertex", -1, [Ref(edges[i]), Long(0), Ref(p)]);
        rows.set(p, "point", -1, [position(from)]);
        rows.set(
            edges[i],
            "edge",
            -1,
            [
                Ref(vertices[i]),
                Double(start),
                Ref(vertices[next]),
                Double(end),
                Ref(uses[i]),
                Ref(c),
                OFF,
                Text("unknown".into()),
            ],
        );
        rows.set(
            uses[i],
            "coedge",
            -1,
            [
                Ref(uses[next]),
                Ref(uses[(i + n - 1) % n]),
                NULL,
                Ref(edges[i]),
                OFF,
                Ref(wire),
                Long(0),
                NULL,
            ],
        );
        rows.attribute(
            edges[i],
            &[
                "NMx_Generated_Brep_tag",
                "NMx_Brep_Name_tag",
                "NMx_Brep_tag",
                "NamingMatching",
                "attrib",
            ],
            &[0, names[i] as i32, 0, 2],
        );
    }
    Ok(sab::file(
        &rows.0.into_iter().flatten().collect::<Vec<_>>(),
        4,
    ))
}

const SWEEP: &[&str] = &[
    "NMx_Sweep_Generated_Brep_tag",
    "NMx_Brep_Name_tag",
    "NMx_Brep_tag",
    "NamingMatching",
    "attrib",
];
const BLEND: &[&str] = &[
    "NMx_blend_tag",
    "NMx_Brep_Name_tag",
    "NMx_Brep_tag",
    "NamingMatching",
    "attrib",
];
const DRILL: &[&str] = &[
    "NMx_Hole_Brep_tag",
    "NMx_Brep_Name_tag",
    "NMx_Brep_tag",
    "NamingMatching",
    "attrib",
];

#[derive(Clone)]
struct FaceLabel {
    surface: Surface,
    class: &'static [&'static str],
    fields: Vec<i32>,
}

impl Stage {
    // the first live tag of each maker binds its input and output revisions
    fn bind(
        &mut self,
        body: &crate::ExactBody,
        graph: &Graph,
        sources: &Sources,
        at: usize,
        previous: &[FaceLabel],
    ) -> Result<Vec<FaceLabel>> {
        let source = sources.features[at] as i32;
        let op = &graph.features[at].operation;
        let mut labels = Vec::new();
        let mut tags = 0;
        let mut finished = std::collections::HashSet::new();
        for (i, face) in body.boundary().faces.iter().enumerate() {
            let owner = self.face_ids[i];
            let TrimmedSurface::Plain(surface) = face.surface else {
                continue;
            };
            // never assign a new maker to an earlier wall that the cut shortened
            let mut earlier = previous
                .iter()
                .filter(|tag| tag.surface.is_flush_with(surface));
            if let Some(tag) = earlier.next() {
                if earlier.next().is_none() {
                    self.rows.attribute(owner, tag.class, &tag.fields);
                    labels.push(tag.clone());
                }
                continue;
            }
            let mut attach = |class: &'static [&'static str], values: &[i32]| {
                labels.push(FaceLabel {
                    surface,
                    class,
                    fields: values.to_vec(),
                });
                self.rows.attribute(owner, class, values);
            };
            let upright = |[x, y]: [f64; 2], r: f64| {
                let Surface::Cylinder { axis, radius, .. } = surface else {
                    return false;
                };
                (radius - r).abs() < 1e-6
                    && (axis.through.x - x).abs() < 1e-6
                    && (axis.through.y - y).abs() < 1e-6
                    && axis.direction.vector().z.abs() > 1. - 1e-9
            };
            match op {
                Operation::Hole {
                    sketch,
                    center,
                    diameter,
                } => {
                    if !upright(
                        graph.sketches[sketch.0].points[center.0],
                        graph.mm(*diameter) / 2.,
                    ) {
                        continue;
                    }
                    attach(DRILL, &[1, source, -1, 1, 7]);
                }
                Operation::Extrude {
                    sketch,
                    region,
                    body,
                    travel,
                } => {
                    let drawing = &graph.sketches[sketch.0];
                    let mut names = vec![];
                    for ring in region.rings() {
                        match ring {
                            Ring::Circle(id) => {
                                let c = drawing.circles[id.0];
                                if upright(drawing.points[c.center.0], graph.mm(c.radius)) {
                                    names.push((drawing.circle_name(*id), 20))
                                }
                            }
                            Ring::Lines(lines) => {
                                if let Surface::Flat { through, outward } = surface
                                    && outward.vector().z.abs() < 1e-8
                                {
                                    for &id in lines {
                                        let (a, b) = drawing.lines[id.0];
                                        if [a, b].iter().all(|p| {
                                            let [x, y] = drawing.points[p.0];
                                            (v3(x, y, 0.) - through).dot(outward.vector()).abs()
                                                < 1e-6
                                        }) {
                                            names.push((drawing.line_name(id), 20))
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if let Surface::Flat { through, outward } = surface
                        && outward.vector().z.abs() > 0.9999999
                    {
                        let sign = if *travel == Travel::Up { 1. } else { -1. };
                        if let Some(length) = body.length()
                            && (through.z - drawing.z - sign * graph.mm(length)).abs() < 1e-6
                        {
                            names.push((0, 12))
                        }
                        if matches!(body, super::graph::Body::New(_)) && through.z.abs() < 1e-6 {
                            names.push((0, 4))
                        }
                    }
                    let [(entity, role)] = names[..] else {
                        continue;
                    };
                    attach(
                        SWEEP,
                        &[1, source, -1, entity as i32, 0, role, 0, 0, 0, 0, 0, 0, 0],
                    );
                }
                Operation::Fillet { radius, .. } | Operation::Chamfer { size: radius, .. } => {
                    let r = graph.mm(*radius);
                    let mut selected = sources.chosen[at].iter().filter(|choice| {
                        let edge = choice.edge;
                        let Some(id) = graph.features[edge.feature.0].operation.sketch() else {
                            return false;
                        };
                        let s = &graph.sketches[id.0];
                        let [x, y] = s.points[edge.corner.0];
                        // the new surface is tangent to both lines at a round, or
                        // crosses both at the specified distance for a chamfer
                        edge.lines.iter().all(|line| {
                            let (a, b) = s.lines[line.0];
                            let [u, v] = s.points[if a == edge.corner { b } else { a }.0];
                            let d = v3(u - x, v - y, 0.).unit();
                            let p = v3(x, y, 0.);
                            match (op, surface) {
                                (
                                    Operation::Fillet { .. },
                                    Surface::Cylinder { axis, radius, .. },
                                ) => {
                                    let q = axis.through - p;
                                    (radius - r).abs() < 1e-6
                                        && ((q.x * d.y - q.y * d.x).abs() - r).abs() < 1e-6
                                        && q.dot(d) > 0.
                                }
                                (Operation::Chamfer { .. }, Surface::Flat { through, outward }) => {
                                    outward.vector().z.abs() < 1e-8
                                        && (p + d * r - through).dot(outward.vector()).abs() < 1e-6
                                }
                                _ => false,
                            }
                        })
                    });
                    let Some(choice) = selected.next() else {
                        continue;
                    };
                    ensure!(selected.next().is_none(), "ambiguous finish face");
                    ensure!(
                        finished.insert(choice.key),
                        "multiple results for one chosen edge"
                    );
                    attach(BLEND, &[1, source, -1, 1, 1, choice.key as i32, 0, 0, 0, 0]);
                }
            }
            tags += 1;
        }
        ensure!(
            tags > 0 && finished.len() == op.edges().len(),
            "no unique result tag for {}",
            graph.features[at].name
        );
        Ok(labels)
    }
}
