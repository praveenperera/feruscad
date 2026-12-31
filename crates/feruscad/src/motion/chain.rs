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
    /// Earliest detected contact on the failing step.
    Collides {
        /// Zero-based leg index.
        step: usize,
        /// Name of the stationary solid.
        obstacle: String,
        /// Progress from the start of the leg, in mm or signed degrees.
        first_contact: PathTravel,
        /// Contact point in world coordinates.
        place: Point3,
    },
    /// A non-contacting pair falls short of the requested clearance.
    TooClose {
        /// Zero-based leg index.
        step: usize,
        /// Name of the stationary solid.
        obstacle: String,
        /// Closest approach on the leg, which can occur after the first breach.
        closest_at: PathTravel,
        /// Midpoint of the nearest points in world coordinates.
        place: Point3,
        /// Minimum gap to kernel search tolerance (one tenth of the required
        /// gap, clamped to 0.001 through 1 mm).
        gap: Length,
    },
    /// Clearance could not be resolved.
    NotClear {
        /// First unresolved leg.
        step: usize,
        /// Why the check could not finish.
        reason: Fault,
    },
}

/// One independent moving-versus-stationary proof per obstacle, in input order.
/// Each claim contains the complete move list, names, vertices and required gap.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PathCertificate {
    /// Replay with [PathChain::replay] to bind these proofs to the original solids.
    pub proofs: Vec<Certificate>,
}

/// Result of searching for proofs for the complete path.
#[derive(Clone, Debug, PartialEq)]
pub enum PathOutcome {
    /// Every obstacle has a proof.
    Holds(PathCertificate),
    /// A proof could not be established.
    NotClear {
        /// Stationary solid whose clearance was unresolved.
        obstacle: String,
        /// Why the search did not establish clearance.
        reason: proof::NotClear,
    },
    /// Invalid input or unsupported claim.
    Unsupported {
        /// Stationary solid involved, or an empty string for an empty list.
        obstacle: String,
        /// Why the claim could not be checked.
        reason: proof::Unsupported,
    },
}

