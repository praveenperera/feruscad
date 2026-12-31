//! Shapes given by distances instead of triangles, and the lattices that fill a part

use std::sync::Arc;

use feruscad_files::parametric::freeform_topo::ImplicitNode;
use feruscad_kernel::{self as kernel, FieldError, LatticeSurface, PathEnds, V3, v3};
use feruscad_units::Length;

use crate::digest::{Digest, Digested, Digester};
use crate::fault::{Fault, FaultCode, Result};
use crate::field::{InGridStep, Sampling};
use crate::operation::Source;
use crate::parametric::Recorded;
use crate::parametric::freeform_topo::{ImplicitRecipe, Inputs, shape as leaf};
use crate::place::{Axis, Move, Plane};
use crate::point::Point3;
use crate::solid::Solid;

/// A shape given by the distance to its surface
///
/// Such shapes join with round seams, grow, repeat without end and change from place to place. None
/// has triangles until [`Implicit::to_solid`] or [`Solid::infilled`] puts it on a grid. Each is
/// centered on the origin unless it says otherwise
#[derive(Clone, Debug)]
pub struct Implicit(
    pub(crate) kernel::Implicit,
    Digest,
    pub(crate) Option<ConstantLattice>,
    pub(crate) Arc<ImplicitRecipe>,
);

#[derive(Clone, Copy, Debug)]
pub(crate) struct ConstantLattice {
    pub surface: LatticeSurface,
    pub period: Length,
    pub wall: Length,
}

impl Digested for Implicit {
    fn digest_into(&self, d: &mut Digester) {
        self.1.digest_into(d);
    }
}

impl Digested for Graded {
    fn digest_into(&self, d: &mut Digester) {
        let ramp = match &self.0 {
            Grade::Level(length) => {
                d.text("level");
                return length.digest_into(d);
            }
            Grade::Along(axis, ramp) => {
                d.text("along");
                axis.digest_into(d);
                ramp
            }
            Grade::Around(axis, ramp) => {
                d.text("around");
                axis.digest_into(d);
                ramp
            }
            Grade::From { shape, ramp } => {
                d.text("from");
                shape.digest_into(d);
                ramp
            }
        };
        let Ramp {
            from,
            to,
            first,
            last,
        } = ramp;
        d.all(&[from, to, first, last]);
    }
}

/// A length that may change from place to place, such as a wall that gets thicker toward the bottom
///
/// A [`Length`] is the same everywhere
#[derive(Clone, Debug)]
pub struct Graded(pub(crate) Grade);

#[derive(Clone, Debug)]
pub(crate) enum Grade {
    Level(Length),
    Along(Axis, Ramp),
    Around(Axis, Ramp),
    From { shape: Implicit, ramp: Ramp },
}

/// A straight change from `first` at the distance `from` to `last` at the distance `to`, level
/// outside of them
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ramp {
    /// Where the change begins
    pub from: Length,
    /// Where it ends
    pub to: Length,
    /// The length up to `from`
    pub first: Length,
    /// The length beyond `to`
    pub last: Length,
}

impl From<Ramp> for kernel::Ramp {
    fn from(r: Ramp) -> Self {
        Self {
            from: r.from.in_mm(),
            to: r.to.in_mm(),
            first: r.first.in_mm(),
            last: r.last.in_mm(),
        }
    }
}

impl From<Length> for Graded {
    fn from(everywhere: Length) -> Self {
        Self(Grade::Level(everywhere))
    }
}

impl Graded {
    /// Changes along an axis, with distances from the point that it goes through
    pub fn along(axis: impl Into<Axis>, ramp: Ramp) -> Self {
        Self(Grade::Along(axis.into(), ramp))
    }

    /// Changes with the distance from an axis
    pub fn around(axis: impl Into<Axis>, ramp: Ramp) -> Self {
        Self(Grade::Around(axis.into(), ramp))
    }

    /// Changes with the distance from the surface of a shape, which is below zero inside of it
    pub fn away_from(shape: &Implicit, ramp: Ramp) -> Self {
        Self(Grade::From {
            shape: shape.clone(),
            ramp,
        })
    }

