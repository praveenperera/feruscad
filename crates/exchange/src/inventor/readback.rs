use crate::ExactBody;
use eyre::{Result, WrapErr, bail, ensure, eyre};
use feruscad_kernel::{
    Axis, Direction, EdgeCurve, EdgeSpline, EdgeUse, Surface, SurfaceSpline, Tolerance,
    TrimmedBody, TrimmedEdge, TrimmedFace, TrimmedSurface, V3, check_budget, v3,
};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
};

pub(crate) const MAGIC: &[u8] = b"ASM BinaryFile4";

#[derive(Clone, Debug)]
enum Value {
    Enum(i32),
    Link(i32),
    Int(i32),
    Real(f64),
    Vec(V3),
    Flag(bool),
    Word(String),
    Other,
}
fn bytes<const N: usize>(s: &mut &[u8]) -> Result<[u8; N]> {
    let mut a = [0; N];
    s.read_exact(&mut a)?;
    Ok(a)
}
fn real(s: &mut &[u8]) -> Result<f64> {
    let n = f64::from_le_bytes(bytes(s)?);
    ensure!(n.is_finite(), "nonfinite SAB number");
    Ok(n)
}
fn word(s: &mut &[u8]) -> Result<String> {
    let [n] = bytes(s)?;
    let mut v = vec![0; n as usize];
    s.read_exact(&mut v)?;
    Ok(String::from_utf8_lossy(&v).into_owned())
}
#[derive(Clone)]
struct Record {
    attribute: Option<i32>,
    kind: String,
    fields: Vec<Value>,
    name: i32,
}
impl Record {
    fn link(&self, i: usize) -> Result<i32> {
        match self.fields.get(i) {
            Some(Value::Link(n)) => Ok(*n),
            _ => bail!("{} link {i}", self.kind),
        }
    }
    fn flag(&self, i: usize) -> Result<bool> {
        match self.fields.get(i) {
            Some(Value::Flag(n)) => Ok(*n),
            _ => bail!("{} flag {i}", self.kind),
        }
    }
    fn num(&self, i: usize) -> Result<f64> {
        match self.fields.get(i) {
            Some(Value::Real(n)) => Ok(*n),
            _ => bail!("{} number {i}", self.kind),
        }
    }
    fn vec(&self, i: usize) -> Result<V3> {
        match self.fields.get(i) {
            Some(Value::Vec(v)) => Ok(*v),
            _ => bail!("{} vector {i}", self.kind),
        }
    }
    fn carrier(&self, reversed: bool) -> Result<TrimmedSurface> {
        if self.kind != "spline-surface" {
            return self.surface(reversed).map(TrimmedSurface::Plain);
        }
        let ([u, v], [ku, kv], poles) = self.spline::<2>()?;
        let (nu, nv) = (ku.len() - u - 1, kv.len() - v - 1);
        let rows: Vec<Vec<_>> = (0..nu)
            .map(|i| (0..nv).map(|j| poles[j * nu + i].0).collect())
            .collect();
        let weights: Vec<_> = (0..nu)
            .flat_map(|i| (0..nv).map(move |j| j * nu + i))
            .map(|k| poles[k].1)
            .collect();
        Ok(TrimmedSurface::Spline {
            spline: SurfaceSpline::weighted([u, v], &rows, &ku, &kv, &weights)?,
            outward: !reversed,
        })
    }
    fn surface(&self, rev: bool) -> Result<Surface> {
        let through = self.vec(0)? * 10.;
        let sign = if rev { -1. } else { 1. };
        let axis = |v| -> Result<Axis> {
            Ok(Axis {
                through,
                direction: Direction::new(v)?,
            })
        };
        Ok(match self.kind.as_str() {
            "plane-surface" => Surface::Flat {
                through,
                outward: Direction::new(self.vec(1)? * sign)?,
            },
            "cone-surface" => {
                ensure!(self.num(3)? == 1., "elliptic cone");
                let z = self.vec(1)?;
                let radius = self.vec(2)?.len() * 10.;
                let (sin, cos) = (self.num(6)?, self.num(7)?);
                let hollow = rev ^ (cos < 0.);
                if sin == 0. {
                    Surface::Cylinder {
                        axis: axis(z)?,
                        radius,
                        hollow,
                    }
                } else {
                    Surface::Cone {
                        axis: Axis {
                            through: through - z * (radius * cos / sin),
                            direction: Direction::new(z * (cos / sin).signum())?,
                        },
                        degrees: feruscad_trig::atan2(sin.abs(), cos.abs()).to_degrees(),
                        hollow,
                    }
                }
            }
            "sphere-surface" => Surface::Sphere {
                center: through,
                radius: self.num(1)?.abs() * 10.,
                hollow: rev ^ (self.num(1)? < 0.),
            },
            "torus-surface" => Surface::Torus {
                axis: axis(self.vec(1)?)?,
                ring_radius: self.num(2)? * 10.,
                tube_radius: self.num(3)?.abs() * 10.,
                hollow: rev ^ (self.num(3)? < 0.),
            },
            k => bail!("unsupported surface {k}"),
        })
    }
    fn curve(&self) -> Result<EdgeCurve> {
        Ok(match self.kind.as_str() {
            "straight-curve" => EdgeCurve::Line,
            "ellipse-curve" => {
                let ratio = self.num(3)?;
                ensure!(
                    ratio.is_finite() && ratio > 0. && ratio <= 1.,
                    "invalid ellipse ratio {ratio}"
                );
                let x = self.vec(2)? * 10.;
                EdgeCurve::Ellipse {
                    center: self.vec(0)? * 10.,
                    x,
                    y: self.vec(1)?.cross(x) * ratio,
                }
            }
            "intcurve-curve" if matches!(self.fields.get(1), Some(Value::Word(_))) => {
                let ([degree], [knots], poles) = self.spline::<1>()?;
                let (points, weights): (Vec<_>, Vec<_>) = poles.into_iter().unzip();
                EdgeCurve::Spline(EdgeSpline::weighted(degree, points, &knots, &weights)?)
            }
            "intcurve-curve" => self.intersection()?,
            k => bail!("unsupported curve {k}"),
        })
    }
    // Direct SAB splines only. Reject periodic axes, singular sides, unsupported
    // subtypes and counts inconsistent with the record before allocating poles.
    fn spline<const N: usize>(&self) -> Result<SplineData<N>> {
        let [Value::Flag(false), Value::Word(form), rest @ ..] = self.fields.as_slice() else {
            bail!("unsupported spline header")
        };
        let stride = match form.as_str() {
            "nurbs" => 4,
            "nubs" => 3,
            _ => bail!("unsupported spline form"),
        };
        let mut fields = rest.iter();
        let mut degrees = [0; N];
        let mut counts = [0; N];
        for degree in &mut degrees {
            let Some(Value::Int(d @ 1..=25)) = fields.next() else {
                bail!("invalid spline degree")
            };
            *degree = *d as usize;
        }
        let flags = if N == 1 { 1 } else { 4 };
        for _ in 0..flags {
            ensure!(
                matches!(fields.next(), Some(Value::Enum(0))),
                "unsupported spline axis"
            );
        }
        for count in &mut counts {
            let Some(Value::Int(n @ 2..)) = fields.next() else {
                bail!("invalid knot count")
            };
            *count = *n as usize;
        }
        let mut knots = std::array::from_fn(|_| Vec::new());
        let mut size = 1usize;
        for ((row, count), degree) in knots.iter_mut().zip(counts).zip(degrees) {
            for i in 0..count {
                let (Some(Value::Real(t)), Some(Value::Int(m @ 1..))) =
                    (fields.next(), fields.next())
                else {
                    bail!("missing spline knot")
                };
                let end = i == 0 || i + 1 == count;
                ensure!(
                    *m as usize <= degree
                        && (!end || *m as usize == degree)
                        && row.last().is_none_or(|last| last < t),
                    "invalid spline knots"
                );
                row.extend(std::iter::repeat_n(*t, *m as usize + usize::from(end)));
            }
            size = size
                .checked_mul(row.len() - degree - 1)
                .ok_or_else(|| eyre!("spline size overflow"))?;
        }
        ensure!(
            size.checked_mul(stride) == Some(fields.len()),
            "incorrect spline pole count"
        );
        let mut poles = Vec::with_capacity(size);
        let mut number = || match fields.next() {
            Some(Value::Real(n)) => Ok(*n),
            _ => bail!("invalid spline pole"),
        };
        for _ in 0..size {
            let p = v3(number()?, number()?, number()?) * 10.;
            poles.push((p, if stride == 4 { number()? } else { 1. }));
        }
        Ok((degrees, knots, poles))
    }
    fn intersection(&self) -> Result<EdgeCurve> {
        let [
            Value::Flag(false),
            _,
            Value::Word(ty),
            _,
            _,
            Value::Word(form),
            Value::Int(3),
            _,
            Value::Int(n),
            ..,
        ] = self.fields.as_slice()
        else {
            bail!("unsupported intersection")
        };
        ensure!(
            ty == "int_int_cur" && form == "nubs" && (2..=4096).contains(n),
            "unsupported intersection spline"
        );
        let n = *n as usize;
        let mut knots = vec![self.num(9)?];
        for j in 0..n {
            let i = 9 + 2 * j;
            let Some(Value::Int(m @ 1..=3)) = self.fields.get(i + 1) else {
                bail!("bad knot multiplicity")
            };
            knots.extend(std::iter::repeat_n(self.num(i)?, *m as usize));
        }
        knots.push(self.num(7 + 2 * n)?);
        ensure!(knots.len() >= 8, "short knot row");
        let mut p = Vec::with_capacity(knots.len() - 4);
        for j in 0..knots.len() - 4 {
            let i = 9 + 2 * n + 3 * j;
            p.push(v3(self.num(i)?, self.num(i + 1)?, self.num(i + 2)?) * 10.);
        }
        // the kernel trims the normalized spline at the edge vertices
        Ok(EdgeCurve::Spline(EdgeSpline::new(3, p, &knots)?))
    }
}
type SplineData<const N: usize> = ([usize; N], [Vec<f64>; N], Vec<(V3, f64)>);

