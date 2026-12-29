//! Solids cut into pieces or stretched to a size, and roofs over drawings

use feruscad_kernel::{self as kernel, Tolerance};
use feruscad_units::{Angle, Length};

use crate::Point3;
use crate::digest::{Digested, Digester};
use crate::drawing::Drawing;
use crate::fault::{Fault, FaultCode, InStep, Result};
use crate::operation::{Source, Transform};
use crate::parametric::{Dim, DimPoint3, ShapeOpRecipe};
use crate::place::Plane;
use crate::solid::{Solid, inner};

/// What lies on both sides of a plane
#[derive(Clone, Debug)]
pub struct Halves {
    /// The side that the plane faces
    pub front: Option<Solid>,
    /// The other side
    pub back: Option<Solid>,
}

/// New sizes for one axis or more, which [`Solid::resized`] takes
///
/// The other axes keep their sizes, unless they follow [in proportion](Self::in_proportion)
#[derive(Clone, Copy, Debug, PartialEq)]
#[must_use]
pub struct Resize {
    first: Dimension,
    sizes: [Option<Length>; 3],
    proportional: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Dimension {
    X,
    Y,
    Z,
}

impl Digested for Resize {
    fn digest_into(&self, d: &mut Digester) {
        let Self {
            first,
            sizes,
            proportional,
        } = self;
        d.text(match first {
            Dimension::X => "x",
            Dimension::Y => "y",
            Dimension::Z => "z",
        });
        d.all(&[sizes, proportional]);
    }
}

impl Resize {
    fn new(first: Dimension, size: Length) -> Self {
        Self {
            first,
            sizes: [None; 3],
            proportional: false,
        }
        .with(first, size)
    }

    fn with(mut self, axis: Dimension, size: Length) -> Self {
        self.sizes[axis as usize] = Some(size);
        self
    }

    fn kernel(self) -> kernel::Resize {
        let first = self.sizes[self.first as usize].expect("first size").in_mm();
        let mut result = match self.first {
            Dimension::X => kernel::Resize::x(first),
            Dimension::Y => kernel::Resize::y(first),
            Dimension::Z => kernel::Resize::z(first),
        };
        let [x, y, z] = self.sizes;
        if let Some(x) = x {
            result = result.and_x(x.in_mm());
        }
        if let Some(y) = y {
            result = result.and_y(y.in_mm());
        }
        if let Some(z) = z {
            result = result.and_z(z.in_mm());
        }
        if self.proportional {
            result.in_proportion()
        } else {
            result
        }
    }

    /// A new size along x
    pub fn x(size: Length) -> Self {
        Self::new(Dimension::X, size)
    }

    /// A new size along y
    pub fn y(size: Length) -> Self {
        Self::new(Dimension::Y, size)
    }

    /// A new size along z
    pub fn z(size: Length) -> Self {
        Self::new(Dimension::Z, size)
    }

    /// Another one along x
    pub fn and_x(self, size: Length) -> Self {
        self.with(Dimension::X, size)
    }

    /// Another one along y
    pub fn and_y(self, size: Length) -> Self {
        self.with(Dimension::Y, size)
    }

    /// Another one along z
    pub fn and_z(self, size: Length) -> Self {
        self.with(Dimension::Z, size)
    }

    /// The axes without a size grow or shrink as much as the one that was named first
    pub fn in_proportion(self) -> Self {
        Self {
            proportional: true,
            ..self
        }
    }
}

impl Solid {
    /// Cuts it along a plane. A side without material is `None`
    pub fn halved(&self, at: Plane) -> Result<Halves> {
        self.halved_dim(at.into())
    }

