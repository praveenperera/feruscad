//! Closed trimmed shells and their containment within an occurrence
use super::*;
use feruscad_kernel::ShapeErrorKind;
use feruscad_kernel::trig::atan2;

const SEW: f64 = 1e-5;

fn flip(surface: &mut TrimmedSurface) {
    match surface {
        TrimmedSurface::Spline { outward, .. } => *outward = !*outward,
        TrimmedSurface::Plain(Surface::Flat { outward, .. }) => *outward = outward.reversed(),
        TrimmedSurface::Plain(
            Surface::Cylinder { hollow, .. }
            | Surface::Sphere { hollow, .. }
            | Surface::Torus { hollow, .. }
            | Surface::Cone { hollow, .. },
        ) => *hollow = !*hollow,
        _ => (),
    }
}

pub(super) fn invert(body: &mut TrimmedBody) {
    for face in body.faces.iter_mut() {
        flip(&mut face.surface);
        for row in &mut face.outlines {
            reverse(row)
        }
    }
}

impl Drawing {
    // account for the kernel's sorted corner search and edge comparisons
    // before it allocates or samples any candidate curves
    pub(super) fn sew(&mut self, file: &File) -> Result<()> {
        let body = &mut self.body;
        let mut conic = vec![false; body.corners.len()];
        let mut rounded = false;
        for e in &body.edges {
            if let EdgeCurve::Ellipse { center, x, y } = e.curve {
                conic[e.from.row()] = true;
                conic[e.to.row()] = true;
                if (x.len() - y.len()).abs() < SEW
                    && (body.corners[e.from].distance_to(center)
                        - body.corners[e.to].distance_to(center))
                    .abs()
                        > SEW
                {
                    rounded = true
                }
            }
        }
        let reach = if rounded { 0.0002 } else { SEW };
        let mut order: Vec<_> = body.corners.ids().collect();
        order.sort_by(|&a, &b| body.corners[a].x.total_cmp(&body.corners[b].x));
        let mut first: Vec<_> = body.corners.ids().collect();
        for (i, &a) in order.iter().enumerate() {
            if first[a.row()] != a {
                continue;
            }
            let p = body.corners[a];
            let rest = &order[i + 1..];
            let n = rest.partition_point(|&b| body.corners[b].x - p.x <= reach);
            file.spend(n)?;
            for &b in &rest[..n] {
                let tolerance = if conic[a.row()] || conic[b.row()] {
                    reach
                } else {
                    SEW
                };
                if first[b.row()] == b && body.corners[b].distance_to(p) <= tolerance {
                    first[b.row()] = a;
                }
            }
        }
        // keep the sample comparison strict even for rounded arc endpoints
        for e in body.edges.iter_mut() {
            e.from = first[e.from.row()];
            e.to = first[e.to.row()];
        }
        let mut counts = HashMap::new();
        for e in &body.edges {
            let (a, b) = (e.from, e.to);
            let n = counts.entry((a.min(b), a.max(b))).or_insert(0usize);
            if *n >= 64 {
                return Err(Rejected(file.current.get(), IgesIssue::WorkLimit));
            }
            *n += 1;
        }
        for e in &body.edges {
            let (a, b) = (e.from, e.to);
            let n = counts[&(a.min(b), a.max(b))];
            let points = e
                .places(&body.corners, Tolerance::STANDARD)
                .map_err(|_| shell(file.current.get()))?;
            file.spend(points.len().saturating_mul(n))?;
        }
        self.body = std::mem::take(&mut self.body)
            .sewn(SEW)
            .with_outlines_agreeing();
        Ok(())
    }

