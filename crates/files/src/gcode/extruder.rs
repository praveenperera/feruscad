//! What E means under the rules of each firmware

use super::nozzle::comment;

/// The three answers of firmwares to G90 and G91 next to M82 and M83
#[derive(Clone, Copy)]
enum Mode {
    /// The last of the four commands decides, as in Marlin 2
    Latest { relative: bool },
    /// E is relative after G91 or M83, and M82 does not undo G91, as in Klipper and Marlin 1
    Either { motion: bool, extrusion: bool },
    /// Only M82 and M83 count, as in RepRapFirmware and Prusa printers up to the MK3
    Separate { relative: bool },
}

const LATEST: Mode = Mode::Latest { relative: false };
const EITHER: Mode = Mode::Either {
    motion: false,
    extrusion: false,
};
const SEPARATE: Mode = Mode::Separate { relative: false };

impl Mode {
    fn is_relative(self) -> bool {
        match self {
            Self::Latest { relative } | Self::Separate { relative } => relative,
            Self::Either { motion, extrusion } => motion || extrusion,
        }
    }
}

/// The firmware that the slicer wrote the file for
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Flavor {
    /// The last of G90, G91, M82 and M83 decides whether E is relative
    Marlin2,
    /// E is relative after G91 or M83, and M82 does not undo G91
    Klipper,
    /// Only M82 and M83 count
    RepRapFirmware,
    /// None told, or a name such as `marlin` that slicers give to printers with different rules
    #[default]
    Ambiguous,
}

impl Flavor {
    /// Reads the value of `gcode_flavor`
    pub fn read(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "marlin2" => Self::Marlin2,
            "klipper" => Self::Klipper,
            "reprapfirmware" => Self::RepRapFirmware,
            _ => Self::Ambiguous,
        }
    }

    fn modes(self) -> &'static [Mode] {
        match self {
            Self::Marlin2 => &[LATEST],
            Self::Klipper => &[EITHER],
            Self::RepRapFirmware => &[SEPARATE],
            Self::Ambiguous => &[LATEST, EITHER, SEPARATE],
        }
    }
}

/// The `; gcode_flavor =` settings in the lines of a file
///
/// Slicers can write them behind the last move, so the whole file goes through this before a [`Nozzle`](super::Nozzle)
/// follows it
#[derive(Debug, Clone, Copy, Default)]
pub struct StatedFlavor(Option<Flavor>);

impl StatedFlavor {
    /// Reads one line, which can be of any kind
    pub fn line(&mut self, line: &str) {
        let Some((key, name)) = comment(line).and_then(|text| text.split_once('=')) else {
            return;
        };
        if key.trim().eq_ignore_ascii_case("gcode_flavor") {
            let flavor = Flavor::read(name);
            // two different names tell nothing
            self.0 = Some(match self.0 {
                Some(own) if own != flavor => Flavor::Ambiguous,
                _ => flavor,
            });
        }
    }

    /// The flavor that all settings so far agree on
    pub fn flavor(self) -> Flavor {
        self.0.unwrap_or_default()
    }
}

/// Whether a move pushes plastic out, from the weakest evidence to the strongest
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Extrusion {
    /// No firmware that the printer could have pushes plastic out
    Nothing,
    /// The possible firmwares do not agree
    Uncertain,
    /// Every firmware that the printer could have pushes plastic out
    Deposits,
}

/// The E register under one rule
struct Reading {
    mode: Mode,
    /// Nothing after a line that could not be read
    e: Option<f64>,
}

impl Reading {
    fn advance(&mut self, e: f64) -> bool {
        if self.mode.is_relative() {
            self.e = self.e.map(|own| own + e);
            e > 0.0
        } else {
            self.e.replace(e).is_some_and(|own| e > own)
        }
    }
}

/// The extruder under every rule that the printer could have
pub(super) struct Extruder(Vec<Reading>);

impl Extruder {
    pub(super) fn new(flavor: Flavor) -> Self {
        let modes = flavor.modes().iter();
        Self(modes.map(|&mode| Reading { mode, e: Some(0.0) }).collect())
    }

    /// G90 or G91
    pub(super) fn set_motion(&mut self, is_relative: bool) {
        for reading in &mut self.0 {
            match &mut reading.mode {
                Mode::Latest { relative } => *relative = is_relative,
                Mode::Either { motion, .. } => *motion = is_relative,
                Mode::Separate { .. } => {}
            }
        }
    }

    /// M82 or M83
    pub(super) fn set_extrusion(&mut self, is_relative: bool) {
        for reading in &mut self.0 {
            match &mut reading.mode {
                Mode::Latest { relative } | Mode::Separate { relative } => *relative = is_relative,
                Mode::Either { extrusion, .. } => *extrusion = is_relative,
            }
        }
    }

    /// G92
    pub(super) fn reset(&mut self, e: f64) {
        for reading in &mut self.0 {
            reading.e = Some(e);
        }
    }

    /// The register can have any value until something sets it
    pub(super) fn forget(&mut self) {
        for reading in &mut self.0 {
            reading.e = None;
        }
    }

    pub(super) fn advance(&mut self, e: f64) -> Extrusion {
        let mut deposits = 0;
        for reading in &mut self.0 {
            deposits += usize::from(reading.advance(e));
        }
        match deposits {
            0 => Extrusion::Nothing,
            n if n == self.0.len() => Extrusion::Deposits,
            _ => Extrusion::Uncertain,
        }
    }
}
