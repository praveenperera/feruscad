//! Rigid motion of recovered boundaries, before choosing the seams

use super::{Body, IgesWriteError};
use feruscad_kernel::{
    EdgeCurve, Placement, ShapeError, ShapeErrorKind, Surface, TrimmedSurface, V3,
};

impl Body {
    // some readers ignore a transformation on the manifold solid itself
    pub(super) fn place(&mut self, place: Placement) -> Result<(), IgesWriteError> {
        if place == Placement::STILL {
            return Ok(());
        }
        let map = place.map();
        let point = |p: &mut V3| -> Result<(), ShapeError> {
            *p = place.point(*p);
            if !p.is_in_reach() {
                return Err(ShapeErrorKind::OutOfReach.into());
            }
            Ok(())
        };
        for p in self.shape.corners.iter_mut() {
            point(p)?;
        }
        for edge in self.shape.edges.iter_mut() {
            match &mut edge.curve {
                EdgeCurve::Line => {}
                EdgeCurve::Spline(s) => *s = s.moved(map)?,
                EdgeCurve::Ellipse { center, x, y }
                | EdgeCurve::Hyperbola { center, x, y }
                | EdgeCurve::Parabola { tip: center, x, y } => {
                    point(center)?;
                    *x = map.vector(*x);
                    *y = map.vector(*y);
                }
            }
        }
        for face in self.shape.faces.iter_mut() {
            match &mut face.surface {
                TrimmedSurface::Spline { spline, .. } => *spline = spline.moved(map)?,
                TrimmedSurface::Plain(s) => match s {
                    Surface::Flat { through, outward } => {
                        point(through)?;
                        *outward = place.direction(*outward);
                    }
                    Surface::Sphere { center, .. } => point(center)?,
                    Surface::Cylinder { axis, .. }
                    | Surface::Cone { axis, .. }
                    | Surface::Torus { axis, .. } => {
                        point(&mut axis.through)?;
                        axis.direction = place.direction(axis.direction);
                    }
                    _ => return Err(IgesWriteError::Boundary),
                },
            }
        }
        for frame in self.frames.values_mut() {
            frame.x = map.vector(frame.x);
            frame.z = map.vector(frame.z);
        }
        Ok(())
    }
}
