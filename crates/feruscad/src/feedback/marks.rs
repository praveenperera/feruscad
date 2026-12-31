//! Numbers as strokes that a nozzle of 0.4 mm prints, without a font

use crate::{Result, Solid, mm};

/// How deep the strokes go into a face
pub(super) const DEEP: f64 = 0.6;
/// From one letter to the next
const PITCH: f64 = 3.4;
/// Half of the height of a letter, with the bar under a letter that is no digit
pub(super) const HALF_HEIGHT: f64 = 2.3;
/// How far the bar under a letter reaches below its middle
pub(super) const BAR_REACH: f64 = 3.6;

/// The middle of a stroke, and how wide and how high it is
struct Stroke([f64; 4]);

/// The strokes of a digit from the top, which do not touch each other
const SEGMENTS: [Stroke; 7] = [
    Stroke([0.0, 2.0, 1.2, 0.6]),
    Stroke([-0.9, 1.0, 0.6, 1.2]),
    Stroke([0.9, 1.0, 0.6, 1.2]),
    Stroke([0.0, 0.0, 1.2, 0.6]),
    Stroke([-0.9, -1.0, 0.6, 1.2]),
    Stroke([0.9, -1.0, 0.6, 1.2]),
    Stroke([0.0, -2.0, 1.2, 0.6]),
];
/// The bar that tells an S from a 5, and a letter from a number
const BAR: Stroke = Stroke([0.0, -3.3, 2.4, 0.6]);
const LETTER_T: [Stroke; 3] = [
    Stroke([0.0, 2.0, 2.4, 0.6]),
    Stroke([0.0, -0.35, 0.6, 3.9]),
    BAR,
];
const POINT: [Stroke; 1] = [Stroke([0.0, -2.0, 0.6, 0.6])];

/// A letter that a coupon can have on it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Letter {
    Digit(u8),
    Minus,
    Point,
    /// Numbers count one side
    PerSide,
    /// Numbers count both sides together
    Total,
}

impl Letter {
    fn strokes(self) -> Vec<&'static Stroke> {
        // from the top: middle, left, right, middle, left, right, middle
        let lit = |mask: u8| (0..7).filter(move |i| mask & (0b100_0000 >> i) != 0);
        let segments = |mask| lit(mask).map(|i| &SEGMENTS[i]).collect::<Vec<_>>();
        match self {
            Self::Digit(own) => segments(match own {
                0 => 0b111_0111,
                1 => 0b001_0010,
                2 => 0b101_1101,
                3 => 0b101_1011,
                4 => 0b011_1010,
                5 => 0b110_1011,
                6 => 0b110_1111,
                7 => 0b101_0010,
                8 => 0b111_1111,
                _ => 0b111_1011,
            }),
            Self::Minus => segments(0b000_1000),
            Self::Point => POINT.iter().collect(),
            Self::PerSide => [segments(0b110_1011), vec![&BAR]].concat(),
            Self::Total => LETTER_T.iter().collect(),
        }
    }
}

/// The letters of a number, as `Display` writes it
pub(super) fn letters_of(number: &str) -> Vec<Letter> {
    number
        .bytes()
        .filter_map(|own| match own {
            b'0'..=b'9' => Some(Letter::Digit(own - b'0')),
            b'-' => Some(Letter::Minus),
            b'.' => Some(Letter::Point),
            _ => None,
        })
        .collect()
}

pub(super) fn width_of(letters: &[Letter]) -> f64 {
    PITCH * letters.len() as f64
}

/// The tools that engrave letters around a point of a level face
pub(super) fn engraving(letters: &[Letter], [x, y]: [f64; 2], face: f64) -> Result<Vec<Solid>> {
    let first = x - PITCH * (letters.len() as f64 - 1.0) / 2.0;
    let mut tools = Vec::new();
    for (i, letter) in letters.iter().enumerate() {
        let middle = first + PITCH * i as f64;
        for Stroke([dx, dy, width, height]) in letter.strokes() {
            tools.push(Solid::block(
                mm(*width),
                mm(*height),
                mm(2.0 * DEEP),
                (mm(middle + dx), mm(y + dy), mm(face)),
            )?);
        }
    }
    Ok(tools)
}
