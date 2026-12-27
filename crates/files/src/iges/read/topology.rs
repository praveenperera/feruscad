//! Shared topology for manifold solids and independent model-space trims.
use super::assembly::Context;
use super::*;
mod shells;
use feruscad_kernel::{Budget, FaceNumber, Id};
pub(super) use shells::Shells;
use std::time::Duration;

enum Boundary {
    UnorientedShell,
    Solid { voids: usize },
}

#[derive(Default)]
struct Drawing {
    body: TrimmedBody,
    colors: Vec<(usize, Option<Color>)>,
    vertices: HashMap<(usize, usize), (CornerNumber, IgesPlacement)>,
    edges: HashMap<(usize, usize), (EdgeNumber, IgesPlacement)>,
}
fn shell(id: usize) -> IgesReadError {
    Rejected(id, IgesIssue::Shell)
}
fn reverse(row: &mut [EdgeUse]) {
    row.reverse();
    for u in row {
        *u = u.turned()
    }
}
impl Drawing {
    fn vertex(
        &mut self,
        file: &File,
        id: usize,
        index: usize,
        map: IgesPlacement,
    ) -> Result<CornerNumber> {
        if let Some(&(c, previous)) = self.vertices.get(&(id, index)) {
            if previous != map {
                return Err(Rejected(id, IgesIssue::Transform));
            }
            return Ok(c);
        }
        let e = file.expect(id, 502)?;
        if index == 0 || index > e.count(1)? {
            return Err(e.syntax());
        }
        let c = self
            .body
            .corners
            .push(file.place(e, map)?.point(e.xyz(2 + 3 * (index - 1))?)?);
        self.vertices.insert((id, index), (c, map));
        Ok(c)
    }
    fn edge(
        &mut self,
        file: &File,
        id: usize,
        index: usize,
        map: IgesPlacement,
    ) -> Result<EdgeNumber> {
        if let Some(&(edge, previous)) = self.edges.get(&(id, index)) {
            if previous != map {
                return Err(Rejected(id, IgesIssue::Transform));
            }
            return Ok(edge);
        }
        let e = file.expect(id, 504)?;
        if index == 0 || index > e.count(1)? {
            return Err(e.syntax());
        }
        let m = file.place(e, map)?;
        let i = 2 + 5 * (index - 1);
        let from = self.vertex(file, e.n(i + 1)?, e.n(i + 2)?, m)?;
        let to = self.vertex(file, e.n(i + 3)?, e.n(i + 4)?, m)?;
        let (curve, [a, b]) = file.curve(e.n(i)?, m)?;
        let (p, q) = (self.body.corners[from], self.body.corners[to]);
        let gap = |x: V3, y: V3| p.distance_to(x).max(q.distance_to(y));
        let reversed = gap(b, a) < gap(a, b);
        if gap(a, b).min(gap(b, a)) > 0.05 {
            return Err(shell(id));
        }
        let edge = self.body.edges.push(TrimmedEdge {
            from,
            to,
            curve,
            reversed,
        });
        self.edges.insert((id, index), (edge, map));
        Ok(edge)
    }
    fn wire(&mut self, file: &File, id: usize, map: IgesPlacement) -> Result<Vec<EdgeUse>> {
        let e = file.expect(id, 508)?;
        let m = file.place(e, map)?;
        let mut row = Vec::new();
        let mut i = 2;
        file.spend(e.count(1)?)?;
        for _ in 0..e.count(1)? {
            let (list, index, forward) = (e.n(i + 1)?, e.n(i + 2)?, e.flag(i + 3)?);
            if e.flag(i)? {
                self.vertex(file, list, index, m)?;
            } else {
                row.push(EdgeUse {
                    edge: self.edge(file, list, index, m)?,
                    forward,
                });
            }
            let count = e.count(i + 4)?;
            for j in 0..count {
                file.get(e.n(i + 6 + 2 * j)?)?;
            }
            i += 5 + count * 2;
        }
        if row.is_empty() {
            return Err(shell(id));
        }
        Ok(row)
    }
    fn add_face(
        &mut self,
        file: &File,
        e: &Entry,
        map: IgesPlacement,
        outward: bool,
        outlines: Vec<Vec<EdgeUse>>,
        color: Option<Color>,
    ) -> Result<()> {
        let basis = e.n(if e.kind == 143 { 2 } else { 1 })?;
        let reach: Vec<_> = outlines
            .iter()
            .flatten()
            .flat_map(|u| {
                let edge = &self.body.edges[u.edge];
                [self.body.corners[edge.from], self.body.corners[edge.to]]
            })
            .collect();
        let surface = file.surface(basis, map, outward, &reach)?;
        let is_open_side =
            e.kind != 510 && !matches!(surface, TrimmedSurface::Plain(Surface::Flat { .. }));
        self.body.faces.push(TrimmedFace {
            surface,
            outlines,
            is_open_side,
        });
        self.colors.push((e.id, e.color.or(color)));
        Ok(())
    }
    fn finish(
        self,
        file: &File,
        id: usize,
        name: String,
        placement: IgesPlacement,
        groups: Vec<usize>,
        boundary: Boundary,
    ) -> Result<IgesBody> {
        let mut body = self.body;
        file.current.set(id);
        file.spend(100 + body.edges.len() * 2)?;
        let mut counts = HashMap::new();
        for u in body.faces.iter().flat_map(|f| f.outlines.iter().flatten()) {
            let pair = counts.entry(u.edge).or_insert((0usize, 0isize));
            pair.0 += 1;
            pair.1 += if u.forward { 1 } else { -1 };
        }
        if body.faces.is_empty() || counts.values().any(|&n| n != (2, 0)) {
            return Err(shell(id));
        }
        let tol = Tolerance::STANDARD;
        // off() holds samples from every edge at once. Charge for them
        // individually first, including curves with an extreme radius.
        for edge in &body.edges {
            let points = edge.places(&body.corners, tol).map_err(|_| shell(id))?;
            file.spend(points.len())?;
        }
        if body.off(tol).map_err(|_| shell(id))? > 0.05 {
            return Err(shell(id));
        }
        let undecided = body.faces.iter().filter(|f| f.is_open_side).count();
        if undecided > 2 {
            return Err(IgesReadError::WorkLimit);
        }
        let convert = |body: &TrimmedBody| {
            if undecided == 0 {
                return Ok(body.to_solid(tol));
            }
            // each side combination can refine up to 200,000 triangles
            file.spend(200_000 << undecided)?;
            Budget {
                time: Some(Duration::from_secs(1)),
                ..Default::default()
            }
            .run(|| body.to_solid(tol))
            .map_err(|_| IgesReadError::WorkLimit)
        };
        let solid = match convert(&body)? {
            // an inner shell may arrive with its outlines directed into the cavity
            Err(_) if matches!(boundary, Boundary::UnorientedShell) => {
                shells::invert(&mut body);
                convert(&body)?.map_err(|_| shell(id))?
            }
            result => result.map_err(|_| shell(id))?,
        };
        let voids = match boundary {
            Boundary::UnorientedShell => 0,
            Boundary::Solid { voids } => voids,
        };
        let surfaces = solid.closed_surfaces();
        if surfaces.len() != 1 + voids || surfaces.iter().filter(|s| s.volume > 0.).count() != 1 {
            return Err(shell(id));
        }
        if solid.volume() <= 0. || !solid.volume().is_finite() {
            return Err(shell(id));
        }
        file.spend(solid.triangle_count())?;
        Ok(IgesBody {
            entity: id,
            name,
            placement,
            groups,
            solid,
            boundary: body,
            face_colors: self.colors,
        })
    }
}
impl File {
    pub(super) fn msbo(
        &self,
        e: &Entry,
        parent: IgesPlacement,
        context: &Context,
    ) -> Result<IgesBody> {
        let map = self.place(e, parent)?;
        let mut drawing = Drawing::default();
        let voids = e.count(3)?;
        let color = e.color.or(context.color);
        for i in 0..=voids {
            let at = if i == 0 { 1 } else { 2 + 2 * i };
            let s = self.expect(e.n(at)?, 514)?;
            if s.form != 1 || s.count(1)? == 0 {
                return Err(shell(s.id));
            }
            let m = self.place(s, map)?;
            let same = e.flag(at + 1)?;
            for j in 0..s.count(1)? {
                let f = self.expect(s.n(2 + 2 * j)?, 510)?;
                let outward = s.flag(3 + 2 * j)? == same;
                let fm = self.place(f, m)?;
                let mut outlines = Vec::new();
                for k in 0..f.count(2)? {
                    let mut row = drawing.wire(self, f.n(4 + k)?, fm)?;
                    if outward == fm.mirrored() {
                        reverse(&mut row)
                    }
                    outlines.push(row);
                }
                if outlines.is_empty() {
                    return Err(shell(f.id));
                }
                drawing.add_face(self, f, fm, outward, outlines, s.color.or(color))?;
            }
        }
        let label = self.name(e, 4 + voids * 2)?;
        drawing.finish(
            self,
            e.id,
            context.name(label),
            map,
            context.groups.clone(),
            Boundary::Solid { voids },
        )
    }

