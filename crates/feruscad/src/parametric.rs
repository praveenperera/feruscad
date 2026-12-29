mod capture;
mod lower;
mod recipe;
mod sketch;

pub use capture::{ParametricCapture, ParametricError, PartialParametricCapture};
pub(crate) use recipe::*;

impl crate::Solid {
    /// Capture a single body for editing and rebuilding in the shared parametric model.
    /// Unsupported construction returns an error with the lost intent.
    pub fn to_parametric(&self, name: &crate::Name) -> Result<ParametricCapture, ParametricError> {
        lower::capture(self.recipe(), name)
    }
}
