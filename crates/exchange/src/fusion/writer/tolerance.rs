//! What counts as nothing, once for all parts of the writer

/// How many mm a cm has. The file measures in cm
pub const CM: f64 = 10.0;

/// A difference between two lengths in mm, two angles in degrees or two numbers that nobody can see
pub const SPECK: f64 = 1e-6;

/// The same in the units of the file
pub const SPECK_CM: f64 = SPECK / CM;

/// A difference between a surface of the engine and the same one in a file, in mm or as a sine. The
/// file went through STEP text and the solver of the format library
pub const SURFACE_SPECK: f64 = 1e-5;
