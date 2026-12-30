//! Single gears and the members of planetary trains, with everything that shapes their teeth.

use feruscad_kernel::{
    Gear, GearHand, GearSpec, GivesWay, InternalGearOptions, PlanetaryGearOptions, PlanetarySpec,
    RingWall, Solid, Teeth, ToothPlane, external_gear, internal_gear, planetary_gear,
};

use super::super::rebuild::Step;
use super::super::{Formula, ModelError, Parameters, PlannedPlane, RebuildError, Sized};
use super::Rule;

/// Whether the feet of the teeth may lose a part of their flanks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlannedUndercut {
    /// A rebuild fails if an undercut would weaken the feet.
    #[default]
    Refused,
    /// The gear is made as it is.
    Allowed,
}

/// How teeth run along the axis.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum PlannedLean {
    /// A spur gear.
    #[default]
    Straight,
    /// Teeth that wind around the axis.
    Helical {
        /// Angle against the axis, above 0 and up to 60 degrees.
        by: Formula,
        /// The way they lean.
        hand: GearHand,
    },
    /// Teeth that turn back at half the thickness.
    Herringbone {
        /// Angle against the axis, above 0 and up to 60 degrees.
        by: Formula,
        /// The way the lower half leans.
        hand: GearHand,
    },
}

impl PlannedLean {
    /// The same lean with the other hand, as gears side by side need it.
    #[must_use]
    pub fn mirrored(self) -> Self {
        match self {
            Self::Straight => Self::Straight,
            Self::Helical { by, hand } => Self::Helical {
                by,
                hand: hand.other(),
            },
            Self::Herringbone { by, hand } => Self::Herringbone {
                by,
                hand: hand.other(),
            },
        }
    }
}

/// The tooth form that gears share when they run together.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedTooth {
    /// Tooth size, a length.
    pub module: Formula,
    /// Angle of the flanks, above 0 and below 90 degrees.
    pub pressure_angle: Formula,
    /// Gap on either side of a tooth between two gears. Half of it is taken off each gear.
    pub backlash: Formula,
    /// Extra depth of the root in modules.
    pub clearance: Formula,
    /// How much shorter the teeth are at the tip in modules.
    pub tip_cut: Formula,
    /// How the teeth run along the axis. In a train, this is the lean of the sun.
    pub lean: PlannedLean,
    /// Where the module and the pressure angle of leaning teeth are measured.
    pub measured: ToothPlane,
    /// Whether the feet may lose a part of their flanks.
    pub undercut: PlannedUndercut,
}

impl PlannedTooth {
    /// Straight teeth at 20 degrees with a root clearance of 0.25 modules and no backlash.
    pub fn new(module: Formula) -> Self {
        Self {
            module,
            pressure_angle: Formula::degrees(20.),
            backlash: Formula::mm(0.),
            clearance: Formula::number(0.25),
            tip_cut: Formula::number(0.),
            lean: PlannedLean::Straight,
            measured: ToothPlane::Normal,
            undercut: PlannedUndercut::Refused,
        }
    }

    /// How far the root of a ring with this shift lies outside its pitch circle.
    pub fn root_depth(&self, shift: &Formula) -> Formula {
        self.module.clone() * (Formula::number(1.) + self.clearance.clone() + shift.clone())
    }
}

/// A sun, its planets and their ring. The ring gets the teeth and the shift that fit the others.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedTrain {
    /// Teeth of the sun, 4 or more.
    pub sun_teeth: Formula,
    /// Teeth of each planet, 4 or more.
    pub planet_teeth: Formula,
    /// Number of planets, 2 or more.
    pub planets: Formula,
    /// Profile shift of the sun in modules.
    pub sun_shift: Formula,
    /// Profile shift of the planets in modules.
    pub planet_shift: Formula,
    /// What changes where the tips of the ring would run into the feet of the planets.
    pub gives_way: GivesWay,
}

/// One gear of a planetary train, around the origin.
#[derive(Clone, Debug, PartialEq)]
pub enum PlannedTrainMember {
    /// The gear in the middle.
    Sun,
    /// One planet. All are alike.
    Planet,
    /// The ring around them.
    Ring {
        /// Material behind the spaces between the teeth, a length.
        rim: Formula,
    },
}