struct Graph(Vec<Record>);

struct Boundary {
    trim: TrimmedBody,
    tips: HashMap<usize, V3>,
}

impl Boundary {
    // both readers number edges and vertices on first use in face order
    // matching that order also ties each tag to its own oriented trims
    fn check_against(&self, expected: &ExactBody) -> Result<()> {
        let source = expected.boundary();
        let saved = &self.trim;
        ensure!(
            source.faces.len() == saved.faces.len()
                && source.edges.len() == saved.edges.len()
                && source.corners.len() == saved.corners.len(),
            "changed SAB boundary counts"
        );
        for (a, b) in source.faces.iter().zip(saved.faces.iter()) {
            ensure!(a.outlines == b.outlines, "changed SAB face loops");
            ensure!(
                matches!((&a.surface, &b.surface),
                    (TrimmedSurface::Plain(x), TrimmedSurface::Plain(y)) if x.is_flush_with(*y)),
                "changed SAB face surface"
            );
        }
        for (a, b) in source.edges.iter().zip(saved.edges.iter()) {
            ensure!(a.from == b.from && a.to == b.to, "changed SAB edge ends");
            let same = match (&a.curve, &b.curve) {
                (EdgeCurve::Line, EdgeCurve::Line) => true,
                (
                    EdgeCurve::Ellipse { center, x, y },
                    EdgeCurve::Ellipse {
                        center: c,
                        x: u,
                        y: v,
                    },
                ) => {
                    // the writer folds arc reversal into the second axis
                    let y = if a.reversed == b.reversed { *y } else { -*y };
                    center.distance_to(*c) < 1e-6
                        && x.distance_to(*u) < 1e-6
                        && y.distance_to(*v) < 1e-6
                }
                _ => false,
            };
            ensure!(same, "changed SAB edge curve");
        }
        ensure!(
            source
                .corners
                .iter()
                .zip(saved.corners.iter())
                .all(|(a, b)| a.distance_to(*b) < 1e-6),
            "changed SAB vertex"
        );
        ensure!(
            self.tips.len() == expected.point_loops().len()
                && self.tips.iter().all(|(i, p)| expected
                    .point_loops()
                    .get(i)
                    .is_some_and(|q| p.distance_to(*q) < 1e-6)),
            "changed SAB cone tip"
        );
        Ok(())
    }

