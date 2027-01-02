//! Straight, pre-pinched installation of generated cantilevers.
//!
//! A uniform rectangular beam is clamped at the root and carries a transverse
//! point load at its free end with zero end moment. For tip travel y, length L
//! and thickness t, the linear model gives root strain 1.5 t y / L² and tip
//! rotation 1.5 y / L radians. It requires L >= 3 t and y / L <= 0.20.
//! For y / L <= 0.20, `pinched()` and `spring_room()` conservatively cover
//! tip shortening up to 0.65 y² / L. Their bounding box for the rotating
//! nose can flag tight clearances.
//! Allow positive separation at a flush seat. A zero-gap stroke can report
//! contact even where a static overlap check permits touching faces.

mod beam;
mod evidence;
mod screen;

pub use beam::{CantileverBeam, CantileverSizes, RootTransition};
pub use evidence::{
    FailingTravel, FlexEvidence, FlexStrain, MIN_FILLET_RATIO, RootStress, StrainBasis,
    TravelStrain,
};
pub use screen::{CantileverFlex, FlexScreenReport};

use crate::{
    Basis, Direction, Fault, Length, PathChain, PathCheck, PathLeg, PathTravel, Solid, Verdict, mm,
};
use feruscad_kernel::{REACH, ShapeErrorKind};
use std::collections::HashSet;

/// Invalid input to a cantilever installation check.
#[derive(Debug, thiserror::Error)]
pub enum FlexError {
    /// A dimension or travel is outside the modeling range.
    #[error("expected a positive length within reach")]
    InvalidLength,
    /// A direction must be a unit vector along the thickness axis.
    #[error("flex must be along the positive or negative profile Y axis")]
    FlexDirection,
    /// The declared bend would reach unit strain or give an invalid result.
    #[error("expected peak bending strain strictly between zero and one")]
    ImpossibleStrain,
    /// The root fillet radius is not shorter than the free length.
    #[error("root fillet radius must be shorter than the free length")]
    InvalidFillet,
    /// Maximum over-travel must be at least the nominal deflection.
    #[error("maximum over-travel must be at least the nominal deflection")]
    InvalidMaxTravel,
    /// The release pusher cannot bear squarely on the pad.
    #[error("release probe exceeds the width or length of the hook pad")]
    ProbeSize,
    /// Missing or nonphysical material or coupon data.
    #[error("invalid strain limit, material or coupon record")]
    InvalidEvidence,
    /// At least one anchored arm is required.
    #[error("a clip needs at least one cantilever")]
    NoBeams,
    /// The generated solid does not span the declared dimensions.
    #[error("generated beam bounds do not match its profile")]
    MismatchedBounds,
    /// The root of this zero-based beam is not on a supporting core face.
    #[error("beam {0} has no rigid support at its root")]
    Unanchored(usize),
    /// A moving or stationary solid has no usable volume.
    #[error("expected a nonempty solid with finite volume")]
    EmptySolid,
    /// An empty scene cannot establish installation clearance.
    #[error("expected at least one obstacle")]
    NoObstacles,
    /// Names must identify obstacles uniquely for the path checker.
    #[error("obstacle names must be nonempty, unique and different from 'moving'")]
    ObstacleName,
    /// The SDK could not construct the geometry or stroke.
    #[error(transparent)]
    Geometry(#[from] Fault),
}

fn positive(size: Length) -> Result<(), FlexError> {
    if size > Length::ZERO && size.in_mm() <= REACH {
        Ok(())
    } else {
        Err(FlexError::InvalidLength)
    }
}

fn validate_solid(solid: &Solid) -> Result<(), FlexError> {
    if solid.kernel().points().is_empty() || solid.triangle_count() == 0 {
        return Err(FlexError::EmptySolid);
    }
    let volume = solid.kernel().volume();
    if volume.is_finite() && volume > 0.0 {
        Ok(())
    } else {
        Err(FlexError::EmptySolid)
    }
}

/// One geometric check. Travel is measured from the start of the full stroke.
#[derive(Clone, Debug, PartialEq)]
pub enum FlexCheck {
    /// Clear for the modeled geometry.
    Clear,
    /// The rigid body met an obstacle.
    CoreCollision {
        /// Name of the stationary solid.
        obstacle: String,
        /// Travel to first contact.
        travel: Length,
    },
    /// The pinched beam met an obstacle.
    BeamCollision {
        /// Name of the stationary solid.
        obstacle: String,
        /// Travel to first contact.
        travel: Length,
    },
    /// The clip or a stationary backing wall blocks flexure.
    SpringRoomBlocked(String),
    /// A stationary solid occupies the seated return envelope.
    TrappedReturn(String),
    /// Clearance could not be established.
    NotClear(String),
}

impl FlexCheck {
    /// Clearance on the generated facets, within kernel tolerances.
    pub fn verdict(&self) -> Verdict {
        match self {
            Self::Clear => Verdict::Holds(Basis::Bounded),
            Self::NotClear(_) => Verdict::NotClear,
            _ => Verdict::Fails(Basis::Bounded),
        }
    }
}

/// Results for one arm, in input order.
#[derive(Clone, Debug, PartialEq)]
pub struct BeamReport {
    /// Full stroke with the hook pinched.
    pub beam_entry: FlexCheck,
    /// Clearance inside the clip and throughout the seated flex stroke.
    /// Other arms reserve their full envelopes so they can move independently.
    pub spring_room: FlexCheck,
    /// Return through the entire pocket to the undeformed shape.
    pub seated_return: FlexCheck,
    /// Elastic strain and evidence limitations.
    pub strain: FlexStrain,
}

/// Coverage of pusher access and withdrawal back along the entry stroke.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceRelease {
    /// All pushers were specified, or a known failure decides release.
    Checked(Verdict),
    /// No claim of removal.
    Unchecked {
        /// Why removal remains open.
        reason: &'static str,
    },
}

