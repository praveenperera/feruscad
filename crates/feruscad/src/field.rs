//! Steps that work on a grid of samples, for what exact steps refuse
//!
//! Whatever such a step makes is rounded by its cells. The solid knows by how much, and a check that
//! needs it more exact gives no answer

use feruscad_files::parametric::Boolean;
use feruscad_kernel::{
    self as kernel, CellLimit, FieldError, FieldErrorKind, Mesh, ThinParts, ThinSpot, V3,
};
use feruscad_units::Length;

use crate::digest::{Digested, Digester};
use crate::face::Faces;
use crate::fault::{Fault, FaultCode, FaultPlace, InStep, Result, coded};
use crate::implicit::{Implicit, endless};
use crate::operation::{Source, Transform};
use crate::parametric::{Dim, Edit, SolidRecipe, Wave};
use crate::point::Point3;
use crate::solid::Solid;

/// How finely a step samples a shape
///
/// Walls, bars and gaps need two cells, and sharp edges are rounded by up to 0.9 of one. Half the
/// cell takes 8 times the memory
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sampling(
    pub(crate) kernel::Sampling,
    pub(crate) Resolution,
    pub(crate) Option<usize>,
);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Resolution {
    Cell(Length),
    Across(usize),
}

impl Default for Sampling {
    fn default() -> Self {
        Self::STANDARD
    }
}

impl Digested for Sampling {
    fn digest_into(&self, d: &mut Digester) {
        if let Some(padding) = self.2 {
            d.text("padding");
            d.count(padding);
        }
        match self.1 {
            Resolution::Cell(size) => {
                d.text("cell");
                size.digest_into(d);
            }
            Resolution::Across(count) => {
                d.text("across");
                d.count(count);
            }
        }
    }
}

impl Sampling {
    /// 48 cells along the longest side
    pub const STANDARD: Self = Self(kernel::Sampling::STANDARD, Resolution::Across(48), None);

    /// Leave this many cells outside the shape on each side of the grid.
    pub fn padded(self, cells: usize) -> Result<Self> {
        Ok(Self(
            self.0.padded(cells).on_grid("sampling")?,
            self.1,
            Some(cells),
        ))
    }

    /// Cells of one size
    pub fn cell(size: Length) -> Result<Self> {
        let made = kernel::Sampling::cell(size.in_mm());
        made.on_grid("sampling")
            .map(|s| Self(s, Resolution::Cell(size), None))
    }

    /// This many cells along the longest side of the shape
    pub fn across(cells: usize) -> Result<Self> {
        kernel::Sampling::across(cells)
            .on_grid("sampling")
            .map(|s| Self(s, Resolution::Across(cells), None))
    }
}

/// How the seam between two solids is filled
#[derive(Clone, Debug)]
pub struct Blend {
    radius: Dim<Length>,
    cell: Option<Dim<Length>>,
    flat: Option<Faces>,
}

impl Blend {
    /// Fills the seam as a ball of this radius would leave it, on cells of a tenth of the radius
    pub fn of(radius: impl Into<Dim<Length>>) -> Self {
        Self {
            radius: radius.into(),
            cell: None,
            flat: None,
        }
    }

    /// The same on cells of another size, up to a quarter of the radius
    #[must_use]
    pub fn on_cells(self, size: impl Into<Dim<Length>>) -> Self {
        Self {
            cell: Some(size.into()),
            ..self
        }
    }

    /// The same with flat faces that stay free, such as the top of a post beside a wall. The
    /// filling ends in their planes
    #[must_use]
    pub fn beside(self, faces: impl Into<Faces>) -> Self {
        Self {
            flat: Some(faces.into()),
            ..self
        }
    }
}

impl Solid {
    /// Grows it by a distance and rounds its outer edges, or shrinks it for one below zero
    pub fn voxel_offset(&self, distance: Length, sampling: Sampling) -> Result<Self> {
        let made = self.0.voxel_offset(distance.in_mm(), sampling.0);
        made.on_grid("voxel offset").map(|s| {
            Transform::VoxelOffset
                .on(self, [])
                .with(&sampling)
                .with(&distance)
                .finish(s)
                .wave_edit(self, Edit::VoxelOffset(distance, sampling))
        })
    }

