//! What became of the curved surfaces of a solid

/// What becomes of the round faces of a solid in a file
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RoundFaces {
    /// Cylinders, cones, balls and rings, wherever their borders allow it
    #[default]
    Exact,
    /// The flat facets of the solid
    Facets,
}

/// How many curved surfaces of the solids a file has in each way
///
/// A surface counts once for every piece of it that hangs together and has one color. The faces of
/// a solid from a mesh have no known surface, so they are not among them
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CurvedFaces {
    /// Exact cylinders, cones, balls, rings and smooth spline surfaces
    pub exact: usize,
    /// The ones that are flat facets, as fine as the tolerance of the solid
    pub facets: usize,
}

/// Why a curved surface patch was exported as flat facets instead of an exact surface
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FacetReason {
    /// Faceted export was explicitly requested (`RoundFaces::Facets`)
    RequestedFacets,
    /// Surface kind has no exact representation here (e.g. `Surface::Free` or `Turned`)
    UnsupportedSurface,
    /// Smooth spline patch exceeded the independent geometric fit tolerance
    FitToleranceExceeded {
        /// Measured maximum deviation in mm
        max_error: f64,
    },
    /// Boundary curve recovery or watertight closure proof failed for this patch
    ClosureFailed,
}

/// Explicit export outcome for one curved surface patch
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PatchExport {
    /// Exact analytic quadric (`CYLINDRICAL_SURFACE`, `CONICAL_SURFACE`, `SPHERICAL_SURFACE`,
    /// `TOROIDAL_SURFACE`)
    Analytic,
    /// Smooth B-spline / NURBS surface (`B_SPLINE_SURFACE_WITH_KNOTS`) with verified deviation bound
    Smooth {
        /// Verified maximum deviation from the defining mathematical surface, in mm
        max_error: f64,
    },
    /// Exported as flat facets with an explicit reason
    Faceted {
        /// Why the patch fell back to facets
        reason: FacetReason,
    },
}