    fn into_solid(self) -> Result<ExactBody> {
        ExactBody::with_point_loops(self.trim, self.tips, Tolerance::new(0.001, 1.5)?)
    }
}

struct Archive {
    active: Graph,
    versions: Vec<Record>,
    deltas: Vec<Vec<Value>>,
}

impl Archive {
    fn parse(data: &[u8]) -> Result<Self> {
        let (archive, tail) = Self::prefix(data, usize::MAX)?;
        ensure!(tail.is_empty(), "bytes after SAB stream");
        Ok(archive)
    }

    fn prefix(data: &[u8], token_limit: usize) -> Result<(Self, &[u8])> {
        ensure!(data.starts_with(MAGIC), "missing SAB signature");
        let mut s = data.get(31..).ok_or_else(|| eyre!("short SAB"))?;
        let mut rows = Vec::new();
        let mut start = None;
        let mut deltas = vec![];
        let mut in_history = false;
        let mut fields = Vec::new();
        let mut kind = String::new();
        let mut tokens = 0usize;
        loop {
            if tokens.is_multiple_of(4096) {
                check_budget()?;
                ensure!(tokens < token_limit, crate::Refusal::LimitExceeded);
            }
            tokens += 1;
            let [tag] = bytes(&mut s)?;
            let v = match tag {
                4 => Value::Int(i32::from_le_bytes(bytes(&mut s)?)),
                6 => Value::Real(real(&mut s)?),
                7 => Value::Word(word(&mut s)?),
                10 | 11 => Value::Flag(tag == 10),
                12 => Value::Link(i32::from_le_bytes(bytes(&mut s)?)),
                13 | 14 if fields.is_empty() => {
                    let w = word(&mut s)?;
                    if !kind.is_empty() {
                        kind.push('-')
                    }
                    kind.push_str(&w);
                    ensure!(kind.len() <= 1024, "overlong SAB class");
                    match kind.as_str() {
                        "Begin-of-ASM-History-Data" => {
                            ensure!(start.is_none(), "duplicate SAB history");
                            start = Some(rows.len());
                            in_history = true;
                            kind.clear();
                        }
                        "End-of-ASM-History-Section" => {
                            ensure!(in_history, "unexpected SAB history end");
                            in_history = false;
                            kind.clear();
                        }
                        "End-of-ASM-data" => break,
                        _ => {}
                    }
                    continue;
                }
                13 | 14 => Value::Word(word(&mut s)?),
                15 | 16 => Value::Other,
                17 => {
                    if in_history {
                        if kind == "delta_state" {
                            deltas.push(std::mem::take(&mut fields));
                        } else {
                            ensure!(kind == "history_stream", "unknown SAB history record");
                            fields.clear();
                        }
                        kind.clear();
                        continue;
                    }
                    if rows.is_empty() {
                        ensure!(
                            matches!(fields.get(3), Some(Value::Real(10.))),
                            "expected cm units"
                        )
                    }
                    let name = match fields.get(1) {
                        Some(Value::Int(i)) => *i,
                        _ => -1,
                    };
                    let attribute = match fields.first() {
                        Some(Value::Link(n)) if *n > 0 => Some(*n),
                        _ => None,
                    };
                    rows.push(Record {
                        attribute,
                        kind: std::mem::take(&mut kind),
                        fields: fields.into_iter().skip(3).collect(),
                        name,
                    });
                    fields = Vec::new();
                    continue;
                }
                19 | 20 => Value::Vec(v3(real(&mut s)?, real(&mut s)?, real(&mut s)?)),
                21 => Value::Enum(i32::from_le_bytes(bytes(&mut s)?)),
                _ => bail!("SAB tag {tag} at {}", data.len() - s.len() - 1),
            };
            fields.push(v);
        }
        ensure!(!in_history && fields.is_empty(), "incomplete SAB stream");
        let versions = rows.split_off(start.unwrap_or(rows.len()));
        Ok((
            Self {
                active: Graph(rows),
                versions,
                deltas,
            },
            s,
        ))
    }

