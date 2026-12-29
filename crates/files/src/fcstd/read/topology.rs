//! Resolves the reverse-numbered topology graph without following external links

use self::Fault::{Bad, Limit, Unsupported};
use super::DEPTH;
use super::geometry::{Geometry, Tokens};
use feruscad_kernel::{
    Affine, Budget, CornerNumber, EdgeNumber, EdgeUse, Placement, Solid, SurfaceSpline, Table,
    Tolerance, TrimmedBody, TrimmedEdge, TrimmedError, TrimmedFace, TrimmedSurface, V3,
    check_budget, v3,
};
use std::collections::HashMap;
use std::rc::Rc;
use thiserror::Error;

/// Why an individual cached shape could not be converted
#[derive(Debug, Error)]
pub enum Fault {
    /// Invalid record, index or placement
    #[error("invalid B-Rep record or shape reference")]
    Bad,
    /// A representation outside the supported subset
    #[error("unsupported B-Rep representation")]
    Unsupported,
    /// The shape exceeds a complexity limit
    #[error("B-Rep exceeds the import limits")]
    Limit,
    /// The kernel could not close the trimmed body
    #[error("invalid closed solid: {0}")]
    Broken(#[from] TrimmedError),
}

pub(super) type Result<T> = std::result::Result<T, Fault>;

/// Remaining allowance for the archive or a single shape
struct Allowance {
    uses: usize,
    triangles: usize,
    work: u64,
}

impl Allowance {
    const SHAPE: Self = Self {
        uses: 500_000,
        triangles: 500_000,
        work: 32_000_000,
    };
    const DOCUMENT: Self = Self {
        uses: 4_000_000,
        triangles: 2_000_000,
        work: 128_000_000,
    };
}

/// Debit both limits before expanding references or entering the mesher
pub(super) struct Room {
    document: Allowance,
    shape: Allowance,
}

impl Room {
    pub(super) fn new() -> Self {
        Self {
            document: Allowance::DOCUMENT,
            shape: Allowance::SHAPE,
        }
    }

    pub(super) fn exhausted(&self) -> bool {
        self.document.work == 0 || self.document.uses == 0 || self.document.triangles == 0
    }

    pub(super) fn surface(&mut self, spline: &SurfaceSpline) -> Result<()> {
        // even a rectangular boundary can enclose a costly control grid.
        // charge it before the kernel tests whether the surface simplifies
        let grid = spline.weights().len();
        self.take(grid)?;
        self.charge(96 * grid as u64 * active_controls(spline))
    }

    fn charge(&mut self, steps: u64) -> Result<()> {
        self.shape.work = self.shape.work.checked_sub(steps).ok_or(Limit)?;
        if steps > self.document.work {
            self.document.work = 0;
            return Err(Limit);
        }
        self.document.work -= steps;
        Ok(())
    }

    pub(super) fn take(&mut self, n: usize) -> Result<()> {
        self.shape.uses = self.shape.uses.checked_sub(n).ok_or(Limit)?;
        if n > self.document.uses {
            self.document.uses = 0;
            return Err(Limit);
        }
        self.document.uses -= n;
        Ok(())
    }

