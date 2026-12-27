//! What E means under the rules of each firmware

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
pub(super) enum Flavor {
    Marlin2,
    Klipper,
    RepRapFirmware,
    /// None told, or a name such as `marlin` that slicers give to printers with different rules
    #[default]
    Ambiguous,
}

impl Flavor {
    /// Reads the value of `gcode_flavor`
    pub(super) fn read(name: &str) -> Self {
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

/// Whether a move pushes plastic out
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Extrusion {
    Deposits,
    Nothing,
    /// The possible firmwares do not agree
    Uncertain,
}

/// The E register under one rule
struct Reading {
    mode: Mode,
    e: f64,
}

impl Reading {
    fn advance(&mut self, e: f64) -> bool {
        if self.mode.is_relative() {
            self.e += e;
            e > 0.0
        } else {
            e > std::mem::replace(&mut self.e, e)
        }
    }
}

/// The extruder under every rule that the printer could have
pub(super) struct Extruder(Vec<Reading>);

impl Extruder {
    pub(super) fn new(flavor: Flavor) -> Self {
        let modes = flavor.modes().iter();
        Self(modes.map(|&mode| Reading { mode, e: 0.0 }).collect())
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
            reading.e = e;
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