    // integrate the oriented boundary as a whole. Holes subtract from the
    // enclosing area regardless of record order, and paired seams cancel
    pub(super) fn orient(&mut self, file: &File, id: usize) -> Result<()> {
        let body = &mut self.body;
        let single = body.faces.len() == 1;
        for (source, f) in self.colors.iter().zip(body.faces.iter_mut()) {
            let entry = file.lookup(source.face.0)?;
            if let TrimmedSurface::Plain(Surface::Sphere { hollow, .. }) = &mut f.surface {
                // the seam of a whole sphere runs in both directions. Its
                // standalone solid always has the material on the inside
                if single {
                    *hollow = false;
                    f.is_open_side = false;
                    continue;
                }
                if entry.kind == 143 && f.outlines.len() == 1 {
                    let mut center = None;
                    if f.outlines[0].iter().all(|u| {
                        let EdgeCurve::Ellipse { center: p, x, y } = body.edges[u.edge].curve
                        else {
                            return false;
                        };
                        (x.len() - y.len()).abs() < SEW
                            && center.get_or_insert(p).distance_to(p) < SEW
                    }) {
                        return Err(Rejected(entry.id, IgesIssue::Ambiguous));
                    }
                }
            }
            let mut segments = Vec::new();
            for u in f.outlines.iter().flatten() {
                let mut p = body.edges[u.edge]
                    .places(&body.corners, Tolerance::STANDARD)
                    .map_err(|_| shell(id))?;
                file.spend(p.len())?;
                if !u.forward {
                    p.reverse()
                }
                segments.extend(p.windows(2).map(|w| [w[0], w[1]]));
            }
            let Some(&[o, _]) = segments.first() else {
                return Err(shell(id));
            };
            if let TrimmedSurface::Plain(Surface::Torus {
                axis,
                ring_radius,
                hollow,
                ..
            }) = &mut f.surface
                && f.outlines.len() == 1
                && let Some(area) = torus_area(&segments, *axis, *ring_radius)
            {
                *hollow = area < 0.;
                f.is_open_side = false;
                continue;
            }
            // on a full cylinder the projected area cancels. In unrolled
            // coordinates the signed area is the integral of -height d(angle)
            if let TrimmedSurface::Plain(Surface::Cylinder { axis, hollow, .. }) = &mut f.surface {
                let z = axis.direction.vector();
                let side = |p: V3| {
                    let v = p - axis.through;
                    v - z * v.dot(z)
                };
                let area = segments
                    .iter()
                    .map(|w| {
                        let (a, b) = (side(w[0]), side(w[1]));
                        let turn = atan2(a.cross(b).dot(z), a.dot(b));
                        -turn * ((w[0] - o) + (w[1] - o)).dot(z)
                    })
                    .sum::<f64>();
                if area.abs() > 1e-9 {
                    *hollow = area < 0.;
                    f.is_open_side = false;
                    continue;
                }
            }
            let area = segments
                .iter()
                .fold(ORIGIN, |a, p| a + (p[0] - o).cross(p[1] - o));
            if area.len() < 1e-12 {
                continue;
            }
            let query = match &f.surface {
                TrimmedSurface::Spline { spline, outward } => Some(spline.query(*outward)),
                _ => None,
            };
            let mut sign = None;
            for &[a, b] in segments.iter().step_by(segments.len().div_ceil(32)) {
                // a pole at a spline corner has no unique parameter normal
                let p = (a + b) * 0.5;
                let way = match &f.surface {
                    TrimmedSurface::Spline { .. } => {
                        query.as_ref().and_then(|q| q.gap(p)).map(|g| g.way)
                    }
                    TrimmedSurface::Plain(s) => s.round_gap(p).map(|g| match s {
                        Surface::Flat { .. } => g.way,
                        Surface::Cylinder { hollow: true, .. }
                        | Surface::Cone { hollow: true, .. }
                        | Surface::Torus { hollow: true, .. }
                        | Surface::Sphere { hollow: true, .. } => -g.way,
                        _ => g.way,
                    }),
                };
                let Some(n) = way else { continue };
                let dot = area.dot(n);
                if dot.abs() < area.len() * 1e-6 {
                    continue;
                }
                let positive = dot > 0.;
                if sign.is_some_and(|s| s != positive) {
                    sign = None;
                    break;
                }
                sign = Some(positive);
            }
            if let Some(same) = sign {
                if !same {
                    flip(&mut f.surface)
                }
                f.is_open_side = false;
            }
        }
        Ok(())
    }

    fn append_void(&mut self, mut inner: IgesBody) {
        invert(&mut inner.boundary);
        let corners: Vec<_> = inner
            .boundary
            .corners
            .into_vec()
            .into_iter()
            .map(|p| self.body.corners.push(p))
            .collect();
        let edges: Vec<_> = inner
            .boundary
            .edges
            .into_vec()
            .into_iter()
            .map(|mut e| {
                e.from = corners[e.from.row()];
                e.to = corners[e.to.row()];
                self.body.edges.push(e)
            })
            .collect();
        for mut f in inner.boundary.faces.into_vec() {
            for u in f.outlines.iter_mut().flatten() {
                u.edge = edges[u.edge.row()]
            }
            self.body.faces.push(f);
        }
        self.colors.extend(inner.face_colors);
    }
}

