//! Details that the line of a nozzle has to draw

use feruscad_kernel::{
    Direction, GripEnd, GripOptions, GripPattern, Nozzle, PrintedFace, Solid, Tolerance, V3, v3,
};
use feruscad_units::Dimension;

use super::super::frame::FrameError;
use super::super::{
    Formula, Key, ModelError, Parameters, PlannedBody, PlannedDirection, PlannedDrawing, Sized,
};
use super::{body_sizes, text};

/// The line that a printer draws
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedNozzle {
    /// Its width
    pub line: Formula,
    /// The height of a layer
    pub layer: Formula,
}

impl PlannedNozzle {
    /// The usual settings for a nozzle of 0.4 mm
    pub fn standard() -> Self {
        Self {
            line: Formula::mm(Nozzle::STANDARD.line()),
            layer: Formula::mm(Nozzle::STANDARD.layer()),
        }
    }

    pub(super) fn sizes(&self) -> Vec<Sized<'_>> {
        vec![
            Sized::positive("line", &self.line),
            Sized::positive("layer", &self.layer),
        ]
    }

    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        vec![&mut self.line, &mut self.layer]
    }
}

/// How the face with a detail lies while it prints
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlannedPrintedFace {
    /// It looks up
    Up,
    /// It stands upright, as around a knob
    Upright,
}

/// How the grooves of a grip run
#[derive(Clone, Debug, PartialEq)]
pub enum PlannedGripPattern {
    /// Along the axis
    Straight,
    /// They all lean by this angle
    Diagonal(Formula),
    /// They cross each other, and lean by this angle both ways
    Diamond(Formula),
}

/// How the grooves end
#[derive(Clone, Debug, PartialEq)]
pub enum GripRunOut {
    /// They get flatter over this length
    Over(Formula),
    /// They leave the part
    Open,
}

/// Grooves around a turned face
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedGrip {
    /// The part before the grooves are cut
    pub blank: PlannedBody,
    /// A place on the face, which the band has in its middle
    pub at: [Formula; 3],
    /// Along the axis
    pub up: PlannedDirection,
    /// How the grooves run
    pub pattern: PlannedGripPattern,
    /// From one groove to the next
    pub pitch: Formula,
    /// Of the grooves
    pub depth: Formula,
    /// Of the band
    pub length: Formula,
    /// The lower end
    pub low: GripRunOut,
    /// The upper end
    pub high: GripRunOut,
}

impl PlannedGrip {
    fn sizes(&self) -> Vec<Sized<'_>> {
        let mut all = body_sizes(&self.blank);
        all.extend(self.at.iter().map(|own| Sized::length("place", own)));
        all.extend(self.up.sizes());
        all.extend(match &self.pattern {
            PlannedGripPattern::Straight => None,
            PlannedGripPattern::Diagonal(lean) | PlannedGripPattern::Diamond(lean) => {
                Some(Sized::angle("lean", lean))
            }
        });
        all.extend([
            Sized::positive("pitch", &self.pitch),
            Sized::positive("depth", &self.depth),
            Sized::positive("length", &self.length),
        ]);
        for end in [&self.low, &self.high] {
            if let GripRunOut::Over(run) = end {
                all.push(Sized::positive("run out", run));
            }
        }
        all
    }

    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = self.blank.formulas_mut();
        all.extend(&mut self.at);
        all.extend(self.up.formulas_mut());
        match &mut self.pattern {
            PlannedGripPattern::Straight => {}
            PlannedGripPattern::Diagonal(lean) | PlannedGripPattern::Diamond(lean) => {
                all.push(lean);
            }
        }
        all.extend([&mut self.pitch, &mut self.depth, &mut self.length]);
        for end in [&mut self.low, &mut self.high] {
            if let GripRunOut::Over(run) = end {
                all.push(run);
            }
        }
        all
    }

    /// Cuts the grooves as the design does, as only the kernel knows how the pattern closes
    fn holds(&self, nozzle: Nozzle, parameters: &Parameters) -> Result<bool, String> {
        let mm = |own: &Formula| length(own, parameters);
        let lean = |own: &Formula| parameters.as_kind(own, Dimension::ANGLE).map_err(text);
        let end = |own: &GripRunOut| {
            Ok::<_, String>(match own {
                GripRunOut::Over(run) => GripEnd::RunOut(mm(run)?),
                GripRunOut::Open => GripEnd::Open,
            })
        };
        let [x, y, z] = &self.at;
        let at = v3(mm(x)?, mm(y)?, mm(z)?);
        let up = direction(&self.up, parameters)?;
        let blank = self.blank.built("a grip", parameters).map_err(text)?;
        let options = GripOptions {
            pattern: match &self.pattern {
                PlannedGripPattern::Straight => GripPattern::Straight,
                PlannedGripPattern::Diagonal(own) => GripPattern::Diagonal(lean(own)?),
                PlannedGripPattern::Diamond(own) => GripPattern::Diamond(lean(own)?),
            },
            pitch: mm(&self.pitch)?,
            depth: mm(&self.depth)?,
            length: mm(&self.length)?,
            low: end(&self.low)?,
            high: end(&self.high)?,
        };
        let made = gripped(&blank.solid, at, up, options)?;
        Ok(nozzle.grip(made).holds)
    }
}

