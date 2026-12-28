//! Finding the apex and cutting a seam through a conical face

use std::f64::consts::{PI, TAU};

use feruscad_kernel::{
    Axis, CornerNumber, EdgeCurve, EdgeNumber, EdgeUse, FaceNumber, Tolerance, TrimmedBody, V3,
};

use super::{Boundary, Frame, IgesWriteError, edge};
use crate::brep::{CLEAR, Meridian, is_pinned, places_around, winding};

// insert a corner in both uses of the same rim, including the neighboring face
fn split_rim(b: &mut TrimmedBody, id: EdgeNumber, point: V3) -> CornerNumber {
    let corner = b.corners.push(point);
    let mut tail = b.edges[id].clone();
    b.edges[id].to = corner;
    tail.from = corner;
    let edge = b.edges.push(tail);
    for face in b.faces.iter_mut() {
        for wire in &mut face.outlines {
            for i in (0..wire.len()).rev() {
                let u = wire[i];
                if u.edge == id {
                    wire.insert(i + usize::from(u.forward), EdgeUse { edge, ..u });
                }
            }
        }
    }
    corner
}

// in the plane normal to the axis, a cone with its apex inside the face has
// one winding rim. A frustum has two opposite turns and side openings have none
pub(super) fn cone_tip(
    b: &mut TrimmedBody,
    face: FaceNumber,
    axis: Axis,
    hollow: bool,
) -> Result<Option<(Frame, Boundary)>, IgesWriteError> {
    let z = axis.direction.vector();
    let tip = axis.through;
    let outlines = &b.faces[face].outlines;
    let mut paths = Vec::with_capacity(outlines.len());
    let mut rim = None;
    let mut total = 0.0;
    let tolerance = Tolerance::new(CLEAR, 2.0)?;
    for (i, wire) in outlines.iter().enumerate() {
        let mut path = Vec::new();
        for u in wire {
            let edge = &b.edges[u.edge];
            // an existing corner at the apex already bounds a partial cone
            if [edge.from, edge.to]
                .iter()
                .any(|&c| b.corners[c].distance_to(tip) <= 1e-7)
            {
                return Ok(None);
            }
            let mut points = edge
                .places(&b.corners, tolerance)
                .map_err(|_| IgesWriteError::Boundary)?;
            if !u.forward {
                points.reverse();
            }
            points.pop();
            path.extend(points);
        }
        let first = *path.first().ok_or(IgesWriteError::Boundary)?;
        path.push(first);
        let turn = winding(axis, &path);
        if turn.abs() > PI {
            rim = Some(i);
        }
        total += turn;
        paths.push(path);
    }
    if total.abs() < 1e-6 {
        return Ok(None);
    }
    if (total.abs() - TAU).abs() > 1e-6 || (total > 0.) != hollow {
        return Err(IgesWriteError::Boundary);
    }
    let rim = rim.ok_or(IgesWriteError::Boundary)?;
    let corner = seam_corner(b, face, axis, rim, &paths, tolerance)?;
    let wire = &mut b.faces[face].outlines[rim];
    if hollow {
        wire.reverse();
        for u in &mut *wire {
            *u = u.turned();
        }
    }
    let index = wire
        .iter()
        .position(|u| {
            let e = &b.edges[u.edge];
            (if u.forward { e.from } else { e.to }) == corner
        })
        .ok_or(IgesWriteError::Boundary)?;
    wire.rotate_left(index);
    let x = Meridian::through(axis, b.corners[corner]).out;
    let pole = b.corners.push(tip);
    let seam = edge(b, pole, corner, EdgeCurve::Line);
    Ok(Some((Frame { x, z }, Boundary::Tip { rim, pole, seam })))
}

fn seam_corner(
    b: &mut TrimmedBody,
    face: FaceNumber,
    axis: Axis,
    rim: usize,
    paths: &[Vec<V3>],
    tolerance: Tolerance,
) -> Result<CornerNumber, IgesWriteError> {
    let wire = &b.faces[face].outlines[rim];
    // choose a meridian that crosses no other border, including side holes
    let clear = |point: V3, movable: bool| {
        let seam = Meridian::through(axis, point);
        paths.iter().enumerate().all(|(i, path)| {
            if movable && i == rim {
                return true;
            }
            path.windows(2).all(|p| {
                let line = [p[0], p[1]];
                if i != rim {
                    return seam.is_clear_of(line, CLEAR);
                }
                // the rim itself touches the seam at its own corner, but must not run along it
                seam.is_clear_of(line, 1e-9)
                    || line.contains(&point) && line.iter().any(|&p| seam.side(p).abs() > 1e-9)
            })
        })
    };
    if let Some(corner) = wire
        .iter()
        .map(|u| b.edges[u.edge].from)
        .find(|&c| clear(b.corners[c], false))
    {
        return Ok(corner);
    }
    if let [u] = wire.as_slice()
        && let EdgeCurve::Ellipse { center, x, y } = b.edges[u.edge].curve
    {
        let corner = b.edges[u.edge].from;
        if is_pinned(b, u.edge) {
            return Err(IgesWriteError::Boundary);
        }
        let point = places_around(center, x, y)
            .find(|&p| clear(p, true))
            .ok_or(IgesWriteError::Boundary)?;
        b.corners[corner] = point;
        return Ok(corner);
    }
    // a slot can hide every corner. Interior samples of a circular or
    // elliptical arc lie on the exact curve and can serve as a new vertex
    let (id, point) = wire
        .iter()
        .find_map(|u| {
            let e = &b.edges[u.edge];
            if !matches!(e.curve, EdgeCurve::Ellipse { .. }) {
                return None;
            }
            let samples = e.places(&b.corners, tolerance).ok()?;
            let n = samples.len() - 1;
            [n / 2, n / 4, 3 * n / 4]
                .into_iter()
                .filter(|&i| i > 0 && i < n)
                .map(|i| samples[i])
                .find(|&p| clear(p, false))
                .map(|p| (u.edge, p))
        })
        .ok_or(IgesWriteError::Boundary)?;
    Ok(split_rim(b, id, point))
}
