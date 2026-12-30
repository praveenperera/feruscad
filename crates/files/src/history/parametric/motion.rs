//! Continuous motion and play evaluated on the final assembly.
use super::{
    AssemblyCheck, Formula, Key, Limit, ModelError, Parameters, PlannedDirection, Rebuilt, Sized,
};
use feruscad_kernel::{self as k, Axis, Motion, PartMove, v3};
use feruscad_units::Dimension;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::Arc;

/// An independently placed member of a planetary train.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrainMember {
    /// Central gear.
    Sun,
    /// One satellite.
    Planet,
    /// Internal gear.
    Ring,
}

/// Straight planetary gear dimensions shared by the tooth solids and mesh check.
#[derive(Clone, Debug, PartialEq)]
#[expect(missing_docs, reason = "fields follow PlanetaryGearOptions")]
pub struct PlannedMotionTrain {
    pub sun: usize,
    pub planet: usize,
    pub planets: usize,
    pub module: Formula,
    pub thickness: Formula,
    pub rim: Formula,
    pub backlash: Formula,
    pub sun_bore: Option<Formula>,
    pub planet_bore: Option<Formula>,
    pub inner_feet: bool,
}

impl PlannedMotionTrain {
    pub(super) fn sizes(&self) -> Vec<Sized<'_>> {
        let mut sizes = vec![
            Sized::positive("module", &self.module),
            Sized::positive("thickness", &self.thickness),
            Sized::positive("rim", &self.rim),
            Sized::length("backlash", &self.backlash),
        ];
        sizes.extend(
            self.sun_bore
                .iter()
                .chain(&self.planet_bore)
                .map(|b| Sized::positive("bore", b)),
        );
        sizes
    }
    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = vec![
            &mut self.module,
            &mut self.thickness,
            &mut self.rim,
            &mut self.backlash,
        ];
        all.extend(&mut self.sun_bore);
        all.extend(&mut self.planet_bore);
        all
    }
    pub(super) fn make(&self, p: &Parameters) -> Result<k::PlanetaryGear, String> {
        let mm = |f| p.as_kind(f, Dimension::LENGTH).map_err(text);
        let spec = k::PlanetarySpec::new(mm(&self.module)?, self.sun, self.planet, self.planets);
        let mut options = k::PlanetaryGearOptions::new(spec, mm(&self.thickness)?);
        options.ring_wall = Some(k::RingWall::Rim(mm(&self.rim)?));
        options.sun_bore = self.sun_bore.as_ref().map(mm).transpose()?;
        options.planet_bore = self.planet_bore.as_ref().map(mm).transpose()?;
        options.backlash = mm(&self.backlash)?;
        if self.inner_feet {
            options.gives_way = k::GivesWay::InnerFeet;
        }
        k::planetary_gear(options).map_err(text)
    }
}