    fn segment(
        &self,
        body: &mut TrimmedBody,
        id: usize,
        map: IgesPlacement,
        row: &mut Vec<EdgeUse>,
        depth: usize,
    ) -> Result<()> {
        if depth > 32 {
            return Err(Limit);
        }
        let e = self.get(id)?;
        if e.kind == 102 {
            let m = self.place(e, map)?;
            for i in 0..e.count(1)? {
                self.segment(body, e.n(i + 2)?, m, row, depth + 1)?
            }
        } else {
            if body.edges.len() >= 20_000 {
                return Err(Limit);
            }
            let (curve, [a, b]) = self.curve(id, map)?;
            // a straight spline has no interior samples for the kernel to pair
            let curve = match curve {
                EdgeCurve::Spline(s) if s.degree() == 1 && s.controls().len() == 2 => {
                    EdgeCurve::Line
                }
                other => other,
            };
            let from = body.corners.push(a);
            let to = body.corners.push(b);
            let edge = body.edges.push(TrimmedEdge {
                from,
                to,
                curve,
                reversed: false,
            });
            row.push(EdgeUse {
                edge,
                forward: true,
            });
        }
        Ok(())
    }
    // Type 144 with a natural outer boundary. In the kernel the first
    // two boundary curves run in v, the next two in u.
    fn natural(
        &self,
        body: &mut TrimmedBody,
        id: usize,
        parent: IgesPlacement,
    ) -> Result<Vec<EdgeUse>> {
        let e = self.get(id)?;
        let bad = || Rejected(id, IgesIssue::Trim);
        if e.kind != 128 {
            return Err(bad());
        }
        let surface = self.spline(e, self.place(e, parent)?)?;
        let [left, right, bottom, top]: [EdgeSpline; 4] =
            surface.boundary_curves().try_into().map_err(|_| bad())?;
        let (u, v) = (e.count(1)? + 1, e.count(2)? + 1);
        let (a, b) = (e.count(3)?, e.count(4)?);
        let k = 12 + u + a + v + b + 4 * u * v;
        if e.row(k, 4)?
            != [
                e.real(10 + a)?,
                e.real(10 + u)?,
                e.real(11 + u + a + b)?,
                e.real(11 + u + a + v)?,
            ]
        {
            return Err(bad());
        }
        if body.edges.len() > 19996 {
            return Err(Limit);
        }
        let mut row = Vec::new();
        for s in [bottom, right, top.reversed(), left.reversed()] {
            let from = body.corners.push(s.evaluate(0.));
            let to = body.corners.push(s.evaluate(1.));
            let edge = body.edges.push(TrimmedEdge {
                from,
                to,
                curve: EdgeCurve::Spline(s),
                reversed: false,
            });
            row.push(EdgeUse {
                edge,
                forward: true,
            });
        }
        Ok(row)
    }
    fn patch(&self, d: &mut Drawing, e: &Entry, context: &Context) -> Result<()> {
        let m = self.place(e, context.map)?;
        let mut outlines = Vec::new();
        let count = if e.kind == 144 {
            if !e.flag(2)? {
                outlines.push(self.natural(&mut d.body, e.n(1)?, m)?);
            }
            e.count(3)? + 1
        } else {
            e.count(3)?
        };
        for i in outlines.len()..count {
            let b = self.expect(e.n(4 + i)?, if e.kind == 144 { 142 } else { 141 })?;
            let bm = self.place(b, m)?;
            let mut row = Vec::new();
            if b.kind == 142 {
                if b.n(2)? != e.n(1)? || b.n(4)? == 0 {
                    return Err(Rejected(b.id, IgesIssue::Trim));
                }
                if b.n(3)? != 0 {
                    self.parameter_curve(b.n(3)?, 0)?;
                }
                self.segment(&mut d.body, b.n(4)?, bm, &mut row, 0)?;
            } else {
                if b.n(3)? != e.n(2)? {
                    return Err(Rejected(b.id, IgesIssue::Trim));
                }
                let mut j = 5;
                for _ in 0..b.count(4)? {
                    let start = row.len();
                    self.segment(&mut d.body, b.n(j)?, bm, &mut row, 0)?;
                    match b.n(j + 1)? {
                        1 => (),
                        2 => reverse(&mut row[start..]),
                        _ => return Err(SYNTAX),
                    }
                    for k in 0..b.count(j + 2)? {
                        self.parameter_curve(b.n(j + 3 + k)?, 0)?;
                    }
                    j += 3 + b.count(j + 2)?;
                }
            }
            if row.is_empty() {
                return Err(shell(e.id));
            }
            outlines.push(row);
        }
        if outlines.is_empty() {
            return Err(shell(e.id));
        }
        d.add_face(self, e, m, true, outlines, context.color)
    }
    fn parameter_curve(&self, id: usize, depth: usize) -> Result<()> {
        if depth >= 32 {
            return Err(Limit);
        }
        let e = self.get(id)?;
        if e.kind == 102 {
            for i in 0..e.count(1)? {
                self.parameter_curve(e.n(i + 2)?, depth + 1)?;
            }
        }
        Ok(())
    }
    pub(super) fn patches(
        &self,
        ids: &[usize],
        context: &Context,
        shells: &mut Shells,
    ) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let mut d = Drawing::default();
        for &id in ids {
            self.patch(&mut d, self.get(id)?, context)?;
        }
        self.current.set(ids[0]);
        d.sew(self)?;
        // Split by shared edges so one open sheet cannot hide a closed neighbor.
        let mut users: HashMap<EdgeNumber, Vec<FaceNumber>> = HashMap::new();
        for (f, face) in d.body.faces.numbered() {
            for u in face.outlines.iter().flatten() {
                users.entry(u.edge).or_default().push(f)
            }
        }
        let mut seen = HashSet::new();
        for first in d.body.faces.ids() {
            if !seen.insert(first) {
                continue;
            }
            let mut stack = vec![first];
            let mut part = Drawing::default();
            let mut edges = HashMap::new();
            let mut corners = HashMap::new();
            while let Some(f) = stack.pop() {
                let mut face = d.body.faces[f].clone();
                for u in face.outlines.iter_mut().flatten() {
                    if let Some(adjacent) = users.remove(&u.edge) {
                        stack.extend(adjacent.into_iter().filter(|&n| seen.insert(n)));
                    }
                    u.edge = *edges.entry(u.edge).or_insert_with(|| {
                        let mut edge = d.body.edges[u.edge].clone();
                        for c in [&mut edge.from, &mut edge.to] {
                            *c = *corners
                                .entry(*c)
                                .or_insert_with(|| part.body.corners.push(d.body.corners[*c]));
                        }
                        part.body.edges.push(edge)
                    });
                }
                part.body.faces.push(face);
                part.colors.push(d.colors[f.row()]);
            }
            let id = d.colors[first.row()].0;
            let e = self.get(id)?;
            let at = 4 + e.count(3)? + usize::from(e.kind == 144);
            let property = self.name(e, at)?;
            let label = context.name(property);
            part.orient(self, id)?;
            shells.push(part.finish(
                self,
                id,
                label,
                context.map,
                context.groups.clone(),
                Boundary::UnorientedShell,
            )?);
        }
        Ok(())
    }
}
