//! Triangles of a file with their colors

use std::sync::Arc;

use feruscad_kernel::{Affine, Bounds, Color, Mesh, ORIGIN, Painted, REACH, V3};

use crate::error::{ImportError, ImportErrorKind};

/// A mesh with a color for each triangle that has one
#[derive(Clone, Debug, PartialEq)]
pub struct ColoredMesh(Arc<Geometry>);

#[derive(Debug, PartialEq)]
struct Geometry {
    mesh: Mesh,
    /// One for each triangle of the mesh
    colors: Vec<Option<Color>>,
}

impl ColoredMesh {
    /// The triangles without their colors. They may hold several bodies, see [`Mesh::to_solids`]
    pub fn mesh(&self) -> &Mesh {
        &self.0.mesh
    }

    /// The color of each triangle
    pub fn colors(&self) -> &[Option<Color>] {
        &self.0.colors
    }

    /// The bodies with the colors of their faces, split as in [`Mesh::to_solids`]
    pub fn to_painted(&self) -> Result<Vec<Painted>, ImportError> {
        Ok(self.0.mesh.clone().to_painted(&self.0.colors)?)
    }
}

impl From<Mesh> for ColoredMesh {
    /// Triangles without any color
    fn from(mesh: Mesh) -> Self {
        Self(Arc::new(Geometry {
            colors: vec![None; mesh.triangles().len()],
            mesh,
        }))
    }
}

/// Triangles that are put together one by one
#[derive(Debug, Default)]
pub(crate) struct ColoredTriangles {
    places: Vec<[V3; 3]>,
    colors: Vec<Option<Color>>,
}

impl ColoredTriangles {
    /// Fits a shared definition into kernel coordinates and returns the map back to its file basis
    pub(crate) fn finish_local(mut self) -> Result<(ColoredMesh, Affine), ImportError> {
        if self.places.iter().flatten().all(|p| p.is_in_reach()) {
            return Ok((self.finish()?, Affine::IDENTITY));
        }
        let bounds = self
            .places
            .iter()
            .flatten()
            .fold(Bounds::NONE, |b, &p| b.join(Bounds { low: p, high: p }));
        let center = bounds.center();
        // a rotation or stretch can also make the local span wider than the placed span
        let half = (bounds.high - center).high(center - bounds.low);
        let span = half.x.max(half.y).max(half.z);
        let scale = if span > REACH {
            (span / REACH).next_up()
        } else {
            1.
        };
        let inverse = scale.recip();
        for point in self.places.iter_mut().flatten() {
            *point = (*point - center) * inverse;
        }
        let mut basis = Affine::scale(scale, scale, scale, ORIGIN);
        basis.origin = center;
        Ok((self.finish()?, basis))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.places.is_empty()
    }

    /// Adds a triangle and tells whether it stayed. One with two corners in one place covers
    /// nothing, and its neighbors meet without it
    pub(crate) fn push(&mut self, places: [V3; 3], color: Option<Color>) -> bool {
        let [a, b, c] = places;
        let stays = a != b && b != c && c != a;
        if stays {
            self.places.push(places);
            self.colors.push(color);
        }
        stays
    }

    /// Fails with `Empty` when no triangle stayed
    pub(crate) fn finish(self) -> Result<ColoredMesh, ImportError> {
        if self.places.is_empty() {
            return Err(ImportErrorKind::Empty.into());
        }
        Ok(ColoredMesh(Arc::new(Geometry {
            mesh: Mesh::from_places(&self.places)?,
            colors: self.colors,
        })))
    }
}