    fn triangles(&self) -> usize {
        self.shape.triangles.min(self.document.triangles)
    }
}

// each evaluation touches a tensor product of active basis functions
fn active_controls(spline: &SurfaceSpline) -> u64 {
    ((spline.u_degree() + 1) * (spline.v_degree() + 1)) as u64
}

// a TopLoc_Location is a product of signed powers of elementary datums.
// use the reduced product for identity, never a rounded affine matrix
type Chain = Rc<[(usize, i32)]>;
type Key = (usize, Chain);

fn append(chain: &mut Vec<(usize, i32)>, id: usize, mut power: i32) -> Result<()> {
    if let Some(&(last, n)) = chain.last()
        && last == id
    {
        chain.pop();
        power = power.checked_add(n).ok_or(Bad)?;
    }
    if power != 0 {
        if chain.len() >= DEPTH {
            return Err(Limit);
        }
        chain.push((id, power));
    }
    Ok(())
}

struct Location {
    place: Placement,
    chain: Chain,
}

struct Link {
    id: usize,
    reversed: bool,
    place: Placement,
    chain: Chain,
}

impl Link {
    fn within(&self, parent: &Self) -> Result<Self> {
        let chain = if self.chain.is_empty() {
            Rc::clone(&parent.chain)
        } else if parent.chain.is_empty() {
            Rc::clone(&self.chain)
        } else {
            let mut chain = self.chain.to_vec();
            for &(id, power) in parent.chain.iter() {
                append(&mut chain, id, power)?;
            }
            chain.into()
        };
        Ok(Self {
            id: self.id,
            reversed: self.reversed ^ parent.reversed,
            place: self.place.then(parent.place),
            chain,
        })
    }
    fn key(&self) -> Key {
        (self.id, Rc::clone(&self.chain))
    }
}

struct Shape {
    kind: Kind,
    children: Vec<Link>,
}

enum Kind {
    Vertex(V3),
    Edge {
        curve: usize,
        place: Placement,
        range: [f64; 2],
    },
    Pole,
    Wire,
    Face {
        sheet: usize,
        place: Placement,
    },
    Shell,
    Solid,
    Compound,
}

struct Tables {
    geometry: Geometry,
    locations: Vec<Location>,
    shapes: Vec<Shape>,
    version_two: bool,
}

impl Tokens<'_> {
    fn locations(&mut self) -> Result<Vec<Location>> {
        let mut entries = vec![Location {
            place: Placement::STILL,
            chain: Rc::default(),
        }];
        for _ in self.table("Locations")? {
            let mut chain = Vec::new();
            let m = match self.word()? {
                "1" => {
                    chain.push((entries.len(), 1));
                    let a = self.point()?;
                    let x = self.real()?;
                    let b = self.point()?;
                    let y = self.real()?;
                    let c = self.point()?;
                    let z = self.real()?;
                    Placement::new(Affine {
                        x: v3(a.x, b.x, c.x),
                        y: v3(a.y, b.y, c.y),
                        z: v3(a.z, b.z, c.z),
                        origin: v3(x, y, z),
                    })
                    .map_err(|_| Unsupported)?
                }
                "2" => {
                    let mut terms = Vec::new();
                    loop {
                        let id = self.count()?;
                        if id == 0 {
                            break;
                        }
                        if terms.len() >= DEPTH {
                            return Err(Limit);
                        }
                        let entry = entries.get(id).ok_or(Bad)?;
                        let power: i32 = self.word()?.parse().map_err(|_| Bad)?;
                        let &[(datum, 1)] = entry.chain.as_ref() else {
                            return Err(Unsupported);
                        };
                        terms.push((datum, entry.place, power));
                    }
                    let mut product = Placement::STILL;
                    // OCCT writes D1^p1 * D2^p2 outer-to-inner; fold inner-to-outer so
                    // Placement::then and Link::within share one order
                    for (datum, p, power) in terms.into_iter().rev() {
                        append(&mut chain, datum, power)?;
                        let mut n = power.unsigned_abs();
                        let mut factor = if power < 0 { p.inverse() } else { p };
                        while n > 0 {
                            if n & 1 == 1 {
                                product = product.then(factor);
                            }
                            factor = factor.then(factor);
                            n >>= 1;
                        }
                    }
                    if chain.is_empty() {
                        Placement::STILL
                    } else {
                        Placement::new(product.map()).map_err(|_| Bad)?
                    }
                }
                _ => return Err(Unsupported),
            };
            entries.push(Location {
                place: m,
                chain: chain.into(),
            });
        }
        Ok(entries)
    }

