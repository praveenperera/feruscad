//! Continuous clearance along a sequence of world-space slides and turns.
//!
//! Supply the moving solid in its starting pose. For installation this is the
//! approach pose, for withdrawal it is the seated pose. Axes and obstacles
//! remain fixed in world coordinates throughout.

use crate::motion_certificate::{
    self as proof, Certificate, Claim, Options, Outcome, Segment, Track,
};
use crate::{
    Angle, Axis, Direction, Drive, Fault, FaultCode, Follow, Length, Motion, Move, Point3, Pushed,
    Result, Solid, degrees, mm,
};
use feruscad_kernel::{self as kernel, MotionError, Placement};

const MOVING: &str = "moving";

/// One increment relative to the preceding endpoint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathLeg {
    /// A straight translation.
    Slide {
        /// World direction of travel.
        direction: Direction,
        /// Positive travel along the direction.
        distance: Length,
    },
    /// A rotation around a fixed line.
    Turn {
        /// A world point on the line.
        axis_point: Point3,
        /// Direction of the rotation axis.
        axis: Direction,
        /// Signed rotation, positive counterclockwise seen from the axis tip.
        angle: Angle,
    },
}

/// Position along a leg, counted from zero at its start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathTravel {
    /// Distance slid.
    Slide(Length),
    /// Signed angle turned.
    Turn(Angle),
}

/// Result of checking the chain in traversal order. Leg indices start at zero.
#[derive(Clone, Debug, PartialEq)]
pub enum PathCheck {
    /// Every leg kept the required clearance.
    Clear,
    /// First contact, or a closest approach below the required gap on a non-contacting leg.
    Blocked {
        /// First failing leg.
        leg_index: usize,
        /// Name of the stationary solid.
        obstacle: String,
        /// Kernel travel at the witness, without display rounding.
        at: PathTravel,
        /// Midpoint of the nearest points in world coordinates.
        place: Point3,
        /// Zero for contact, positive for a clearance shortfall.
        gap: Length,
    },
    /// Clearance could not be resolved.
    NotClear {
        /// First unresolved leg.
        leg_index: usize,
        /// Why the check could not finish.
        reason: Fault,
    },
}

/// Nonempty path with a rigid placement at every junction, including both ends.
#[derive(Clone, Debug, PartialEq)]
pub struct PathChain {
    legs: Vec<PathLeg>,
    poses: Vec<Placement>,
}

impl PathLeg {
    fn increment(self) -> Result<Move> {
        match self {
            Self::Slide {
                direction,
                distance,
            } if distance > Length::ZERO && distance.in_mm() <= kernel::REACH => {
                Ok(Move::shift(direction * distance))
            }
            Self::Turn {
                axis_point,
                axis,
                angle,
            } if angle != Angle::ZERO
                && angle.in_degrees().abs() <= kernel::REACH
                && kernel::V3::from(axis_point).is_in_reach() =>
            {
                Ok(Move::turn(
                    angle,
                    Axis {
                        through: axis_point,
                        direction: axis,
                    },
                ))
            }
            _ => Err(Fault::new(
                FaultCode::OutOfRange,
                "path leg",
                "use a positive slide or a nonzero turn with travel and axis point within reach",
            )),
        }
    }

    fn track(self) -> Track {
        let xyz = |d: Direction| [d.x(), d.y(), d.z()];
        match self {
            Self::Slide {
                direction,
                distance,
            } => Track::Slide {
                direction: xyz(direction),
                ratio: distance.in_mm(),
            },
            Self::Turn {
                axis_point,
                axis,
                angle,
            } => Track::Turn {
                through: [
                    axis_point.x.in_mm(),
                    axis_point.y.in_mm(),
                    axis_point.z.in_mm(),
                ],
                direction: xyz(axis),
                ratio: angle.in_degrees(),
            },
        }
    }
}

impl PathChain {
    /// Validates the increments and composes each one after the previous world pose.
    pub fn new(legs: Vec<PathLeg>) -> Result<Self> {
        if legs.is_empty() {
            return Err(Fault::new(
                FaultCode::BadCount,
                "path chain",
                "a path needs at least one leg",
            ));
        }
        let mut pose = Placement::STILL;
        let mut poses = vec![pose];
        for leg in &legs {
            pose = Placement::new(pose.map().then(leg.increment()?.0))
                .map_err(|e| Fault::new(FaultCode::BadMove, "path chain", e.to_string()))?;
            poses.push(pose);
        }
        Ok(Self { legs, poses })
    }

    /// Increments in traversal order.
    pub fn legs(&self) -> &[PathLeg] {
        &self.legs
    }

    /// Rigid transform from the supplied pose after exactly `completed` legs.
    /// Zero gives the identity, and a count beyond the end gives `None`.
    pub fn pose_after(&self, completed: usize) -> Option<Move> {
        self.poses.get(completed).map(|p| Move(p.map()))
    }

