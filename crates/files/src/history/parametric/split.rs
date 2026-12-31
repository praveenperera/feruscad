//! Geometry shared by SDK split parts and numbered fit selectors.
mod outline;
pub mod pins;
pub mod touch;
use feruscad_kernel::{Id, V3};
use std::cmp::Ordering;
/// Points this close to a plane are on it. Cuts at an angle round their points
pub const ON_PLANE: f64 = 1e-5;

/// The sides of a seam
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Half {
    /// The normal of the plane points away from it
    Behind,
    /// The normal of the plane points into it
    Front,
}

/// The number of a piece, counting along the normal of the first seam, then of the second one, and
/// so on
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CellId(usize);

impl Id for CellId {
    fn new(row: usize) -> Self {
        Self(row)
    }
    fn row(self) -> usize {
        self.0
    }
}

/// A plane that a joint has to keep away from, with the joints that lie along it
#[derive(Clone, Copy)]
pub struct Fence {
    /// Point in the plane.
    pub at: V3,
    /// Plane normal.
    pub normal: V3,
    /// Reserved width.
    pub width: f64,
}

fn by_size(a: f64, b: f64) -> Ordering {
    a.partial_cmp(&b).unwrap_or(Ordering::Equal)
}

use super::{FitClass, PlannedPrinter, ResolvedSplit, SeamJoint};
use feruscad_kernel::{self as k, Affine, Solid, v3};

struct Piece {
    solid: Solid,
    sides: Vec<Half>,
}

fn local(frame: Affine) -> Affine {
    let back = Affine {
        x: v3(frame.x.x, frame.y.x, frame.z.x),
        y: v3(frame.x.y, frame.y.y, frame.z.y),
        z: v3(frame.x.z, frame.y.z, frame.z.z),
        origin: k::ORIGIN,
    };
    Affine {
        origin: -back.vector(frame.origin),
        ..back
    }
}

/// Apply the same behind-first ordering as the printed files. A seam
/// crossing disjoint bodies numbers each connected component separately.
fn divide(stock: &Solid, split: &ResolvedSplit) -> Result<Vec<Piece>, String> {
    let mut pieces = vec![Piece {
        solid: stock.clone(),
        sides: vec![],
    }];
    for seam in &split.seams {
        let before = pieces.len();
        let mut next = Vec::new();
        for piece in pieces {
            let halves = piece.solid.halved(seam.plane).map_err(text)?;
            for (half, solid) in [(Half::Behind, halves.back), (Half::Front, halves.front)] {
                let Some(solid) = solid else { continue };
                let mut bodies = solid.bodies().map_err(text)?;
                let order = |s: &Solid| s.bounds().center().dot(v3(1., 0.01, 0.0001));
                bodies.sort_by(|a, b| by_size(order(a), order(b)));
                for solid in bodies {
                    let mut sides = piece.sides.clone();
                    sides.push(half);
                    next.push(Piece { solid, sides });
                }
            }
        }
        if next.len() <= before {
            return Err("seam does not divide the part".into());
        }
        pieces = next;
    }
    Ok(pieces)
}

fn text(error: impl ToString) -> String {
    error.to_string()
}

pub(super) fn selected(
    stock: &Solid,
    split: &ResolvedSplit,
    printer: Option<PlannedPrinter>,
    number: usize,
    pin: bool,
) -> Result<Solid, String> {
    let pieces = divide(stock, split)?;
    let mut shaped: Vec<_> = pieces.iter().map(|p| p.solid.clone()).collect();
    let mut pins = Vec::new();
    let mut reaches = vec![0.; split.seams.len()];
    for (i, seam) in split.seams.iter().enumerate() {
        let (diameter, depth, count, wall, gap, upright, fixed) = match seam.joint {
            SeamJoint::Flat => continue,
            SeamJoint::Pins {
                diameter,
                depth,
                count,
                wall,
                gap,
                upright_holes,
                fixed,
            } => (diameter, depth, count, wall, gap, upright_holes, fixed),
            _ => return Err("cannot resolve this joint for a numbered wall".into()),
        };
        let p = printer.ok_or("pin fit needs printer calibration")?;
        let gap = match gap {
            FitClass::Press => p.press,
            FitClass::Snug => p.snug,
            FitClass::Sliding => p.sliding,
            FitClass::Loose => p.loose,
        } + if upright {
            p.hole_compensation / 2.
        } else {
            0.
        };
        if gap.abs() >= diameter / 4. {
            return Err("gap too large for the pin".into());
        }
        let reach = depth + 0.5_f64.max(gap);
        reaches[i] = reach;
        let layout = pins::Layout {
            radius: diameter / 2.,
            gap,
            reach,
            wall,
            count: count as usize,
        };
        let frame = Affine::onto(seam.plane);
        let back = local(frame);
        let fences = split
            .seams
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(j, s)| Fence {
                at: back.point(s.plane.origin()),
                normal: back.vector(s.plane.normal().vector()),
                width: reaches[j],
            })
            .collect::<Vec<_>>();
        let locals = pieces
            .iter()
            .map(|p| p.solid.moved(back).map_err(text))
            .collect::<Result<Vec<_>, _>>()?;
        let rims = |half| {
            pieces
                .iter()
                .enumerate()
                .filter(|(_, p)| p.sides[i] == half)
                .flat_map(|(j, _)| touch::rims(CellId(j), &locals[j], half))
                .collect::<Vec<_>>()
        };
        let backs = rims(Half::Behind);
        for front in rims(Half::Front) {
            for behind in &backs {
                let (a, b) = (front.cell.row(), behind.cell.row());
                if pieces[a]
                    .sides
                    .iter()
                    .zip(&pieces[b].sides)
                    .enumerate()
                    .any(|(j, (x, y))| j != i && x != y)
                {
                    continue;
                }
                let touch = touch::Touch::of(&front, behind);
                if touch.edges().is_empty() {
                    continue;
                }
                let (places, _) = layout.places(&touch, &locals[a], &locals[b], &fences);
                if places.len() != layout.count {
                    return Err("not enough room for pins".into());
                }
                for at in places {
                    let options = k::RoundOptions {
                        at: v3(at.x, at.y, 0.),
                        axis: k::Direction::Z,
                        centered: true,
                        tolerance: k::Tolerance::default(),
                    };
                    let hole = k::cylinder(diameter / 2. + gap, 2. * reach, options)
                        .and_then(|s| s.moved(frame))
                        .map_err(text)?;
                    shaped[a] = shaped[a].cut(&hole).map_err(text)?;
                    if fixed {
                        let root = pins::fixed_pin(at, diameter / 2., depth, 1.)
                            .and_then(|s| s.moved(frame))
                            .map_err(text)?;
                        shaped[b] = shaped[b].union(&root).map_err(text)?;
                        continue;
                    }
                    shaped[b] = shaped[b].cut(&hole).map_err(text)?;
                    let solid = super::joinery::loose_pin(at, diameter, depth)
                        .and_then(|s| s.moved(frame))
                        .map_err(text)?;
                    pins.push((a.max(b), solid));
                }
            }
        }
    }
    let index = number.checked_sub(1).ok_or("numbering starts at one")?;
    if pin {
        pins.sort_by_key(|(later, _)| *later);
        pins.into_iter()
            .nth(index)
            .map(|(_, s)| s)
            .ok_or_else(|| format!("missing pin {number}"))
    } else {
        shaped
            .into_iter()
            .nth(index)
            .ok_or_else(|| format!("missing piece {number}"))
    }
}
