//! The shapes that a history starts from

use std::sync::Arc;

use feruscad_kernel::{
    Affine, Affine2, Axis, Bounds, Direction, Drawing, Loop, Path, Placement, Plane, Profile,
    RectanglePosition, ShapeError, V3, v2, v3,
};

use super::Similarity;

/// A ready-made shape at its place
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Primitive {
    /// What it is
    pub kind: PrimitiveKind,
    /// Takes the shape from where its kind puts it to where it goes
    pub place: Placement,
}

/// The kinds of ready-made shapes with their sizes in mm
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PrimitiveKind {
    /// A box with its lowest corner in the origin
    Block {
        /// Its size along x, y and z
        size: V3,
    },
    /// It stands on the origin and goes up
    Cylinder {
        /// Its radius
        radius: f64,
        /// How high it is
        height: f64,
    },
    /// It stands on the origin and goes up. One of the radii may be zero
    Cone {
        /// The radius below
        bottom: f64,
        /// The radius above
        top: f64,
        /// How high it is
        height: f64,
    },
    /// Around the origin
    Ball {
        /// Its radius
        radius: f64,
    },
    /// It lies flat around the origin
    Ring {
        /// The radius of the middle line
        ring: f64,
        /// The radius of the tube
        tube: f64,
    },
}

impl PrimitiveKind {
    /// The same shape so many times as large
    fn scaled(self, times: f64) -> Self {
        match self {
            Self::Block { size } => Self::Block { size: size * times },
            Self::Cylinder { radius, height } => Self::Cylinder {
                radius: radius * times,
                height: height * times,
            },
            Self::Cone {
                bottom,
                top,
                height,
            } => Self::Cone {
                bottom: bottom * times,
                top: top * times,
                height: height * times,
            },
            Self::Ball { radius } => Self::Ball {
                radius: radius * times,
            },
            Self::Ring { ring, tube } => Self::Ring {
                ring: ring * times,
                tube: tube * times,
            },
        }
    }

    /// The y of the plane that mirrors the shape onto itself
    fn middle(self) -> f64 {
        match self {
            Self::Block { size } => size.y / 2.0,
            Self::Cylinder { .. } | Self::Cone { .. } | Self::Ball { .. } | Self::Ring { .. } => {
                0.0
            }
        }
    }
}

impl Primitive {
    /// The same shape after a move. None out of reach
    pub fn moved(self, by: Similarity) -> Option<Self> {
        let map = self.place.map().then(by.map());
        let even = 1.0 / by.scale();
        let (mut y, mut origin) = (map.y * even, map.origin);
        if by.mirrors() {
            // each kind is its own mirror image, so the mirror only turns the frame around
            origin = origin + map.y * (2.0 * self.kind.middle());
            y = -y;
        }
        let place = Placement::new(Affine {
            x: map.x * even,
            y,
            z: map.z * even,
            origin,
        });
        Some(Self {
            kind: self.kind.scaled(by.scale()),
            place: place.ok()?,
        })
    }

    /// The outline of a round or rectangular bar that is the same shape, with its plane and height.
    /// None for a shape that is no prism
    pub fn as_prism(self) -> Option<Prism> {
        let (outline, height) = match self.kind {
            PrimitiveKind::Block { size } => {
                let corner = RectanglePosition::Corner(v2(0.0, 0.0));
                (Loop::rectangle(size.x, size.y, corner), size.z)
            }
            PrimitiveKind::Cylinder { radius, height } => (Loop::circle(radius), height),
            PrimitiveKind::Cone { .. }
            | PrimitiveKind::Ball { .. }
            | PrimitiveKind::Ring { .. } => {
                return None;
            }
        };
        let profile = Profile::new(outline.ok()?).ok()?;
        let Affine { x, z, origin, .. } = self.place.map();
        let plane = Plane::new(origin, Direction::new(x).ok()?, Direction::new(z).ok()?);
        Some(Prism {
            drawing: Arc::new(profile.into()),
            plane: plane.ok()?,
            height,
        })
    }
}

impl Primitive {
    /// The half section of a cone, a ball or a ring, which turns around its middle line. None for a
    /// box, and for a cylinder, which is better a prism
    pub fn as_turned(self) -> Option<Turned> {
        let origin = v2(0.0, 0.0);
        let outline = match self.kind {
            PrimitiveKind::Block { .. } | PrimitiveKind::Cylinder { .. } => return None,
            PrimitiveKind::Cone {
                bottom,
                top,
                height,
            } => {
                let mut corners = vec![origin];
                corners.extend((bottom > 0.0).then_some(v2(bottom, 0.0)));
                corners.extend((top > 0.0).then_some(v2(top, height)));
                corners.push(v2(0.0, height));
                Loop::polygon(&corners)
            }
            PrimitiveKind::Ball { radius } => {
                let half = || {
                    let mut path = Path::start(v2(0.0, -radius))?;
                    path.arc_through(v2(radius, 0.0), v2(0.0, radius))?;
                    path.close()
                };
                half()
            }
            PrimitiveKind::Ring { ring, tube } => {
                Loop::circle(tube).and_then(|own| own.moved(Affine2::shift(ring, 0.0)))
            }
        };
        let profile = Profile::new(outline.ok()?).ok()?;
        let Affine { x, y, z, origin } = self.place.map();
        let up = Direction::new(z).ok()?;
        let plane = Plane::new(
            origin,
            Direction::new(x).ok()?,
            Direction::new(y * -1.0).ok()?,
        );
        Some(Turned {
            drawing: Arc::new(profile.into()),
            plane: plane.ok()?,
            axis: Axis {
                through: origin,
                direction: up,
            },
            degrees: 360.0,
        })
    }
}

