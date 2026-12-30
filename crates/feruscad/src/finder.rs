//! Descriptions of faces, edges and corners

use std::fmt;

use feruscad_kernel::{self as kernel, FaceName};
use feruscad_units::{Angle, Area, Length};

use crate::face::{Corner, Edge, Face};
use crate::parametric::{DimPoint3, EdgeFilter, FaceOrigin};
use crate::place::{Direction, Plane};
use crate::point::Point3;

// None means a predicate cannot be replayed. Never keep just a supported
// prefix or suffix, since that could select additional edges after an edit.
fn narrowed<T>(mut rules: Option<Vec<T>>, rule: T) -> Option<Vec<T>> {
    rules.as_mut()?.push(rule);
    rules
}

macro_rules! finders {
    ($($(#[$doc:meta])* $name:ident($inner:ident, $rule:ty) over $part:ident, $(#[$make_doc:meta])* $make:ident;)+) => {$(
        $(#[$doc])*
        ///
        /// Every call narrows it, so all conditions have to hold. It holds no solid, so a model can
        /// use it at every size
        #[derive(Clone, Debug)]
        pub struct $name(pub(crate) kernel::$inner, pub(crate) Option<Vec<$rule>>);

        impl Default for $name {
            fn default() -> Self {
                Self(kernel::$inner::new(), Some(Vec::new()))
            }
        }

        $(#[$make_doc])*
        pub fn $make() -> $name {
            $name::default()
        }

        impl $name {
            /// What fits at least one of the finders too
            #[must_use]
            pub fn any_of(self, others: impl IntoIterator<Item = Self>) -> Self {
                Self(self.0.any_of(others.into_iter().map(|f| f.0).collect()), None)
            }

            /// What does not fit the other one
            #[must_use]
            pub fn not(self, other: Self) -> Self {
                Self(self.0.not(other.0), None)
            }

            /// What fits both
            #[must_use]
            pub fn and(self, other: Self) -> Self {
                Self(self.0.and(other.0), self.1.zip(other.1).map(|(mut a,b)| {a.extend(b); a}))
            }

            /// What fits this one or the other one
            #[must_use]
            pub fn or(self, other: Self) -> Self {
                Self(self.0.or(other.0), None)
            }

            /// What lies wholly in a box between any two opposite corners
            #[must_use]
            pub fn within(self, a: impl Into<Point3>, b: impl Into<Point3>) -> Self {
                Self(self.0.within(a.into().into(), b.into().into()), None)
            }

            /// Those whose nearest place is this far from a point. A distance of zero finds those
            /// that go through it
            #[must_use]
            pub fn at_distance(self, distance: Length, from: impl Into<Point3>) -> Self {
                let from = from.into();
                Self(self.0.at_distance(distance.in_mm(), from.into()), Self::distance_rules(self.1, distance, from))
            }

            /// Those of a list
            #[must_use]
            pub fn among<'a>(self, list: impl IntoIterator<Item = &'a $part>) -> Self {
                Self(self.0.among(list.into_iter().map($part::kernel)), None)
            }
        }

        /// What it asks for, in words
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }
    )+};
}

finders! {
    /// A description of faces, as `faces().flat().facing(Direction::Z)`
    FaceFinder(FaceFinder, FaceOrigin) over Face,
    /// All faces, to narrow down
    faces;
    /// A description of edges, as `edges().round().with_radius(mm(3.0))`
    EdgeFinder(EdgeFinder, EdgeFilter) over Edge,
    /// All edges, to narrow down
    edges;
    /// A description of corners, as `corners().at((mm(1.0), mm(2.0), mm(3.0)))`
    CornerFinder(VertexFinder, ()) over Corner,
    /// All corners, to narrow down
    corners;
}

impl FaceFinder {
    fn distance_rules(_: Option<Vec<FaceOrigin>>, _: Length, _: Point3) -> Option<Vec<FaceOrigin>> {
        None
    }

    /// Faces in one plane
    #[must_use]
    pub fn flat(self) -> Self {
        Self(self.0.flat(), narrowed(self.1, FaceOrigin::Flat))
    }

    /// Faces that are not flat
    #[must_use]
    pub fn round(self) -> Self {
        Self(self.0.round(), None)
    }

    /// Parts of a cylinder, such as the wall of a hole
    #[must_use]
    pub fn cylinder(self) -> Self {
        Self(self.0.cylinder(), None)
    }

    /// Parts of a cone
    #[must_use]
    pub fn cone(self) -> Self {
        Self(self.0.cone(), None)
    }

    /// Parts of a ball
    #[must_use]
    pub fn sphere(self) -> Self {
        Self(self.0.sphere(), None)
    }

    /// Parts of a ring with a round tube, such as a rounded rim
    #[must_use]
    pub fn torus(self) -> Self {
        Self(self.0.torus(), None)
    }

    /// Pieces of the faces with this name. Several names find the faces that have all of them
    #[must_use]
    pub fn named(self, name: &FaceName) -> Self {
        Self(
            self.0.named(name.clone()),
            narrowed(self.1, FaceOrigin::Named(name.clone())),
        )
    }

    /// Faces that look along a direction
    ///
    /// A round face counts by its mean direction. One that goes all the way around a line and leaves it
    /// free, such as the shoulder of a bottle or a rounded rim, has none and never fits
    #[must_use]
    pub fn facing(self, way: Direction) -> Self {
        self.facing_up_to(way, Angle::ZERO)
    }

    /// Faces that look along a direction, up to an angle off
    #[must_use]
    pub fn facing_up_to(self, way: Direction, off: Angle) -> Self {
        Self(
            self.0.facing(way.0, off.in_degrees()),
            narrowed(self.1, FaceOrigin::Facing(way, off)),
        )
    }

    /// Faces that look along a direction or against it
    #[must_use]
    pub fn along(self, way: Direction) -> Self {
        Self(self.0.in_direction(way.0, 0.0), None)
    }

    /// Flat faces whose direction is exactly this far from another one or its opposite
    #[must_use]
    pub fn at_angle(self, way: Direction, angle: Angle) -> Self {
        Self(self.0.at_angle(way.0, angle.in_degrees()), None)
    }

    /// Faces of this area, up to 0.001 mm2 off
    #[must_use]
    pub fn with_area(self, area: Area) -> Self {
        Self(self.0.with_area(area.in_mm2()), None)
    }

    /// Parts of a cylinder or ball of this radius, up to 0.001 mm off
    #[must_use]
    pub fn with_radius(self, radius: Length) -> Self {
        Self(self.0.with_radius(radius.in_mm()), None)
    }

    /// Faces that lie in a plane, whichever way they look
    #[must_use]
    pub fn on_plane(self, plane: Plane) -> Self {
        Self(self.0.on_plane(plane.0), None)
    }

    /// Faces that share an edge with a face that fits the other finder
    #[must_use]
    pub fn beside(self, other: Self) -> Self {
        Self(self.0.beside(other.0), None)
    }
}

impl EdgeFinder {
    fn distance_rules(
        rules: Option<Vec<EdgeFilter>>,
        distance: Length,
        from: Point3,
    ) -> Option<Vec<EdgeFilter>> {
        if distance == Length::ZERO {
            narrowed(rules, EdgeFilter::At(Box::new(from.into())))
        } else {
            None
        }
    }

    /// Edges that pass through a point.
    #[must_use]
    pub fn at(self, point: impl Into<Point3>) -> Self {
        self.at_distance(Length::ZERO, point)
    }

    /// Edges through a point whose coordinates can be formulas.
    #[must_use]
    pub fn at_dim(self, point: impl Into<DimPoint3>) -> Self {
        let point = point.into();
        Self(
            self.0.at_distance(0., point.value().into()),
            narrowed(self.1, EdgeFilter::At(Box::new(point))),
        )
    }

    /// Straight edges
    #[must_use]
    pub fn straight(self) -> Self {
        Self(self.0.straight(), narrowed(self.1, EdgeFilter::Straight))
    }

    /// Circles and parts of circles
    #[must_use]
    pub fn round(self) -> Self {
        Self(self.0.round(), None)
    }

    /// Edges that are neither straight nor part of a circle
    #[must_use]
    pub fn curved(self) -> Self {
        Self(self.0.curved(), narrowed(self.1, EdgeFilter::Curved))
    }

    /// Edges without ends, such as the rim of a cylinder
    #[must_use]
    pub fn closed(self) -> Self {
        Self(self.0.closed(), None)
    }

    /// Edges that stick out, as on a box
    #[must_use]
    pub fn convex(self) -> Self {
        Self(self.0.convex(), narrowed(self.1, EdgeFilter::Convex))
    }

    /// Inner edges, as between a wall and a floor
    #[must_use]
    pub fn concave(self) -> Self {
        Self(self.0.concave(), narrowed(self.1, EdgeFilter::Concave))
    }

    /// Edges that run along a direction or against it, measured at half their length
    #[must_use]
    pub fn along(self, way: Direction) -> Self {
        Self(
            self.0.in_direction(way.0, 0.0),
            narrowed(self.1, EdgeFilter::Along(way)),
        )
    }

    /// Edges at exactly this angle to a direction or its opposite, measured at half their length
    #[must_use]
    pub fn at_angle(self, way: Direction, angle: Angle) -> Self {
        Self(self.0.at_angle(way.0, angle.in_degrees()), None)
    }

    /// Edges of this length, up to 0.001 mm off
    #[must_use]
    pub fn with_length(self, length: Length) -> Self {
        Self(self.0.with_length(length.in_mm()), None)
    }

    /// Parts of a circle with this radius, up to 0.001 mm off
    #[must_use]
    pub fn with_radius(self, radius: Length) -> Self {
        Self(self.0.with_radius(radius.in_mm()), None)
    }

    /// Edges where the angle through the material lies between two angles, both included
    #[must_use]
    pub fn with_angle(self, from: Angle, to: Angle) -> Self {
        Self(self.0.with_angle(from.in_degrees(), to.in_degrees()), None)
    }

    /// Edges that lie in a plane
    #[must_use]
    pub fn on_plane(self, plane: Plane) -> Self {
        Self(self.0.on_plane(plane.0), None)
    }

    /// Edges of a face that fits
    #[must_use]
    pub fn beside(self, face: FaceFinder) -> Self {
        Self(self.0.beside(face.0), None)
    }

    /// Edges with a face that fits `one` on one side and a face that fits `other` on the other side
    #[must_use]
    pub fn between(self, one: FaceFinder, other: FaceFinder) -> Self {
        Self(self.0.between(one.0, other.0), None)
    }
}

impl CornerFinder {
    fn distance_rules(_: Option<Vec<()>>, _: Length, _: Point3) -> Option<Vec<()>> {
        None
    }

    /// The corner at a place, up to 0.0001 mm off
    #[must_use]
    pub fn at(self, place: impl Into<Point3>) -> Self {
        Self(self.0.at(place.into().into()), None)
    }

    /// Corners of a face that fits
    #[must_use]
    pub fn beside(self, face: FaceFinder) -> Self {
        Self(self.0.beside(face.0), None)
    }
}

/// Which part comes first
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Order {
    /// The largest area or length
    Largest,
    /// The smallest area or length
    Smallest,
    /// The center farthest along a direction. `Farthest(Direction::Z)` gives the highest
    Farthest(Direction),
    /// The nearest to a point
    Nearest(Point3),
}

impl Order {
    pub(crate) fn kernel(self) -> kernel::FinderOrder {
        match self {
            Self::Largest => kernel::FinderOrder::Largest,
            Self::Smallest => kernel::FinderOrder::Smallest,
            Self::Farthest(way) => kernel::FinderOrder::Farthest(way.0),
            Self::Nearest(place) => kernel::FinderOrder::Nearest(place.into()),
        }
    }
}
