//! Finds places for round pins, and makes the pins and their holes

use feruscad_files::parametric::split::pins::Layout;
pub(super) use feruscad_files::parametric::split::pins::{Wall, near_plane};
use std::f64::consts::PI;

use feruscad_kernel::{
    self as kernel, AtLeast, AtMost, Direction, RoundOptions, ShapeError, Tolerance, V2, cylinder,
    v3,
};
use feruscad_units::Length;

use crate::fault::{FaultCode, Result};
use crate::joint::Pins;
use crate::printer::{Fit, Gap, Printer};
use crate::require::{GAP_WITHIN, GapLimits};
use crate::text::tidy;

use super::touch::Touch;
use super::{Between, Cutter, Fence, LAP};

/// How far a hole goes on behind its pin, for glue and dust. A wider gap than this one is there too
const END: f64 = 0.5;

/// Pins in numbers, for the gaps of a printer
pub(super) struct PinTool {
    radius: f64,
    /// Between a pin and its hole, with all allowances
    gap: f64,
    depth: f64,
    wall: f64,
    count: usize,
    fixed: bool,
    /// What the gap was asked as
    pub(super) wanted: Gap,
    pub(super) upright_holes: bool,
}

/// Whether pins with this gap in the model go in with force, and may touch their holes
fn presses(wanted: Gap, gap: f64) -> bool {
    wanted == Gap::Fit(Fit::Press) && tidy(gap - GAP_WITHIN) <= 0.0
}

/// A hole through the cut, with its axis at this place
pub(super) struct Pin {
    pub(super) at: V2,
    pub(super) between: Between,
}

impl PinTool {
    pub(super) fn new(p: &Pins, cutter: &Cutter, printer: &Printer, bias: Length) -> Result<Self> {
        let allowance = if p.upright_holes {
            printer.hole(Length::ZERO).in_mm() / 2.0
        } else {
            0.0
        };
        let gap = printer.gap_with(p.gap, bias).in_mm() + allowance;
        let diameter = p.diameter.in_mm();
        if gap.abs() >= diameter / 4.0 {
            let reason = format!(
                "the gap of {} does not go with the pins of seam {}",
                Length::mm(gap),
                cutter.number
            );
            return Err(cutter.refused(FaultCode::BadOptions, reason));
        }
        if !presses(p.gap, gap) {
            GapLimits::for_gap(printer, p.gap, bias, allowance, GAP_WITHIN)
                .map_err(|e| cutter.no_gap(&e))?;
        }
        Ok(Self {
            radius: diameter / 2.0,
            gap,
            depth: p.depth.in_mm(),
            wall: p.wall.in_mm(),
            count: p.count,
            fixed: p.fixed,
            wanted: p.gap,
            upright_holes: p.upright_holes,
        })
    }

    /// Whether the pins are part of the piece behind the plane
    pub(super) fn is_fixed(&self) -> bool {
        self.fixed
    }

    /// Whether the fit is one with force. A press fit in a hole that prints much smaller is a gap in
    /// the model, and is measured as one
    pub(super) fn presses(&self) -> bool {
        presses(self.wanted, self.gap)
    }

    /// Whether a fixed press pin needs to pull the cut faces apart so touching faces (`0 mm`)
    /// cannot satisfy `[least, most]` vacuously. Deeper overlaps stay unpulled so short pins keep
    /// their full cylindrical shaft in the hole
    pub(super) fn pulls_press(&self) -> bool {
        tidy(self.gap + GAP_WITHIN) >= 0.0
    }

    pub(super) fn depth(&self) -> f64 {
        self.depth
    }

    /// How far the holes reach away from the plane
    pub(super) fn reach(&self) -> f64 {
        self.depth + END.max(self.gap)
    }

    /// A pin prints upright, on the chamfered end of a round
    pub(super) fn least_contact(&self) -> f64 {
        PI * self.radius * self.radius / 2.0
    }

    /// The hole through both pieces
    pub(super) fn hole(&self, at: V2) -> std::result::Result<kernel::Solid, ShapeError> {
        round(self.radius + self.gap, 2.0 * self.reach(), at)
    }

    /// A pin of its own, which reaches into both pieces
    pub(super) fn loose_pin(&self, at: V2) -> std::result::Result<kernel::Solid, ShapeError> {
        feruscad_files::parametric::joinery::loose_pin(at, self.diameter(), self.depth)
    }

    pub(super) fn diameter(&self) -> f64 {
        self.radius * 2.
    }

    /// A pin that grows out of the piece behind the plane
    pub(super) fn fixed_pin(&self, at: V2) -> std::result::Result<kernel::Solid, ShapeError> {
        feruscad_files::parametric::split::pins::fixed_pin(at, self.radius, self.depth, LAP)
    }

    /// The empty space around one pin when it is in its hole
    pub(super) fn space(&self) -> std::result::Result<f64, ShapeError> {
        let origin = V2::default();
        Ok(if self.fixed {
            // the pin begins inside of its own piece, and that much of it fills no hole
            round(self.radius + self.gap, self.reach(), origin)?.volume()
                - self.fixed_pin(origin)?.volume()
                + round(self.radius, LAP, origin)?.volume()
        } else {
            self.hole(origin)?.volume() - self.loose_pin(origin)?.volume()
        })
    }

    /// Finds the places where two pieces touch
    pub(super) fn places(
        &self,
        cutter: &Cutter,
        touch: &Touch,
        front: &kernel::Solid,
        back: &kernel::Solid,
        fences: &[Fence],
    ) -> Result<Vec<Pin>> {
        let layout = Layout {
            radius: self.radius,
            gap: self.gap,
            reach: self.reach(),
            wall: self.wall,
            count: self.count,
        };
        let (chosen, best) = layout.places(touch, front, back, fences);
        let need = self.radius + self.gap.max(0.) + self.wall;
        if chosen.len() < self.count {
            let diameter = Length::mm(2.0 * self.radius);
            // rounded apart, so that they never look the same
            let room = Length::mm(AtMost(best.1.max(0.0)).number());
            let need = Length::mm(AtLeast(need).number());
            let found = if chosen.is_empty() {
                format!(
                    "the widest place there has {} around the middle of a pin, and a pin of \
                     {diameter} with a wall of {} needs {}",
                    room,
                    Length::mm(self.wall),
                    need
                )
            } else {
                format!(
                    "there is room for {} of {} pins of {diameter}",
                    chosen.len(),
                    self.count
                )
            };
            let reason = format!(
                "seam {} cuts through material that is too thin for its pins: {found}",
                cutter.number
            );
            let mut fault = cutter
                .refused(FaultCode::NoRoom, reason)
                .at(cutter.place(v3(best.0.x, best.0.y, 0.0)))
                .hint("move the seam, or use smaller or fewer pins");
            if chosen.is_empty() {
                fault = fault.measured(room, need);
            }
            return Err(fault);
        }
        let between = Between {
            front: touch.front.cell,
            back: touch.back.cell,
        };
        Ok(chosen.into_iter().map(|at| Pin { at, between }).collect())
    }
}

/// A round bar along z, with its middle on the plane
fn round(radius: f64, height: f64, at: V2) -> std::result::Result<kernel::Solid, ShapeError> {
    let options = RoundOptions {
        at: v3(at.x, at.y, 0.0),
        axis: Direction::Z,
        centered: true,
        tolerance: Tolerance::default(),
    };
    cylinder(radius, height, options)
}