    fn location(&mut self, t: &Tables) -> Result<Placement> {
        Ok(t.locations.get(self.count()?).ok_or(Bad)?.place)
    }
    fn link(&mut self, word: &str, n: usize, t: &Tables) -> Result<Link> {
        let (sign, digits) = word.split_at_checked(1).ok_or(Bad)?;
        let reversed = match sign {
            "+" => false,
            "-" => true,
            _ => return Err(Unsupported),
        };
        let number: usize = digits.parse().map_err(|_| Bad)?;
        let id = n.checked_sub(number).ok_or(Bad)?;
        if id >= t.shapes.len() {
            return Err(Bad);
        }
        let location = t.locations.get(self.count()?).ok_or(Bad)?;
        Ok(Link {
            id,
            reversed,
            place: location.place,
            chain: Rc::clone(&location.chain),
        })
    }
    fn index(&mut self, n: usize) -> Result<usize> {
        self.count()?.checked_sub(1).filter(|&i| i < n).ok_or(Bad)
    }
    fn edge(&mut self, t: &Tables) -> Result<Kind> {
        self.real()?;
        self.flag()?;
        self.flag()?;
        let pole = self.flag()?;
        let mut curve = None;
        let g = &t.geometry;
        loop {
            match self.word()? {
                "0" => break,
                "1" => {
                    if curve.is_some() || pole {
                        return Err(Bad);
                    }
                    let id = self.index(g.curves.len())?;
                    let place = self.location(t)?;
                    let range = self.interval()?;
                    curve = Some(Kind::Edge {
                        curve: id,
                        place,
                        range,
                    });
                }
                kind @ ("2" | "3") => {
                    self.index(g.pcurves)?;
                    if kind == "3" {
                        // OCCT writes the continuity directly after the second index
                        let token = self.word()?;
                        let (number, grade) = token
                            .split_at_checked(token.len().checked_sub(2).ok_or(Bad)?)
                            .ok_or(Bad)?;
                        let second: usize = number.parse().map_err(|_| Bad)?;
                        if !(1..=g.pcurves).contains(&second)
                            || !matches!(grade, "C0" | "C1" | "C2" | "C3" | "CN" | "G1" | "G2")
                        {
                            return Err(Bad);
                        }
                    }
                    self.index(g.sheets.len())?;
                    self.location(t)?;
                    self.interval()?;
                    if t.version_two {
                        for _ in 0..4 {
                            self.real()?;
                        }
                    }
                }
                "4" => {
                    self.word()?;
                    for _ in 0..2 {
                        self.index(g.sheets.len())?;
                        self.location(t)?;
                    }
                }
                _ => return Err(Unsupported),
            }
        }
        if pole {
            Ok(Kind::Pole)
        } else {
            curve.ok_or(Unsupported)
        }
    }

    fn shape(&mut self, n: usize, t: &Tables, room: &mut Room) -> Result<Shape> {
        let kind = match self.word()? {
            "Ve" => {
                self.real()?;
                let point = self.point()?;
                self.expect("0")?;
                self.expect("0")?;
                Kind::Vertex(point)
            }
            "Ed" => self.edge(t)?,
            "Wi" => Kind::Wire,
            "Fa" => {
                self.flag()?;
                self.real()?;
                Kind::Face {
                    sheet: self.index(t.geometry.sheets.len())?,
                    place: self.location(t)?,
                }
            }
            "Sh" => Kind::Shell,
            "So" => Kind::Solid,
            "Co" | "CS" => Kind::Compound,
            _ => return Err(Unsupported),
        };
        let flags = self.word()?;
        if flags.len() != 7 || !flags.bytes().all(|b| matches!(b, b'0' | b'1')) {
            return Err(Bad);
        }
        let mut children = Vec::new();
        loop {
            let word = self.word()?;
            if word == "*" {
                break;
            }
            room.take(1)?;
            children.push(self.link(word, n, t)?);
        }
        if !children.is_empty() && matches!(kind, Kind::Vertex(_)) {
            return Err(Bad);
        }
        Ok(Shape { kind, children })
    }
}

#[derive(Default)]
struct Body {
    trimmed: TrimmedBody,
    corners: HashMap<Key, CornerNumber>,
    edges: HashMap<Key, EdgeNumber>,
}

impl Body {
    fn corner(&mut self, t: &Tables, v: Link) -> Result<CornerNumber> {
        let Kind::Vertex(p) = t.shapes[v.id].kind else {
            return Err(Bad);
        };
        let at = v.place.point(p);
        if !at.is_in_reach() {
            return Err(Bad);
        }
        Ok(*self
            .corners
            .entry(v.key())
            .or_insert_with(|| self.trimmed.corners.push(at)))
    }

    fn side(&mut self, t: &Tables, e: Link, room: &mut Room) -> Result<Option<EdgeUse>> {
        let forward = !e.reversed;
        if let Some(&edge) = self.edges.get(&e.key()) {
            return Ok(Some(EdgeUse { edge, forward }));
        }
        let node = &t.shapes[e.id];
        let [a, b] = node.children.as_slice() else {
            return Err(Bad);
        };
        if a.reversed == b.reversed {
            return Err(Bad);
        }
        let (a, b) = if a.reversed { (b, a) } else { (a, b) };
        let from = self.corner(t, a.within(&e)?)?;
        let to = self.corner(t, b.within(&e)?)?;
        let Kind::Edge {
            curve,
            place,
            range,
        } = node.kind
        else {
            // a parameter edge at a pole collapses to one vertex in space
            return if matches!(node.kind, Kind::Pole) && from == to {
                Ok(None)
            } else {
                Err(Bad)
            };
        };
        let ends = [from, to].map(|v| self.trimmed.corners[v]);
        let curve = t.geometry.curves[curve].trimmed(place.then(e.place), range, ends, room)?;
        let edge = self.trimmed.edges.push(TrimmedEdge {
            from,
            to,
            curve,
            reversed: false,
        });
        self.edges.insert(e.key(), edge);
        Ok(Some(EdgeUse { edge, forward }))
    }

