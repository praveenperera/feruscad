//! Resolve closed face loops without losing any part of a definition

use super::{
    Cycle, Limit, ParasolidReadError as Error, Reference, Result, get,
    records::{Record, Records},
    shape,
};
use feruscad_kernel::{
    CornerNumber, EdgeCurve, EdgeNumber, EdgeUse, Solid, Tolerance, TrimmedBody, TrimmedEdge,
    TrimmedFace,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

pub(super) const GAP: f64 = 1e-5;

#[derive(Default)]
pub(super) struct Budget {
    controls: usize,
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
                let &Record::Shell { owner, .. } = get(records, shell)? else {
                    return Err(Reference(shell));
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
        let mut reach = Vec::new();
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
                        let e = &self.shape.edges[edge];
                        reach.extend([self.shape.corners[e.from], self.shape.corners[e.to]]);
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
        let surface = shape::surface(records, surface, forward, &reach, budget)?;
        self.shape.faces.push(TrimmedFace {
            surface,
            outlines,
            is_open_side: false,
        });
        Ok(next)
    }
}

pub(super) fn build(
    records: &Records,
    id: u32,
    mut shell: u32,
    mut edge: u32,
    own: &Contents,
    budget: &mut Budget,
) -> Result<(Solid, Vec<u32>)> {
    let mut b = Boundary::default();
    let mut faces = Vec::new();
    if own.faces.len() > 10_000 || own.edges > 25_000 {
        return Err(Limit);
    }
    while shell != 0 {
        b.visit(shell)?;
        let &Record::Shell {
            owner,
            next,
            mut face,
        } = get(records, shell)?
        else {
            return Err(Reference(shell));
        };
        if owner != id {
            return Err(Reference(owner));
        }
        while face != 0 {
            faces.push(face);
            face = b.face(records, face, shell, budget)?;
        }
        shell = next;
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
    let gap = match t.off(tol) {
        Ok(gap) => gap,
        Err(_) => {
            t = t.sewn(GAP).with_outlines_agreeing();
            t.off(tol)?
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
    Ok((solid, faces))
}
