//! The parameter seam of a sphere between two circular openings

use std::collections::HashSet;

use feruscad_kernel::{
    CornerNumber, EdgeCurve, EdgeNumber, EdgeUse, FaceNumber, Surface, TrimmedBody, TrimmedEdge,
    TrimmedSurface, V3,
};

use super::EXACT;
use crate::brep::{Frame, axes};

/// Where the poles and the seam of a sphere lie
pub(crate) enum SphereTrim {
    /// One opening around a pole
    Cap(V3),
    /// A frame with both poles clear of the trim and no explicit meridian
    Openings(Frame),
    /// A meridian that is an edge of the face, from rim to rim or from the free pole to the rim of
    /// the wide opening
    Seam { edge: EdgeNumber, frame: Frame },
}

struct Rim {
    center: V3,
    normal: V3,
    radius: f64,
    corner: CornerNumber,
    around: EdgeUse,
}

impl Rim {
    fn of(body: &TrimmedBody, outline: &[EdgeUse], hollow: bool) -> Option<Self> {
        let &[around] = outline else { return None };
        let edge = &body.edges[around.edge];
        let EdgeCurve::Ellipse { center, x, y } = edge.curve else {
            return None;
        };
        if edge.from != edge.to || (x.len() - y.len()).abs() > EXACT {
            return None;
        }
        Some(Self {
            center,
            // the wire points around the retained surface, even at the equator or when both
            // rim centers lie in the same hemisphere. Point into the missing side of the sphere
            normal: if around.forward == hollow {
                x.cross(y)
            } else {
                y.cross(x)
            }
            .unit(),
            radius: x.len(),
            corner: edge.from,
            around,
        })
    }

    /// How far the opening is from the center of the ball, or less than 0 for more than half a ball
    fn depth(&self, center: V3) -> f64 {
        self.normal.dot(self.center - center)
    }

    /// Whether the rim is at most 45 degrees from the axis of the opening
    ///
    /// A pole or a seam at a right angle to the axis is then as far from the rim. A CAD program still
    /// cuts well at 53 degrees, and no longer at 66
    fn is_narrow(&self, center: V3) -> bool {
        self.depth(center) >= self.radius
    }
}

impl SphereTrim {
    /// Where the poles and the start of the seam go
    pub(crate) fn frame(&self) -> Frame {
        match *self {
            Self::Cap(z) => Frame::around(z),
            Self::Openings(frame) | Self::Seam { frame, .. } => frame,
        }
    }

    /// Keep the poles away from the trim curves and the seam inside the face
    ///
    /// Openings on nearly opposite sides hold a pole each. Two narrow ones with a sharper bend lie on
    /// the equator. A wide one next to another holds one pole, and the other pole is in the face
    pub(super) fn fit(
        body: &mut TrimmedBody,
        f: FaceNumber,
        fixed: &mut HashSet<CornerNumber>,
    ) -> Option<Self> {
        let face = &body.faces[f];
        let TrimmedSurface::Plain(Surface::Sphere {
            center,
            radius,
            hollow,
        }) = face.surface
        else {
            return None;
        };
        if let [only] = face.outlines.as_slice() {
            return Some(Self::Cap(Rim::of(body, only, hollow)?.normal));
        }
        let [first, second] = face.outlines.as_slice() else {
            return None;
        };
        let south = Rim::of(body, first, hollow)?;
        let north = Rim::of(body, second, hollow)?;
        let z = (north.normal - south.normal).unit();
        let offset = z.cross(north.normal).len() * radius;
        // longitude becomes ill-conditioned near a pole. Keep the pole in the inner
        // three quarters of each opening, measured in its circular projection
        if offset > 0.75 * south.radius.min(north.radius) {
            return Some(if south.is_narrow(center) && north.is_narrow(center) {
                // the seam is on the far side of the ball
                Self::Openings(Frame {
                    z: south.normal.cross(north.normal).unit(),
                    x: -(north.normal + south.normal).unit(),
                })
            } else if south.depth(center) < north.depth(center) {
                Self::around_wide(body, f, fixed, (center, radius), [&south, &north])
            } else {
                Self::around_wide(body, f, fixed, (center, radius), [&north, &south])
            });
        }
        // two intersecting balls can share a rim. Its vertex must stay on the first seam
        if fixed.contains(&south.corner) || fixed.contains(&north.corner) || z.len() == 0.0 {
            return None;
        }
        // use the plane through both rim centers, or any meridian for coaxial rims
        let x = if offset <= EXACT {
            axes(z).0
        } else {
            z.cross(north.normal).cross(z).unit()
        };
        let y = z.cross(x);
        fixed.extend([south.corner, north.corner]);
        body.corners[south.corner] = south.center + south.normal.cross(y).unit() * south.radius;
        body.corners[north.corner] = north.center + y.cross(north.normal).unit() * north.radius;
        let edge = body.edges.push(TrimmedEdge {
            from: south.corner,
            to: north.corner,
            curve: EdgeCurve::Ellipse {
                center,
                x: x * radius,
                y: z * radius,
            },
            reversed: false,
        });
        let up = EdgeUse {
            edge,
            forward: true,
        };
        body.faces[f].outlines = vec![vec![south.around, up, north.around, up.turned()]];
        let frame = Frame { x, z };
        Some(Self::Seam { edge, frame })
    }

    /// One pole on the axis of the wide opening, and the seam behind the small one
    ///
    /// The other pole is clear of the small opening. Its angle from the axis of that opening is `b`,
    /// and sin(b / 2) > 0.75 sin(a) in `fit`, where a <= 90 degrees is the angle of the opening from
    /// axis to rim. As 0.75 sin(a) = 1.5 cos(a / 2) sin(a / 2) > sin(a / 2), b is larger than a
    fn around_wide(
        body: &mut TrimmedBody,
        f: FaceNumber,
        fixed: &mut HashSet<CornerNumber>,
        (center, radius): (V3, f64),
        [wide, small]: [&Rim; 2],
    ) -> Self {
        let z = wide.normal;
        let x = z.cross(z.cross(small.normal)).unit();
        let frame = Frame { x, z };
        // a vertex on the rim of another ball can have its own seam already
        if !fixed.insert(wide.corner) {
            return Self::Openings(frame);
        }
        body.corners[wide.corner] = wide.center + x * wide.radius;
        // a program that finds no seam up to the free pole makes one of its own that is only close to
        // the sphere, and cuts near that pole fail
        let edge = body.edges.push(TrimmedEdge {
            from: body.corners.push(center - z * radius),
            to: wide.corner,
            curve: EdgeCurve::Ellipse {
                center,
                x: x * radius,
                y: z * radius,
            },
            reversed: false,
        });
        let up = EdgeUse {
            edge,
            forward: true,
        };
        body.faces[f].outlines = vec![vec![wide.around, up.turned(), up], vec![small.around]];
        Self::Seam { edge, frame }
    }
}
