//! Single gears and the members of planetary trains, with everything that shapes their teeth.

use feruscad_kernel::{
    ExternalGearOptions, GearGeometry, GearHand, GearSpec, GivesWay, InternalGearOptions,
    PlanetaryGearOptions, PlanetarySpec, RingWall, Solid, Teeth, ToothPlane, external_gear,
    internal_gear, planetary_gear,
};

use serde::{Deserialize, Serialize};

use super::super::rebuild::Step;
use super::super::{Formula, ModelError, Parameters, PlannedPlane, RebuildError, Sized};
use super::Rule;

/// Whether the feet of the teeth may lose a part of their flanks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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

/// The teeth of a whole planetary train, which decide how much play it has.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedTrainMesh {
    /// The form of all teeth.
    pub tooth: PlannedTooth,
    /// The gears.
    pub train: PlannedTrain,
    /// Length of all gears along the axis.
    pub thickness: Formula,
}

/// One gear of a planetary train, around the origin.
#[derive(Clone, Debug, PartialEq)]
pub enum PlannedTrainMember {
    /// The gear in the middle.
    Sun {
        /// Diameter of the hole along its axis.
        bore: Option<Formula>,
    },
    /// One planet. All are alike.
    Planet {
        /// Diameter of the hole along its axis.
        bore: Option<Formula>,
    },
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

macro_rules! tooth_fields {
    ($tooth:expr) => {{
        let PlannedTooth {
            module,
            pressure_angle,
            backlash,
            clearance,
            tip_cut,
            lean,
            measured: _,
            undercut: _,
        } = $tooth;
        let mut all = vec![
            ("module", Rule::Length, module),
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
        all
    }};
}

macro_rules! train_fields {
    ($train:expr) => {{
        let PlannedTrain {
            sun_teeth,
            planet_teeth,
            planets,
            sun_shift,
            planet_shift,
            gives_way: _,
        } = $train;
        [
            ("sun_teeth", Rule::Count(4), sun_teeth),
            ("planet_teeth", Rule::Count(4), planet_teeth),
            ("planets", Rule::Count(2), planets),
            ("sun_shift", Rule::Signed, sun_shift),
            ("planet_shift", Rule::Signed, planet_shift),
        ]
    }};
}

macro_rules! mesh_fields {
    ($mesh:expr) => {{
        let PlannedTrainMesh {
            tooth,
            train,
            thickness,
        } = $mesh;
        let mut all = tooth_fields!(tooth);
        all.push(("thickness", Rule::Length, thickness));
        all.extend(train_fields!(train));
        all
    }};
}

macro_rules! fields {
    ($gear:expr) => {{
        let PlannedGear {
            on: _,
            thickness,
            tooth,
            kind,
        } = $gear;
        let mut all = tooth_fields!(tooth);
        all.push(("thickness", Rule::Length, thickness));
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
                all.extend(train_fields!(train));
                match member {
                    PlannedTrainMember::Sun { bore } | PlannedTrainMember::Planet { bore } => {
                        all.extend(bore.into_iter().map(|own| ("bore", Rule::Length, own)));
                    }
                    PlannedTrainMember::Ring { rim } => all.push(("rim", Rule::Length, rim)),
                }
            }
        }
        all
    }};
}

fn sizes<'a>(fields: Vec<Field<&'a Formula>>) -> impl Iterator<Item = Sized<'a>> {
    let size = |(label, rule, formula): Field<&'a Formula>| rule.size(label, formula);
    fields.into_iter().map(size)
}

fn check(of: &str, fields: Vec<Field<&Formula>>, p: &Parameters) -> Result<(), ModelError> {
    fields
        .into_iter()
        .try_for_each(|(label, rule, formula)| rule.check(of, label, formula, p))
}

/// The numbers behind the formulas of gears. Model validation has checked their ranges.
struct Values<'a> {
    of: &'a str,
    parameters: &'a Parameters,
}