    /// Open CASCADE stores wire members in insertion order. Follow their
    /// oriented endpoints and preserve the given order when it already closes
    fn ordered(&self, sides: Vec<EdgeUse>) -> Result<Vec<EdgeUse>> {
        let ends = |u: EdgeUse| {
            let edge = &self.trimmed.edges[u.edge];
            if u.forward {
                (edge.from, edge.to)
            } else {
                (edge.to, edge.from)
            }
        };
        if sides
            .windows(2)
            .all(|pair| ends(pair[0]).1 == ends(pair[1]).0)
        {
            return Ok(sides);
        }
        // a seam can have several departures at one vertex. Splice closed
        // walks on the way back, keeping both occurrences of every seam
        let mut next = HashMap::<_, Vec<_>>::new();
        for &u in sides.iter().rev() {
            next.entry(ends(u).0).or_default().push(u);
        }
        let start = ends(sides[0]).0;
        let mut stack = Vec::new();
        let mut ordered = Vec::with_capacity(sides.len());
        loop {
            let at = stack.last().map_or(start, |&u| ends(u).1);
            if let Some(u) = next.get_mut(&at).and_then(Vec::pop) {
                stack.push(u);
            } else if let Some(u) = stack.pop() {
                ordered.push(u);
            } else {
                break;
            }
        }
        if ordered.len() != sides.len() {
            return Err(Bad);
        }
        ordered.reverse();
        Ok(ordered)
    }

    fn face(&mut self, t: &Tables, f: Link, room: &mut Room) -> Result<()> {
        let node = &t.shapes[f.id];
        let Kind::Face { sheet, place } = node.kind else {
            return Err(Bad);
        };
        let (sheet, indirect) = &t.geometry.sheets[sheet];
        let surface = sheet.placed(place.then(f.place), f.reversed ^ indirect, room)?;
        let mut outlines = Vec::new();
        for w in &node.children {
            let w = w.within(&f)?;
            let wire = &t.shapes[w.id];
            if !matches!(wire.kind, Kind::Wire) {
                return Err(Bad);
            }
            room.take(1 + wire.children.len())?;
            let mut sides = Vec::new();
            for e in &wire.children {
                if let Some(side) = self.side(t, e.within(&w)?, room)? {
                    sides.push(side);
                }
            }
            if sides.is_empty() {
                return Err(Bad);
            }
            if w.reversed {
                sides.reverse();
            }
            outlines.push(self.ordered(sides)?);
        }
        if outlines.is_empty() {
            return Err(Bad);
        }
        self.trimmed.faces.push(TrimmedFace {
            surface,
            outlines,
            is_open_side: false,
        });
        Ok(())
    }
}

impl Tables {
    fn solids(
        &self,
        root: Link,
        depth: usize,
        room: &mut Room,
        out: &mut Vec<Solid>,
    ) -> Result<()> {
        if depth > DEPTH || out.len() >= 1024 {
            return Err(Limit);
        }
        let shape = &self.shapes[root.id];
        room.take(1 + shape.children.len())?;
        match shape.kind {
            Kind::Compound => {
                for child in &shape.children {
                    self.solids(child.within(&root)?, depth + 1, room, out)?;
                }
            }
            Kind::Solid => {
                if shape.children.is_empty() {
                    return Err(Bad);
                }
                let mut body = Body::default();
                for shell in &shape.children {
                    let shell = shell.within(&root)?;
                    let node = &self.shapes[shell.id];
                    if !matches!(node.kind, Kind::Shell) || node.children.is_empty() {
                        return Err(Bad);
                    }
                    room.take(node.children.len())?;
                    for face in &node.children {
                        body.face(self, face.within(&shell)?, room)?;
                    }
                }
                let tolerance = Tolerance::STANDARD;
                let budget = Budget {
                    triangles: Some(room.triangles()),
                    ..Budget::default()
                };
                let solid = budget
                    .run(|| -> Result<Solid> {
                        check_gaps(&body.trimmed, tolerance, room)?;
                        Ok(body.trimmed.to_solid(tolerance)?)
                    })
                    .map_err(|_| Limit)??;
                let count = solid.triangle_count();
                if count > room.triangles() {
                    return Err(Limit);
                }
                room.shape.triangles -= count;
                room.document.triangles -= count;
                out.push(solid);
            }
            // datums and open geometry supply no solids
            _ => {}
        }
        Ok(())
    }
}

