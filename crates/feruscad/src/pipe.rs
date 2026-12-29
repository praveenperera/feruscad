//! Pipes with several arms

use feruscad_kernel::{self as kernel, Tolerance, branched_pipe, rounded_branched_pipe};
use feruscad_units::Length;

use crate::fault::{InStep, Result};
use crate::operation::Source;
use crate::parametric::{Dim, ShapeRecipe};
use crate::solid::Solid;
use crate::sweep::SweptStep;
use crate::wire::Wire;

/// One arm of a branched pipe
///
/// It is open at both ends of its path, except where an end lies inside another arm. There it joins
/// that one
#[derive(Clone, Debug, PartialEq)]
pub struct PipeArm {
    /// The middle of the passage
    pub path: Wire,
    /// The diameter of the passage
    pub bore: Length,
}

/// Pipes
impl Solid {
    /// Sweep a solid disk along the centerline. Lines and three-point arcs
    /// retain their editable paths in the shared model.
    pub fn pipe_along(path: &Wire, radius: Length) -> Result<Self> {
        Self::pipe_along_dim(path, radius)
    }

    /// Sweep a disk with a radius that can be a formula.
    pub fn pipe_along_dim(path: &Wire, radius: impl Into<Dim<Length>>) -> Result<Self> {
        let radius = radius.into();
        radius.tag().unmixed().step("pipe")?;
        let disk = kernel::Loop::circle(radius.value().in_mm())
            .and_then(kernel::Profile::new)
            .step("pipe")?;
        let made = kernel::sweep(&disk, &path.0, &Default::default()).swept(Source::Pipe)?;
        Ok(made.with_shape(ShapeRecipe::Pipe {
            path: path.clone(),
            radius,
        }))
    }

    /// A pipe with several arms and one open passage through all of them
    ///
    /// A tee is a straight arm and one that starts on its middle line. A Y has three arms that end
    /// in one place. No wall stays inside, and arms that end together meet in a ball as wide as the
    /// widest one
    pub fn pipe(arms: &[PipeArm], wall: Length) -> Result<Self> {
        Self::pipe_dim(arms, wall)
    }

    /// A pipe whose wall can be a formula. A single straight arm can be
    /// rebuilt in the shared model, including its passage.
    pub fn pipe_dim(arms: &[PipeArm], wall: impl Into<Dim<Length>>) -> Result<Self> {
        let wall = wall.into();
        wall.tag().unmixed().step("pipe")?;
        let made = branched_pipe(&arms_of(arms), walls(wall.value())).swept(Source::Pipe)?;
        Ok(made.with_pipe(arms, wall))
    }

    /// The same with rounded crotches, as if a ball of this radius had been pressed along them from
    /// outside
    ///
    /// The passage gets rounds that are wider by the wall, so the wall goes around the crotch as
    /// thick as it is elsewhere. Refused where less than four fifths of the wall would stay. Longer
    /// arms or a smaller radius help
    pub fn rounded_pipe(arms: &[PipeArm], wall: Length, radius: Length) -> Result<Self> {
        rounded_branched_pipe(&arms_of(arms), radius.in_mm(), walls(wall))
            .swept(Source::RoundedPipe)
    }
}

fn arms_of(arms: &[PipeArm]) -> Vec<kernel::PipeArm> {
    let arm = |arm: &PipeArm| kernel::PipeArm {
        path: arm.path.0.clone(),
        bore: arm.bore.in_mm(),
    };
    arms.iter().map(arm).collect()
}

fn walls(wall: Length) -> kernel::PipeOptions {
    kernel::PipeOptions {
        wall: wall.in_mm(),
        tolerance: Tolerance::STANDARD,
    }
}