fn gripped(
    blank: &Solid,
    at: V3,
    up: Direction,
    options: GripOptions,
) -> Result<feruscad_kernel::Groove, String> {
    let skin = blank.skin_at(at, up).map_err(text)?;
    let made = blank.gripped(&skin, options, Tolerance::STANDARD);
    made.map(|own| own.narrowest()).map_err(text)
}

/// A detail that a nozzle may fail to draw
#[derive(Clone, Debug, PartialEq)]
pub enum NozzleTest {
    /// Every stroke of the drawing is wide enough, and every gap stays open
    Drawing(PlannedDrawing),
    /// Raised or engraved areas show, and their lower sides hold
    Relief {
        /// How far they stand out or go in
        depth: Formula,
        /// The face that has them
        face: PlannedPrintedFace,
    },
    /// The line leaves enough of the grooves
    Grip(Box<PlannedGrip>),
}

impl NozzleTest {
    pub(super) fn check(&self, by: &Key) -> Result<(), ModelError> {
        match self {
            Self::Grip(own)
                if matches!(own.blank.first.work, super::super::FirstWork::Imported(_)) =>
            {
                Err(ModelError::ImportedTool(by.clone()))
            }
            Self::Drawing(_) | Self::Relief { .. } | Self::Grip(_) => Ok(()),
        }
    }

    pub(super) fn sizes(&self) -> Vec<Sized<'_>> {
        match self {
            Self::Drawing(_) => Vec::new(),
            Self::Relief { depth, .. } => vec![Sized::positive("depth", depth)],
            Self::Grip(own) => own.sizes(),
        }
    }

    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Drawing(own) => own.formulas_mut(),
            Self::Relief { depth, .. } => vec![depth],
            Self::Grip(own) => own.formulas_mut(),
        }
    }

    pub(super) fn tools(&self) -> Vec<&PlannedBody> {
        match self {
            Self::Grip(own) => vec![&own.blank],
            Self::Drawing(_) | Self::Relief { .. } => Vec::new(),
        }
    }

    pub(super) fn judge(
        &self,
        nozzle: &PlannedNozzle,
        parameters: &Parameters,
    ) -> Result<(), String> {
        let line = length(&nozzle.line, parameters)?;
        let layer = length(&nozzle.layer, parameters)?;
        let nozzle = Nozzle::new(line, layer).map_err(text)?;
        let lost = |is_right: bool, why: &str| {
            is_right
                .then_some(())
                .ok_or_else(|| format!("{why}, with a line of {line} mm in layers of {layer} mm"))
        };
        match self {
            Self::Drawing(own) => {
                let drawing = own.drawn(parameters, &mut |_| {});
                let drawing = drawing.map_err(text)?;
                let found = nozzle.legibility(&drawing).map_err(text)?;
                lost(found.strokes_hold, "a stroke is too thin to print")?;
                lost(found.gaps_hold, "a gap or a hole fills up")
            }
            Self::Relief { depth, face } => {
                let face = match face {
                    PlannedPrintedFace::Up => PrintedFace::Up,
                    PlannedPrintedFace::Upright => PrintedFace::Upright,
                };
                let depth = length(depth, parameters)?;
                let found = nozzle.relief(depth, face);
                lost(
                    found.depth_shows,
                    &format!("a relief of {depth} mm does not show"),
                )?;
                lost(
                    found.ledges_hold,
                    &format!("the lower side of a relief of {depth} mm hangs in the air"),
                )
            }
            Self::Grip(own) => lost(
                own.holds(nozzle, parameters)?,
                "the grooves of the grip fill up or lean too much",
            ),
        }
    }
}

fn length(own: &Formula, parameters: &Parameters) -> Result<f64, String> {
    parameters.as_kind(own, Dimension::LENGTH).map_err(text)
}

fn direction(own: &PlannedDirection, parameters: &Parameters) -> Result<Direction, String> {
    own.resolve(parameters).map_err(|e| match e {
        FrameError::Formula(why) => why.to_string(),
        FrameError::Shape(why) => why.to_string(),
    })
}