/// Installation results and separate service coverage.
#[derive(Clone, Debug, PartialEq)]
pub struct FlexReport {
    /// Checked distance, extended to start outside all obstacles.
    pub stroke: Length,
    /// The unchanged rigid body against every obstacle.
    pub rigid_core: FlexCheck,
    /// One entry per cantilever.
    pub beams: Vec<BeamReport>,
    /// Material or coupon record used for every arm.
    pub evidence: FlexEvidence,
    /// Whether the clip can be released and withdrawn.
    pub service_release: ServiceRelease,
    removal_requested: bool,
}

impl FlexReport {
    /// Installation alone. A passing analytic strain screen leaves this
    /// inconclusive until a physical coupon supports the required strain.
    pub fn installation_verdict(&self) -> Verdict {
        let mut result = self.rigid_core.verdict();
        for beam in &self.beams {
            result = combine(result, beam.beam_entry.verdict());
            result = combine(result, beam.spring_room.verdict());
            result = combine(result, beam.seated_return.verdict());
            result = combine(result, beam.strain.verdict);
        }
        result
    }

    /// All requested checks. Missing access keeps requested removal open.
    pub fn verdict(&self) -> Verdict {
        let install = self.installation_verdict();
        match self.service_release {
            ServiceRelease::Checked(service) => combine(install, service),
            ServiceRelease::Unchecked { .. } if self.removal_requested => {
                combine(install, Verdict::NotClear)
            }
            ServiceRelease::Unchecked { .. } => install,
        }
    }
}

fn combine(a: Verdict, b: Verdict) -> Verdict {
    match (a, b) {
        (Verdict::Fails(basis), _) | (_, Verdict::Fails(basis)) => Verdict::Fails(basis),
        (Verdict::Holds(x), Verdict::Holds(y)) => Verdict::Holds(x.min(y)),
        _ => Verdict::NotClear,
    }
}

/// A rigid body and one or more independently pinched cantilevers, all
/// modeled in their seated positions. The core includes every peg, boss,
/// backing rib and other rigid feature. No part of it is ever subtracted.
///
/// Assumes the arms are pinched before entry and held until seated.
/// This checks geometric feasibility and elastic strain, without claiming
/// passive cam action, retention force or print survival.
#[derive(Clone, Debug)]
pub struct FlexInstall {
    rigid_core: Solid,
    beams: Vec<CantileverBeam>,
    approach: Direction,
    distance: Length,
    evidence: FlexEvidence,
    removal: bool,
}