/// A drawing pushed along the normal of its plane
#[derive(Clone, Debug, PartialEq)]
pub struct Prism {
    /// The outline
    pub drawing: Arc<Drawing>,
    /// Where it lies
    pub plane: Plane,
    /// How far it goes along the normal in mm, or against it below zero
    pub height: f64,
}

/// The drawing on a plane that a move takes along
fn carried(
    drawing: &Arc<Drawing>,
    plane: Plane,
    by: Similarity,
) -> Result<(Arc<Drawing>, Plane), ShapeError> {
    let plane = plane.moved(by.map())?;
    let (scale, mirrors) = (by.scale(), by.mirrors());
    if scale == 1.0 && !mirrors {
        return Ok((Arc::clone(drawing), plane));
    }
    // the plane never mirrors a drawing, so the drawing does it itself
    let y = if mirrors { -scale } else { scale };
    Ok((Arc::new(drawing.moved(Affine2::scale(scale, y))?), plane))
}

impl Prism {
    /// The same prism after a move
    pub fn moved(&self, by: Similarity) -> Result<Self, ShapeError> {
        let (drawing, plane) = carried(&self.drawing, self.plane, by)?;
        Ok(Self {
            drawing,
            plane,
            height: self.height * by.scale(),
        })
    }

    /// The heights over its plane where it starts and ends, the lower one first
    pub fn span(&self) -> [f64; 2] {
        [self.height.min(0.0), self.height.max(0.0)]
    }

    /// Whether it starts before all of some places and ends behind them, seen along its way
    pub fn passes(&self, places: &[V3]) -> bool {
        let up = self.plane.normal().vector();
        let [low, high] = self.span();
        places.iter().all(|&p| {
            let at = (p - self.plane.origin()).dot(up);
            low <= at && at <= high
        })
    }
}

/// A drawing turned around an axis in its plane
#[derive(Clone, Debug, PartialEq)]
pub struct Turned {
    /// The outline, on one side of the axis
    pub drawing: Arc<Drawing>,
    /// Where it lies
    pub plane: Plane,
    /// The line that it turns around
    pub axis: Axis,
    /// How far it turns, up to 360. Counterclockwise seen from the tip of the axis
    pub degrees: f64,
}

impl Turned {
    /// The same shape after a move
    pub fn moved(&self, by: Similarity) -> Result<Self, ShapeError> {
        let (drawing, plane) = carried(&self.drawing, self.plane, by)?;
        let way = by.map().vector(self.axis.direction.vector());
        // a mirror turns counterclockwise into clockwise, which the other tip of the axis undoes
        let way = if by.mirrors() { -way } else { way };
        Ok(Self {
            drawing,
            plane,
            axis: Axis {
                through: by.map().point(self.axis.through),
                direction: Direction::new(way)?,
            },
            degrees: self.degrees,
        })
    }

    /// The same shape on a plane whose y runs along the axis, with the origin on it
    ///
    /// A sketch then turns around its own y axis, and nothing else has to say where the axis is
    pub fn upright(&self) -> Result<Self, ShapeError> {
        let (up, out) = (self.axis.direction, self.plane.normal());
        let right = Direction::new(up.vector().cross(out.vector()))?;
        let plane = Plane::new(self.axis.through, right, out)?;
        let along = |way: Direction| {
            let way = way.vector();
            v2(way.dot(right.vector()), way.dot(up.vector()))
        };
        let map = Affine2 {
            x: along(self.plane.x()),
            y: along(self.plane.y()),
            origin: plane.to_local(self.plane.origin()),
        };
        Ok(Self {
            drawing: Arc::new(self.drawing.moved(map)?),
            plane,
            ..self.clone()
        })
    }
}

/// The eight corners of a box
pub(crate) fn corners_of(room: Bounds) -> [V3; 8] {
    let pick = |i: usize, bit: usize, low: f64, high: f64| {
        if i & bit == 0 { low } else { high }
    };
    std::array::from_fn(|i| {
        v3(
            pick(i, 1, room.low.x, room.high.x),
            pick(i, 2, room.low.y, room.high.y),
            pick(i, 4, room.low.z, room.high.z),
        )
    })
}