/// A drive moves by degrees or millimeters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Drive {
    /// Rotating drive.
    Turn,
    /// Translating drive.
    Slide,
}
/// Line of action for a motion or stop.
#[derive(Clone, Debug, PartialEq)]
pub enum Travel {
    /// Linear displacement.
    Along(PlannedDirection),
    /// Rotation about a line through a given point.
    Around([Formula; 3], PlannedDirection),
}
/// One participant in a drive.
#[derive(Clone, Debug, PartialEq)]
pub enum MotionStock {
    /// Name of a placed occurrence.
    Placed(Key),
    /// External cylindrical hardware in assembly coordinates.
    Cylinder {
        /// Name within this motion.
        name: Key,
        /// Axis endpoints.
        ends: Box<[[Formula; 3]; 2]>,
        /// Shaft radius.
        radius: Formula,
    },
}
impl MotionStock {
    fn name(&self) -> &Key {
        match self {
            Self::Placed(k) | Self::Cylinder { name: k, .. } => k,
        }
    }
}
/// One test across the complete drive interval.
#[derive(Clone, Debug, PartialEq)]
#[expect(missing_docs, reason = "fields follow Motion checks")]
pub enum MotionTest {
    KeepsClear(Formula),
    StaysDown {
        held: Vec<Key>,
        ways: Vec<(String, PlannedDirection)>,
        climb: Formula,
    },
}
/// A motion or play requirement. A move uses a ratio when drive and travel
/// have like units, and millimeters per revolution otherwise.
#[derive(Clone, Debug, PartialEq)]
#[expect(missing_docs, reason = "fields follow Motion checks")]
pub enum MotionCheck {
    Sweep {
        drive: Drive,
        range: [Formula; 2],
        tracks: Vec<(MotionStock, Vec<(Travel, Formula)>)>,
        touching: Vec<([Key; 2], Formula)>,
        test: MotionTest,
    },
    StopsAt {
        moving: Vec<Key>,
        obstacles: Vec<Key>,
        way: Travel,
        limit: Formula,
    },
    GearGap {
        train: PlannedMotionTrain,
        limit: Limit,
        size: Formula,
    },
    Assembly(Box<AssemblyCheck>),
}
impl Travel {
    pub(super) fn drive(&self) -> Drive {
        match self {
            Self::Along(_) => Drive::Slide,
            Self::Around(..) => Drive::Turn,
        }
    }
    pub(super) fn sizes(&self) -> Vec<Sized<'_>> {
        match self {
            Self::Along(d) => d.sizes(),
            Self::Around(p, d) => p
                .iter()
                .map(|f| Sized::length("axis", f))
                .chain(d.sizes())
                .collect(),
        }
    }
    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Along(d) => d.formulas_mut(),
            Self::Around(p, d) => p.iter_mut().chain(d.formulas_mut()).collect(),
        }
    }
    pub(super) fn movement(&self, b: &Rebuilt, ratio: f64) -> Result<PartMove, String> {
        Ok(match self {
            Self::Along(d) => PartMove::Slide {
                along: b.direction(d)?,
                ratio,
            },
            Self::Around(p, d) => PartMove::Turn {
                around: Axis {
                    through: b.motion_point(p)?,
                    direction: b.direction(d)?,
                },
                ratio,
            },
        })
    }
}
impl Drive {
    pub(super) fn size(self, f: &Formula) -> Sized<'_> {
        match self {
            Self::Turn => Sized::angle("travel", f),
            Self::Slide => Sized::length("travel", f),
        }
    }
}