    fn to_kernel(&self) -> std::result::Result<kernel::Graded, FieldError> {
        match &self.0 {
            Grade::Level(length) => kernel::Graded::constant(length.in_mm()),
            &Grade::Along(axis, ramp) => kernel::Graded::along(axis.into(), ramp.into()),
            &Grade::Around(axis, ramp) => kernel::Graded::around(axis.into(), ramp.into()),
            Grade::From { shape, ramp } => {
                let ramp = kernel::Ramp::from(*ramp);
                let slope = (ramp.last - ramp.first) / (ramp.to - ramp.from);
                let start = ramp.first - slope * ramp.from;
                let low = ramp.first.min(ramp.last);
                kernel::Graded::distance(&shape.0, slope, start)?
                    .clamped(low, ramp.first.max(ramp.last))
            }
        }
    }
}

/// A shape that a step of the kernel made
fn made(
    shape: std::result::Result<kernel::Implicit, FieldError>,
    step: &str,
    args: &[&dyn Digested],
    recipe: impl FnOnce(&mut Inputs) -> ImplicitNode<Recorded>,
) -> Result<Implicit> {
    shape
        .on_grid(step)
        .map(|shape| Implicit::record(shape, step, args, recipe))
}

fn size(width: Length, depth: Length, height: Length) -> V3 {
    v3(width.in_mm(), depth.in_mm(), height.in_mm())
}

impl Implicit {
    // an implicit lattice can itself be a shared expression. Hash each node once
    fn record(
        shape: kernel::Implicit,
        step: &str,
        args: &[&dyn Digested],
        recipe: impl FnOnce(&mut Inputs) -> ImplicitNode<Recorded>,
    ) -> Self {
        let mut d = Digester::default();
        d.text("feruscad implicit 1");
        d.text(step);
        d.all(args);
        Self(shape, d.end(), None, ImplicitRecipe::new(recipe))
    }

    /// A ball
    pub fn sphere(radius: Length) -> Result<Self> {
        made(
            kernel::Implicit::sphere(radius.in_mm()),
            "implicit sphere",
            &[&radius],
            |_| ImplicitNode::Sphere {
                radius: leaf::size(radius),
            },
        )
    }

    /// A box with its width along x, its depth along y and its height along z
    pub fn block(width: Length, depth: Length, height: Length) -> Result<Self> {
        let size = size(width, depth, height);
        made(
            kernel::Implicit::block(size),
            "implicit box",
            &[&size],
            |_| ImplicitNode::Block {
                width: leaf::size(width),
                depth: leaf::size(depth),
                height: leaf::size(height),
            },
        )
    }

    /// A box with these outer sizes and all edges rounded
    pub fn rounded_block(
        width: Length,
        depth: Length,
        height: Length,
        radius: Length,
    ) -> Result<Self> {
        let size = size(width, depth, height);
        let shape = kernel::Implicit::rounded_block(size, radius.in_mm());
        made(shape, "implicit rounded box", &[&size, &radius], |_| {
            ImplicitNode::RoundedBlock {
                width: leaf::size(width),
                depth: leaf::size(depth),
                height: leaf::size(height),
                radius: leaf::size(radius),
            }
        })
    }

    /// An upright cylinder
    pub fn cylinder(radius: Length, height: Length) -> Result<Self> {
        let shape = kernel::Implicit::cylinder(radius.in_mm(), height.in_mm());
        made(shape, "implicit cylinder", &[&radius, &height], |_| {
            ImplicitNode::Cylinder {
                radius: leaf::size(radius),
                height: leaf::size(height),
            }
        })
    }

    /// An upright cone with its tip above
    pub fn cone(radius: Length, height: Length) -> Result<Self> {
        let shape = kernel::Implicit::cone(radius.in_mm(), height.in_mm());
        made(shape, "implicit cone", &[&radius, &height], |_| {
            ImplicitNode::Cone {
                radius: leaf::size(radius),
                height: leaf::size(height),
            }
        })
    }

    /// A bar with ball ends around two points
    pub fn capsule(from: impl Into<Point3>, to: impl Into<Point3>, radius: Length) -> Result<Self> {
        let ends = (from.into(), to.into());
        let (from, to) = (ends.0.into(), ends.1.into());
        let shape = kernel::Implicit::capsule(from, to, radius.in_mm());
        made(shape, "implicit capsule", &[&from, &to, &radius], |_| {
            ImplicitNode::Capsule {
                from: leaf::place(ends.0),
                to: leaf::place(ends.1),
                radius: leaf::size(radius),
            }
        })
    }