    fn check(
        &self,
        plan: &super::graph::Graph,
        states: &[&super::kernel::State<'_>],
        audit: &super::audit::Evidence,
    ) -> Result<()> {
        if plan.features.is_empty() {
            ensure!(self.deltas.is_empty(), "unexpected history");
            return Ok(());
        }
        let n = plan.features.len();
        ensure!(
            self.deltas.len() == states.len() + 1
                && states.len() == n + usize::from(plan.has_base()),
            "wrong SAB state count"
        );
        let mut live = self.active.0.clone();
        self.active.check_faces(
            plan,
            &states
                .last()
                .ok_or_else(|| eyre!("missing final state"))?
                .makers,
            audit,
        )?;
        let mut version = self.active.0.len();
        // the first delta is current and the second is the oldest
        for (at, delta) in self.deltas[0..1]
            .iter()
            .chain(&self.deltas[2..])
            .enumerate()
        {
            let revision = states.len() - 1 - at;
            ensure!(
                matches!(delta.first(),Some(Value::Int(k)) if *k==revision as i32+3),
                "wrong SAB revision"
            );
            let mut changes = delta.get(12..).ok_or_else(|| eyre!("short delta"))?;
            let mut next = vec![live[0].clone()];
            let mut slots = vec![0];
            let mut retired = HashSet::new();
            while let [
                Value::Int(1),
                Value::Link(old),
                Value::Link(slot),
                tail @ ..,
            ] = changes
            {
                changes = tail;
                if *slot > 0 {
                    ensure!(retired.insert(*slot), "repeated SAB slot");
                }
                if *old < 0 {
                    continue;
                }
                ensure!(*old as usize == version, "wrong SAB revision order");
                let row = self
                    .versions
                    .get(version - self.active.0.len())
                    .ok_or_else(|| eyre!("missing archived record"))?;
                slots.push(if *slot > 0 { *slot } else { *old });
                next.push(row.clone());
                version += 1;
            }
            ensure!(
                matches!(changes, [Value::Int(0), Value::Int(0), Value::Int(0)])
                    && retired.len() + 1 == live.len(),
                "incomplete SAB delta"
            );
            // reverse relocation to dense record numbers for this state
            let numbers: HashMap<_, _> = slots.iter().copied().zip(0i32..).collect();
            for row in next.iter_mut().skip(1) {
                let relocate = |n: &mut i32| -> Result<()> {
                    if *n > 0 {
                        *n = *numbers
                            .get(n)
                            .ok_or_else(|| eyre!("SAB reference outside previous state"))?;
                    }
                    Ok(())
                };
                if let Some(n) = &mut row.attribute {
                    relocate(n)?;
                }
                for value in &mut row.fields {
                    if let Value::Link(n) = value {
                        relocate(n)?;
                    }
                }
            }
            let previous = Graph(next);
            if let Some(index) = revision.checked_sub(1) {
                let feature = revision - usize::from(plan.has_base());
                previous.boundary()?.check_against(states[index].body)?;
                previous.check_faces(plan, &states[index].makers, audit)?;
                previous.check_edges(plan, feature, &audit.selectors[feature])?;
            } else {
                ensure!(previous.0.len() == 1, "initial state has a body");
            }
            live = previous.0;
        }
        ensure!(
            version == self.active.0.len() + self.versions.len(),
            "unreferenced SAB records"
        );
        Ok(())
    }
}

impl Graph {
    fn check_faces(
        &self,
        plan: &super::graph::Graph,
        makers: &[super::kernel::Maker],
        audit: &super::audit::Evidence,
    ) -> Result<()> {
        use super::graph::Operation;
        let mut faces = self
            .0
            .iter()
            .enumerate()
            .filter(|(_, row)| row.kind == "face");
        for (index, maker) in makers.iter().enumerate() {
            let name = &maker.name;
            let (row, face) = faces.next().ok_or_else(|| eyre!("missing face {name}"))?;
            ensure!(face.name == index as i32 + 2, "wrong face key");
            let Some(at) = maker.step.checked_sub(plan.fixed_steps) else {
                ensure!(
                    face.attribute.is_none(),
                    "fixed face {name} has a feature tag"
                );
                continue;
            };
            ensure!(
                plan.features[at].name == name.feature_name(),
                "face maker mismatch"
            );
            let tag = self.get(
                face.attribute
                    .ok_or_else(|| eyre!("missing face tag for {name}"))?,
            )?;
            let class = match plan.features[at].operation {
                Operation::Hole { .. } => "NMx_Hole_Brep_tag",
                Operation::Extrude { .. } => "NMx_Sweep_Generated_Brep_tag",
                Operation::Fillet { .. } | Operation::Chamfer { .. } => "NMx_blend_tag",
            };
            ensure!(
                tag.kind == format!("{class}-NMx_Brep_Name_tag-NMx_Brep_tag-NamingMatching-attrib")
                    && tag.link(1)? == row as i32
                    && matches!(tag.fields.as_slice(), [Value::Link(-1), _, Value::Int(43), Value::Int(1), Value::Int(maker), ..] if *maker == audit.makers[at] as i32),
                "wrong face tag for {name}"
            );
        }
        ensure!(faces.next().is_none(), "extra tagged face");
        Ok(())
    }

