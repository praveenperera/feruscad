//! Keep exact boundaries with the kernel assembly that owns their placements
use eyre::{Result, ensure};
use feruscad_kernel::{
    EdgeKind, Face, Id, Solid, Surface, Tolerance, Topology, TrimmedBody, TrimmedSurface, V3,
};
use std::{collections::HashMap, sync::Arc};

/// A validated kernel boundary and its closed solid, shared by every copy
#[derive(Debug)]
pub struct ExactBody {
    pub solid: Arc<Solid>,
    trim: TrimmedBody,
    // the kernel omits point loops when building a solid
    tips: HashMap<usize, V3>,
}

impl ExactBody {
    /// Preserve collapsed cone loops by zero-based face number, in local mm
    pub fn with_point_loops(
        trim: TrimmedBody,
        tips: HashMap<usize, V3>,
        tol: Tolerance,
    ) -> Result<Self> {
        ensure!(!trim.faces.is_empty(), "empty boundary");
        for (&i, tip) in &tips {
            let Some(TrimmedSurface::Plain(Surface::Cone { axis, .. })) =
                trim.faces.iter().nth(i).map(|f| &f.surface)
            else {
                eyre::bail!("point loop outside a cone");
            };
            ensure!(tip.distance_to(axis.through) < 1e-6, "invalid cone tip");
        }
        check_edges(&trim)?;
        ensure!(trim.off(tol)? < 0.01, "trim gap at least 0.01 mm");
        let solid = Arc::new(trim.to_solid(tol)?);
        ensure!(
            solid.closed_surfaces().len() == 1,
            "expected one connected shell, found separate solid surfaces"
        );
        Ok(Self { solid, trim, tips })
    }

    /// Collapsed point loops keyed by zero-based face number
    pub fn point_loops(&self) -> &HashMap<usize, V3> {
        &self.tips
    }

    /// Exact curves, edges and surfaces in the part frame
    pub fn boundary(&self) -> &TrimmedBody {
        &self.trim
    }
}

// a manifold edge has exactly two opposite uses, even on a periodic seam
fn check_edges(trim: &TrimmedBody) -> Result<()> {
    let mut uses = vec![[false; 2]; trim.edges.len()];
    for edge in trim.faces.iter().flat_map(|f| f.outlines.iter().flatten()) {
        let Some(pair) = uses.get_mut(edge.edge.row()) else {
            eyre::bail!("missing trim edge")
        };
        let used = &mut pair[usize::from(edge.forward)];
        ensure!(
            !*used,
            "non-manifold boundary: multiple faces use the same side of edge {}",
            edge.edge.row() + 1
        );
        *used = true;
    }
    ensure!(
        uses.iter().all(|pair| *pair == [true; 2]),
        "open shell: edge without an opposite face"
    );
    Ok(())
}

pub(super) type ExactAssembly = crate::placed::ExactAssembly<ExactBody>;

impl crate::placed::BoundarySource for ExactBody {
    fn colors(&self) -> crate::select::Colors {
        crate::select::Colors::Exact
    }

    fn solid(&self) -> &Arc<Solid> {
        &self.solid
    }
    #[cfg(feature = "inventor")]
    fn boundary_source(&self) -> crate::select::Boundary<'_> {
        crate::select::Boundary::Exact(self)
    }
}

impl ExactAssembly {
    pub fn with_body(
        self,
        id: &str,
        body: ExactBody,
        places: Vec<feruscad_kernel::Placement>,
    ) -> Result<Self> {
        let painted = body.solid.painted();
        self.with_definition(id, body, painted, places)
    }
}

// STEP readers may choose different points along an arc. Compare each
// topological edge once with its end vertices and the two incident surfaces
pub(super) fn matches(a: &Topology<'_>, b: &Topology<'_>) -> Result<bool> {
    if a.vertices().len() != b.vertices().len()
        || a.edges().len() != b.edges().len()
        || a.faces().len() != b.faces().len()
    {
        return Ok(false);
    }
    if !same_set(a.faces().as_slice(), b.faces().as_slice(), same_surface)? {
        return Ok(false);
    }
    same_set(a.edges().as_slice(), b.edges().as_slice(), |l, r| {
        let [x, y] = l.face_ids().map(|f| &a.faces()[f]);
        let [u, v] = r.face_ids().map(|f| &b.faces()[f]);
        if l.is_closed() != r.is_closed()
            || !(same_surface(x, u) && same_surface(y, v)
                || same_surface(x, v) && same_surface(y, u))
        {
            return false;
        }
        if !l.is_closed()
            && !(near(l.start(), r.start()) && near(l.end(), r.end())
                || near(l.start(), r.end()) && near(l.end(), r.start()))
        {
            return false;
        }
        // the kernel fits circles to facet points. Radius and axis come
        // from the exact surfaces above, never from that fit
        matches!(l.kind(), EdgeKind::Straight { .. })
            == matches!(r.kind(), EdgeKind::Straight { .. })
    })
}