/// What a gear is, with the sizes that only this kind has.
#[derive(Clone, Debug, PartialEq)]
pub enum PlannedGearKind {
    /// Teeth that point out.
    External {
        /// Number of teeth, 4 or more.
        teeth: Formula,
        /// Profile shift in modules.
        shift: Formula,
    },
    /// A ring with teeth that point in.
    Internal {
        /// Number of teeth, 4 or more.
        teeth: Formula,
        /// Profile shift in modules.
        shift: Formula,
        /// Material measured outwards from the pitch circle, a length. The part up to
        /// [`PlannedTooth::root_depth`] has the spaces between the teeth.
        rim: Formula,
    },
    /// A member of a planetary train, which depends on the sizes of the whole train.
    Planetary {
        /// The whole train.
        train: PlannedTrain,
        /// Which of its gears this is.
        member: PlannedTrainMember,
    },
}

/// A gear that stands on a datum plane.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedGear {
    /// Where the gear stands.
    pub on: PlannedPlane,
    /// Length along the axis.
    pub thickness: Formula,
    /// The form of its teeth.
    pub tooth: PlannedTooth,
    /// What the gear is.
    pub kind: PlannedGearKind,
}

type Field<F> = (&'static str, Rule, F);

macro_rules! fields {
    ($gear:expr) => {{
        let PlannedGear {
            on: _,
            thickness,
            tooth:
                PlannedTooth {
                    module,
                    pressure_angle,
                    backlash,
                    clearance,
                    tip_cut,
                    lean,
                    measured: _,
                    undercut: _,
                },
            kind,
        } = $gear;
        let mut all = vec![
            ("module", Rule::Length, module),
            ("thickness", Rule::Length, thickness),
            ("pressure_angle", Rule::Pressure, pressure_angle),
            ("backlash", Rule::NonnegativeLength, backlash),
            ("clearance", Rule::Ratio, clearance),
            ("tip_cut", Rule::Ratio, tip_cut),
        ];
        match lean {
            PlannedLean::Straight => {}
            PlannedLean::Helical { by, hand: _ } | PlannedLean::Herringbone { by, hand: _ } => {
                all.push(("lean", Rule::Lean, by));
            }
        }
        match kind {
            PlannedGearKind::External { teeth, shift } => {
                all.extend([
                    ("teeth", Rule::Count(4), teeth),
                    ("shift", Rule::Signed, shift),
                ]);
            }
            PlannedGearKind::Internal { teeth, shift, rim } => {
                all.extend([
                    ("teeth", Rule::Count(4), teeth),
                    ("shift", Rule::Signed, shift),
                    ("rim", Rule::Length, rim),
                ]);
            }
            PlannedGearKind::Planetary { train, member } => {
                let PlannedTrain {
                    sun_teeth,
                    planet_teeth,
                    planets,
                    sun_shift,
                    planet_shift,
                    gives_way: _,
                } = train;
                all.extend([
                    ("sun_teeth", Rule::Count(4), sun_teeth),
                    ("planet_teeth", Rule::Count(4), planet_teeth),
                    ("planets", Rule::Count(2), planets),
                    ("sun_shift", Rule::Signed, sun_shift),
                    ("planet_shift", Rule::Signed, planet_shift),
                ]);
                match member {
                    PlannedTrainMember::Sun | PlannedTrainMember::Planet => {}
                    PlannedTrainMember::Ring { rim } => all.push(("rim", Rule::Length, rim)),
                }
            }
        }
        all
    }};
}

impl PlannedGear {
    fn fields(&self) -> Vec<Field<&Formula>> {
        fields!(self)
    }

    pub(super) fn sizes(&self) -> Vec<Sized<'_>> {
        let mut sizes = self.on.sizes();
        sizes.extend(
            self.fields()
                .into_iter()
                .map(|(label, rule, formula)| rule.size(label, formula)),
        );
        sizes
    }

    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let fields: Vec<Field<&mut Formula>> = {
            let gear = &mut *self;
            fields!(gear)
        };
        fields.into_iter().map(|(.., formula)| formula).collect()
    }

    pub(super) fn check(&self, of: &str, p: &Parameters) -> Result<(), ModelError> {
        self.fields()
            .into_iter()
            .try_for_each(|(label, rule, formula)| rule.check(of, label, formula, p))
    }

    pub(super) fn solid(&self, step: &Step<'_>, p: &Parameters) -> Result<Solid, RebuildError> {
        let value = |formula: &Formula| {
            p.value_of(formula)
                .map(|q| q.value)
                .map_err(|why| RebuildError::Formula {
                    of: step.to_string(),
                    why,
                })
        };
        let failed = |why: String| RebuildError::Mechanical {
            of: step.to_string(),
            why,
        };
        let refused = |e: feruscad_kernel::GearError| failed(e.to_string());
        // model validation has checked the dimension and the range of every field
        let count = |formula: &Formula| value(formula).map(|n| n as usize);
        let tooth = &self.tooth;
        let lean = match &tooth.lean {
            PlannedLean::Straight => Teeth::Straight,
            PlannedLean::Helical { by, hand } => Teeth::Helical {
                degrees: value(by)?,
                hand: *hand,
            },
            PlannedLean::Herringbone { by, hand } => Teeth::Herringbone {
                degrees: value(by)?,
                hand: *hand,
            },
        };
        let thickness = value(&self.thickness)?;
        let backlash = value(&tooth.backlash)?;
        let clearance = value(&tooth.clearance)?;
        let single = |teeth, shift| {
            Ok::<_, RebuildError>(GearSpec {
                plane: tooth.measured,
                pressure_angle: value(&tooth.pressure_angle)?,
                shift: value(shift)?,
                clearance,
                flank_thinning: backlash / 2.,
                tip_cut: value(&tooth.tip_cut)?,
                lean,
                ..GearSpec::new(count(teeth)?, value(&tooth.module)?)
            })
        };
        let gear = match &self.kind {
            PlannedGearKind::External { teeth, shift } => {
                let gear = external_gear(single(teeth, shift)?, thickness, Default::default())
                    .map_err(refused)?;
                tooth.undercut.judge(&gear).map_err(failed)?;
                gear
            }
            PlannedGearKind::Internal { teeth, shift, rim } => {
                let options = InternalGearOptions {
                    wall: Some(value(rim)?),
                    ..Default::default()
                };
                internal_gear(single(teeth, shift)?, thickness, options).map_err(refused)?
            }
            PlannedGearKind::Planetary { train, member } => {
                let (sun_shift, planet_shift) =
                    (value(&train.sun_shift)?, value(&train.planet_shift)?);
                let spec = PlanetarySpec {
                    plane: tooth.measured,
                    pressure_angle: value(&tooth.pressure_angle)?,
                    sun_shift,
                    planet_shift,
                    tip_cut: value(&tooth.tip_cut)?,
                    lean,
                    ..PlanetarySpec::new(
                        value(&tooth.module)?,
                        count(&train.sun_teeth)?,
                        count(&train.planet_teeth)?,
                        count(&train.planets)?,
                    )
                };
                let made = planetary_gear(PlanetaryGearOptions {
                    clearance,
                    gives_way: train.gives_way,
                    backlash,
                    ring_shift: sun_shift + 2. * planet_shift,
                    ring_wall: match member {
                        PlannedTrainMember::Ring { rim } => Some(RingWall::Rim(value(rim)?)),
                        PlannedTrainMember::Sun | PlannedTrainMember::Planet => None,
                    },
                    ..PlanetaryGearOptions::new(spec, thickness)
                })
                .map_err(refused)?;
                for gear in [&made.sun, &made.planet] {
                    tooth.undercut.judge(gear).map_err(failed)?;
                }
                match member {
                    PlannedTrainMember::Sun => made.sun,
                    PlannedTrainMember::Planet => made.planet,
                    PlannedTrainMember::Ring { .. } => made.ring,
                }
            }
        };
        Ok(gear.solid)
    }
}

impl PlannedUndercut {
    fn judge(self, gear: &Gear) -> Result<(), String> {
        let geometry = &gear.geometry;
        let missing = geometry.undercut();
        // the SDK allows the same rounding
        if self == Self::Allowed || missing <= 1e-9 {
            return Ok(());
        }
        let spec = geometry.spec();
        Err(format!(
            "{} teeth are so few that their feet lose a part of the flanks. A shift of {:.3} modules or an allowed undercut helps",
            spec.teeth,
            spec.shift + missing,
        ))
    }
}