// charge all uses before the first closest-point search. A short wire table
// can expand into millions of queries against the same curve
fn check_gaps(body: &TrimmedBody, tolerance: Tolerance, room: &mut Room) -> Result<()> {
    let mut samples = Table::<EdgeNumber, _>::new();
    for edge in &body.edges {
        check_budget().map_err(|_| Limit)?;
        let count = edge.places(&body.corners, tolerance)?.len();
        room.take(count)?;
        samples.push(count);
    }
    for face in &body.faces {
        let mut points = 0;
        for side in face.outlines.iter().flatten() {
            let n = samples[side.edge];
            room.take(n)?;
            points += n;
        }
        // sorting and searching the boundary and its holes scales with n log n
        let n = points as u64;
        room.charge(n * (1 + n.max(1).ilog2() as u64))?;
        if let TrimmedSurface::Spline { spline, .. } = &face.surface {
            room.charge(active_controls(spline) * n)?;
        }
    }
    check_budget().map_err(|_| Limit)?;
    // off carries the preceding parameter along the trim. A fresh search can
    // land on a neighbouring turn of the same helical surface
    let gap = body.off(tolerance)?;
    check_budget().map_err(|_| Limit)?;
    if !(0.0..=crate::MOST_EDGE_GAP).contains(&gap) {
        return Err(Bad);
    }
    Ok(())
}

pub(super) fn read(
    data: &[u8],
    object: Placement,
    group: Placement,
    room: &mut Room,
) -> Result<(Placement, Vec<Solid>)> {
    room.shape = Allowance::SHAPE;
    let text = std::str::from_utf8(data)
        .map_err(|_| Bad)?
        .trim_ascii_start();
    let text = text
        .strip_prefix("DBRep_DrawableShape")
        .unwrap_or(text)
        .trim_ascii_start();
    let (header, rest) = text.split_once('\n').ok_or(Bad)?;
    let version_two = match header.split_once(',').ok_or(Bad)?.0 {
        "CASCADE Topology V1" | "CASCADE Topology V3" => false,
        "CASCADE Topology V2" => true,
        _ => return Err(Unsupported),
    };
    let mut tokens = Tokens(rest.split_ascii_whitespace());
    let locations = tokens.locations()?;
    let geometry = tokens.geometry()?;
    let mut t = Tables {
        geometry,
        locations,
        version_two,
        shapes: Vec::new(),
    };
    // A faceted spring has separate vertex, edge, wire and face records
    // for each small patch. Allow more topology for line/plane tables only.
    // Keep the document, meshing, geometry and work budgets unchanged.
    let n = if !t.geometry.sheets.is_empty()
        && t.geometry
            .sheets
            .iter()
            .all(|(s, _)| matches!(s, super::geometry::Sheet::Plane(_)))
        && t.geometry
            .curves
            .iter()
            .all(|c| matches!(c, super::geometry::Curve::Line(..)))
    {
        tokens.expect("TShapes")?;
        let count = tokens.count()?;
        if count > 250_000 {
            return Err(Limit);
        }
        // A closed triangulated shell charges about 6.5 uses per record:
        // links, visits and two endpoint samples per edge and per edge use.
        room.shape.uses = room.shape.uses.max(7 * count);
        count
    } else {
        tokens.table("TShapes")?.len()
    };
    room.take(n)?;
    for _ in 0..n {
        let shape = tokens.shape(n, &t, room)?;
        t.shapes.push(shape);
    }
    let word = tokens.word()?;
    let mut root = tokens.link(word, n, &t)?;
    if tokens.0.next().is_some() {
        return Err(Bad);
    }
    // FreeCAD can store the same placement in Shape and Placement
    let local = if root.place == Placement::STILL {
        object
    } else {
        root.place
    };
    root.place = local.then(group);
    let mut out = Vec::new();
    t.solids(root, 0, room, &mut out)?;
    Ok((local, out))
}
