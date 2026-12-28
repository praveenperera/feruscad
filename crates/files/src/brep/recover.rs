//! Bodies with nothing but exact faces, for the formats that take no facets in place of a round one

use std::collections::HashMap;

use feruscad_kernel::{
    Color, CornerNumber, Direction, EdgeCurve, EdgeUse, FaceNumber, Painted, PointId, Solid,
    Surface, Table, TrimmedBody, TrimmedEdge, TrimmedFace, TrimmedSurface,
};

use super::{
    ConeSeams, ExactBody, ExactError, FaceError, FlatBody, Frame, PatchExport, RoundFaces, Rounds,
    steps_of,
};

/// A closed body whose faces are all exact, with shared edges between them
#[derive(Clone)]
pub(crate) struct Body {
    pub(crate) shape: TrimmedBody,
    pub(crate) colors: Table<FaceNumber, Option<Color>>,
    /// The faces around the outside, and then those around each hollow
    pub(crate) shells: Vec<Vec<FaceNumber>>,
    /// Where the poles and the seam of each trimmed ball go
    pub(crate) frames: HashMap<FaceNumber, Frame>,
    /// The largest deviation of a spline from the surface that it stands for, in mm
    pub(crate) fit: f64,
}

/// The color of each face. The bodies of a solid keep the numbers of its faces
pub(crate) fn face_colors(paint: &Painted) -> Table<FaceNumber, Option<Color>> {
    let solid = paint.solid();
    let mut colors = Table::filled(solid.face_count(), None);
    let shown = paint.triangle_colors();
    for (triangle, &face) in solid.face_numbers().numbered() {
        colors[face] = shown[triangle];
    }
    colors
}

/// Every separate body of a part, or the reason why one of them has a face that is not exact
pub(crate) fn bodies(paint: &Painted) -> Result<Vec<Body>, ExactError> {
    let colors = face_colors(paint);
    paint
        .solid()
        .bodies()
        .map_err(FaceError::from)?
        .iter()
        .map(|s| recover(s, &colors))
        .collect()
}

fn recover(solid: &Solid, colors: &Table<FaceNumber, Option<Color>>) -> Result<Body, ExactError> {
    if solid
        .face_numbers()
        .iter()
        .any(|&f| matches!(solid.surface(f), Some(Surface::Unknown { .. })))
    {
        return Err(ExactError::UnknownSurface);
    }
    // the flat check also detects vanishing walls, even for a round body
    let flat = FlatBody::of(solid, colors)?;
    let rounds = Rounds::recover(solid, colors, RoundFaces::Exact, ConeSeams::Deferred)?;
    let exact = match rounds {
        Rounds::Exact(exact) => *exact,
        Rounds::Facets { count: 0, .. } => return planar(flat),
        Rounds::Facets { outcomes, .. } => return Err(faceted(outcomes)),
    };
    let ExactBody {
        body,
        colors,
        shells,
        spheres,
        curved,
        outcomes,
        ..
    } = exact;
    if curved.facets != 0 {
        return Err(faceted(outcomes));
    }
    let frames = spheres
        .into_iter()
        .map(|(face, trim)| (face, trim.frame()))
        .collect();
    let fit = outcomes
        .iter()
        .filter_map(|p| match p {
            PatchExport::Smooth { max_error } => Some(*max_error),
            _ => None,
        })
        .fold(0.0, f64::max);
    Ok(Body {
        shape: body,
        colors,
        shells,
        frames,
        fit,
    })
}

fn faceted(outcomes: Vec<PatchExport>) -> ExactError {
    ExactError::Facets(
        outcomes
            .into_iter()
            .filter_map(|p| match p {
                PatchExport::Faceted { reason } => Some(reason),
                _ => None,
            })
            .collect(),
    )
}

fn planar(flat: FlatBody) -> Result<Body, ExactError> {
    let mut shape = TrimmedBody::default();
    let mut colors = Table::new();
    let mut corners = Table::<PointId, Option<CornerNumber>>::filled(flat.points.len(), None);
    let mut edges = HashMap::new();
    let mut shells = Vec::new();
    for shell in std::iter::once(flat.outside).chain(flat.hollows) {
        let mut faces = Vec::with_capacity(shell.len());
        for face in shell {
            let through = face.at.place(&flat.points);
            let outward = Direction::new(face.outward).map_err(|_| ExactError::Boundary)?;
            let outlines = std::iter::once(face.outline)
                .chain(face.holes)
                .map(|walk| {
                    steps_of(&walk)
                        .map(|(a, b)| {
                            let [from, to] = [a, b].map(|p| {
                                *corners[p]
                                    .get_or_insert_with(|| shape.corners.push(flat.points[p]))
                            });
                            let edge = *edges.entry((a.min(b), a.max(b))).or_insert_with(|| {
                                shape.edges.push(TrimmedEdge {
                                    from,
                                    to,
                                    curve: EdgeCurve::Line,
                                    reversed: false,
                                })
                            });
                            EdgeUse {
                                edge,
                                forward: shape.edges[edge].from == from,
                            }
                        })
                        .collect()
                })
                .collect();
            faces.push(shape.faces.push(TrimmedFace {
                surface: TrimmedSurface::Plain(Surface::Flat { through, outward }),
                outlines,
                is_open_side: false,
            }));
            colors.push(face.color);
        }
        shells.push(faces);
    }
    Ok(Body {
        shape,
        colors,
        shells,
        frames: HashMap::new(),
        fit: 0.0,
    })
}