impl MotionCheck {
    /// Description for the feature graph.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Sweep {
                test: MotionTest::KeepsClear(_),
                ..
            } => "continuous clearance",
            Self::Sweep {
                test: MotionTest::StaysDown { .. },
                ..
            } => "support throughout motion",
            Self::StopsAt { .. } => "maximum play",
            Self::GearGap { .. } => "planetary mesh gap",
            Self::Assembly(own) => own.label(),
        }
    }
    pub(super) fn placed(&self) -> Vec<&Key> {
        match self {
            Self::Sweep { tracks, .. } => tracks
                .iter()
                .filter_map(|(stock, _)| {
                    if let MotionStock::Placed(k) = stock {
                        Some(k)
                    } else {
                        None
                    }
                })
                .collect(),
            Self::StopsAt {
                moving, obstacles, ..
            } => moving.iter().chain(obstacles).collect(),
            Self::GearGap { .. } => vec![],
            Self::Assembly(own) => own.placed(),
        }
    }
    pub(super) fn check(&self, by: &Key) -> Result<(), ModelError> {
        let bad = |why| ModelError::InvalidShape {
            feature: by.clone(),
            why,
        };
        match self {
            Self::Sweep {
                tracks,
                touching,
                test,
                ..
            } => {
                let names = super::unique(tracks.iter().map(|(s, _)| s.name()))?;
                if names.len() < 2 {
                    return Err(bad("motion needs at least two participants"));
                }
                let mut pairs = BTreeSet::new();
                for ([a, b], _) in touching {
                    if a == b
                        || !names.contains(a)
                        || !names.contains(b)
                        || !pairs.insert((a.min(b), a.max(b)))
                    {
                        return Err(bad("invalid motion contact"));
                    }
                }
                if let MotionTest::StaysDown { held, ways, .. } = test {
                    super::unique(held)?;
                    if ways.is_empty() || held.iter().any(|n| !names.contains(n)) {
                        return Err(bad("invalid rest test"));
                    }
                }
            }
            Self::StopsAt { moving, .. } if moving.is_empty() => {
                return Err(bad("play needs a moving part"));
            }
            Self::GearGap { train, .. }
                if [train.sun, train.planet, train.planets]
                    .iter()
                    .any(|n| !(2..=128).contains(n)) =>
            {
                return Err(bad("invalid train counts"));
            }
            Self::Assembly(own) => own.check(by)?,
            _ => (),
        }
        Ok(())
    }
    pub(super) fn sizes(&self) -> Vec<Sized<'_>> {
        let mut all = vec![];
        match self {
            Self::Sweep {
                drive,
                range,
                tracks,
                touching,
                test,
            } => {
                all.extend(range.iter().map(|f| drive.size(f)));
                for (stock, moves) in tracks {
                    if let MotionStock::Cylinder { ends, radius, .. } = stock {
                        all.extend(ends.iter().flatten().map(|f| Sized::length("endpoint", f)));
                        all.push(Sized::positive("radius", radius));
                    }
                    for (way, f) in moves {
                        all.extend(way.sizes());
                        all.push(if *drive == way.drive() {
                            Sized {
                                dimension: Dimension::NONE,
                                formula: f,
                                label: "ratio",
                                positive: false,
                            }
                        } else {
                            Sized::length("per turn", f)
                        });
                    }
                }
                all.extend(touching.iter().map(|(_, f)| Sized::length("deep", f)));
                match test {
                    MotionTest::KeepsClear(f) => all.push(Sized::length("gap", f)),
                    MotionTest::StaysDown { ways, climb, .. } => {
                        all.extend(ways.iter().flat_map(|(_, d)| d.sizes()));
                        all.push(Sized::positive("climb", climb));
                    }
                }
            }
            Self::StopsAt { way, limit, .. } => {
                all.extend(way.sizes());
                all.push(way.drive().size(limit));
            }
            Self::GearGap { train, size, .. } => {
                all.extend(train.sizes());
                all.push(Sized::length("limit", size));
            }
            Self::Assembly(own) => all.extend(own.sizes()),
        }
        all
    }
    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = vec![];
        match self {
            Self::Sweep {
                range,
                tracks,
                touching,
                test,
                ..
            } => {
                all.extend(range);
                for (stock, moves) in tracks {
                    if let MotionStock::Cylinder { ends, radius, .. } = stock {
                        all.extend(ends.iter_mut().flatten());
                        all.push(radius);
                    }
                    for (way, f) in moves {
                        all.extend(way.formulas_mut());
                        all.push(f);
                    }
                }
                all.extend(touching.iter_mut().map(|(_, f)| f));
                match test {
                    MotionTest::KeepsClear(f) => all.push(f),
                    MotionTest::StaysDown { ways, climb, .. } => {
                        all.extend(ways.iter_mut().flat_map(|(_, d)| d.formulas_mut()));
                        all.push(climb);
                    }
                }
            }
            Self::StopsAt { way, limit, .. } => {
                all.extend(way.formulas_mut());
                all.push(limit);
            }
            Self::GearGap { train, size, .. } => {
                all.extend(train.formulas_mut());
                all.push(size);
            }
            Self::Assembly(own) => all.extend(own.formulas_mut()),
        }
        all
    }
}

fn text(e: impl ToString) -> String {
    e.to_string()
}
impl Rebuilt {
    fn motion_point(&self, [x, y, z]: &[Formula; 3]) -> Result<k::V3, String> {
        Ok(v3(self.length(x)?, self.length(y)?, self.length(z)?))
    }
    pub(super) fn motion_check(&self, check: &MotionCheck) -> Result<(), String> {
        self.motion_with_joined(check, &[])
    }