    fn check_edges(
        &self,
        plan: &super::graph::Graph,
        feature: usize,
        selectors: &[(u32, u32)],
    ) -> Result<()> {
        let edges = plan.features[feature].operation.edges();
        ensure!(edges.len() == selectors.len(), "edge selector count");
        for (edge, &(selector, key)) in edges.iter().zip(selectors) {
            let mut matches=self.0.iter().enumerate().filter(|(_,r)|r.kind=="NMx_Matched_Entity-NamingMatching-attrib" && matches!(r.fields.as_slice(),
                [_,_,Value::Int(43),Value::Int(1),Value::Int(s),Value::Int(-1),Value::Int(k),Value::Int(0)] if *s==selector as i32 && *k==key as i32));
            let (at, tag) = matches
                .next()
                .ok_or_else(|| eyre!("no match for selected edge"))?;
            let owner = self.get(tag.link(1)?)?;
            ensure!(
                matches.next().is_none()
                    && owner.kind == "edge"
                    && owner.attribute == Some(at as i32),
                "ambiguous edge name"
            );
            let id = plan.features[edge.feature.0]
                .operation
                .sketch()
                .ok_or_else(|| eyre!("no edge sketch"))?;
            let [x, y] = plan.sketches[id.0].points[edge.corner.0];
            for end in [0, 2] {
                let p = self.get(self.get(owner.link(end)?)?.link(2)?)?.vec(0)? * 10.;
                ensure!(
                    (p.x - x).abs() < 1e-6 && (p.y - y).abs() < 1e-6,
                    "wrong selected edge"
                );
            }
        }
        Ok(())
    }

    fn names(&self) -> impl Iterator<Item = (usize, &str, i32)> {
        self.0
            .iter()
            .enumerate()
            .filter(|(_, r)| matches!(r.kind.as_str(), "edge" | "face"))
            .map(|(i, r)| (i, r.kind.as_str(), r.name))
    }
    fn get(&self, i: i32) -> Result<&Record> {
        self.0
            .get(i as usize)
            .ok_or_else(|| eyre!("missing SAB row {i}"))
    }
    fn chain(&self, mut i: i32, k: &str, seen: &mut HashSet<i32>) -> Result<Vec<&Record>> {
        let mut out = vec![];
        let first = i;
        while i != -1 {
            ensure!(seen.insert(i), "cycle or repeated {k}");
            let r = self.get(i)?;
            ensure!(r.kind == k, "expected {k} at {i}, got {}", r.kind);
            out.push(r);
            i = r.link(0)?;
            if k == "coedge" && i == first {
                break;
            }
        }
        Ok(out)
    }
    fn boundary(&self) -> Result<Boundary> {
        let mut bodies = self.0.iter().filter(|r| r.kind == "body");
        let body = bodies.next().ok_or_else(|| eyre!("no body"))?;
        ensure!(bodies.next().is_none(), "multiple bodies");
        self.trim(body, &mut HashSet::new(), true)
    }