impl FlexInstall {
    /// Slide along `approach` from at least `distance` before the seat.
    pub fn new(
        rigid_core: Solid,
        beams: Vec<CantileverBeam>,
        approach: Direction,
        distance: Length,
        evidence: FlexEvidence,
    ) -> Result<Self, FlexError> {
        positive(distance)?;
        validate_solid(&rigid_core)?;
        evidence.validate()?;
        if beams.is_empty() {
            return Err(FlexError::NoBeams);
        }
        for (i, beam) in beams.iter().enumerate() {
            if !beam.anchored(&rigid_core) {
                return Err(FlexError::Unanchored(i));
            }
        }
        Ok(Self {
            rigid_core,
            beams,
            approach,
            distance,
            evidence,
            removal: false,
        })
    }

    /// Require straight access to press every hook and clearance for the
    /// pinched clip on the way out. Assumes the pinch can be maintained
    /// after pressing. Pad contact during rotation, hand space and tool
    /// handling are outside this access check.
    #[must_use]
    pub fn with_removal(mut self) -> Self {
        self.removal = true;
        self
    }

    fn moving(&self) -> impl Iterator<Item = &Solid> {
        std::iter::once(&self.rigid_core).chain(self.beams.iter().map(CantileverBeam::spring_room))
    }

    /// Check all named stationary solids, which may touch one another.
    /// Names must be unique, nonempty and different from "moving".
    pub fn check(&self, obstacles: &[(&str, &Solid)]) -> Result<FlexReport, FlexError> {
        if obstacles.is_empty() {
            return Err(FlexError::NoObstacles);
        }
        let mut names = HashSet::from(["moving"]);
        for &(name, solid) in obstacles {
            validate_solid(solid)?;
            if name.trim().is_empty() || !names.insert(name) {
                return Err(FlexError::ObstacleName);
            }
        }

        // Project the entire clip (including the room to pre-pinch) past
        // the nearest face of every obstacle, even for a short input stroke.
        let outside = extent(self.moving(), self.approach)
            + extent(obstacles.iter().map(|pair| pair.1), -self.approach);
        let stroke = mm(self.distance.in_mm().max(outside + 1.0));
        positive(stroke)?;
        let path = PathChain::new(vec![PathLeg::Slide {
            direction: self.approach,
            distance: stroke,
        }])?;
        let sweep = |solid: &Solid| {
            let start = solid.moved(-self.approach * stroke)?;
            path.verify(&start, obstacles, Length::ZERO)
        };
        let rigid_core = contact(sweep(&self.rigid_core), |obstacle, travel| {
            FlexCheck::CoreCollision { obstacle, travel }
        });
        let mut beams = Vec::with_capacity(self.beams.len());
        for (i, beam) in self.beams.iter().enumerate() {
            let beam_entry = contact(sweep(beam.pinched()), |obstacle, travel| {
                FlexCheck::BeamCollision { obstacle, travel }
            });
            let mut spring_room = FlexCheck::Clear;
            for (other, solid) in self.moving().enumerate() {
                if other == i + 1 {
                    continue;
                }
                check_space(
                    &mut spring_room,
                    &overlaps(beam.spring_room(), solid),
                    || {
                        let name = if other == 0 {
                            "rigid core".to_owned()
                        } else {
                            format!("beam {}", other - 1)
                        };
                        FlexCheck::SpringRoomBlocked(name)
                    },
                );
            }
            let mut seated_return = FlexCheck::Clear;
            for &(name, solid) in obstacles {
                // A stationary obstruction anywhere in the spring room
                // also blocks the reverse motion at the seat.
                let overlap = overlaps(beam.spring_room(), solid);
                check_space(&mut spring_room, &overlap, || {
                    FlexCheck::SpringRoomBlocked(name.into())
                });
                check_space(&mut seated_return, &overlap, || {
                    FlexCheck::TrappedReturn(name.into())
                });
            }
            beams.push(BeamReport {
                beam_entry,
                spring_room,
                seated_return,
                strain: self
                    .evidence
                    .check(beam.sizes, beam.root_transition, beam.max_travel),
            });
        }
        let mut report = FlexReport {
            stroke,
            rigid_core,
            beams,
            evidence: self.evidence.clone(),
            service_release: ServiceRelease::Unchecked {
                reason: "removal was not requested",
            },
            removal_requested: self.removal,
        };
        if self.removal {
            report.service_release = self.release(obstacles, report.installation_verdict());
        }
        Ok(report)
    }