    /// The same where each of these pairs goes as one, and is not compared
    pub(super) fn motion_with_joined(
        &self,
        check: &MotionCheck,
        joined: &[[Key; 2]],
    ) -> Result<(), String> {
        let p = self.model().parameters();
        let value = |f| p.value_of(f).map(|q| q.value).map_err(text);
        match check {
            MotionCheck::Sweep {
                drive,
                range: [from, to],
                tracks,
                touching,
                test,
            } => {
                let mut motion = Motion::new(value(from)?, value(to)?).map_err(text)?;
                for (stock, moves) in tracks {
                    let solid = match stock {
                        MotionStock::Placed(key) => self.whole(key)?.solid,
                        MotionStock::Cylinder { ends, radius, .. } => {
                            let [from, to] = ends.as_ref();
                            let at = self.motion_point(from)?;
                            let delta = self.motion_point(to)? - at;
                            Arc::new(
                                k::cylinder(
                                    value(radius)?,
                                    delta.len(),
                                    k::RoundOptions {
                                        at,
                                        axis: k::Direction::new(delta).map_err(text)?,
                                        ..Default::default()
                                    },
                                )
                                .map_err(text)?,
                            )
                        }
                    };
                    let moves = moves
                        .iter()
                        .map(|(way, f)| {
                            let r = value(f)?;
                            way.movement(
                                self,
                                match (drive, way.drive()) {
                                    (Drive::Turn, Drive::Slide) => r / 360.,
                                    (Drive::Slide, Drive::Turn) => 360. / r,
                                    _ => r,
                                },
                            )
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    motion = motion
                        .with_part(stock.name().as_str(), solid, &moves)
                        .map_err(text)?;
                }
                for ([a, b], deep) in touching {
                    motion = motion
                        .with_touching(a.as_str(), b.as_str(), value(deep)?)
                        .map_err(text)?;
                }
                for [a, b] in joined {
                    motion = motion.with_joined(a.as_str(), b.as_str()).map_err(text)?;
                }
                match test {
                    MotionTest::KeepsClear(gap) => {
                        let gap = value(gap)?;
                        motion
                            .check_clearance(gap, (gap / 10.).clamp(0.001, 0.01))
                            .map_err(text)
                    }
                    MotionTest::StaysDown { held, ways, climb } => {
                        let held = held.iter().map(Key::as_str).collect::<Vec<_>>();
                        let climb = value(climb)?;
                        for (name, up) in ways {
                            let rests = motion
                                .at_rest(&held, self.direction(up)?, climb)
                                .map_err(text)?;
                            if rests.is_empty() || rests.iter().any(|r| r.climbs > climb) {
                                return Err(format!("support failed for {name} at {climb} mm"));
                            }
                        }
                        Ok(())
                    }
                }
            }
            MotionCheck::StopsAt {
                moving,
                obstacles,
                way,
                limit,
            } => {
                let others = obstacles
                    .iter()
                    .map(|name| self.whole(name))
                    .collect::<Result<Vec<_>, _>>()?;
                let refs = others
                    .iter()
                    .map(|o| (o.name.as_str(), o.solid.as_ref()))
                    .collect::<Vec<_>>();
                let limit = value(limit)?;
                let step = way.movement(self, 1.)?;
                let mut travel = f64::INFINITY;
                for name in moving {
                    let play = k::play_of(&self.whole(name)?.solid, &refs, step).map_err(text)?;
                    if play.stop.is_some() {
                        travel = travel.min(play.travel);
                    }
                }
                if (travel * 1000.).round() / 1000. <= limit {
                    Ok(())
                } else {
                    Err(format!("no stop within {limit}"))
                }
            }
            MotionCheck::GearGap { train, limit, size } => {
                self.within(train.make(p)?.gap.max(0.), *limit, size)
            }
            MotionCheck::Assembly(own) => self.assembly_check(own),
        }
    }
}