    fn trim(&self, body: &Record, used: &mut HashSet<i32>, writer_order: bool) -> Result<Boundary> {
        ensure!(body.link(2)? == -1, "unsupported body transform");
        let mut b = TrimmedBody::default();
        let mut vertices = HashMap::new();
        let mut edges = HashMap::new();
        let mut tips = HashMap::new();
        for lump in self.chain(body.link(0)?, "lump", used)? {
            for shell in self.chain(lump.link(1)?, "shell", used)? {
                for face in self.chain(shell.link(2)?, "face", used)? {
                    check_budget()?;
                    ensure!(
                        !writer_order || face.name == b.faces.len() as i32 + 2,
                        "wrong SAB face order"
                    );
                    let surface = self.get(face.link(4)?)?.carrier(face.flag(5)?)?;
                    let mut outlines = vec![];
                    for ring in self.chain(face.link(1)?, "loop", used)? {
                        let mut outline = vec![];
                        for co in self.chain(ring.link(1)?, "coedge", used)? {
                            let id = co.link(3)?;
                            let edge = if let Some(e) = edges.get(&id) {
                                *e
                            } else {
                                let e = self.get(id)?;
                                // a collapsed loop marks a cone tip and has no curve
                                if e.link(5)? == -1
                                    && e.link(0)? == e.link(2)?
                                    && matches!(
                                        surface,
                                        TrimmedSurface::Plain(Surface::Cone { .. })
                                    )
                                {
                                    let tip =
                                        self.get(self.get(e.link(0)?)?.link(2)?)?.vec(0)? * 10.;
                                    ensure!(
                                        tips.insert(b.faces.len(), tip).is_none(),
                                        "duplicate cone tip"
                                    );
                                    continue;
                                }
                                let mut corner = |v: i32| -> Result<_> {
                                    let point = self.get(self.get(v)?.link(2)?)?.vec(0)? * 10.;
                                    Ok(*vertices.entry(v).or_insert_with(|| b.corners.push(point)))
                                };
                                let curve = self
                                    .get(e.link(5)?)?
                                    .curve()
                                    .wrap_err_with(|| format!("edge {id}"))?;
                                let index = b.edges.push(TrimmedEdge {
                                    from: corner(e.link(0)?)?,
                                    to: corner(e.link(2)?)?,
                                    curve,
                                    reversed: e.flag(6)?,
                                });
                                edges.insert(id, index);
                                index
                            };
                            outline.push(EdgeUse {
                                edge,
                                forward: !co.flag(4)?,
                            });
                        }
                        if !outline.is_empty() {
                            outlines.push(outline);
                        }
                    }
                    b.faces.push(TrimmedFace {
                        surface,
                        outlines,
                        is_open_side: false,
                    });
                }
            }
        }
        Ok(Boundary { trim: b, tips })
    }
}

fn active_graphs(mut streams: &[u8], mut visit: impl FnMut(Graph) -> Result<()>) -> Result<()> {
    while !streams.is_empty() {
        // individual flags and record terminators occupy only one byte on disk
        let (archive, tail) = Archive::prefix(streams, 4_194_304).wrap_err("invalid SAB stream")?;
        streams = tail;
        visit(archive.active)?;
    }
    Ok(())
}

fn mark_body_topology(graph: &Graph, body: &Record, used: &mut HashSet<i32>) -> Result<usize> {
    let mut faces = 0usize;
    for lump in graph.chain(body.link(0)?, "lump", used)? {
        for shell in graph.chain(lump.link(1)?, "shell", used)? {
            faces += graph.chain(shell.link(2)?, "face", used)?.len();
        }
    }
    Ok(faces)
}

/// An assembly can store an empty kernel or wire-only cosmetic welds when only parts carry solids
pub(super) fn require_no_solid_bodies(
    carrier: u32,
    streams: &[u8],
    cosmetic: &HashSet<(u32, i32)>,
) -> Result<usize> {
    let mut cosmetic_omitted = 0usize;
    active_graphs(streams, |graph| {
        for body in graph.0.iter().filter(|record| record.kind == "body") {
            let mut used = HashSet::new();
            let faces = mark_body_topology(&graph, body, &mut used)?;
            if cosmetic.contains(&(carrier, body.name)) && faces == 0 {
                cosmetic_omitted += 1;
                continue;
            }
            bail!("assembly kernel contains a body (possible cut or weld)");
        }
        Ok(())
    })?;
    Ok(cosmetic_omitted)
}

/// Decode active final-part bodies, skipping kind-3 non-final stored bodies when descriptors exist
pub(super) fn import_part(
    carrier: u32,
    streams: &[u8],
    descriptors: Option<&HashMap<(u32, i32), u8>>,
    bodies: &mut Vec<ExactBody>,
) -> Result<(usize, usize)> {
    let mut skipped_non_final = 0usize;
    let mut unclassified = 0usize;
    active_graphs(streams, |graph| {
        let mut used = HashSet::new();
        let mut saw_body = false;
        for body in graph.0.iter().filter(|record| record.kind == "body") {
            saw_body = true;
            if let Some(kinds) = descriptors {
                match kinds.get(&(carrier, body.name)).copied() {
                    Some(0) => {}
                    Some(3) => {
                        mark_body_topology(&graph, body, &mut used)?;
                        skipped_non_final += 1;
                        continue;
                    }
                    Some(other) => {
                        bail!(
                            "unsupported Inventor body descriptor kind {other} for body {} in carrier {carrier}",
                            body.name
                        );
                    }
                    None => {
                        bail!(
                            "body {} in carrier {carrier} has no kind descriptor",
                            body.name
                        );
                    }
                }
            } else {
                unclassified += 1;
            }
            let Boundary { trim, tips } = graph.trim(body, &mut used, false)?;
            // cylinder intersection trims need a finer chord for targets that facet them
            let tolerance = if trim
                .edges
                .iter()
                .any(|edge| matches!(edge.curve, EdgeCurve::Spline(_)))
            {
                Tolerance::new(0.0002, 0.7)?
            } else {
                Tolerance::new(0.001, 1.5)?
            };
            bodies.push(ExactBody::with_point_loops(trim, tips, tolerance)?);
        }
        ensure!(saw_body, "no active SAB body");
        ensure!(
            graph.0.iter().enumerate().all(|(index, row)| {
                !matches!(row.kind.as_str(), "lump" | "shell" | "face")
                    || used.contains(&(index as i32))
            }),
            "unlinked or suppressed SAB topology"
        );
        Ok(())
    })?;
    Ok((skipped_non_final, unclassified))
}

/// Reopen only the finished CFB bytes, using the separate Inventor SAB reader
pub fn solid(ipt: &[u8]) -> Result<ExactBody> {
    Ok(checked(ipt, &super::graph::Graph::default(), &[])?.0)
}

pub(super) fn checked(
    ipt: &[u8],
    plan: &super::graph::Graph,
    states: &[&super::kernel::State<'_>],
) -> Result<(ExactBody, std::collections::BTreeMap<String, f64>)> {
    use super::{class, document::Container};
    let file = Container::read(ipt)?;
    let segments = file.segments()?;
    ensure!(
        segments.len() == 7 && file.registry()?.entries.len() == 7,
        "missing segment"
    );
    let segment = segments
        .iter()
        .find(|s| s.kind == "PmBrepSegmentType")
        .ok_or_else(|| eyre!("missing BRep segment"))?;
    let mut streams = segment
        .bulk
        .records
        .iter()
        .filter(|r| r.id == class::KERNEL);
    let carrier = &streams
        .next()
        .ok_or_else(|| eyre!("missing kernel"))?
        .payload;
    ensure!(streams.next().is_none(), "multiple streams");
    let data = carrier
        .get(14..carrier.len().saturating_sub(18))
        .ok_or_else(|| eyre!("short kernel record"))?;
    ensure!(data.starts_with(MAGIC), "missing SAB signature");
    let archive = Archive::parse(data)?;
    let selectors = super::audit::check(&segments, plan)?;
    archive.check(plan, states, &selectors)?;
    let graph = archive.active;
    let solid = graph.boundary()?.into_solid()?;
    let result = segments
        .iter()
        .find(|s| s.kind == "PmResultSegmentType")
        .and_then(|s| s.bulk.records.iter().find(|r| r.id == class::RESULTS))
        .ok_or_else(|| eyre!("missing result bounds"))?;
    let mut lists = super::bytes::Reader::new(&result.payload);
    lists.take(30)?;
    let count = lists.count()?;
    if count > 0 {
        lists.take(4 + 4 * count)?;
    }
    lists.take(16)?;
    let mut coordinates = lists
        .rest()
        .get(..48)
        .ok_or_else(|| eyre!("short result record"))?;
    let mut corner = || -> Result<V3> {
        Ok(v3(
            real(&mut coordinates)?,
            real(&mut coordinates)?,
            real(&mut coordinates)?,
        ) * super::records::CM)
    };
    let slack = v3(1e-6, 1e-6, 1e-6);
    let stored = feruscad_kernel::Bounds {
        low: corner()? - slack,
        high: corner()? + slack,
    };
    ensure!(
        stored.holds(solid.solid.bounds()),
        "IPT result bounds omit geometry"
    );
    let names: HashSet<_> = graph.names().map(|(_, _, id)| id).collect();
    ensure!(
        names.len() == graph.names().count() && !names.is_empty(),
        "invalid topology keys"
    );
    Ok((solid, selectors.lengths))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamped_spline_requires_the_recorded_poles_and_multiplicities() {
        use Value::{Enum, Flag, Int, Real, Word};
        let mut curve = Record {
            attribute: None,
            kind: "intcurve-curve".into(),
            fields: vec![
                Flag(false),
                Word("nurbs".into()),
                Int(2),
                Enum(0),
                Int(2),
                Real(0.),
                Int(2),
                Real(1.),
                Int(2),
                Real(0.),
                Real(0.),
                Real(0.),
                Real(1.),
                Real(1.),
                Real(1.),
                Real(0.),
                Real(0.5),
                Real(2.),
                Real(0.),
                Real(0.),
                Real(1.),
            ],
            name: 0,
        };
        let EdgeCurve::Spline(spline) = curve.curve().unwrap() else {
            panic!()
        };
        assert!(spline.evaluate(0.5).distance_to(v3(10., 10. / 3., 0.)) < 1e-10);
        curve.fields[6] = Int(1);
        assert!(curve.curve().is_err());
        curve.fields[6] = Int(2);
        curve.fields.pop();
        assert!(curve.curve().is_err());
    }

    #[test]
    fn historical_trims_reject_a_missing_face_or_changed_geometry() {
        use crate::inventor::tests::round_trip;
        use feruscad_kernel::cylinder;

        let source = round_trip(cylinder(3., 10., Default::default()).unwrap());
        let mut saved = Boundary {
            trim: source.boundary().clone(),
            tips: source.point_loops().clone(),
        };
        saved.check_against(&source).unwrap();
        let reject = |body: &Boundary, reason| {
            assert_eq!(body.check_against(&source).unwrap_err().to_string(), reason);
        };
        let first = saved
            .trim
            .edges
            .iter_mut()
            .find(|e| matches!(e.curve, EdgeCurve::Ellipse { .. }))
            .unwrap();
        first.reversed = !first.reversed;
        reject(&saved, "changed SAB edge curve");
        saved.trim.edges = source.boundary().edges.clone();
        let face = saved.trim.faces.iter_mut().next().unwrap();
        face.surface = TrimmedSurface::Plain(Surface::Free);
        reject(&saved, "changed SAB face surface");
        saved.trim.faces = Default::default();
        reject(&saved, "changed SAB boundary counts");
    }

    #[test]
    fn a_valid_tag_on_one_face_does_not_cover_another() {
        use crate::inventor::{
            audit::Evidence,
            graph::{Feature, Graph as Plan, Operation},
            kernel::Maker,
            parameters::ParameterId,
        };
        use feruscad_kernel::FaceName;
        let plan = Plan {
            features: ["first", "second"]
                .map(|name| Feature {
                    name: name.into(),
                    operation: Operation::Fillet {
                        edges: vec![],
                        radius: ParameterId(0),
                    },
                })
                .into(),
            ..Default::default()
        };
        let audit = Evidence {
            makers: vec![17, 23],
            selectors: vec![],
            lengths: Default::default(),
        };
        let makers = [0, 1, 1].map(|step| Maker {
            step,
            name: FaceName::feature(&plan.features[step].name),
        });
        let face = |name| Record {
            name,
            attribute: Some(name + 1),
            kind: "face".into(),
            fields: vec![],
        };
        let tag = |row, maker| Record {
            name: -1,
            attribute: None,
            kind: "NMx_blend_tag-NMx_Brep_Name_tag-NMx_Brep_tag-NamingMatching-attrib".into(),
            fields: vec![
                Value::Link(-1),
                Value::Link(row),
                Value::Int(43),
                Value::Int(1),
                Value::Int(maker),
            ],
        };
        let mut saved = Graph(vec![
            face(2),
            face(3),
            face(4),
            tag(0, 17),
            tag(1, 23),
            tag(2, 23),
        ]);
        saved.check_faces(&plan, &makers, &audit).unwrap();
        saved.0[5] = tag(2, 17);
        assert!(
            saved
                .check_faces(&plan, &makers, &audit)
                .unwrap_err()
                .to_string()
                .contains("wrong face tag for second")
        );
        saved.0[2].attribute = None;
        assert!(
            saved
                .check_faces(&plan, &makers, &audit)
                .unwrap_err()
                .to_string()
                .contains("missing face tag for second")
        );
    }

    #[test]
    fn ellipse_readback_rejects_ratio_above_one() {
        let bad = Record {
            attribute: None,
            kind: "ellipse-curve".into(),
            fields: vec![
                Value::Vec(v3(0., 0., 0.)),
                Value::Vec(v3(0., 0., 1.)),
                Value::Vec(v3(1., 0., 0.)),
                Value::Real(1.0 + 4. * f64::EPSILON),
            ],
            name: 0,
        };
        assert!(bad.curve().unwrap_err().to_string().contains("ratio"));
        let circle = Record {
            attribute: None,
            kind: "ellipse-curve".into(),
            fields: vec![
                Value::Vec(v3(0., 0., 0.)),
                Value::Vec(v3(0., 0., 1.)),
                Value::Vec(v3(1., 0., 0.)),
                Value::Real(1.),
            ],
            name: 0,
        };
        assert!(matches!(circle.curve().unwrap(), EdgeCurve::Ellipse { .. }));
    }
}