    /// Hollows it and leaves a wall that goes inward. The cavity is sealed, so cut an opening
    pub fn voxel_shell(&self, wall: Length, sampling: Sampling) -> Result<Self> {
        let made = self.0.voxel_shell(wall.in_mm(), sampling.0);
        made.on_grid("voxel shell").map(|s| {
            Transform::VoxelShell
                .on(self, [])
                .with(&sampling)
                .with(&wall)
                .finish(s)
                .wave_edit(self, Edit::VoxelShell(wall, sampling))
        })
    }

    /// Everything in either solid
    pub fn voxel_join(&self, other: &Self, sampling: Sampling) -> Result<Self> {
        let made = kernel::voxel_union(&self.0, &other.0, sampling.0);
        made.on_grid("voxel join").map(|s| {
            Transform::VoxelJoin
                .on(self, [other])
                .with(&sampling)
                .finish(s)
                .wave(Wave::Voxel(Boolean::Join, sampling), &[self, other])
        })
    }

    /// What is left of it without the other
    pub fn voxel_cut(&self, tool: &Self, sampling: Sampling) -> Result<Self> {
        let made = kernel::voxel_cut(&self.0, &tool.0, sampling.0);
        made.on_grid("voxel cut").map(|s| {
            Transform::VoxelCut
                .on(self, [tool])
                .with(&sampling)
                .finish(s)
                .wave(Wave::Voxel(Boolean::Cut, sampling), &[self, tool])
        })
    }

    /// Everything that is in both
    pub fn voxel_common(&self, other: &Self, sampling: Sampling) -> Result<Self> {
        let made = kernel::voxel_intersect(&self.0, &other.0, sampling.0);
        made.on_grid("voxel common part").map(|s| {
            Transform::VoxelCommon
                .on(self, [other])
                .with(&sampling)
                .finish(s)
                .wave(Wave::Voxel(Boolean::Common, sampling), &[self, other])
        })
    }

    /// Replaces its inside by a lattice and keeps a closed wall around it
    pub fn infilled(&self, lattice: &Implicit, wall: Length, sampling: Sampling) -> Result<Self> {
        let made = self.0.infilled(&lattice.0, wall.in_mm(), sampling.0);
        made.on_grid("infill").map(|s| {
            Transform::Infill
                .on(self, [])
                .with(lattice)
                .with(&sampling)
                .with(&wall)
                .finish(s)
                .wave(
                    Wave::Lattice {
                        spec: lattice.2,
                        shell: Some(wall),
                        sampling,
                    },
                    &[self],
                )
        })
    }

    /// Keeps the part of a lattice that is inside of it, without a wall around
    pub fn latticed(&self, lattice: &Implicit, sampling: Sampling) -> Result<Self> {
        let made = self.0.latticed(&lattice.0, sampling.0);
        made.on_grid("lattice").map(|s| {
            Transform::Lattice
                .on(self, [])
                .with(lattice)
                .with(&sampling)
                .finish(s)
                .wave(
                    Wave::Lattice {
                        spec: lattice.2,
                        shell: None,
                        sampling,
                    },
                    &[self],
                )
        })
    }

    /// Joins two solids and fills the seam between them round. Everything away from the seam stays
    /// as exact as it was
    pub fn blend(&self, other: &Self, how: &Blend) -> Result<Self> {
        let radius = how.radius.value();
        let cell = how.cell.as_ref().map(Dim::value);
        how.radius
            .tag()
            .with(
                how.cell
                    .as_ref()
                    .map_or(crate::parametric::ScopeTag::Literal, Dim::tag),
            )
            .unmixed()
            .step("blend")?;
        let options = kernel::Blend {
            radius: radius.in_mm(),
            cell: cell.map(Length::in_mm),
            flat: how.flat.as_ref().map(|f| &*f.0),
        };
        let made = self.0.blend(&other.0, options);
        made.on_grid("blend").map(|s| {
            let mut op = Transform::Blend.on(self, [other]).with(&radius).with(&cell);
            if let Some(faces) = &how.flat {
                let first = faces.0.triangles_on(self.kernel()).is_ok();
                op = op
                    .with(&first)
                    .faces(if first { self } else { other }, faces);
                return op.finish(s);
            }
            op.finish(s).with_recipe(SolidRecipe::Blend {
                base: self.recipe().clone(),
                other: other.recipe().clone(),
                radius: how.radius.clone(),
                cell: how.cell.clone(),
            })
        })
    }