    /// Split at a plane whose elevation can be a formula.
    pub fn halved_dim(&self, at: crate::DimPlane) -> Result<Halves> {
        let kernel::Halves { front, back } = self.0.halved(at.plane.0).step("halve")?;
        let split = Transform::Split.on(self, []).with(&at.plane).shared();
        Ok(Halves {
            front: front.map(|s| {
                split
                    .piece(s)
                    .wave_edit(self, crate::parametric::Edit::Split(at.clone(), true))
            }),
            back: back.map(|s| {
                split
                    .piece(s)
                    .wave_edit(self, crate::parametric::Edit::Split(at, false))
            }),
        })
    }

    /// Cuts it into the pieces inside and outside of every tool, each a solid of its own
    ///
    /// Where tools overlap, their shared part is a piece of its own. Nothing gets lost: the pieces
    /// have the volume of the whole
    pub fn split_by(&self, tools: &[Self]) -> Result<Vec<Self>> {
        let pieces = self.0.split_by(&inner(tools)).step("split")?;
        let split = Transform::Split.on(self, tools).shared();
        Ok(pieces.into_iter().map(|s| split.piece(s)).collect())
    }

    /// Scale along the part axes about a fixed point, or about the origin.
    pub fn scaled(&self, x: f64, y: f64, z: f64, about: Option<Point3>) -> Result<Self> {
        self.scaled_dim(x, y, z, about.map(Into::into))
    }

    /// Scale by factors and about a point that can be formulas.
    pub fn scaled_dim(
        &self,
        x: impl Into<Dim<f64>>,
        y: impl Into<Dim<f64>>,
        z: impl Into<Dim<f64>>,
        about: Option<DimPoint3>,
    ) -> Result<Self> {
        let [x, y, z] = [x.into(), y.into(), z.into()];
        if [&x, &y, &z]
            .iter()
            .any(|factor| factor.value() <= 0. || !factor.value().is_finite())
        {
            return Err(Fault::new(
                FaultCode::BadSize,
                "resize",
                "scale factors must be positive",
            ));
        }
        let center = about.as_ref().map_or(kernel::ORIGIN, |p| p.value().into());
        let by = kernel::Affine::scale(x.value(), y.value(), z.value(), center);
        let op = ShapeOpRecipe::Resize {
            scale: [x, y, z],
            about: about.map(Box::new),
        };
        op.tag().unmixed().step("resize")?;
        let made = self.0.moved(by).step("resize")?;
        Ok(Transform::Resize
            .on(self, [])
            .with(&by)
            .finish(made)
            .with_shape_op(self, op))
    }

    /// Stretches it so that its bounds have a size along one axis or more
    ///
    /// Holes and rounds stretch with it, so this is for a part from a file in a wrong size
    ///
    /// [`stretched`](Self::stretched) makes a part longer and keeps its holes. The origin stays
    /// where it is
    pub fn resized(&self, to: Resize) -> Result<Self> {
        self.0.resized(to.kernel()).step("resize").map(|s| {
            Transform::Resize
                .on(self, [])
                .with(&to)
                .finish(s)
                .with_shape_op(
                    self,
                    ShapeOpRecipe::ToSize {
                        sizes: to.sizes,
                        follow: to.proportional.then_some(to.first as usize),
                    },
                )
        })
    }
}

impl Drawing {
    /// A roof over the drawing, with a slope over each edge that rises by an angle from level
    ///
    /// Slopes over a hole rise away from it. The eaves lie on the ground, and the angle is from 1
    /// to 89 degrees
    pub fn roof(&self, slope: Angle) -> Result<Solid> {
        self.roof_dim(slope)
    }
    /// A roof whose slope can be a formula.
    pub fn roof_dim(&self, slope: impl Into<Dim<Angle>>) -> Result<Solid> {
        let slope = slope.into();
        slope.tag().with(self.1.tag()).unmixed().step("roof")?;
        self.0
            .roof(slope.value().in_degrees(), Tolerance::STANDARD)
            .step("roof")
            .map(|s| {
                Source::Roof
                    .make(s)
                    .wave(crate::parametric::Wave::Roof(self.1.clone(), slope), &[])
            })
    }
}
