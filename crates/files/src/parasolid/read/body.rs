//! Resolve closed face loops without losing any part of a definition

use super::{
    Cycle, Limit, ParasolidReadError as Error, Reference, Result, StepRepair, get,
    records::{Record, Records},
    shape,
};
use feruscad_kernel::{
    CornerNumber, EdgeCurve, EdgeNumber, EdgeUse, Solid, Tolerance, TrimmedBody, TrimmedEdge,
    TrimmedErrorKind, TrimmedFace, V3,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

pub(super) const GAP: f64 = 1e-5;

#[derive(Default)]
pub(super) struct Budget {
    controls: usize,
    samples: usize,
    triangles: usize,
}
impl Budget {
    pub fn controls(&mut self, n: usize) -> Result<()> {
        self.controls += n;
        if self.controls > 250_000 {
            return Err(Limit);
        }
        Ok(())
    }

    pub(super) fn reach(
        &mut self,
        body: &TrimmedBody,
        outlines: &[Vec<EdgeUse>],
    ) -> Result<Vec<V3>> {
        let mut reach = Vec::new();
        let mut seen = HashSet::new();
        for usage in outlines.iter().flatten() {
            // a seam can occur twice and a malformed loop can repeat an edge
            if seen.insert(usage.edge) {
                let places = body.edges[usage.edge].places(&body.corners, Tolerance::STANDARD)?;
                self.samples += places.len();
                if self.samples > 2_000_000 {
                    return Err(Limit);
                }
                reach.extend(places);
            }
        }
        Ok(reach)
    }
}

#[derive(Default)]
pub(super) struct Contents {
    pub faces: BTreeSet<u32>,
    edges: usize,
}

pub(super) fn index(records: &Records) -> Result<BTreeMap<u32, Contents>> {
    let mut all = BTreeMap::<u32, Contents>::new();
    for (&id, record) in records {
        match *record {
            Record::Body { .. } => {
                all.entry(id).or_default();
            }
            Record::Face { shell, .. } => {
                let &Record::Shell { region, .. } = get(records, shell)? else {
                    return Err(Reference(shell));
                };
                let &Record::Region { owner, .. } = get(records, region)? else {
                    return Err(Reference(region));
                };
                if !matches!(records.get(&owner), Some(Record::Body { .. })) {
                    return Err(Reference(owner));
                }
                all.entry(owner).or_default().faces.insert(id);
            }
            Record::Edge { owner, .. } => {
                all.entry(owner).or_default().edges += 1;
            }
            _ => (),
        }
    }
    Ok(all)
}

#[derive(Default)]
struct Boundary {
    shape: TrimmedBody,
    corners: HashMap<u32, CornerNumber>,
    edges: HashMap<u32, EdgeNumber>,
    seen: HashSet<u32>,
}

impl Boundary {
    fn visit(&mut self, id: u32) -> Result<()> {
        if !self.seen.insert(id) {
            return Err(Cycle(id));
        }
        Ok(())
    }

    fn corner(&mut self, records: &Records, id: u32) -> Result<CornerNumber> {
        let &Record::Vertex(point) = get(records, id)? else {
            return Err(Reference(id));
        };
        let &Record::Point(at) = get(records, point)? else {
            return Err(Reference(point));
        };
        if !at.is_in_reach() {
            return Err(Error::Geometry(point));
        }
        Ok(*self
            .corners
            .entry(id)
            .or_insert_with(|| self.shape.corners.push(at)))
    }

    fn edge(
        &mut self,
        records: &Records,
        face: u32,
        id: u32,
        budget: &mut Budget,
    ) -> Result<EdgeNumber> {
        if let Some(&edge) = self.edges.get(&id) {
            return Ok(edge);
        }
        let &Record::Edge { fin, curve, .. } = get(records, id)? else {
            return Err(Reference(id));
        };
        let &Record::Fin {
            vertex: a,
            other,
            forward,
            edge,
            ..
        } = get(records, fin)?
        else {
            return Err(Reference(fin));
        };
        let &Record::Fin {
            vertex: b,
            other: back,
            edge: pair,
            ..
        } = get(records, other)?
        else {
            return Err(Reference(other));
        };
        if back != fin || edge != id || pair != id || other == fin {
            return Err(Reference(id));
        }
        let ends = if a == 0 && b == 0 {
            None
        } else {
            let (a, b) = (self.corner(records, a)?, self.corner(records, b)?);
            Some(if forward { [b, a] } else { [a, b] })
        };
        let positions = ends.map(|pair| pair.map(|v| self.shape.corners[v]));
        let (curve, reversed) = shape::curve(records, face, id, curve, positions, budget)?;
        let [from, to] = if let Some(pair) = ends {
            pair
        } else {
            let at = match &curve {
                EdgeCurve::Ellipse { center, x, .. } => *center + *x,
                EdgeCurve::Spline(s) => s.evaluate(s.domain().0),
                _ => return Err(Error::Geometry(id)),
            };
            let corner = self.shape.corners.push(at);
            [corner, corner]
        };
        let number = self.shape.edges.push(TrimmedEdge {
            from,
            to,
            curve,
            reversed,
        });
        self.edges.insert(id, number);
        Ok(number)
    }

    fn face(
        &mut self,
        records: &Records,
        id: u32,
        shell_id: u32,
        budget: &mut Budget,
    ) -> Result<u32> {
        self.visit(id)?;
        let &Record::Face {
            next,
            mut first,
            shell,
            surface,
            forward,
        } = get(records, id)?
        else {
            return Err(Reference(id));
        };
        if shell != shell_id {
            return Err(Reference(shell));
        }
        let mut outlines = Vec::new();
        while first != 0 {
            self.visit(first)?;
            let &Record::Loop { fin, face, next } = get(records, first)? else {
                return Err(Reference(first));
            };
            if face != id {
                return Err(Reference(face));
            }
            let mut current = fin;
            let mut uses = Vec::new();
            loop {
                self.visit(current)?;
                match *get(records, current)? {
                    Record::Tip {
                        outline,
                        vertex,
                        next,
                    } if outline == first && next == fin && current == fin => {
                        self.corner(records, vertex)?;
                        break;
                    }
                    Record::Fin {
                        outline,
                        next,
                        edge,
                        forward,
                        ..
                    } if outline == first => {
                        let edge = self.edge(records, id, edge, budget)?;
                        uses.push(EdgeUse { edge, forward });
                        current = next;
                        if current == fin {
                            break;
                        }
                    }
                    _ => return Err(Reference(current)),
                }
            }
            if !uses.is_empty() {
                outlines.push(uses);
            }
            first = next;
        }
        let surface = shape::surface(records, surface, forward, &self.shape, &outlines, budget)?;
        self.shape.faces.push(TrimmedFace {
            surface,
            outlines,
            is_open_side: false,
        });
        Ok(next)
    }

    fn shells(
        &mut self,
        records: &Records,
        region: u32,
        mut shell: u32,
        faces: &mut Vec<u32>,
        budget: &mut Budget,
    ) -> Result<()> {
        while shell != 0 {
            self.visit(shell)?;
            let &Record::Shell {
                region: owner,
                next,
                mut face,
            } = get(records, shell)?
            else {
                return Err(Reference(shell));
            };
            if owner != region {
                return Err(Reference(owner));
            }
            while face != 0 {
                faces.push(face);
                face = self.face(records, face, shell, budget)?;
            }
            shell = next;
        }
        Ok(())
    }
}

pub(super) fn build(
    records: &Records,
    id: u32,
    mut region: u32,
    mut edge: u32,
    own: &Contents,
    budget: &mut Budget,
) -> Result<(Solid, Vec<u32>, StepRepair)> {
    let mut b = Boundary::default();
    let mut faces = Vec::new();
    if own.faces.len() > 10_000 || own.edges > 25_000 {
        return Err(Limit);
    }
    while region != 0 {
        b.visit(region)?;
        let &Record::Region {
            owner,
            next,
            shell,
            solid,
        } = get(records, region)?
        else {
            return Err(Reference(region));
        };
        if owner != id {
            return Err(Reference(owner));
        }
        // the void regions describe the opposite sides of the same faces
        if solid {
            b.shells(records, region, shell, &mut faces, budget)?;
        }
        region = next;
    }
    if faces.is_empty() || faces.len() != own.faces.len() || b.edges.len() != own.edges {
        return Err(Reference(id));
    }
    while edge != 0 {
        b.visit(edge)?;
        let &Record::Edge { next, owner, .. } = get(records, edge)? else {
            return Err(Reference(edge));
        };
        if owner != id || b.edges.remove(&edge).is_none() {
            return Err(Reference(edge));
        }
        edge = next;
    }
    if !b.edges.is_empty() {
        return Err(Reference(id));
    }
    let mut t = b.shape;
    let tol = Tolerance::STANDARD;
    let (gap, repair) = match t.off(tol) {
        Ok(gap) => (gap, StepRepair::None),
        Err(_) => {
            t = t.sewn(GAP);
            match t.off(tol) {
                Ok(gap) => (gap, StepRepair::Sewn),
                Err(e) if e.kind == TrimmedErrorKind::OpenEdge => {
                    t = t.with_outlines_agreeing();
                    (t.off(tol)?, StepRepair::SewnAndReoriented)
                }
                Err(e) => return Err(e.into()),
            }
        }
    };
    if gap > GAP {
        return Err(Error::Gap(gap));
    }
    let solid = t.to_solid(tol)?;
    budget.triangles += solid.triangle_count();
    if budget.triangles > 2_000_000 {
        return Err(Limit);
    }
    Ok((solid, faces, repair))
}
