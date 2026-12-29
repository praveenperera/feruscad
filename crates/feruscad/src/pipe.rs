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

impl Solid {
    /// Sweep one profile along a polyline with tangent circular bends.
    /// Each segment must have room for the bends at both ends.
    pub fn rounded_pipe_along(
        points: &[crate::DimPoint3],
        bend: impl Into<Dim<Length>>,
        drawing: &crate::Drawing,
    ) -> Result<Self> {
        use crate::parametric::Wave;
        use kernel::{Direction, V3, Wire};
        let bend = bend.into();
        let recipe = Wave::RoundedPipe(points.to_vec(), bend.clone(), drawing.1.clone());
        let step = "rounded pipe";
        recipe.tag().unmixed().step(step)?;
        let bad = |why: &str| crate::Fault::new(crate::FaultCode::BadOptions, step, why);
        let [profile] = drawing.0.profiles() else {
            return Err(bad("expected a single profile"));
        };
        if points.len() < 3 {
            return Err(bad("a bend needs at least three points"));
        }
        let path: Vec<V3> = points.iter().map(|p| p.value().into()).collect();
        let mut pieces = Vec::new();
        let mut start = path[0];
        for triple in path.windows(3) {
            let corner = triple[1];
            let incoming = Direction::new(corner - triple[0]).step(step)?;
            let a = incoming.vector();
            let b = Direction::new(triple[2] - corner).step(step)?.vector();
            // Tangent distance from the corner is r tan(turn / 2).
            let trim = bend.value().in_mm() * ((a - b).len() / (a + b).len());
            if !(trim > 0. && trim < (corner - start).len() && trim < (triple[2] - corner).len()) {
                return Err(bad("the bend does not fit this corner"));
            }
            let before = corner - a * trim;
            let after = corner + b * trim;
            pieces.push(Wire::line(start, before).step(step)?);
            pieces.push(Wire::tangent_arc(before, incoming, after).step(step)?);
            start = after;
        }
        pieces.push(Wire::line(start, path[path.len() - 1]).step(step)?);
        let wire = Wire::joined(&pieces).step(step)?;
        let made = kernel::sweep(profile, &wire, &Default::default()).swept(Source::RoundedPipe)?;
        Ok(made.wave(recipe, &[]))
    }
}
