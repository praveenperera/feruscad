//! The nozzle and the extruder, as the commands of a file move them

use std::borrow::Cow;
use std::f64::consts::{FRAC_PI_2, TAU};

use feruscad_kernel::trig::{atan2, sin_cos};

use super::extruder::{Extruder, Extrusion, Flavor};
use super::geometry::{add, length, scale, sub};
use crate::text::number;

const CHORD_MM: f64 = 0.02;

/// The reason tells a person what is wrong with the line
pub(super) type Read<T> = Result<T, &'static str>;

pub(super) fn value(text: &str) -> Read<f64> {
    number(text.trim().as_bytes())
        .filter(|n| n.abs() <= 1e9)
        .ok_or("invalid number")
}

/// The text of a line that is only a comment. Slicers put what they tell there, and people write anything behind a command
pub(super) fn comment(line: &str) -> Option<&str> {
    Some(line.trim_start().strip_prefix(';')?.trim())
}

/// The command of a line without `;` and `(...)` comments
fn command(line: &str) -> Cow<'_, str> {
    let end = line.find([';', '(']).unwrap_or(line.len());
    if !line[end..].starts_with('(') {
        return line[..end].into();
    }
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find([';', '(']) {
        out.push_str(&rest[..at]);
        rest = match rest[at..].split_once(')') {
            Some((inside, after)) if inside.starts_with('(') => after,
            _ => "",
        };
    }
    (out + rest).into()
}

/// A number behind G or M, with the part behind the dot
#[derive(Clone, Copy)]
struct Code {
    number: u32,
    sub: Option<u32>,
}

impl Code {
    /// Nothing for a word that only starts with the letter, such as a macro of Klipper
    fn read(rest: &str) -> Read<Option<(Self, &str)>> {
        let digits =
            |text: &str| text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if rest.starts_with(|c: char| c == '_' || c.is_alphabetic()) {
            return Ok(None);
        }
        let read = |text: &str| text.parse::<u32>().map_err(|_| "invalid command");
        let (number, args) = rest.split_at(digits(rest));
        let number = read(number)?;
        let Some(after) = args.strip_prefix('.') else {
            return Ok(Some((Self { number, sub: None }, args)));
        };
        let (sub, args) = after.split_at(digits(after));
        let sub = Some(read(sub)?);
        Ok(Some((Self { number, sub }, args)))
    }
}

/// The numbers of a move
#[derive(Default)]
pub(super) struct Words {
    pub(super) xyz: [Option<f64>; 3],
    e: Option<f64>,
    i: Option<f64>,
    j: Option<f64>,
    r: Option<f64>,
}

impl Words {
    fn read(mut args: &str) -> Read<Self> {
        let mut words = Self::default();
        while let Some((&key, _)) = args.trim_start().as_bytes().split_first() {
            if !key.is_ascii_alphabetic() {
                return Err("expected a motion word");
            }
            let text = args.trim_start()[1..].trim_start();
            args = text
                .trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '+' | '-' | '.'));
            let text = &text[..text.len() - args.len()];
            // a template can leave the speed out, and firmware then keeps the last one
            if text.is_empty() && matches!(key, b'F' | b'f') {
                continue;
            }
            let n = value(text)?;
            let slot = match key.to_ascii_uppercase() {
                b'X' => &mut words.xyz[0],
                b'Y' => &mut words.xyz[1],
                b'Z' => &mut words.xyz[2],
                b'E' => &mut words.e,
                b'I' => &mut words.i,
                b'J' => &mut words.j,
                b'R' => &mut words.r,
                b'F' | b'S' | b'H' => continue,
                b'P' if n == 1.0 => continue,
                _ => return Err("unsupported motion word"),
            };
            if slot.replace(n).is_some() {
                return Err("duplicate motion word");
            }
        }
        Ok(words)
    }

    fn center(&self, start: [f64; 2], end: [f64; 2], direction: f64) -> Read<[f64; 2]> {
        match (self.r, self.i, self.j) {
            (Some(r), None, None) => {
                let [x, y] = sub(end, start);
                let chord = length([x, y]);
                let height_sq = r * r - chord * chord * 0.25;
                if chord == 0.0 || height_sq < -1e-10 {
                    return Err("impossible radius arc");
                }
                let side = direction * r.signum() * height_sq.max(0.0).sqrt() / chord;
                Ok(add(scale(add(start, end), 0.5), scale([-y, x], side)))
            }
            (None, i, j) if i.is_some() || j.is_some() => {
                Ok(add(start, [i.unwrap_or(0.0), j.unwrap_or(0.0)]))
            }
            _ => Err("arc needs either I/J or R"),
        }
    }

    pub(super) fn arc(
        &self,
        start: [f64; 2],
        end: [f64; 2],
        clockwise: bool,
        mut deposit: impl FnMut([f64; 2]) -> Read<()>,
    ) -> Read<()> {
        let direction = if clockwise { -1.0 } else { 1.0 };
        let center = self.center(start, end, direction)?;
        let [x, y] = sub(start, center);
        let [u, v] = sub(end, center);
        let radius = length([x, y]);
        // reserve part of the chord budget for rounded slicer endpoints
        let tolerance = CHORD_MM - (radius - length([u, v])).abs();
        if radius == 0.0 || tolerance <= 0.0 {
            return Err("arc endpoints disagree with center");
        }
        let angle = atan2(y, x);
        let sweep = if start == end {
            TAU
        } else {
            (direction * (atan2(v, u) - angle)).rem_euclid(TAU)
        };
        // sagitta <= radius * step² / 8
        let step = (8.0 * tolerance / radius).sqrt().min(FRAC_PI_2);
        let count = (sweep / step).ceil() as usize;
        for k in 1..count {
            let (s, c) = sin_cos(angle + direction * sweep * (k as f64 / count as f64));
            deposit(add(center, scale([c, s], radius)))?;
        }
        deposit(end)
    }
}

