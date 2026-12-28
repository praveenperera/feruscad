//! Shared topology for manifold solids and independent model-space trims.
use super::assembly::Context;
use super::*;
mod shells;
use feruscad_kernel::{Budget, FaceNumber, Id};
use feruscad_kernel::{TrimmedError, TrimmedErrorKind};
pub(super) use shells::Shells;

#[derive(Clone, Copy, PartialEq)]
enum Winding {
    Forward,
    Reversed,
}

struct Converted {
    body: IgesBody,
    winding: Winding,
}

enum Boundary {
    UnorientedShell,
    Solid { voids: usize },
}

#[derive(Default)]
struct Drawing {
    body: TrimmedBody,
    colors: Vec<IgesFaceColor>,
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
            .push(file.place(e, map)?.point(e, e.xyz(2 + 3 * (index - 1))?)?);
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
        let mut reach = Vec::new();
        if matches!(file.lookup(basis)?.kind, 120 | 122) {
            let mut seen = HashSet::new();
            for u in outlines.iter().flatten() {
                if seen.insert(u.edge) {
                    let points = self.body.edges[u.edge]
                        .places(&self.body.corners, Tolerance::STANDARD)
                        .map_err(|_| shell(e.id))?;
                    file.spend(points.len())?;
                    reach.extend(points);
                }
            }
        }
        let surface = file.surface(basis, map, outward, &reach)?;
        let is_open_side =
            e.kind != 510 && !matches!(surface, TrimmedSurface::Plain(Surface::Flat { .. }));
        self.body.faces.push(TrimmedFace {
            surface,
            outlines,
            is_open_side,
        });
        self.colors.push(IgesFaceColor {
            face: IgesEntity(e.id),
            color: e.color.or(color),
        });
        Ok(())
    }
    fn finish(
        self,
        file: &File,
        id: usize,
        name: String,
        placement: IgesPlacement,
        groups: Vec<IgesEntity>,
        boundary: Boundary,
    ) -> Result<Converted> {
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
        let mut samples = 0usize;
        for edge in &body.edges {
            let points = edge.places(&body.corners, tol).map_err(|_| shell(id))?;
            file.spend(points.len())?;
            samples += points.len();
        }
        if body.off(tol).map_err(|_| shell(id))? > 0.05 {
            return Err(shell(id));
        }
        let mut winding = Winding::Forward;
        if matches!(boundary, Boundary::UnorientedShell) && body.faces.len() == 1 {
            let face = file.lookup(id)?;
            let basis = file.lookup(face.n(if face.kind == 143 { 2 } else { 1 })?)?;
            if basis.kind == 120
                && file
                    .place(basis, IgesPlacement::scaled(1., ORIGIN))?
                    .mirrored()
            {
                winding = Winding::Reversed;
            }
        }
        let convert = |body: &TrimmedBody| file.convert(body, id, samples);
        let solid = match convert(&body)? {
            Ok(s) => s,
            Err(TrimmedError {
                kind: TrimmedErrorKind::EitherSide { .. },
                ..
            }) => return Err(Rejected(id, IgesIssue::Ambiguous)),
            Err(_) if matches!(boundary, Boundary::UnorientedShell) => {
                shells::invert(&mut body);
                winding = Winding::Reversed;
                convert(&body)?.map_err(|_| shell(id))?
            }
            Err(_) => return Err(shell(id)),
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
        // the kernel preserves face numbers when it resolves an open side
        for f in body.faces.ids().collect::<Vec<_>>() {
            if !body.faces[f].is_open_side {
                continue;
            }
            let surface = &mut body.faces[f].surface;
            match surface {
                TrimmedSurface::Plain(plain) => {
                    *plain = solid.surface(f).ok_or_else(|| shell(id))?
                }
                TrimmedSurface::Spline { spline, outward } => {
                    let (resolved, same) = solid.surface_spline(f).ok_or_else(|| shell(id))?;
                    if resolved != spline {
                        return Err(shell(id));
                    }
                    *outward = same;
                }
            }
            body.faces[f].is_open_side = false;
        }
        Ok(Converted {
            winding,
            body: IgesBody {
                entity: IgesEntity(id),
                name,
                placement,
                groups,
                solid,
                boundary: body,
                face_colors: self.colors,
            },
        })
    }
}
impl File {
    // reserve the cost of every possible side trial before entering the kernel.
    // a failed trial cannot report its triangle count, so it spends its reservation
    fn convert(
        &self,
        body: &TrimmedBody,
        id: usize,
        samples: usize,
    ) -> Result<std::result::Result<Solid, TrimmedError>> {
        let open = body.faces.iter().filter(|f| f.is_open_side).count();
        let limit = || Rejected(id, IgesIssue::WorkLimit);
        if open > 4 {
            return Err(limit());
        }
        let flat = body
            .faces
            .iter()
            .all(|f| matches!(f.surface, TrimmedSurface::Plain(Surface::Flat { .. })));
        let cap = if flat {
            samples * 4
        } else {
            samples
                .saturating_pow(2)
                .saturating_mul(16)
                .clamp(100_000, 1_000_000)
        };
        let trials = 1usize << open;
        let remaining = self.triangles.get();
        let reserve = cap.saturating_mul(trials).saturating_add(samples);
        if reserve > remaining {
            return Err(limit());
        }
        self.triangles.set(remaining - reserve);
        let budget = Budget {
            triangles: Some(cap),
            ..Default::default()
        };
        let result = budget
            .run(|| body.to_solid(Tolerance::STANDARD))
            .map_err(|_| limit())?;
        if let Ok(solid) = &result {
            let used = solid.triangle_count().saturating_mul(trials);
            if used > reserve {
                return Err(limit());
            }
            self.triangles.set(remaining - used);
        }
        Ok(result)
    }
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
        drawing
            .finish(
                self,
                e.id,
                context.name(label),
                map,
                context.groups.clone(),
                Boundary::Solid { voids },
            )
            .map(|done| done.body)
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
            if row.len() >= 20_000 {
                return Err(Rejected(id, IgesIssue::WorkLimit));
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
        model: &mut IgesModel,
    ) -> Result<()> {
        let mut d = Drawing::default();
        // several trims can refer to the same unsupported basis in one instance
        let occurrence = model.report.losses.len();
        for &id in ids {
            match self.patch(&mut d, self.get(id)?, context) {
                Err(Rejected(bad, issue)) => {
                    model.loss_at(self, occurrence, id, bad, issue)?;
                    shells.missing(&context.groups, None);
                }
                other => other?,
            }
        }
        for mut cluster in d.components(Connectivity::Nearby) {
            let root = cluster.colors[0].face.0;
            self.current.set(root);
            let sewn = if cluster.body.edges.len() > 20_000 {
                Err(Rejected(root, IgesIssue::WorkLimit))
            } else {
                cluster.sew(self)
            };
            if let Err(err) = sewn {
                let Rejected(bad, issue) = err else {
                    return Err(err);
                };
                shells.missing(&context.groups, cluster.body.span());
                model.lost_faces(self, &cluster.colors, bad, issue)?;
                continue;
            }
            for mut part in cluster.components(Connectivity::SharedEdge) {
                let id = part.colors[0].face.0;
                let e = self.get(id)?;
                let at = 4 + e.count(3)? + usize::from(e.kind == 144);
                let label = context.name(self.name(e, at)?);
                let span = part.body.span();
                let sources = part.colors.clone();
                let made = part.orient(self, id).and_then(|()| {
                    part.finish(
                        self,
                        id,
                        label,
                        context.map,
                        context.groups.clone(),
                        Boundary::UnorientedShell,
                    )
                });
                match made {
                    Ok(done) => shells.push(done),
                    Err(Rejected(bad, issue)) => {
                        shells.missing(&context.groups, span);
                        model.lost_faces(self, &sources, bad, issue)?;
                    }
                    Err(err) => return Err(err),
                }
            }
        }
        Ok(())
    }
}