    /// A ring that lies flat, with the radius of its middle line and that of its tube
    pub fn torus(ring: Length, tube: Length) -> Result<Self> {
        let shape = kernel::Implicit::torus(ring.in_mm(), tube.in_mm());
        made(shape, "implicit torus", &[&ring, &tube], |_| {
            ImplicitNode::Torus {
                ring: leaf::size(ring),
                tube: leaf::size(tube),
            }
        })
    }

    /// Everything behind a plane, seen from the side that it faces. It has no end
    pub fn half_space(plane: Plane) -> Self {
        Self::record(
            kernel::Implicit::half_space(plane.0),
            "half space",
            &[&plane],
            |_| ImplicitNode::HalfSpace {
                plane: leaf::plane(plane),
            },
        )
    }

    /// Takes the outline that a shape has on the ground along straight lines between points
    ///
    /// The outline turns around the outside of each corner. One that reaches past the inside of a
    /// tight bend is wrong there
    pub fn sweep(path: &[Point3], profile: &Self, ends: PathEnds) -> Result<Self> {
        let points = path;
        let path: Vec<V3> = points.iter().map(|&p| p.into()).collect();
        let shape = kernel::Implicit::sweep(&path, &profile.0, ends);
        made(
            shape,
            "implicit sweep",
            &[&path, profile, &matches!(ends, PathEnds::Closed)],
            |inputs| leaf::sweep(points, inputs.add(&profile.3), ends),
        )
    }

    /// Walls along a surface that repeats without end
    ///
    /// `period` is the size of one cell of the pattern. Letting it change squeezes the pattern,
    /// more so far from the origin, so change the wall instead where possible. A wall is within 3 %
    /// of the thickness asked for while it takes up to a fifth of a period
    pub fn lattice(
        surface: LatticeSurface,
        period: impl Into<Graded>,
        wall: impl Into<Graded>,
    ) -> Result<Self> {
        let step = "lattice";
        let (period, wall) = (period.into(), wall.into());
        let pitch = period.to_kernel().on_grid(step)?;
        let thickness = kernel::LatticeWall::Thick(wall.to_kernel().on_grid(step)?);
        let kind: usize = match surface {
            LatticeSurface::Gyroid => 0,
            LatticeSurface::SchwarzP => 1,
            LatticeSurface::Diamond => 2,
        };
        let mut lattice = made(
            kernel::Implicit::lattice(surface, &pitch, &thickness),
            step,
            &[&kind, &period, &wall],
            |inputs| ImplicitNode::Lattice {
                kind: surface.into(),
                period: leaf::graded(&period.0, inputs),
                wall: leaf::graded(&wall.0, inputs),
            },
        )?;
        if let (Grade::Level(period), Grade::Level(wall)) = (period.0, wall.0) {
            lattice.2 = Some(ConstantLattice {
                surface,
                period,
                wall,
            });
        }
        Ok(lattice)
    }

    /// Round bars along x, y and z that cross at every multiple of `period`, without end
    pub fn struts(period: Length, radius: impl Into<Graded>) -> Result<Self> {
        let step = "struts";
        let radius = radius.into();
        let grade = radius.to_kernel().on_grid(step)?;
        made(
            kernel::Implicit::struts(period.in_mm(), &grade),
            step,
            &[&period, &radius],
            |inputs| ImplicitNode::Struts {
                period: leaf::size(period),
                radius: leaf::graded(&radius.0, inputs),
            },
        )
    }

    /// Everything in either shape
    #[must_use]
    pub fn join(&self, other: &Self) -> Self {
        Self::record(self.0.union(&other.0), "union", &[self, other], |inputs| {
            ImplicitNode::Join {
                a: inputs.add(&self.3),
                b: inputs.add(&other.3),
            }
        })
    }

