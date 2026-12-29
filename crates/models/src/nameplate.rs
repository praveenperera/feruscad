//! A plate with a name on it

use feruscad::{
    Body, Color, Design, Dim, Drawing, Fault, FaultCode, Filament, Font, Length, Loop, ParamScope,
    Part, Path, Printer, Result, Solid, TextAlign, TextOptions, mm,
};

use crate::{Inputs, Model};

/// How the letters look
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lettering {
    /// They stand out
    Raised,
    /// They go in
    Engraved,
    /// They fill a second color in
    Inlaid,
}

/// A plate with a line of text on it
#[derive(Clone, Debug)]
pub struct Nameplate {
    /// On the plate
    pub text: String,
    /// How the letters look
    pub lettering: Lettering,
    /// Of the font. Capitals are about 0.7 of it
    pub size: Length,
    /// How far the letters stand out or go in
    pub relief: Length,
}

const FONT: &[u8] = include_bytes!("../../../fonts/inter/Inter-Bold-subset.ttf");

/// Free space around the letters, in mm
const MARGIN: f64 = 5.0;

/// Thickness of the plate, in mm
const THICK: f64 = 2.4;

impl Nameplate {
    /// Size scales the centered glyph outlines, retaining their original facets.
    /// A fresh build samples curved letters again at the new size.
    pub fn parametric(&self, printer: &Printer) -> Result<Design> {
        let mut scope = ParamScope::new();
        let size = scope.declare("size", self.size, mm(8.0)..=mm(40.0))?;
        let relief = scope.declare("relief", self.relief, mm(0.4)..=mm(1.6))?;
        let words = self.words()?;
        let around = words.bounds();
        let scale = |length: Length| &size * (length.in_mm() / self.size.in_mm());
        let side = |length| scale(length) + mm(2.0 * MARGIN);
        let plate =
            Loop::rounded_rectangle_dim(side(around.width()), side(around.height()), mm(3.0))?
                .extrude(mm(THICK))?;
        let words = outlines(&words, scale)?;
        self.lettered(printer, plate, words, relief.dim())?
            .with_name(Self::NAME)?
            .with_parameters(&scope)
    }

    fn words(&self) -> Result<Drawing> {
        let options = TextOptions {
            align: TextAlign::Center,
            ..TextOptions::default()
        };
        Font::parse(FONT)?
            .draw_with(&self.text, self.size, &options)?
            .centered()
    }

    fn lettered(
        &self,
        printer: &Printer,
        plate: Solid,
        words: Drawing,
        relief: Dim<Length>,
    ) -> Result<Design> {
        let thick = Dim::fixed(mm(THICK));
        let standing = |from: Dim<Length>, to: Dim<Length>| {
            words
                .extrude_dim(to - &from)?
                .moved_dim((Length::ZERO, Length::ZERO, from))
        };
        let engraved = || plate.cut(&standing(&thick - &relief, &thick + mm(1.0))?);
        let part = match self.lettering {
            Lettering::Raised => {
                let letters = standing(&thick - mm(1.0), &thick + &relief)?;
                Part::new("plate", &plate.join(&letters)?)?
            }
            Lettering::Engraved => Part::new("plate", &engraved()?)?,
            Lettering::Inlaid => {
                let letters = standing(&thick - &relief, thick.clone())?;
                inlaid(&engraved()?, &letters)?
            }
        };
        Design::new(printer, vec![part], vec![], vec![])
    }
}

impl Model for Nameplate {
    const NAME: &str = "nameplate";

    fn read(inputs: &mut Inputs) -> Result<Self> {
        use Lettering::{Engraved, Inlaid, Raised};
        let looks = [
            ("raised", Raised),
            ("engraved", Engraved),
            ("inlaid", Inlaid),
        ];
        Ok(Self {
            text: inputs.text("text", "Workshop", 20)?,
            lettering: inputs.choice("lettering", "raised", &looks)?,
            size: inputs.length("size", mm(14.0), mm(8.0)..=mm(40.0))?,
            relief: inputs.length("relief", mm(0.8), mm(0.4)..=mm(1.6))?,
        })
    }

    fn build(&self, printer: &Printer) -> Result<Design> {
        let thick = mm(THICK);
        let words = self.words()?;
        let around = words.bounds();
        let margin = 2.0 * mm(MARGIN);
        let plate =
            Loop::rounded_rectangle(around.width() + margin, around.height() + margin, mm(3.0))?
                .drawing()
                .extrude(thick)?;

        self.lettered(printer, plate, words, self.relief.into())
    }
}

fn inlaid(base: &Solid, letters: &Solid) -> Result<Part> {
    let white = Filament::new(1, "white", Color::rgb(240, 240, 240))?;
    let blue = Filament::new(2, "blue", Color::rgb(30, 80, 180))?;
    Part::of_bodies(
        "plate",
        vec![
            Body::new("base", base, &white)?,
            Body::new("letters", letters, &blue)?,
        ],
    )
}

/// Font contours are line segments on a 1/16384 mm grid. Centering can add a half step.
fn outlines(words: &Drawing, scale: impl Fn(Length) -> Dim<Length>) -> Result<Drawing> {
    let invalid = || {
        Fault::new(
            FaultCode::BadText,
            "nameplate",
            "expected closed polygonal letters",
        )
    };
    let coordinate = |token: Option<&str>| {
        let value = token
            .and_then(|s| s.parse::<f64>().ok())
            .ok_or_else(invalid)?;
        Ok::<_, Fault>(mm((value * 32768.0).round() / 32768.0))
    };
    let svg = words.svg_path();
    let mut tokens = svg.split_whitespace();
    let mut areas = std::collections::VecDeque::new();
    while let Some(command) = tokens.next() {
        if command != "M" {
            return Err(invalid());
        }
        let first = (coordinate(tokens.next())?, -coordinate(tokens.next())?);
        let mut path = Path::start_dim((scale(first.0), scale(first.1)))?;
        let mut previous = first;
        let mut area = 0.0;
        loop {
            match tokens.next() {
                Some("L") => {
                    let x = coordinate(tokens.next())?;
                    let y = -coordinate(tokens.next())?;
                    area += previous.0.in_mm() * y.in_mm() - previous.1.in_mm() * x.in_mm();
                    previous = (x, y);
                    path = path.line_dim((scale(x), scale(y)))?;
                }
                Some("Z") if previous == first => break,
                _ => return Err(invalid()),
            }
        }
        let outline = path.close()?.drawing();
        if area > 0.0 {
            areas.push_back(outline);
        } else {
            let outer = areas.pop_back().ok_or_else(invalid)?;
            areas.push_back(outer.cut(&outline)?);
        }
    }
    while areas.len() > 1 {
        let b = areas.pop_back().ok_or_else(invalid)?;
        let a = areas.pop_back().ok_or_else(invalid)?;
        areas.push_front(a.join(&b)?);
    }
    areas.pop_back().ok_or_else(invalid)
}