// Two free surfaces cannot be identified by their Surface::Free tag. Match
// the complete oriented control net, allowing for unit conversion roundoff.
fn same_surface(a: &Face, b: &Face) -> bool {
    match (a.spline(), b.spline()) {
        (None, None) => a.surface().is_flush_with(b.surface()),
        (Some((x, left)), Some((y, right))) => {
            left == right
                && x.u_degree() == y.u_degree()
                && x.v_degree() == y.v_degree()
                && same_numbers(x.u_knots(), y.u_knots())
                && same_numbers(x.v_knots(), y.v_knots())
                && same_numbers(x.weights(), y.weights())
                && x.control_rows()
                    .into_iter()
                    .flatten()
                    .zip(y.control_rows().into_iter().flatten())
                    .all(|(&p, &q)| near(p, q))
        }
        _ => false,
    }
}

fn same_numbers(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-12)
}

fn near(a: V3, b: V3) -> bool {
    a.distance_to(b) < 1e-6
}

// consume matches to preserve multiplicity, independent of record order
fn same_set<T>(a: &[T], b: &[T], equal: impl Fn(&T, &T) -> bool) -> Result<bool> {
    if a.len() != b.len() {
        return Ok(false);
    }
    let mut left: Vec<_> = b.iter().rev().collect();
    for item in a {
        feruscad_kernel::check_budget()?;
        let Some(i) = left.iter().rposition(|other| equal(item, other)) else {
            return Ok(false);
        };
        left.swap_remove(i);
    }
    Ok(true)
}

#[cfg(feature = "inventor")]
impl ExactBody {
    // distinguish trims on identical supporting surfaces, including the
    // two complementary arcs between the same pair of endpoints
    pub(super) fn same_trims(
        &self,
        other: &Self,
        place: feruscad_kernel::Placement,
    ) -> Result<bool> {
        use feruscad_kernel::EdgeCurve;
        let a = self.boundary();
        let b = other.boundary();
        if !same_set(a.corners.as_slice(), b.corners.as_slice(), |&l, &r| {
            near(place.point(l), r)
        })? || !same_set(
            &self.tips.values().copied().collect::<Vec<_>>(),
            &other.tips.values().copied().collect::<Vec<_>>(),
            |&l, &r| near(place.point(l), r),
        )? {
            return Ok(false);
        }
        same_set(a.edges.as_slice(), b.edges.as_slice(), |l, r| {
            let start = place.point(a.corners[l.from]);
            let end = place.point(a.corners[l.to]);
            let same = near(start, b.corners[r.from]) && near(end, b.corners[r.to]);
            if !(same || near(start, b.corners[r.to]) && near(end, b.corners[r.from])) {
                return false;
            }
            match (&l.curve, &r.curve) {
                (EdgeCurve::Line, EdgeCurve::Line) => true,
                (EdgeCurve::Spline(x), EdgeCurve::Spline(y)) => {
                    let reverse = (!same) ^ l.reversed ^ r.reversed;
                    let reversed;
                    let x = if reverse {
                        reversed = x.reversed();
                        &reversed
                    } else {
                        x
                    };
                    x.degree() == y.degree()
                        && same_numbers(x.knot_row(), y.knot_row())
                        && same_numbers(x.weights(), y.weights())
                        && x.controls()
                            .iter()
                            .zip(y.controls())
                            .all(|(&p, &q)| near(place.point(p), q))
                }
                (
                    EdgeCurve::Ellipse { center, x, y },
                    EdgeCurve::Ellipse {
                        center: c,
                        x: u,
                        y: v,
                    },
                ) => {
                    let x = place.map().vector(*x);
                    let y = place.map().vector(*y);
                    let normal = x.cross(y).unit();
                    let axis = u.cross(*v).unit();
                    let reverse = (!same) ^ l.reversed ^ r.reversed;
                    near(place.point(*center), *c)
                        && (x.len() - u.len()).abs() < 1e-6
                        && (y.len() - v.len()).abs() < 1e-6
                        && near(normal, if reverse { -axis } else { axis })
                        && ((x.len() - y.len()).abs() < 1e-6 || near(x, *u) || near(x, -*u))
                }
                _ => false,
            }
        })
    }
}

// a different chord subdivision can change volume by the area of the
// boundary times the combined distance of the facets from that boundary
pub(super) fn check_volume(source: &Solid, saved: &Solid, distance: f64) -> Result<()> {
    let delta = (source.volume() - saved.volume()).abs();
    ensure!(
        delta <= source.area() * distance,
        "solid volume changed by {delta} mm³"
    );
    Ok(())
}