    /// Builds a solid from triangles with holes, or that are doubled, turned around or pass through
    /// each other
    ///
    /// Models from scans nearly always have parts that are too thin for the cells.
    /// [`ThinParts::LeaveOut`] goes on without them, and nothing tells where they were
    pub fn voxel_repair(
        triangles: impl IntoIterator<Item = [Point3; 3]>,
        sampling: Sampling,
        thin: ThinParts,
    ) -> Result<Self> {
        let places: Vec<[V3; 3]> = triangles.into_iter().map(|t| t.map(V3::from)).collect();
        let made = Mesh::from_places(&places)
            .map_err(FieldError::from)
            .and_then(|m| m.voxel_repair(sampling.0, thin));
        Source::VoxelRepair
            .make(made.on_grid("voxel repair")?)
            .of_repaired_triangles(places, sampling, thin)
    }

    /// This solid built anew from cells, as [`voxel_repair`](Self::voxel_repair) builds one from
    /// triangles
    ///
    /// Edges get as round as the cells are large, and faces lose their names. A model repeats the
    /// step for every edit of the solid and of the cells
    pub fn voxel_repaired(&self, sampling: Sampling, thin: ThinParts) -> Result<Self> {
        let made = self.0.to_mesh().voxel_repair(sampling.0, thin);
        let made = made.on_grid("voxel repair")?;
        Ok(Source::VoxelRepair
            .after(self)
            .with(&sampling)
            .with(&(thin == ThinParts::LeaveOut))
            .finish(made)
            .of_voxel_repair(self, sampling, thin))
    }

    /// How far a grid or [`Solid::with_fewer_triangles`] may have put a point of the surface off, which
    /// is zero if none had a part in it. This leaves out how facets follow a curve
    pub fn grid_error(&self) -> Length {
        Length::mm(self.0.most_grid_error())
    }
}

/// Adds the name of the step to an error from a grid
pub(crate) trait InGridStep<T> {
    fn on_grid(self, step: &str) -> Result<T>;
}

impl<T> InGridStep<T> for std::result::Result<T, FieldError> {
    fn on_grid(self, step: &str) -> Result<T> {
        self.map_err(|e| {
            let fault = of_field(step, e.kind);
            match e.place {
                Some(p) => fault.at(FaultPlace::Space(p.into())),
                None => fault,
            }
        })
    }
}

/// The fault for an error from a grid, with the nearest size that works where one is known
fn of_field(step: &str, kind: FieldErrorKind) -> Fault {
    use FieldErrorKind as Kind;
    let plain = |code: FaultCode| Fault::new(code, step, kind.to_string());
    match kind {
        Kind::Shape(e) => {
            let (code, hint) = coded(e);
            hint.into_iter().fold(plain(code), Fault::hint)
        }
        Kind::Apart => plain(FaultCode::NoSeam)
            .hint("let the solids cross, or use `join` for two that only touch"),
        Kind::NotFlat => plain(FaultCode::NotFlat),
        Kind::BadSize => plain(FaultCode::BadSize),
        Kind::BadRange => plain(FaultCode::OutOfRange),
        Kind::BadSpine => plain(FaultCode::BadPath),
        Kind::Stretched => {
            plain(FaultCode::Stretched).hint("scale by one factor, or stretch the solid instead")
        }
        Kind::BadSampling | Kind::LeavesGrid | Kind::DifferentGrids => plain(FaultCode::BadCells),
        Kind::TooManySamples(CellLimit { cell, fits }) => match fits {
            Some(fits) => plain(FaultCode::TooManyCells)
                .at_least(Length::mm(cell), Length::mm(fits))
                .hint("use larger cells, or work on a smaller part"),
            None => plain(FaultCode::TooManyCells).hint("work on a smaller part"),
        },
        Kind::Unbounded => endless(step, kind.to_string()),
        Kind::TooThin(ThinSpot { cell, thickness }) => {
            let fault = plain(FaultCode::TooThin);
            let hint = "use smaller cells, or make the wall, bar or gap at least two cells thick";
            match thickness {
                Some(found) => fault.at_least(Length::mm(found), Length::mm(2.0 * cell)),
                None => fault,
            }
            .hint(hint)
        }
        Kind::Nothing => plain(FaultCode::NothingLeft),
        Kind::EmptyMesh => plain(FaultCode::EmptyList),
        Kind::Tangled => plain(FaultCode::Tangled).hint("change the size of the cells a little"),
    }
}
