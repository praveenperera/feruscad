//! Closed trimmed shells and their containment within an occurrence
use super::*;
use feruscad_kernel::ShapeErrorKind;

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
                return Err(IgesReadError::WorkLimit);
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
        for f in body.faces.iter_mut() {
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
                        let turn = feruscad_kernel::trig::atan2(a.cross(b).dot(z), a.dot(b));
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

#[derive(Default)]
pub(in super::super) struct Shells {
    bodies: Vec<IgesBody>,
    pub(in super::super) failed: bool,
}

impl Shells {
    pub(super) fn push(&mut self, body: IgesBody) {
        self.bodies.push(body)
    }
    pub(in super::super) fn resolve(self, file: &File, model: &mut IgesModel) -> Result<()> {
        let ids: Vec<_> = self.bodies.iter().map(|b| b.entity).collect();
        let Some(&root) = ids.first() else {
            return Ok(());
        };
        file.current.set(root);
        let result = if self.failed {
            Err(shell(root))
        } else {
            self.nested(file)
        };
        match result {
            Ok(bodies) => model.bodies.extend(bodies),
            Err(Rejected(bad, issue)) => {
                for id in ids {
                    model.loss(file, id, bad, issue)?;
                }
            }
            Err(err) => return Err(err),
        }
        Ok(())
    }
    fn nested(self, file: &File) -> Result<Vec<IgesBody>> {
        let mut parent = vec![None; self.bodies.len()];
        for (i, one) in self.bodies.iter().enumerate() {
            file.spend(i)?;
            let a = one.solid.bounds();
            for (j, two) in self.bodies[..i].iter().enumerate() {
                let b = two.solid.bounds();
                if a.high.x <= b.low.x
                    || b.high.x <= a.low.x
                    || a.high.y <= b.low.y
                    || b.high.y <= a.low.y
                    || a.high.z <= b.low.z
                    || b.high.z <= a.low.z
                {
                    continue;
                }
                file.spend(one.solid.triangle_count() + two.solid.triangle_count())?;
                let nearest = one
                    .solid
                    .closest_points(&two.solid)
                    .map_err(|_| IgesReadError::WorkLimit)?;
                if nearest.distance <= SEW {
                    // meeting boundaries can enclose disjoint interiors. Only
                    // an empty intersection establishes contact without overlap
                    match one.solid.intersect(&two.solid) {
                        Err(err) if err.kind == ShapeErrorKind::Nothing => continue,
                        Err(err) if err.is_over_budget() => return Err(IgesReadError::WorkLimit),
                        _ => return Err(shell(one.entity)),
                    }
                }
                // with separated connected shells a single point settles containment
                let (outer, inner) = if a.holds(b) && one.solid.contains(nearest.second) {
                    (i, j)
                } else if b.holds(a) && two.solid.contains(nearest.first) {
                    (j, i)
                } else {
                    continue;
                };
                if parent[inner].replace(outer).is_some() {
                    return Err(shell(self.bodies[inner].entity));
                }
            }
        }
        let mut holes: HashMap<usize, Vec<_>> = HashMap::new();
        let mut solids = Vec::new();
        for (i, body) in self.bodies.into_iter().enumerate() {
            if let Some(outer) = parent[i] {
                if parent[outer].is_some() {
                    return Err(shell(body.entity));
                }
                holes.entry(outer).or_default().push(body);
            } else {
                solids.push((i, body));
            }
        }
        solids
            .into_iter()
            .map(|(i, body)| {
                let Some(voids) = holes.remove(&i) else {
                    return Ok(body);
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
                // the kernel rejects intersecting shells and checks every shell's sign
                d.finish(
                    file,
                    body.entity,
                    body.name,
                    body.placement,
                    body.groups,
                    Boundary::Solid { voids: count },
                )
            })
            .collect()
    }
}