fn validate_obstacles(obstacles: &[(&str, &Solid)]) -> Result<()> {
    if obstacles.is_empty() {
        return Err(Fault::new(
            FaultCode::BadCount,
            "path",
            "expected at least one obstacle",
        ));
    }
    let mut names = std::collections::HashSet::from([MOVING]);
    for &(name, _) in obstacles {
        if !names.insert(name) {
            return Err(Fault::new(
                FaultCode::NameTaken,
                name,
                "duplicate or reserved path name",
            ));
        }
    }
    Ok(())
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
    /// Zero gap requires separation. Supply at least one obstacle, with unique
    /// names excluding "moving". Obstacles may touch one another. On each step
    /// a detected contact takes priority over a shortfall or unresolved pair.
    pub fn verify(
        &self,
        moving: &Solid,
        obstacles: &[(&str, &Solid)],
        required_gap: Length,
    ) -> Result<PathCheck> {
        validate_obstacles(obstacles)?;
        if !(0.0..=kernel::REACH).contains(&required_gap.in_mm()) {
            return Err(Fault::new(
                FaultCode::OutOfRange,
                "path clearance",
                "expected a gap from 0 mm to 1 km",
            ));
        }
        for (step, (&leg, pose)) in self.legs.iter().zip(&self.poses).enumerate() {
            // Start from the original mesh every time, avoiding repeated remeshing.
            let placed = if step == 0 {
                moving.clone()
            } else {
                match moving.moved(Move(pose.map())) {
                    Ok(solid) => solid,
                    Err(reason) => return Ok(PathCheck::NotClear { step, reason }),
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
                    step,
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
                        step,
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

    /// Searches independently against each obstacle. Stationary pairs need
    /// no separation. Search options apply per attempt. Two concave solids
    /// can require up to ten attempts: one whole, then three axes for each
    /// of the two single partitions and for the joint partition.
    pub fn certify_clearance(
        &self,
        moving: &Solid,
        obstacles: &[(&str, &Solid)],
        required_gap: Length,
        options: Options,
    ) -> PathOutcome {
        if let Err(error) = validate_obstacles(obstacles) {
            return PathOutcome::Unsupported {
                obstacle: if obstacles.is_empty() {
                    String::new()
                } else {
                    error.subject.clone()
                },
                reason: proof::Unsupported::Input,
            };
        }
        let mut proofs = Vec::with_capacity(obstacles.len());
        for &obstacle in obstacles {
            match self.certify_pair(moving, obstacle, required_gap, options) {
                Outcome::Holds(cert) => proofs.push(cert),
                Outcome::NotClear(reason) => {
                    return PathOutcome::NotClear {
                        obstacle: obstacle.0.into(),
                        reason,
                    };
                }
                Outcome::Unsupported(reason) => {
                    return PathOutcome::Unsupported {
                        obstacle: obstacle.0.into(),
                        reason,
                    };
                }
            }
        }
        PathOutcome::Holds(PathCertificate { proofs })
    }

    fn certify_pair(
        &self,
        moving: &Solid,
        obstacle: (&str, &Solid),
        gap: Length,
        options: Options,
    ) -> Outcome {
        let claim = |axes| self.claim(moving, obstacle, gap, axes);
        let whole = proof::certify(claim([None; 2]), options);
        if !matches!(whole, Outcome::NotClear(_)) {
            return whole;
        }

        // As in Motion::certify_clearance, open one dent at a time before
        // splitting both solids. Every hull pair costs at least one span per leg.
        let solids = [moving.kernel(), obstacle.1.kernel()];
        let mut concave: Vec<_> = (0..2).filter(|&i| !solids[i].is_convex()).collect();
        concave.sort_by_key(|&i| solids[i].triangle_count());
        let singles = concave.iter().map(std::slice::from_ref);
        for split in singles.chain((concave.len() == 2).then_some(concave.as_slice())) {
            let cost = split.iter().fold(self.legs.len(), |n, &i| {
                n.saturating_mul(solids[i].triangle_count())
            });
            if cost > options.max_intervals {
                continue;
            }
            for axis in [2, 1, 0] {
                let axes = std::array::from_fn(|i| split.contains(&i).then_some(axis));
                if let held @ Outcome::Holds(_) = proof::certify(claim(axes), options) {
                    return held;
                }
            }
        }
        whole
    }

    /// Rebuilds the claims, including facet indices and hull membership, from
    /// the supplied solids and path before independently checking every proof.
    pub fn replay(
        &self,
        moving: &Solid,
        obstacles: &[(&str, &Solid)],
        required_gap: Length,
        certificate: &PathCertificate,
    ) -> bool {
        validate_obstacles(obstacles).is_ok()
            && certificate.proofs.len() == obstacles.len()
            && certificate
                .proofs
                .iter()
                .zip(obstacles)
                .all(|(cert, &obstacle)| {
                    if cert.claim.parts.len() != 2 {
                        return false;
                    }
                    let axes = std::array::from_fn(|j| {
                        cert.claim.parts[j].partition.as_ref().map(|p| p.axis)
                    });
                    cert.claim == self.claim(moving, obstacle, required_gap, axes)
                        && proof::verify(cert)
                })
    }

    fn claim(
        &self,
        moving: &Solid,
        obstacle: (&str, &Solid),
        required_gap: Length,
        axes: [Option<usize>; 2],
    ) -> Claim {
        let parts: Vec<_> = [(MOVING, moving), obstacle]
            .into_iter()
            .zip(axes)
            .map(|((name, solid), axis)| match axis {
                Some(axis) => proof::partitioned(name, solid.kernel(), Track::Still {}, axis),
                None => proof::Part {
                    name: name.into(),
                    vertices: solid
                        .kernel()
                        .points()
                        .iter()
                        .map(|v| [v.x, v.y, v.z])
                        .collect(),
                    track: Track::Still {},
                    partition: None,
                },
            })
            .collect();
        // Segment time only orders the legs. Each local drive spans [0, 1].
        let time = |i: usize| i as f64 / self.legs.len() as f64;
        let segments = self
            .legs
            .iter()
            .enumerate()
            .map(|(i, leg)| Segment {
                range: [time(i), time(i + 1)],
                tracks: vec![leg.track(), Track::Still {}],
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
    motion: Motion<D>,
    obstacles: &[(&str, &Solid)],
    gap: Length,
    step: usize,
    travel: impl Fn(f64) -> PathTravel,
) -> Result<PathCheck> {
    // Inspect unrounded kernel witnesses and keep searching after an
    // unresolved pair. A later obstacle can still establish a definite hit.
    let mut best = Witnesses::default();
    for &(name, obstacle) in obstacles {
        let pair = motion.clone().with_still(name, obstacle)?;
        if let Err(error) = pair.kernel().check_gap(gap.in_mm()) {
            best.record(error);
        }
    }
    Ok(best.result::<D>(step, gap, travel))
}

#[derive(Default)]
struct Witnesses {
    contact: Option<kernel::Approach>,
    closest: Option<kernel::Approach>,
    unresolved: Option<MotionError>,
}

impl Witnesses {
    fn record(&mut self, error: MotionError) {
        match error {
            MotionError::Collision(a) => {
                // Negative turns advance towards more negative angles.
                if self
                    .contact
                    .as_ref()
                    .is_none_or(|b| a.value.abs() < b.value.abs())
                {
                    self.contact = Some(a);
                }
            }
            MotionError::TooClose(a) => {
                if self.closest.as_ref().is_none_or(|b| a.gap < b.gap) {
                    self.closest = Some(a);
                }
            }
            other => {
                self.unresolved.get_or_insert(other);
            }
        }
    }

    fn result<D: Drive>(
        self,
        step: usize,
        gap: Length,
        travel: impl Fn(f64) -> PathTravel,
    ) -> PathCheck {
        if let Some(a) = self.contact {
            PathCheck::Collides {
                step,
                obstacle: a.second,
                first_contact: travel(a.value),
                place: a.place.into(),
            }
        } else if let Some(a) = self.closest {
            PathCheck::TooClose {
                step,
                obstacle: a.second,
                closest_at: travel(a.value),
                place: a.place.into(),
                gap: mm(a.gap),
            }
        } else if let Some(error) = self.unresolved {
            PathCheck::NotClear {
                step,
                reason: Fault::of_motion::<D>(error, gap),
            }
        } else {
            PathCheck::Clear
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn definite_hit_beats_unproven_in_either_order() {
        for reverse in [false, true] {
            let mut errors = [
                MotionError::Unproven {
                    first: MOVING.into(),
                    second: "ring".into(),
                    value: 0.0,
                },
                MotionError::Collision(kernel::Approach {
                    first: MOVING.into(),
                    second: "stop".into(),
                    value: -15.0,
                    gap: 0.0,
                    place: kernel::v3(0., 0., 0.),
                }),
            ];
            if reverse {
                errors.reverse();
            }
            let mut witnesses = Witnesses::default();
            for error in errors {
                witnesses.record(error);
            }
            assert!(
                matches!(witnesses.result::<Angle>(0, Length::ZERO, |v| PathTravel::Turn(degrees(v))),
                PathCheck::Collides { obstacle, first_contact: PathTravel::Turn(a), .. } if obstacle == "stop" && a == degrees(-15.))
            );
        }
    }
}