/// One G0, G1, G2 or G3
pub(super) struct Move {
    pub(super) code: u32,
    pub(super) start: [f64; 2],
    pub(super) end: [f64; 2],
    pub(super) words: Words,
    pub(super) extrusion: Extrusion,
}

impl Move {
    /// Whether the nozzle goes somewhere in the plane. A circle ends where it began, and no firmware follows an arc
    /// without a center
    fn is_along_plane(&self) -> bool {
        let direction = match self.code {
            0 | 1 => return self.start != self.end,
            2 => -1.0,
            _ => 1.0,
        };
        self.words
            .center(self.start, self.end, direction)
            .is_ok_and(|center| center != self.start)
    }
}

/// What a line does
pub(super) enum Step {
    /// A command that this does not follow, such as a macro
    Unknown,
    /// No motion
    Nothing,
    Move(Move),
}

/// The state that the commands of a file give to a printer
///
/// ```
/// use feruscad_files::gcode::{Extrusion, Flavor, Nozzle};
///
/// let modes = ["M83", "G91", "G90", "G92 E1"];
/// for (flavor, expected) in [
///     // G90 makes E absolute again, so the move pulls the filament back
///     (Flavor::Marlin2, Extrusion::Nothing),
///     (Flavor::RepRapFirmware, Extrusion::Deposits),
///     (Flavor::Ambiguous, Extrusion::Uncertain),
/// ] {
///     let mut nozzle = Nozzle::new(flavor);
///     for line in modes {
///         assert_eq!(nozzle.run(line), Extrusion::Nothing);
///     }
///     assert_eq!(nozzle.run("G1 X2 E0.1"), expected);
/// }
/// ```
pub struct Nozzle {
    pub(super) xyz: [f64; 3],
    offset: [f64; 3],
    relative: bool,
    extruder: Extruder,
}

impl Nozzle {
    /// At the origin, with absolute coordinates
    pub fn new(flavor: Flavor) -> Self {
        Self {
            xyz: [0.0; 3],
            offset: [0.0; 3],
            relative: false,
            extruder: Extruder::new(flavor),
        }
    }

    /// Follows one line and tells whether it puts plastic along a way in the XY plane
    ///
    /// Priming in place gives [`Extrusion::Nothing`]. So does a line that cannot be read, and then an absolute E
    /// tells nothing until another line sets the register
    pub fn run(&mut self, line: &str) -> Extrusion {
        match self.step(line) {
            Ok(Step::Move(own)) if own.extrusion != Extrusion::Nothing && own.is_along_plane() => {
                own.extrusion
            }
            Ok(_) => Extrusion::Nothing,
            Err(_) => {
                self.extruder.forget();
                Extrusion::Nothing
            }
        }
    }

    /// Follows one line. After an error the position and E can be wrong
    pub(super) fn step(&mut self, line: &str) -> Read<Step> {
        let line = command(line);
        let line = line.split('*').next().unwrap_or("").trim();
        let line = match line.strip_prefix(['N', 'n']) {
            Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit()) => rest
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .trim_start(),
            _ => line,
        };
        let Some(kind) = line.as_bytes().first() else {
            return Ok(Step::Nothing);
        };
        let kind = kind.to_ascii_uppercase();
        let code = if matches!(kind, b'G' | b'M') {
            Code::read(&line[1..])?
        } else {
            None
        };
        let Some((Code { number, sub }, args)) = code else {
            return Ok(Step::Unknown);
        };
        match (kind, number, sub) {
            (b'G', 0..=3, None) => {
                return Ok(Step::Move(self.travel(number, Words::read(args)?)?));
            }
            (b'G', 0..=3 | 5, _) => return Err("unsupported motion command"),
            (b'G', 92, None) => {
                let words = Words::read(args)?;
                for (i, axis) in words.xyz.iter().enumerate() {
                    if let Some(position) = axis {
                        self.offset[i] = self.xyz[i] - position;
                    }
                }
                if let Some(e) = words.e {
                    self.extruder.reset(e);
                }
            }
            // both take the offsets of G92 away
            (b'G', 92, Some(1 | 2)) => {
                self.offset = [0.0; 3];
                if let Some(e) = Words::read(args)?.e {
                    self.extruder.reset(e);
                }
            }
            (b'G', 92, _) => return Err("unsupported coordinate offset"),
            (b'G', 90 | 91, None) => {
                self.relative = number == 91;
                self.extruder.set_motion(self.relative);
            }
            (b'G', 17 | 21, _) | (b'G', 91, Some(1)) => {}
            (b'G', 18..=20 | 90 | 91, _) => {
                return Err("expected XY arcs, relative centers and millimeters");
            }
            (b'M', 82 | 83, None) => self.extruder.set_extrusion(number == 83),
            _ => return Ok(Step::Unknown),
        }
        Ok(Step::Nothing)
    }

    fn travel(&mut self, code: u32, words: Words) -> Read<Move> {
        let start = [self.xyz[0], self.xyz[1]];
        for (i, axis) in words.xyz.iter().enumerate() {
            if let Some(position) = axis {
                self.xyz[i] = position
                    + if self.relative {
                        self.xyz[i]
                    } else {
                        self.offset[i]
                    };
                if self.xyz[i].abs() > 1e9 {
                    return Err("position out of range");
                }
            }
        }
        let extrusion = words
            .e
            .map_or(Extrusion::Nothing, |e| self.extruder.advance(e));
        Ok(Move {
            code,
            start,
            end: [self.xyz[0], self.xyz[1]],
            words,
            extrusion,
        })
    }
}
