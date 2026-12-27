//! The checked surfaces and flat shells shared by the two solid writers

use std::collections::HashMap;

use feruscad_kernel::{
    Color, CornerNumber, Direction, EdgeCurve, EdgeUse, FaceNumber, Painted, PointId, Solid,
    Surface, Table, TrimmedBody, TrimmedEdge, TrimmedFace, TrimmedSurface,
};

use super::exact::{ExactBody, Rounds, SphereTrim};
use super::flat::{Anchor, FlatBody, axes, steps_of};
use super::{PatchExport, RoundFaces, StepWriteError};
use crate::iges::{Body, Frame, IgesWriteError};

pub(crate) fn bodies(paint: &Painted) -> Result<Vec<Body>, IgesWriteError> {
    let solid = paint.solid();
    let mut colors = Table::filled(solid.face_count(), None);
    let shown = paint.triangle_colors();
    for (triangle, &face) in solid.face_numbers().numbered() {
        colors[face] = shown[triangle];
    }
    solid
        .bodies()
        .map_err(StepWriteError::from)?
        .iter()
        .map(|s| recover(s, &colors))
        .collect()
}

fn recover(
    solid: &Solid,
    colors: &Table<FaceNumber, Option<Color>>,
) -> Result<Body, IgesWriteError> {
    if solid
        .face_numbers()
        .iter()
        .any(|&f| matches!(solid.surface(f), Some(Surface::Unknown { .. })))
    {
        return Err(IgesWriteError::UnknownSurface);
    }
    // the flat check also detects vanishing walls, even for a round body
    let flat = FlatBody::of(solid, colors)?;
    let rounds = Rounds::of(solid, colors, RoundFaces::Exact).map_err(StepWriteError::from)?;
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
    let mut frames: HashMap<_, _> = spheres
        .into_iter()
        .map(|(face, trim)| {
            let frame = match trim {
                SphereTrim::Cap(z) => Frame { x: axes(z).0, z },
                SphereTrim::Seam { x, z, .. } | SphereTrim::Openings { x, z } => Frame { x, z },
            };
            (face, frame)
        })
        .collect();
    for (id, face) in body.faces.numbered() {
        if let TrimmedSurface::Plain(Surface::Sphere {
            center,
            radius,
            hollow,
        }) = face.surface
            && !face.outlines.is_empty()
            && let std::collections::hash_map::Entry::Vacant(slot) = frames.entry(id)
        {
            slot.insert(Frame::trimmed_sphere(&body, face, center, radius, hollow)?);
        }
    }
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

fn faceted(outcomes: Vec<PatchExport>) -> IgesWriteError {
    IgesWriteError::Facets(
        outcomes
            .into_iter()
            .filter_map(|p| match p {
                PatchExport::Faceted { reason } => Some(reason),
                _ => None,
            })
            .collect(),
    )
}

fn planar(flat: FlatBody) -> Result<Body, IgesWriteError> {
    let mut shape = TrimmedBody::default();
    let mut colors = Table::new();
    let mut corners = Table::<PointId, Option<CornerNumber>>::filled(flat.points.len(), None);
    let mut edges = HashMap::new();
    let mut shells = Vec::new();
    for shell in std::iter::once(flat.outside).chain(flat.hollows) {
        let mut faces = Vec::with_capacity(shell.len());
        for face in shell {
            let through = match face.at {
                Anchor::Corner(p) => flat.points[p],
                Anchor::Place(p) => p,
            };
            let outward = Direction::new(face.outward).map_err(|_| IgesWriteError::Boundary)?;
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
