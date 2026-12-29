//! A funnel whose mouth is a rounded square and whose spout is round

use feruscad::{
    Design, Dim, Drawing, Length, LoftOptions, Loop, ParamScope, Part, Plane, Printer, Result,
    Solid, mm,
};

use crate::{Inputs, Model};

/// A funnel whose mouth is a rounded square and whose spout is round
#[derive(Clone, Copy, Debug)]
pub struct Funnel {
    /// Across the mouth, outside
    pub width: Length,
    /// Across the spout, outside
    pub spout: Length,
    /// How long the straight spout is
    pub neck: Length,
    /// Thickness of the wall, measured level
    pub wall: Length,
}

/// A rounded square, with a radius in proportion to the mouth
fn square(width: Length, radius: Length) -> Result<Drawing> {
    Ok(Loop::rounded_rectangle(width, width, radius)?.drawing())
}

fn round(radius: Length) -> Result<Drawing> {
    Ok(Loop::circle(radius)?.drawing())
}

impl Funnel {
    /// The mouth, spout and both loft elevations follow the four lengths.
    pub fn parametric(&self, printer: &Printer) -> Result<Design> {
        let mut scope = ParamScope::new();
        let width = scope.declare("width", self.width, mm(40.0)..=mm(160.0))?;
        let spout = scope.declare("spout", self.spout, mm(10.0)..=mm(30.0))?;
        let neck = scope.declare("neck", self.neck, mm(5.0)..=mm(60.0))?;
        let wall = scope.declare("wall", self.wall, mm(1.2)..=mm(3.0))?;
        let square = |side: Dim<Length>, radius| {
            Loop::rounded_rectangle_dim(&side, &side, radius).map(|outline| outline.drawing())
        };
        let corner = 0.2 * &width;
        let mouth = square(width.dim(), corner.clone())?
            .cut(&square(&width - 2.0 * &wall, corner - &wall)?)?;
        let ring = Loop::circle_dim(&spout / 2.0)?
            .drawing()
            .cut(&Loop::circle_dim(&spout / 2.0 - wall)?.drawing())?;
        let slope = 0.75 * width - 0.6 * spout;
        let sections = [
            (mouth, Plane::ground().into()),
            (ring.clone(), Plane::level_dim(&slope)?),
            (ring, Plane::level_dim(slope + neck)?),
        ];
        let funnel = Solid::loft_dim(&sections, &LoftOptions::default())?;
        Design::new(printer, vec![Part::new("funnel", &funnel)?], vec![], vec![])?
            .with_name(Self::NAME)?
            .with_parameters(&scope)
    }
}

impl Model for Funnel {
    const NAME: &str = "funnel";

    fn read(inputs: &mut Inputs) -> Result<Self> {
        Ok(Self {
            width: inputs.length("width", mm(80.0), mm(40.0)..=mm(160.0))?,
            spout: inputs.length("spout", mm(14.0), mm(10.0)..=mm(30.0))?,
            neck: inputs.length("neck", mm(25.0), mm(5.0)..=mm(60.0))?,
            wall: inputs.length("wall", mm(1.6), mm(1.2)..=mm(3.0))?,
        })
    }

    fn build(&self, printer: &Printer) -> Result<Design> {
        let &Self {
            width,
            spout,
            neck,
            wall,
        } = self;
        // steep enough that the corners, which come in further than the sides, lean by 40 degrees at
        // most. So the funnel prints on its mouth without supports
        let slope = 0.75 * width - 0.6 * spout;
        let corner = 0.2 * width;
        let mouth = square(width, corner)?.cut(&square(width - 2.0 * wall, corner - wall)?)?;
        let ring = round(spout / 2.0)?.cut(&round(spout / 2.0 - wall)?)?;

        let level = |height| Plane::ground().moved((Length::ZERO, Length::ZERO, height));
        // every drawing has a hole, so the loft is hollow already
        let sections = [
            (mouth, Plane::ground()),
            (ring.clone(), level(slope)?),
            (ring, level(slope + neck)?),
        ];
        let funnel = Solid::loft(&sections, &LoftOptions::default())?;
        Design::new(printer, vec![Part::new("funnel", &funnel)?], vec![], vec![])
    }
}