impl IgesModel {
    fn lost_faces(
        &mut self,
        file: &File,
        faces: &[IgesFaceColor],
        bad: usize,
        issue: IgesIssue,
    ) -> Result<()> {
        let occurrence = self.report.losses.len();
        for source in faces {
            self.loss_at(file, occurrence, source.face.0, bad, issue)?;
        }
        Ok(())
    }
}

enum Connectivity {
    Nearby,
    SharedEdge,
}

impl Drawing {
    // overlapping cells keep all corners within the rounded endpoint tolerance
    // together. After sewing only actual shared edges connect shell faces
    fn components(&self, by: Connectivity) -> Vec<Drawing> {
        let mut neighbors = vec![Vec::new(); self.body.faces.len()];
        let mut cells = HashMap::new();
        let mut users = HashMap::new();
        for (f, face) in self.body.faces.numbered() {
            let mut connect = |other: Option<FaceNumber>| {
                if let Some(g) = other
                    && f != g
                {
                    neighbors[f.row()].push(g);
                    neighbors[g.row()].push(f);
                }
            };
            for u in face.outlines.iter().flatten() {
                match by {
                    Connectivity::SharedEdge => connect(users.insert(u.edge, f)),
                    Connectivity::Nearby => {
                        let edge = &self.body.edges[u.edge];
                        let p = self.body.corners[if u.forward { edge.from } else { edge.to }];
                        let [x, y, z] = [p.x, p.y, p.z].map(|v| (v / 0.0004).floor() as i64);
                        for i in 0..8 {
                            connect(
                                cells.insert((x + (i & 1), y + ((i >> 1) & 1), z + (i >> 2)), f),
                            );
                        }
                    }
                }
            }
        }
        let mut components = Vec::new();
        let mut seen = HashSet::new();
        for first in self.body.faces.ids() {
            if !seen.insert(first) {
                continue;
            }
            let mut stack = vec![first];
            let mut part = Drawing::default();
            let mut edges = HashMap::new();
            let mut corners = HashMap::new();
            while let Some(f) = stack.pop() {
                stack.extend(
                    neighbors[f.row()]
                        .iter()
                        .copied()
                        .filter(|&n| seen.insert(n)),
                );
                let mut face = self.body.faces[f].clone();
                for u in face.outlines.iter_mut().flatten() {
                    u.edge = *edges.entry(u.edge).or_insert_with(|| {
                        let mut edge = self.body.edges[u.edge].clone();
                        for c in [&mut edge.from, &mut edge.to] {
                            *c = *corners
                                .entry(*c)
                                .or_insert_with(|| part.body.corners.push(self.body.corners[*c]));
                        }
                        part.body.edges.push(edge)
                    });
                }
                part.body.faces.push(face);
                part.colors.push(self.colors[f.row()]);
            }

            components.push(part);
        }
        components
    }
}