    // The return envelope in reverse covers pinching in place. Straight
    // withdrawal with that same pinch visits exactly the poses checked by
    // both continuous entry sweeps, including the immutable core.
    fn release(&self, obstacles: &[(&str, &Solid)], mut result: Verdict) -> ServiceRelease {
        let mut channels: Vec<Solid> = Vec::new();
        let mut missing_probe = false;
        for (i, beam) in self.beams.iter().enumerate() {
            let Some(side) = beam.probe else {
                missing_probe = true;
                continue;
            };
            if beam.offset > Length::ZERO {
                result = Verdict::Fails(Basis::Bounded);
                continue;
            }
            let fixed = obstacles.iter().map(|pair| pair.1);
            let outside = extent(self.moving().chain(fixed.clone()), beam.outward()) + 1.0;
            let Ok(channel) = beam.channel(side, outside) else {
                result = combine(result, Verdict::NotClear);
                continue;
            };
            let others = self
                .moving()
                .enumerate()
                .filter_map(|(j, solid)| (j != i + 1).then_some(solid));
            for solid in others.chain(fixed).chain(&channels) {
                let access = match overlaps(&channel, solid) {
                    Ok(false) => Verdict::Holds(Basis::Bounded),
                    Ok(true) => Verdict::Fails(Basis::Bounded),
                    Err(_) => Verdict::NotClear,
                };
                result = combine(result, access);
            }
            channels.push(channel);
        }
        if missing_probe && !matches!(result, Verdict::Fails(_)) {
            ServiceRelease::Unchecked {
                reason: "a beam has no release access probe",
            }
        } else {
            ServiceRelease::Checked(result)
        }
    }
}

fn extent<'a>(solids: impl Iterator<Item = &'a Solid>, way: Direction) -> f64 {
    solids
        .flat_map(|solid| solid.kernel().points().iter())
        .map(|point| point.dot(way.0.vector()))
        .fold(f64::NEG_INFINITY, f64::max)
}

fn contact(
    result: crate::Result<PathCheck>,
    collision: impl FnOnce(String, Length) -> FlexCheck,
) -> FlexCheck {
    match result {
        Ok(PathCheck::Clear) => FlexCheck::Clear,
        Ok(PathCheck::Collides {
            obstacle,
            first_contact: PathTravel::Slide(travel),
            ..
        }) => collision(obstacle, travel),
        Ok(PathCheck::NotClear { reason, .. }) | Err(reason) => {
            FlexCheck::NotClear(reason.to_string())
        }
        Ok(_) => FlexCheck::NotClear("unexpected result for a zero-gap slide".into()),
    }
}

// Face contact at an attachment is intentional. Require shared material
// for a static obstruction, subject to kernel Boolean tolerances.
fn overlaps(one: &Solid, other: &Solid) -> crate::Result<bool> {
    match one.kernel().intersect(other.kernel()) {
        Ok(_) => Ok(true),
        Err(e) if e.kind == ShapeErrorKind::Nothing => Ok(false),
        Err(e) => Err(Fault::of_shape("spring room", e)),
    }
}

fn check_space(
    check: &mut FlexCheck,
    overlap: &crate::Result<bool>,
    blocked: impl FnOnce() -> FlexCheck,
) {
    match overlap {
        Ok(true) => *check = blocked(),
        Err(e) if *check == FlexCheck::Clear => *check = FlexCheck::NotClear(e.to_string()),
        _ => {}
    }
}