    /// Checks each complete leg with the facet tolerances of [Motion::check].
    /// Zero gap requires separation. Obstacles may touch one another. Name
    /// them uniquely and reserve "moving" for the traveling solid.
    pub fn verify(
        &self,
        moving: &Solid,
        obstacles: &[(&str, &Solid)],
        required_gap: Length,
    ) -> Result<PathCheck> {
        if !(0.0..=kernel::REACH).contains(&required_gap.in_mm()) {
            return Err(Fault::new(
                FaultCode::OutOfRange,
                "path clearance",
                "expected a gap from 0 mm to 1 km",
            ));
        }
        for (leg_index, (&leg, pose)) in self.legs.iter().zip(&self.poses).enumerate() {
            // Start from the original mesh every time, avoiding repeated remeshing.
            let placed = if leg_index == 0 {
                moving.clone()
            } else {
                match moving.moved(Move(pose.map())) {
                    Ok(solid) => solid,
                    Err(reason) => return Ok(PathCheck::NotClear { leg_index, reason }),
                }
            };
            let result = match leg {
                PathLeg::Slide {
                    direction,
                    distance,
                } => sweep(
                    Motion::new(Length::ZERO, distance)?.with_moving(
                        MOVING,
                        &placed,
                        &[Pushed::along(direction)],
                    )?,
                    obstacles,
                    required_gap,
                    leg_index,
                    |v| PathTravel::Slide(mm(v)),
                ),
                PathLeg::Turn {
                    axis_point,
                    axis,
                    angle,
                } => {
                    let around = Axis {
                        through: axis_point,
                        direction: axis,
                    };
                    sweep(
                        Motion::new(Angle::ZERO, angle)?.with_moving(
                            MOVING,
                            &placed,
                            &[Follow::around(around)],
                        )?,
                        obstacles,
                        required_gap,
                        leg_index,
                        |v| PathTravel::Turn(degrees(v)),
                    )
                }
            }?;
            if result != PathCheck::Clear {
                return Ok(result);
            }
        }
        Ok(PathCheck::Clear)
    }

    /// Searches for a single independently replayable proof across all junctions.
    /// The checker encloses each solid by its convex hull and checks every pair,
    /// including stationary pairs. This can be inconclusive even for a clear path.
    pub fn certify_clearance(
        &self,
        moving: &Solid,
        obstacles: &[(&str, &Solid)],
        required_gap: Length,
        options: Options,
    ) -> Outcome {
        proof::certify(self.claim(moving, obstacles, required_gap), options)
    }

    /// Matches the complete embedded claim to this path and these input vertices,
    /// names, order and gap, then replays the planes without repeating the search.
    /// [proof::verify] alone only checks the claim inside the certificate.
    pub fn replay(
        &self,
        moving: &Solid,
        obstacles: &[(&str, &Solid)],
        required_gap: Length,
        certificate: &Certificate,
    ) -> bool {
        certificate.claim == self.claim(moving, obstacles, required_gap)
            && proof::verify(certificate)
    }

    fn claim(&self, moving: &Solid, obstacles: &[(&str, &Solid)], required_gap: Length) -> Claim {
        let parts: Vec<_> = std::iter::once((MOVING, moving))
            .chain(obstacles.iter().copied())
            .map(|(name, solid)| proof::Part {
                name: name.into(),
                vertices: solid
                    .kernel()
                    .points()
                    .iter()
                    .map(|v| [v.x, v.y, v.z])
                    .collect(),
                track: Track::Still {},
                partition: None,
            })
            .collect();
        // Segment time only orders the legs. Each local drive spans [0, 1].
        let time = |i: usize| i as f64 / self.legs.len() as f64;
        let segments = self
            .legs
            .iter()
            .enumerate()
            .map(|(i, leg)| {
                let mut tracks = vec![Track::Still {}; parts.len()];
                tracks[0] = leg.track();
                Segment {
                    range: [time(i), time(i + 1)],
                    tracks,
                }
            })
            .collect();
        Claim {
            parts,
            range: [0.0, 1.0],
            gap: required_gap.in_mm(),
            segments,
        }
    }
}

fn sweep<D: Drive>(
    mut motion: Motion<D>,
    obstacles: &[(&str, &Solid)],
    gap: Length,
    leg_index: usize,
    travel: impl Fn(f64) -> PathTravel,
) -> Result<PathCheck> {
    for &(name, obstacle) in obstacles {
        motion = motion.with_still(name, obstacle)?;
    }
    // Only mover-obstacle pairs are relevant to the sweep.
    let names: Vec<_> = obstacles.iter().map(|&(name, _)| name).collect();
    let motion = motion.with_all_joined(&names)?;
    // Read the same check as Motion::check before Fault rounds its drive value.
    Ok(match motion.kernel().check_gap(gap.in_mm()) {
        Ok(()) => PathCheck::Clear,
        Err(MotionError::Collision(a) | MotionError::TooClose(a)) => PathCheck::Blocked {
            leg_index,
            obstacle: a.second,
            at: travel(a.value),
            place: a.place.into(),
            gap: mm(a.gap),
        },
        Err(error) => PathCheck::NotClear {
            leg_index,
            reason: Fault::of_motion::<D>(error, gap),
        },
    })
}
