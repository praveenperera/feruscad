//! A uniform arm with a flat push pad and a 45 degree lead.

use super::{FlexError, extent, positive};
use crate::{Direction, Length, Loop, Plane, Point2, Solid, mm};
use feruscad_kernel::V3;

/// Rectangular cantilever with equal root and tip thickness.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CantileverSizes {
    /// Free length from the clamp to the back of the hook.
    pub length: Length,
    /// Constant thickness in the bending direction.
    pub thickness: Length,
    /// Width perpendicular to the profile.
    pub width: Length,
    /// Hook overhang. The push pad and lead each run this far along the arm.
    pub grip: Length,
    /// Required lateral travel of the hook, including clearance.
    pub deflection: Length,
}

/// Three inseparable solids generated in the seated frame of the rigid core.
#[derive(Clone, Debug)]
pub struct CantileverBeam {
    root: Plane,
    pub(super) sizes: CantileverSizes,
    pub(super) offset: Length,
    rest: Solid,
    pinched: Solid,
    room: Solid,
    pub(super) probe: Option<Length>,
}

impl CantileverBeam {
    /// The profile plane is centered on the clamp face. Its local X runs to
    /// the hook, local Y points out of the hook and its normal spans the width.
    /// Flex must be along either sign of local Y. Both signs generate actual
    /// geometry, so a reversed pinch is checked against the lip too.
    pub fn new(root: Plane, sizes: CantileverSizes, flex: Direction) -> Result<Self, FlexError> {
        let CantileverSizes {
            length,
            thickness,
            width,
            grip,
            deflection,
        } = sizes;
        for size in [length, thickness, width, grip, deflection] {
            positive(size)?;
        }
        let strain = sizes.peak_strain();
        if !(strain > 0.0 && strain < 1.0) {
            return Err(FlexError::ImpossibleStrain);
        }
        let y = root.0.y().vector();
        let way = flex.0.vector();
        let offset = if (way + y).len() <= 1e-9 {
            -deflection
        } else if (way - y).len() <= 1e-9 {
            deflection
        } else {
            return Err(FlexError::FlexDirection);
        };
        let plane = root.moved(-root.normal() * (width * 0.5))?;
        let zero = Length::ZERO;
        let (low, high) = if offset < zero {
            (offset, zero)
        } else {
            (zero, offset)
        };
        Ok(Self {
            root,
            sizes,
            offset,
            rest: sizes.profile(plane, zero, zero)?,
            pinched: sizes.profile(plane, offset, offset)?,
            room: sizes.profile(plane, low, high)?,
            probe: None,
        })
    }

    /// Request access for a square-ended pusher centered on the hook pad.
    /// The side length must fit on the pad in both directions.
    pub fn with_release_access(mut self, side: Length) -> Result<Self, FlexError> {
        positive(side)?;
        if side > self.sizes.width || side > self.sizes.grip {
            return Err(FlexError::ProbeSize);
        }
        self.probe = Some(side);
        Ok(self)
    }

    /// Undeformed beam and hook.
    pub fn rest(&self) -> &Solid {
        &self.rest
    }

    /// Beam and hook held aside throughout the straight stroke.
    pub fn pinched(&self) -> &Solid {
        &self.pinched
    }

    /// Whole volume occupied between the generated positions, including both ends.
    pub fn spring_room(&self) -> &Solid {
        &self.room
    }

    pub(super) fn anchored(&self, core: &Solid) -> bool {
        let center = self.root.origin();
        let behind = center - Direction(self.root.0.x()) * mm(1e-6);
        let y = self.outward() * (self.sizes.thickness * 0.5);
        let z = self.root.normal() * (self.sizes.width * 0.5);
        let corners = [center + y + z, center + y - z, center - y + z, center - y - z];
        let supported = |p| core.kernel().distance_to(V3::from(p)) <= 1e-7;
        supported(center)
            && corners.into_iter().all(supported)
            && core.kernel().contains(behind.into())
    }

    // The access channel ends on the pinched pad, covering both the
    // approach to the resting hook and the full inward push.
    pub(super) fn channel(&self, side: Length, outside: f64) -> crate::Result<Solid> {
        let x = Direction(self.root.0.x());
        let y = self.outward();
        let pad = self.root.origin()
            + x * (self.sizes.length + self.sizes.grip * 0.5)
            + y * (self.sizes.thickness * 0.5 + self.sizes.grip + self.offset);
        let depth = outside - V3::from(pad).dot(y.0.vector());
        let plane = Plane::facing(pad, y)?.with_x(x)?;
        Loop::rectangle(side, side)?
            .drawing()
            .extrude_on(plane, mm(depth))
    }

    pub(super) fn outward(&self) -> Direction {
        Direction(self.root.0.y())
    }
}

impl CantileverSizes {
    /// Peak root strain of a uniform, end-loaded beam in small deflection
    /// theory, 1.5 t y / L². All three lengths are in mm.
    pub(super) fn peak_strain(self) -> f64 {
        let length = self.length.in_mm();
        1.5 * self.thickness.in_mm() * self.deflection.in_mm() / (length * length)
    }

    // The modeled arm has piecewise linear sides through stations of the
    // end-loaded cubic u²(3-u)/2. Each section translates laterally, with
    // the nose held parallel. At every x the displacement is monotone in
    // tip travel, so the two extreme sides bound the entire return exactly
    // for this faceted model. There is no sampling in travel.
    fn profile(self, plane: Plane, low: Length, high: Length) -> Result<Solid, FlexError> {
        let half = self.thickness * 0.5;
        let mut outline = Vec::new();
        let side = |travel: Length, edge: Length| {
            let steps = if travel == Length::ZERO { 1 } else { 16 };
            (0..=steps).map(move |i| {
                let u = f64::from(i) / f64::from(steps);
                let shift = travel * (u * u * (3.0 - u) * 0.5);
                Point2::new(self.length * u, edge + shift)
            })
        };
        outline.extend(side(low, -half));
        let tip = self.length + self.grip * 2.0;
        let top = half + high;
        outline.extend([
            Point2::new(tip, low - half),
            Point2::new(tip, top),
            Point2::new(self.length + self.grip, top + self.grip),
            Point2::new(self.length, top + self.grip),
        ]);
        outline.extend(side(high, half).rev());
        let solid = Loop::polygon(&outline)?
            .drawing()
            .extrude_on(plane, self.width)?;
        // Check in profile coordinates even for an arbitrarily rotated clamp.
        let zero = Length::ZERO;
        let bottom = low.min(zero) - half;
        let top = (top + self.grip).max(half);
        for (axis, min, max) in [
            (Direction(plane.0.x()), zero, tip),
            (Direction(plane.0.y()), bottom, top),
            (plane.normal(), zero, self.width),
        ] {
            let origin = V3::from(plane.origin()).dot(axis.0.vector());
            let start = -extent(std::iter::once(&solid), -axis) - origin;
            let end = extent(std::iter::once(&solid), axis) - origin;
            if (start - min.in_mm()).abs() > 1e-7 || (end - max.in_mm()).abs() > 1e-7 {
                return Err(FlexError::MismatchedBounds);
            }
        }
        Ok(solid)
    }
}
