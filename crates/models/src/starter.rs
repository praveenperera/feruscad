//! A box with a lid that drops in

use std::ops::RangeInclusive;

use feruscad::{
    Design, Dim, Direction, Fit, Length, Move, ParamScope, Part, PartFit, Printer, Result, Solid,
    degrees, mm,
};

use crate::{Inputs, Model};

/// A box with a lid that drops in
#[derive(Clone, Copy, Debug)]
pub struct Starter {
    /// Outside, from left to right
    pub width: Length,
    /// Outside, from front to back
    pub depth: Length,
    /// Outside, without the lid
    pub height: Length,
    /// Of the walls, the floor and the lid
    pub wall: Length,
    /// How tight the lid sits in the box
    pub fit: Fit,
}

/// How deep the lid reaches into the box, in mm
const LIP: f64 = 4.0;

/// What each length may be
struct Ranges {
    width: RangeInclusive<Length>,
    depth: RangeInclusive<Length>,
    height: RangeInclusive<Length>,
    wall: RangeInclusive<Length>,
}

impl Ranges {
    fn usual() -> Self {
        Self {
            width: mm(20.0)..=mm(250.0),
            // two parts of 125 mm fit behind each other on one plate
            depth: mm(20.0)..=mm(125.0),
            height: mm(10.0)..=mm(200.0),
            wall: mm(0.8)..=mm(5.0),
        }
    }
}

/// The lengths of a box, which are fixed or follow parameters
struct Sizes {
    width: Dim<Length>,
    depth: Dim<Length>,
    height: Dim<Length>,
    wall: Dim<Length>,
}

/// A block around the z axis that starts at a height
fn block(
    width: impl Into<Dim<Length>>,
    depth: impl Into<Dim<Length>>,
    height: impl Into<Dim<Length>>,
    from: impl Into<Dim<Length>>,
) -> Result<Solid> {
    let (height, from) = (height.into(), from.into());
    let middle = (mm(0.0), mm(0.0), from + &height / 2.0);
    Solid::block_dim(width, depth, height, middle)
}

impl Sizes {
    fn design(&self, fit: Fit, printer: &Printer) -> Result<Design> {
        let Self {
            width,
            depth,
            height,
            wall,
        } = self;
        let lip = mm(LIP);
        let room = block(width - 2.0 * wall, depth - 2.0 * wall, height, wall)?;
        let base = block(width, depth, height, mm(0.0))?.cut(&room)?;

        // on every side, as the printer in use needs it
        let inset = 2.0 * (wall + printer.gap(fit));
        // the lip reaches a little into the plate, so that both become one body
        let reach = Dim::from(lip) + wall / 2.0;
        let tongue = block(width - &inset, depth - &inset, reach, height - lip)?;
        let lid = block(width, depth, wall, height)?.join(&tongue)?;

        let base = Part::new("base", &base)?;
        // modeled where it goes, and printed upside down
        let lid = Part::new("lid", &lid)?.with_print(Move::turn(degrees(180.0), Direction::X))?;
        // the lid rests on the box, so the gap beside the lip shows after lifting it a little
        let beside = PartFit::of_class(&base, &lid, fit, (mm(0.0), mm(0.0), lip / 2.0))?;
        Design::new(printer, vec![base, lid], vec![beside], vec![])
    }
}

impl Starter {
    /// The same box with a parameter for each length, in the range that its input has
    ///
    /// [`Design::to_parametric`] gives a model where they can be edited without this program. The gap
    /// beside the lip is the one that this printer needs for the fit
    pub fn parametric(&self, printer: &Printer) -> Result<Design> {
        let &Self {
            width,
            depth,
            height,
            wall,
            fit,
        } = self;
        let ranges = Ranges::usual();
        let mut scope = ParamScope::new();
        let sizes = Sizes {
            width: scope.declare("width", width, ranges.width)?.into(),
            depth: scope.declare("depth", depth, ranges.depth)?.into(),
            height: scope.declare("height", height, ranges.height)?.into(),
            wall: scope.declare("wall", wall, ranges.wall)?.into(),
        };
        sizes
            .design(fit, printer)?
            .with_name(Self::NAME)?
            .with_parameters(&scope)
    }
}

impl Model for Starter {
    const NAME: &str = "starter";

    fn read(inputs: &mut Inputs) -> Result<Self> {
        let ranges = Ranges::usual();
        Ok(Self {
            width: inputs.length("width", mm(60.0), ranges.width)?,
            depth: inputs.length("depth", mm(40.0), ranges.depth)?,
            height: inputs.length("height", mm(25.0), ranges.height)?,
            wall: inputs.length("wall", mm(2.0), ranges.wall)?,
            fit: inputs.fit("fit", Fit::Sliding)?,
        })
    }

    fn build(&self, printer: &Printer) -> Result<Design> {
        let &Self {
            width,
            depth,
            height,
            wall,
            fit,
        } = self;
        let sizes = Sizes {
            width: width.into(),
            depth: depth.into(),
            height: height.into(),
            wall: wall.into(),
        };
        sizes.design(fit, printer)
    }
}
