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

/// Geometry where the cantilever root joins the rigid core.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum RootTransition {
    /// Unfilleted 90-degree re-entrant corner at the clamp.
    #[default]
    Sharp,
    /// Circular fillet of radius `r` at the root transition.
    Filleted(Length),
}

/// Three inseparable solids generated in the seated frame of the rigid core.
#[derive(Clone, Debug)]
pub struct CantileverBeam {
    root: Plane,
    pub(super) sizes: CantileverSizes,
    pub(super) root_transition: RootTransition,
    pub(super) max_travel: Option<Length>,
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
        let strain = peak_strain(length, thickness, deflection);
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
            root_transition: RootTransition::Sharp,
            max_travel: None,
            offset,
            rest: sizes.profile(plane, zero, zero)?,
            pinched: sizes.profile(plane, offset, offset)?,
            room: sizes.profile(plane, low, high)?,
            probe: None,
        })
    }

    /// Declare a circular root fillet of `radius` at the clamp transition.
    /// The radius must be positive and shorter than the free length.
    pub fn with_root_fillet(mut self, radius: Length) -> Result<Self, FlexError> {
        positive(radius)?;
        if radius >= self.sizes.length {
            return Err(FlexError::InvalidFillet);
        }
        self.root_transition = RootTransition::Filleted(radius);
        Ok(self)
    }

    /// Declare the maximum over-travel / travel-stop tip deflection.
    /// Must be at least the nominal deflection and remain below unit nominal strain.
    pub fn with_max_travel(mut self, max_travel: Length) -> Result<Self, FlexError> {
        positive(max_travel)?;
        if max_travel < self.sizes.deflection {
            return Err(FlexError::InvalidMaxTravel);
        }
        let strain = peak_strain(self.sizes.length, self.sizes.thickness, max_travel);
        if !(strain > 0.0 && strain < 1.0) {
            return Err(FlexError::ImpossibleStrain);
        }
        self.max_travel = Some(max_travel);
        Ok(self)
    }

    /// Root transition geometry declared for this arm.
    pub fn root_transition(&self) -> RootTransition {
        self.root_transition
    }

    /// Maximum over-travel / travel-stop deflection declared for this arm, if any.
    pub fn max_travel(&self) -> Option<Length> {
        self.max_travel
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

    /// Conservative envelope of the beam and rotated hook during entry.
    /// For y / L <= 0.20, this covers tip shortening up to 0.65 y² / L.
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
        let corners = [
            center + y + z,
            center + y - z,
            center - y + z,
            center - y - z,
        ];
        let supported = |p| core.kernel().distance_to(V3::from(p)) <= 1e-7;
        supported(center)
            && corners.into_iter().all(supported)
            && core.kernel().contains(behind.into())
    }

    // Extend access to the deepest possible point of the rotated pad.
    // Bound sin(theta) by theta and 1 - cos(theta) by theta² / 2.
    pub(super) fn channel(&self, side: Length, outside: f64) -> crate::Result<Solid> {
        let x = Direction(self.root.0.x());
        let y = self.outward();
        let height = self.sizes.thickness * 0.5 + self.sizes.grip;
        let theta = self.sizes.tip_angle(self.offset.abs());
        let drop = self.sizes.grip * theta + height * (0.5 * theta * theta);
        let pad = self.root.origin()
            + x * (self.sizes.length + self.sizes.grip * 0.5)
            + y * (height + self.offset - drop);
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

pub(super) fn peak_strain(length: Length, thickness: Length, travel: Length) -> f64 {
    let length = length.in_mm();
    1.5 * thickness.in_mm() * travel.in_mm() / (length * length)
}

impl CantileverSizes {
    fn tip_angle(self, travel: Length) -> f64 {
        1.5 * travel.in_mm() / self.length.in_mm()
    }

    // Bound the rigid nose about the translated free end. For local nose
    // coordinates (x,y), rotation adds at most |y| theta axially and
    // x theta laterally, since sin(theta) <= theta and cos(theta) <= 1.
    // Use the largest angle for each direction over the entire stroke.
    fn profile(self, plane: Plane, low: Length, high: Length) -> Result<Solid, FlexError> {
        let zero = Length::ZERO;
        let half = self.thickness * 0.5;
        let height = half + self.grip;
        let nose = self.grip * 2.0;
        let inward = self.tip_angle((-low).max(zero));
        let outward = self.tip_angle(high.max(zero));
        // Extend only the near edge so the box still reaches the unshortened tip.
        let y = low.abs().max(high.abs()).in_mm();
        let shortening = mm(0.65 * y * y / self.length.in_mm());
        let start = self.length - (half * inward).max(height * outward) - shortening;
        let tip = self.length + nose + (height * inward).max(half * outward);
        if start <= zero {
            return Err(FlexError::MismatchedBounds);
        }

        // Facet the end-loaded cubic up to the near edge of the nose
        // envelope. Each station moves monotonically with tip travel.
        let shift = |x: Length, travel: Length| {
            let u = x.in_mm() / self.length.in_mm();
            travel * (u * u * (3.0 - u) * 0.5)
        };
        let side = |travel: Length, edge: Length| {
            let steps = if travel == zero { 1 } else { 16 };
            (0..=steps).map(move |i| {
                let x = start * (f64::from(i) / f64::from(steps));
                Point2::new(x, edge + shift(x, travel))
            })
        };
        let mut outline = Vec::new();
        outline.extend(side(low, -half));
        let lower = shift(start, low) - half;
        let upper = shift(start, high) + half;
        let bottom = (low - half - nose * inward).min(lower);
        let top = (high + height + nose * outward).max(upper);
        if bottom < lower {
            outline.push(Point2::new(start, bottom));
        }
        outline.push(Point2::new(tip, bottom));
        if low == zero && high == zero {
            // Preserve the actual 45 degree lead on the resting solid.
            outline.push(Point2::new(tip, half));
            outline.push(Point2::new(self.length + self.grip, height));
        } else {
            outline.push(Point2::new(tip, top));
        }
        if top > upper {
            outline.push(Point2::new(start, top));
        }
        outline.extend(side(high, half).rev());
        let solid = Loop::polygon(&outline)?
            .drawing()
            .extrude_on(plane, self.width)?;
        // Check in profile coordinates even for an arbitrarily rotated clamp.
        let bottom = bottom.min(-half);
        let top = top.max(half);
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