    /// Everything in either shape, with inner corners filled over a width. Where both surfaces meet
    /// at a right angle, the filling is a quarter of it deep
    pub fn smooth_join(&self, other: &Self, width: impl Into<Graded>) -> Result<Self> {
        let step = "smooth join";
        let width = width.into();
        let grade = width.to_kernel().on_grid(step)?;
        made(
            self.0.smooth_union_by(&other.0, &grade),
            step,
            &[self, other, &width],
            |inputs| ImplicitNode::SmoothJoin {
                a: inputs.add(&self.3),
                b: inputs.add(&other.3),
                width: leaf::graded(&width.0, inputs),
            },
        )
    }

    /// What is left of it without the other
    #[must_use]
    pub fn cut(&self, tool: &Self) -> Self {
        Self::record(self.0.cut(&tool.0), "cut", &[self, tool], |inputs| {
            ImplicitNode::Cut {
                base: inputs.add(&self.3),
                tool: inputs.add(&tool.3),
            }
        })
    }

    /// What is left of it without the other, with outer edges rounded off over a width
    pub fn smooth_cut(&self, tool: &Self, width: Length) -> Result<Self> {
        made(
            self.0.smooth_cut(&tool.0, width.in_mm()),
            "smooth cut",
            &[self, tool, &width],
            |inputs| ImplicitNode::SmoothCut {
                base: inputs.add(&self.3),
                tool: inputs.add(&tool.3),
                width: leaf::width(width),
            },
        )
    }

    /// Everything that is in both
    #[must_use]
    pub fn common(&self, other: &Self) -> Self {
        Self::record(
            self.0.intersect(&other.0),
            "intersect",
            &[self, other],
            |inputs| ImplicitNode::Common {
                a: inputs.add(&self.3),
                b: inputs.add(&other.3),
            },
        )
    }

    /// Everything that is in both, with outer edges rounded off over a width
    pub fn smooth_common(&self, other: &Self, width: Length) -> Result<Self> {
        let shape = self.0.smooth_intersect(&other.0, width.in_mm());
        made(
            shape,
            "smooth common part",
            &[self, other, &width],
            |inputs| ImplicitNode::SmoothCommon {
                a: inputs.add(&self.3),
                b: inputs.add(&other.3),
                width: leaf::width(width),
            },
        )
    }

    /// Grows it by a distance and rounds its outer edges, or shrinks it for one below zero
    pub fn offset(&self, distance: impl Into<Graded>) -> Result<Self> {
        let distance = distance.into();
        let grade = distance.to_kernel().on_grid("implicit offset")?;
        Ok(Self::record(
            self.0.offset_by(&grade),
            "offset",
            &[self, &distance],
            |inputs| ImplicitNode::Offset {
                shape: inputs.add(&self.3),
                distance: leaf::graded(&distance.0, inputs),
            },
        ))
    }

    /// Keeps a wall that reaches this far to each side of the surface, so it is twice as thick
    pub fn wall(&self, half: impl Into<Graded>) -> Result<Self> {
        let step = "implicit wall";
        let half = half.into();
        let grade = half.to_kernel().on_grid(step)?;
        made(self.0.onion_by(&grade), step, &[self, &half], |inputs| {
            ImplicitNode::Wall {
                shape: inputs.add(&self.3),
                half: leaf::graded(&half.0, inputs),
            }
        })
    }

    /// Moves, turns, mirrors or scales it. A stretch by different factors is refused
    pub fn moved(&self, by: impl Into<Move>) -> Result<Self> {
        let by = by.into();
        made(
            self.0.moved(by.0),
            "implicit move",
            &[self, &by],
            |inputs| leaf::moved(inputs.add(&self.3), by.0),
        )
    }

    /// How far a point is from the surface, below zero inside. Away from the surface of a joined or
    /// swept shape it is only a bound
    pub fn distance(&self, point: impl Into<Point3>) -> Length {
        Length::mm(self.0.at(point.into().into()))
    }

    /// Builds the solid of a shape that has an end
    pub fn to_solid(&self, sampling: Sampling) -> Result<Solid> {
        let made = self.0.to_solid(sampling.0);
        let made = made.on_grid("implicit solid")?;
        Source::Implicit.make(made).of_implicit(&self.3, sampling)
    }
}

/// Where a shape without end is used as a solid
pub(crate) fn endless(step: &str, reason: String) -> Fault {
    Fault::new(FaultCode::Endless, step, reason)
        .hint("fill a part with it through `infilled` or `latticed`, or take what it has in common with a shape")
}