impl Values<'_> {
    fn number(&self, formula: &Formula) -> Result<f64, RebuildError> {
        let value = self.parameters.value_of(formula).map(|own| own.value);
        value.map_err(|why| RebuildError::Formula {
            of: self.of.into(),
            why,
        })
    }

    fn count(&self, formula: &Formula) -> Result<usize, RebuildError> {
        self.number(formula).map(|n| n as usize)
    }

    fn failed(&self, why: impl ToString) -> RebuildError {
        RebuildError::Mechanical {
            of: self.of.into(),
            why: why.to_string(),
        }
    }

    fn lean(&self, lean: &PlannedLean) -> Result<Teeth, RebuildError> {
        Ok(match lean {
            PlannedLean::Straight => Teeth::Straight,
            PlannedLean::Helical { by, hand } => Teeth::Helical {
                degrees: self.number(by)?,
                hand: *hand,
            },
            PlannedLean::Herringbone { by, hand } => Teeth::Herringbone {
                degrees: self.number(by)?,
                hand: *hand,
            },
        })
    }

    fn single(
        &self,
        tooth: &PlannedTooth,
        teeth: &Formula,
        shift: &Formula,
    ) -> Result<GearSpec, RebuildError> {
        Ok(GearSpec {
            plane: tooth.measured,
            pressure_angle: self.number(&tooth.pressure_angle)?,
            shift: self.number(shift)?,
            clearance: self.number(&tooth.clearance)?,
            flank_thinning: self.number(&tooth.backlash)? / 2.,
            tip_cut: self.number(&tooth.tip_cut)?,
            lean: self.lean(&tooth.lean)?,
            ..GearSpec::new(self.count(teeth)?, self.number(&tooth.module)?)
        })
    }

    fn train(
        &self,
        tooth: &PlannedTooth,
        train: &PlannedTrain,
        thickness: &Formula,
    ) -> Result<PlanetaryGearOptions, RebuildError> {
        let (sun_shift, planet_shift) = (
            self.number(&train.sun_shift)?,
            self.number(&train.planet_shift)?,
        );
        let spec = PlanetarySpec {
            plane: tooth.measured,
            pressure_angle: self.number(&tooth.pressure_angle)?,
            sun_shift,
            planet_shift,
            tip_cut: self.number(&tooth.tip_cut)?,
            lean: self.lean(&tooth.lean)?,
            ..PlanetarySpec::new(
                self.number(&tooth.module)?,
                self.count(&train.sun_teeth)?,
                self.count(&train.planet_teeth)?,
                self.count(&train.planets)?,
            )
        };
        Ok(PlanetaryGearOptions {
            clearance: self.number(&tooth.clearance)?,
            gives_way: train.gives_way,
            backlash: self.number(&tooth.backlash)?,
            ring_shift: sun_shift + 2. * planet_shift,
            ..PlanetaryGearOptions::new(spec, self.number(thickness)?)
        })
    }
}

impl PlannedTrainMesh {
    pub(in super::super) fn sizes(&self) -> Vec<Sized<'_>> {
        sizes(mesh_fields!(self)).collect()
    }

    pub(in super::super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mesh = &mut *self;
        let fields: Vec<Field<&mut Formula>> = mesh_fields!(mesh);
        fields.into_iter().map(|(.., formula)| formula).collect()
    }

    pub(in super::super) fn check(&self, of: &str, p: &Parameters) -> Result<(), ModelError> {
        check(of, mesh_fields!(self), p)
    }

    /// The least gap between the teeth of all gears.
    pub(in super::super) fn gap(&self, of: &str, p: &Parameters) -> Result<f64, RebuildError> {
        let values = Values { of, parameters: p };
        let options = values.train(&self.tooth, &self.train, &self.thickness)?;
        let made = planetary_gear(options).map_err(|e| values.failed(e))?;
        Ok(made.gap.max(0.))
    }
}

impl PlannedGear {
    pub(super) fn sizes(&self) -> Vec<Sized<'_>> {
        let mut all = self.on.sizes();
        all.extend(sizes(fields!(self)));
        all
    }

    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let gear = &mut *self;
        let fields: Vec<Field<&mut Formula>> = fields!(gear);
        fields.into_iter().map(|(.., formula)| formula).collect()
    }

    pub(super) fn check(&self, of: &str, p: &Parameters) -> Result<(), ModelError> {
        check(of, fields!(self), p)
    }

    pub(super) fn solid(&self, step: &Step<'_>, p: &Parameters) -> Result<Solid, RebuildError> {
        let of = step.to_string();
        let values = Values {
            of: &of,
            parameters: p,
        };
        let refused = |e: feruscad_kernel::GearError| values.failed(e);
        let judged = |gear: &GearGeometry| {
            let judged = self.tooth.undercut.judge(gear);
            judged.map_err(|why| values.failed(why))
        };
        let gear = match &self.kind {
            PlannedGearKind::External { teeth, shift } => {
                let spec = values.single(&self.tooth, teeth, shift)?;
                let thickness = values.number(&self.thickness)?;
                let gear = external_gear(spec, thickness, ExternalGearOptions::default())
                    .map_err(refused)?;
                judged(&gear.geometry)?;
                gear
            }
            PlannedGearKind::Internal { teeth, shift, rim } => {
                let options = InternalGearOptions {
                    wall: Some(values.number(rim)?),
                    ..Default::default()
                };
                let spec = values.single(&self.tooth, teeth, shift)?;
                let thickness = values.number(&self.thickness)?;
                internal_gear(spec, thickness, options).map_err(refused)?
            }
            PlannedGearKind::Planetary { train, member } => {
                let mut options = values.train(&self.tooth, train, &self.thickness)?;
                let bore =
                    |own: &Option<Formula>| own.as_ref().map(|own| values.number(own)).transpose();
                match member {
                    PlannedTrainMember::Sun { bore: own } => options.sun_bore = bore(own)?,
                    PlannedTrainMember::Planet { bore: own } => options.planet_bore = bore(own)?,
                    PlannedTrainMember::Ring { rim } => {
                        options.ring_wall = Some(RingWall::Rim(values.number(rim)?));
                    }
                }
                let made = planetary_gear(options).map_err(refused)?;
                for gear in [&made.sun, &made.planet] {
                    judged(&gear.geometry)?;
                }
                match member {
                    PlannedTrainMember::Sun { .. } => made.sun,
                    PlannedTrainMember::Planet { .. } => made.planet,
                    PlannedTrainMember::Ring { .. } => made.ring,
                }
            }
        };
        Ok(gear.solid)
    }
}

impl PlannedUndercut {
    pub(in super::super) fn judge(self, geometry: &GearGeometry) -> Result<(), String> {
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