// integrate both angles continuously across the seams. An outline that
// stays open in the parameter plane cannot determine the patch on its own
fn torus_area(segments: &[[V3; 2]], axis: Axis, radius: f64) -> Option<f64> {
    let z = axis.direction.vector();
    let view = |p: V3| {
        let delta = p - axis.through;
        let height = delta.dot(z);
        let radial = delta - z * height;
        (radial, radial.len() - radius, height)
    };
    let (mut u, mut v, mut area) = (0., 0., 0.);
    for &[a, b] in segments {
        let (p, x, y) = view(a);
        let (q, r, s) = view(b);
        let du = atan2(p.cross(q).dot(z), p.dot(q));
        let dv = atan2(x * s - y * r, x * r + y * s);
        area += u * dv - v * du;
        u += du;
        v += dv;
    }
    (u.abs() < 1e-6 && v.abs() < 1e-6 && area.abs() > 1e-9).then_some(area)
}

struct Missing {
    groups: Vec<IgesEntity>,
    span: Option<Bounds>,
}

#[derive(Default)]
pub(in super::super) struct Shells {
    bodies: Vec<Converted>,
    missing: Vec<Missing>,
}

enum Relation {
    Separate,
    Inside,
    Around,
    Clash,
}

impl Converted {
    // anonymous subordinate shell sets can describe the inside and outside
    // of one group. A placed or named group always owns its own material
    fn owner<'a>(&'a self, file: &File, model: &IgesModel) -> Result<&'a [IgesEntity]> {
        let path = &self.body.groups;
        if let Some((last, parent)) = path.split_last()
            && !parent.is_empty()
        {
            let e = file.lookup(last.0)?;
            if e.kind == 402
                && e.form == 1
                && e.subordinate
                && e.matrix == 0
                && !model.report.group_names.contains_key(last)
            {
                return Ok(parent);
            }
        }
        Ok(path)
    }

    fn relation(&self, other: &Self, file: &File) -> Result<Relation> {
        let (a, b) = (&self.body.solid, &other.body.solid);
        let (x, y) = (a.bounds(), b.bounds());
        if x.high.x <= y.low.x
            || y.high.x <= x.low.x
            || x.high.y <= y.low.y
            || y.high.y <= x.low.y
            || x.high.z <= y.low.z
            || y.high.z <= x.low.z
        {
            return Ok(Relation::Separate);
        }
        file.spend(a.triangle_count() + b.triangle_count())?;
        let nearest = a.closest_points(b).map_err(|_| IgesReadError::WorkLimit)?;
        if nearest.distance <= SEW {
            if fits(file, &self.body, &other.body)? || fits(file, &other.body, &self.body)? {
                return Ok(Relation::Separate);
            }
            return match a.intersect(b) {
                Err(err) if err.kind == ShapeErrorKind::Nothing => Ok(Relation::Separate),
                Err(err) if err.is_over_budget() => Err(IgesReadError::WorkLimit),
                _ => Ok(Relation::Clash),
            };
        }
        // a connected shell cannot change sides without crossing the other
        Ok(if x.holds(y) && a.contains(nearest.second) {
            Relation::Around
        } else if y.holds(x) && b.contains(nearest.first) {
            Relation::Inside
        } else {
            Relation::Separate
        })
    }
}

impl Shells {
    pub(super) fn push(&mut self, body: Converted) {
        self.bodies.push(body)
    }
    pub(in super::super) fn missing(&mut self, groups: &[IgesEntity], span: Option<Bounds>) {
        self.missing.push(Missing {
            groups: groups.to_vec(),
            span,
        });
    }
    pub(in super::super) fn resolve(self, file: &File, model: &mut IgesModel) -> Result<()> {
        let mut invalid = vec![false; self.bodies.len()];
        let mut parents = vec![None; self.bodies.len()];
        for (i, one) in self.bodies.iter().enumerate() {
            let id = one.body.entity.0;
            file.current.set(id);
            file.spend(i + self.missing.len())?;
            let bounds = one.body.solid.bounds();
            invalid[i] |= self.missing.iter().any(|m| match m.span {
                Some(span) => bounds.holds(span),
                None => one.body.groups == m.groups,
            });
            for (j, two) in self.bodies[..i].iter().enumerate() {
                let (outer, inner) = match one.relation(two, file)? {
                    Relation::Separate => continue,
                    Relation::Clash => {
                        invalid[i] = true;
                        invalid[j] = true;
                        continue;
                    }
                    Relation::Inside => (j, i),
                    Relation::Around => (i, j),
                };
                let (inside, outside) = (&self.bodies[inner], &self.bodies[outer]);
                if inside.owner(file, model)? != outside.owner(file, model)? {
                    continue;
                }
                if inside.winding == Winding::Forward {
                    if inside.body.groups != outside.body.groups {
                        continue;
                    }
                    // two outward shells without distinct owners can be an
                    // insert or a void. Make the containment assumption visible
                    let face = inside.body.entity.0;
                    model.loss(file, face, face, IgesIssue::Ambiguous)?;
                }
                if let Some(previous) = parents[inner].replace(outer) {
                    invalid[previous] = true;
                    invalid[outer] = true;
                    invalid[inner] = true;
                }
            }
        }
        // an incomplete cavity must never leave its owner filled in
        for (inner, &outer) in parents.iter().enumerate() {
            if let Some(outer) = outer
                && (invalid[inner] || parents[outer].is_some())
            {
                invalid[outer] = true;
            }
        }
        let mut holes: HashMap<usize, Vec<_>> = HashMap::new();
        let mut solids = Vec::new();
        for (i, converted) in self.bodies.into_iter().enumerate() {
            let body = converted.body;
            if invalid[i] || parents[i].is_some_and(|outer| invalid[outer]) {
                model.lost_faces(file, &body.face_colors, body.entity.0, IgesIssue::Shell)?;
            } else if let Some(outer) = parents[i] {
                holes.entry(outer).or_default().push(body);
            } else {
                solids.push((i, body));
            }
        }
        for (i, body) in solids {
            let Some(voids) = holes.remove(&i) else {
                model.bodies.push(body);
                continue;
            };
            let count = voids.len();
            let mut d = Drawing {
                body: body.boundary,
                colors: body.face_colors,
                ..Default::default()
            };
            for inner in voids {
                d.append_void(inner)
            }
            let sources = d.colors.clone();
            match d.finish(
                file,
                body.entity.0,
                body.name,
                body.placement,
                body.groups,
                Boundary::Solid { voids: count },
            ) {
                Ok(done) => model.bodies.push(done.body),
                Err(Rejected(bad, issue)) => model.lost_faces(file, &sources, bad, issue)?,
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }
}

// the same analytic wall can have two different facet patterns. Require a
// common radius and check the entire part on each side of the separating wall
fn fits(file: &File, seat: &IgesBody, insert: &IgesBody) -> Result<bool> {
    for f in &seat.boundary.faces {
        let TrimmedSurface::Plain(wall) = f.surface else {
            continue;
        };
        if !matches!(
            wall,
            Surface::Cylinder { hollow: true, .. } | Surface::Sphere { hollow: true, .. }
        ) {
            continue;
        }
        file.spend(insert.solid.points().len() + seat.solid.triangle_count())?;
        let mut touches = false;
        let inside = insert.solid.points().iter().all(|&p| {
            let Some(g) = wall.round_gap(p) else {
                return false;
            };
            touches |= g.off.abs() <= SEW;
            g.off <= SEW
        });
        if !inside || !touches {
            continue;
        }
        // standard tessellation has one chord of error per curved direction
        let clear = match wall {
            Surface::Cylinder { axis, radius, .. } if radius > 0.01 => seat
                .solid
                .places()
                .all(|t| outside_bore(t, axis, radius - 0.01)),
            Surface::Sphere { center, radius, .. } if radius > 0.02 => {
                !seat.solid.contains(center) && seat.solid.distance_to(center) >= radius - 0.02
            }
            _ => false,
        };
        if clear {
            return Ok(true);
        }
    }
    Ok(false)
}

// project the triangle onto a plane normal to the bore and find its nearest
// point to the axis, including the case where the axis pierces the triangle
fn outside_bore(triangle: [V3; 3], axis: Axis, radius: f64) -> bool {
    let z = axis.direction.vector();
    let [a, b, c] = triangle.map(|p| {
        let v = p - axis.through;
        v - z * v.dot(z)
    });
    let mut turns = [false; 2];
    for (p, q) in [(a, b), (b, c), (c, a)] {
        let v = q - p;
        let turn = p.cross(q).dot(z);
        turns[0] |= turn >= 0.;
        turns[1] |= turn <= 0.;
        let nearest = if v.dot(v) > 0. {
            p + v * (-p.dot(v) / v.dot(v)).clamp(0., 1.)
        } else {
            p
        };
        if nearest.len() < radius {
            return false;
        }
    }
    turns[0] && turns[1]
}
