//! Authored mechanical primitives and part printing instructions.

mod gears;

use feruscad_kernel::{
    Affine, CompressionSpec, Hand, Solid, SpringEnds, SpringRise, SpringShape, SpringWire,
    ThreadOptions, ThreadSize, compression_spring, thread_cutter, threaded_rod,
};
use feruscad_units::Dimension;
use serde::{Deserialize, Serialize};

use super::rebuild::Step;
use super::{
    FirstWork, Formula, ModelError, Operand, Parameters, PlannedBody, PlannedPlane, RebuildError,
    Sized, Work, formula_error,
};
pub use gears::{
    PlannedGear, PlannedGearKind, PlannedLean, PlannedTooth, PlannedTrain, PlannedTrainMember,
    PlannedUndercut,
};

/// Where the slicer may put supports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlannedSupports {
    /// No supports.
    Off,
    /// Supports standing on the bed.
    FromBed,
    /// Supports may also start on the part.
    Everywhere,
}

/// Filament assigned to a specific named body.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannedFilament {
    /// One-based extruder slot.
    pub slot: u32,
    /// Material label.
    pub name: String,
    /// Red, green and blue components.
    pub rgb: [u8; 3],
}

/// Placement and limits beyond the original print settings.
/// Explicit support policies, brim widths and piece counts use PlannedPrintSettings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Manufacturing {
    /// Material assignments by body name.
    pub filaments: std::collections::BTreeMap<super::Key, PlannedFilament>,
    /// Minimum printable wall width.
    pub least_width: Option<Formula>,
    /// Delegate support placement to the slicer.
    pub auto_supports: bool,
    /// Delegate the brim to the slicer.
    pub auto_brim: bool,
    /// Enable or disable a brim without specifying a width.
    pub brim: Option<bool>,
    /// One-based build plate.
    pub plate: Option<u32>,
    /// Coordinates relative to the bed center.
    pub spot: Option<[Formula; 2]>,
    /// Largest permitted overhanging area.
    pub most_overhang: Option<Formula>,
    /// Least area on the bed.
    pub least_contact: Option<Formula>,
    /// Maximum unsupported length.
    pub most_reach: Option<Formula>,
    /// Minimum separation between printed bodies.
    pub body_gap: Option<Formula>,
    /// Pull the first layer in by the spread measured on the printer.
    pub auto_relief: bool,
}

impl Manufacturing {
    pub(super) fn formulas(&self) -> impl Iterator<Item = &Formula> {
        self.spot
            .iter()
            .flatten()
            .chain(&self.most_overhang)
            .chain(&self.least_contact)
            .chain(&self.least_width)
            .chain(&self.most_reach)
            .chain(&self.body_gap)
    }
    pub(super) fn formulas_mut(&mut self) -> impl Iterator<Item = &mut Formula> {
        self.spot
            .iter_mut()
            .flatten()
            .chain(&mut self.most_overhang)
            .chain(&mut self.least_contact)
            .chain(&mut self.least_width)
            .chain(&mut self.most_reach)
            .chain(&mut self.body_gap)
    }
    fn check(&self, part: &super::PlannedPart, p: &Parameters) -> Result<(), ModelError> {
        let of = part.name.as_str();
        let invalid = |label, value| ModelError::InvalidSize {
            of: of.into(),
            label,
            value,
        };
        if part.reference
            && (part.print.is_some() || part.print_settings.is_some() || self != &Self::default())
        {
            return Err(invalid("print instructions on a reference", 1.));
        }
        for (key, filament) in &self.filaments {
            if !part.body_names().any(|name| name == key) {
                return Err(ModelError::Missing {
                    by: of.into(),
                    name: key.to_string(),
                });
            }
            if !(1..=32).contains(&filament.slot)
                || filament.name.is_empty()
                || filament.name.len() > 64
                || filament.name.chars().any(char::is_control)
            {
                return Err(invalid("filament", filament.slot.into()));
            }
        }
        let settings = part.print_settings.as_ref();
        if self.auto_supports && settings.is_some_and(|s| s.supports.is_some()) {
            return Err(invalid("conflicting support policies", 2.));
        }
        let widths = settings.and_then(|s| s.brim.as_ref());
        if (self.auto_brim && self.brim.is_some())
            || ((self.auto_brim || self.brim.is_some()) && widths.is_some())
        {
            return Err(invalid("conflicting brim policies", 2.));
        }
        if self.auto_relief && settings.is_some_and(|s| s.first_layer_relief.is_some()) {
            return Err(invalid("conflicting relief policies", 2.));
        }
        if let Some(plate) = self.plate
            && !(1..=36).contains(&plate)
        {
            return Err(invalid("plate", plate.into()));
        }
        let length = |f| {
            p.as_kind(f, Dimension::LENGTH)
                .map_err(|why| formula_error(of, why))
        };
        if let Some([x, y]) = &self.spot {
            let spot = feruscad_kernel::v2(length(x)?, length(y)?);
            if !spot.is_in_reach() {
                return Err(invalid("spot", spot.x.abs().max(spot.y.abs())));
            }
        }
        if let Some(f) = &self.body_gap {
            let gap = length(f)?;
            if gap <= super::fits::GAP_WITHIN {
                return Err(invalid("body_gap", gap));
            }
        }
        for (label, f, dimension) in [
            ("most_overhang", &self.most_overhang, Dimension::AREA),
            ("least_contact", &self.least_contact, Dimension::AREA),
            ("least_width", &self.least_width, Dimension::LENGTH),
            ("most_reach", &self.most_reach, Dimension::LENGTH),
        ] {
            if let Some(f) = f {
                let value = p
                    .as_kind(f, dimension)
                    .map_err(|why| formula_error(of, why))?;
                if value < 0. {
                    return Err(invalid(label, value));
                }
            }
        }
        Ok(())
    }
}

/// Optional printing instructions, independent of geometric placement.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlannedPrintSettings {
    /// Support policy, if specified.
    pub supports: Option<PlannedSupports>,
    /// Positive whole number of pieces printed together.
    pub pieces: Option<Formula>,
    /// Non-negative brim width.
    pub brim: Option<Formula>,
    /// Non-negative first layer relief.
    pub first_layer_relief: Option<Formula>,
    /// Wall loops, a whole number from 1 to 100.
    pub walls: Option<Formula>,
    /// Sparse infill in percent, a whole number from 0 to 100.
    pub infill: Option<Formula>,
}

#[derive(Clone, Copy)]
enum Rule {
    Length,
    NonnegativeLength,
    Ratio,
    Turns,
    Pressure,
    Share,
    Lean,
    Signed,
    Count(u8),
    /// A whole number between two others
    Within(u8, u8),
}

impl Rule {
    fn size<'a>(self, label: &'static str, formula: &'a Formula) -> Sized<'a> {
        match self {
            Self::Length | Self::NonnegativeLength => Sized::length(label, formula),
            Self::Pressure | Self::Lean => Sized::angle(label, formula),
            _ => Sized {
                positive: false,
                label,
                formula,
                dimension: Dimension::NONE,
            },
        }
    }

    fn check(
        self,
        of: &str,
        label: &'static str,
        formula: &Formula,
        p: &Parameters,
    ) -> Result<(), ModelError> {
        let value = p
            .as_kind(formula, self.size(label, formula).dimension)
            .map_err(|why| formula_error(&format!("{label} of {of}"), why))?;
        let valid = match self {
            Self::Length | Self::Turns => value > 0.,
            Self::NonnegativeLength | Self::Ratio => value >= 0.,
            Self::Pressure => value > 0. && value < 90.,
            Self::Share => value > 0. && value < 1.,
            Self::Lean => value > 0. && value <= 60.,
            Self::Signed => true,
            Self::Count(min) => {
                value >= f64::from(min) && value.fract() == 0. && value < usize::MAX as f64
            }
            Self::Within(least, most) => {
                (f64::from(least)..=f64::from(most)).contains(&value) && value.fract() == 0.
            }
        };
        if !valid || !value.is_finite() {
            return Err(ModelError::InvalidSize {
                of: of.into(),
                label,
                value,
            });
        }
        Ok(())
    }
}

impl PlannedPrintSettings {
    pub(super) fn formulas_mut(&mut self) -> impl Iterator<Item = &mut Formula> {
        self.pieces
            .iter_mut()
            .chain(&mut self.brim)
            .chain(&mut self.first_layer_relief)
            .chain(&mut self.walls)
            .chain(&mut self.infill)
    }

    pub(super) fn formulas(&self) -> impl Iterator<Item = &Formula> {
        self.pieces
            .iter()
            .chain(&self.brim)
            .chain(&self.first_layer_relief)
            .chain(&self.walls)
            .chain(&self.infill)
    }

    fn check(&self, of: &str, p: &Parameters) -> Result<(), ModelError> {
        if let Some(f) = &self.pieces {
            Rule::Count(1).check(of, "pieces", f, p)?;
        }
        if let Some(f) = &self.brim {
            let width = p
                .as_kind(f, Dimension::LENGTH)
                .map_err(|why| formula_error(of, why))?;
            // Existing models use zero to turn the brim off.
            if width != 0. && !(0.5..=100.).contains(&width) {
                return Err(ModelError::InvalidSize {
                    of: of.into(),
                    label: "brim",
                    value: width,
                });
            }
        }
        if let Some(f) = &self.first_layer_relief {
            Rule::NonnegativeLength.check(of, "first_layer_relief", f, p)?;
        }
        if let Some(f) = &self.walls {
            Rule::Within(1, 100).check(of, "walls", f, p)?;
        }
        if let Some(f) = &self.infill {
            Rule::Within(0, 100).check(of, "infill", f, p)?;
        }
        Ok(())
    }
}

/// The shape of a thread ridge and of its ends
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedThreadProfile {
    /// Flat at the crest, as a share of the pitch
    pub crest: Formula,
    /// Flat at the bottom of the groove, as a share of the pitch
    pub root: Formula,
    /// Height of the ridge. None gives the flanks of an ISO thread, which meet at 60 degrees
    pub depth: Option<Formula>,
    /// Slopes both ends by 45 degrees over the depth of the thread
    pub lead_in: bool,
}

impl Default for PlannedThreadProfile {
    fn default() -> Self {
        let ThreadOptions {
            crest,
            root,
            lead_in,
            ..
        } = ThreadOptions::default();
        Self {
            crest: Formula::number(crest),
            root: Formula::number(root),
            depth: None,
            lead_in,
        }
    }
}

impl PlannedThreadProfile {
    fn fields(&self) -> impl Iterator<Item = (Rule, &'static str, &Formula)> {
        [
            (Rule::Share, "crest", &self.crest),
            (Rule::Share, "root", &self.root),
        ]
        .into_iter()
        .chain(self.depth.iter().map(|f| (Rule::Length, "depth", f)))
    }

    fn sizes(&self) -> impl Iterator<Item = Sized<'_>> {
        self.fields().map(|(rule, label, f)| rule.size(label, f))
    }

    fn formulas_mut(&mut self) -> impl Iterator<Item = &mut Formula> {
        [&mut self.crest, &mut self.root]
            .into_iter()
            .chain(&mut self.depth)
    }

    fn check(&self, of: &str, p: &Parameters) -> Result<(), ModelError> {
        self.fields()
            .try_for_each(|(rule, label, f)| rule.check(of, label, f, p))
    }
}

// Keep the dimension, range, dependency and rename traversals in sync.
macro_rules! primitives {
    ($(#[doc = $doc:literal] $kind:ident { $($field:ident: $rule:expr),+ $(; $flag:ident, $profile:ident)? })+) => {
        /// A kernel solid built in local XY and placed on a datum plane.
        #[derive(Clone, Debug, PartialEq)]
        #[expect(missing_docs, reason = "field units are documented per primitive")]
        pub enum PlannedMechanical {
            $(#[doc = $doc]
            $kind { on: PlannedPlane, $($field: Formula,)+ $($flag: bool, $profile: PlannedThreadProfile,)? },)+
            /// A single gear or a member of a planetary train.
            Gear(Box<PlannedGear>),
        }

        impl PlannedMechanical {
            pub(super) fn sizes(&self) -> Vec<Sized<'_>> {
                match self {
                    $(Self::$kind { on, $($field,)+ $($profile,)? .. } => {
                        let mut sizes = on.sizes();
                        $(sizes.push($rule.size(stringify!($field), $field));)+
                        $(sizes.extend($profile.sizes());)?
                        sizes
                    })+
                    Self::Gear(gear) => gear.sizes(),
                }
            }

            pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
                match self {
                    $(Self::$kind { on, $($field,)+ $($profile,)? .. } => {
                        let mut all = on.formulas_mut();
                        all.extend([$($field,)+]);
                        $(all.extend($profile.formulas_mut());)?
                        all
                    })+
                    Self::Gear(gear) => gear.formulas_mut(),
                }
            }

            pub(super) fn check(&self, of: &str, p: &Parameters) -> Result<(), ModelError> {
                match self {
                    $(Self::$kind { $($field,)+ $($profile,)? .. } => {
                        $($rule.check(of, stringify!($field), $field, p)?;)+
                        $($profile.check(of, p)?;)?
                    })+
                    Self::Gear(gear) => gear.check(of, p)?,
                }
                Ok(())
            }

            fn plane(&self) -> &PlannedPlane {
                match self {
                    $(Self::$kind { on, .. } => on,)+
                    Self::Gear(gear) => &gear.on,
                }
            }
        }
    };
}

use Rule::*;
primitives! {
    /// ISO rod with nominal diameter, pitch, length and radial clearance in mm.
    ThreadedRod { diameter: Length, pitch: Length, length: Length, clearance: NonnegativeLength; left_hand, profile }
    /// Matching hole cutter with the same dimensions as the rod.
    ThreadCutter { diameter: Length, pitch: Length, length: Length, clearance: NonnegativeLength; left_hand, profile }
    /// Right-handed compression spring with closed ground ends. Mean coil diameter, wire and pitch in mm.
    Spring { wire_diameter: Length, coil_diameter: Length, turns: Turns, pitch: Length }
}

impl super::PlannedPart {
    pub(super) fn check_print(&self, p: &Parameters) -> Result<(), ModelError> {
        for (_, w) in self.recipes() {
            w.check(p)?;
        }
        self.check_split()?;
        self.manufacturing.check(self, p)?;
        if let Some(settings) = &self.print_settings {
            settings.check(self.name.as_str(), p)?;
        }
        Ok(())
    }
}

impl PlannedBody {
    fn mechanical(&self) -> impl Iterator<Item = (&super::Key, &PlannedMechanical)> {
        let first = match &self.first.work {
            FirstWork::Mechanical(m) => Some((&self.first.name, m)),
            _ => None,
        };
        first
            .into_iter()
            .chain(self.then.iter().filter_map(|step| match &step.work {
                Work::Boolean {
                    tool: Operand::Mechanical(m),
                    ..
                } => Some((&step.name, m)),
                _ => None,
            }))
    }

    pub(super) fn check_mechanical(&self, p: &Parameters) -> Result<(), ModelError> {
        for (name, m) in self.mechanical() {
            m.check(name.as_str(), p)?;
        }
        Ok(())
    }

    pub(super) fn has_mechanical(&self) -> bool {
        self.mechanical().next().is_some()
            || self
                .then
                .iter()
                .filter_map(super::PlannedFeature::construction)
                .any(Self::has_mechanical)
    }
}

/// The lengths of a [`PlannedMechanical::Spring`], as the kernel winds it.
impl PlannedMechanical {
    // Shares of the wire diameter and turns from kernel spring/compression.rs.
    const FUSE: f64 = 0.9;
    const RAMP: f64 = 0.5;
    const FLAT: f64 = 0.75;

    /// Pitch of a spring that is `free` long without a load.
    pub fn spring_pitch(wire_diameter: &Formula, turns: &Formula, free: Formula) -> Formula {
        (free - Self::closed_ends(wire_diameter)) / Self::moving_turns(turns)
    }

    /// Length of a spring without a load.
    pub fn spring_free_length(
        wire_diameter: &Formula,
        turns: &Formula,
        pitch: &Formula,
    ) -> Formula {
        Self::closed_ends(wire_diameter) + Self::moving_turns(turns) * pitch.clone()
    }

    /// Length of a spring once all of its coils touch.
    pub fn spring_solid_length(
        wire_diameter: &Formula,
        coil_diameter: &Formula,
        turns: &Formula,
        pitch: &Formula,
    ) -> Formula {
        let touching = Self::spring_touching_pitch(wire_diameter, coil_diameter);
        let pushed = Self::spring_free_length(wire_diameter, turns, &touching);
        let free = Self::spring_free_length(wire_diameter, turns, pitch);
        pushed.max(wire_diameter.clone().min(free))
    }

    /// Pitch at which the coils of a spring touch. Its own pitch has to be larger.
    pub fn spring_touching_pitch(wire_diameter: &Formula, coil_diameter: &Formula) -> Formula {
        let lean = wire_diameter.clone() / (coil_diameter.clone() * std::f64::consts::PI);
        wire_diameter.clone() / (Formula::number(1.) - lean.squared()).sqrt()
    }

    fn closed_ends(wire_diameter: &Formula) -> Formula {
        let fused = Self::FUSE * (2. + Self::RAMP);
        let ground = 2. * (0.5 - Self::FLAT * Self::FUSE);
        wire_diameter.clone() * (fused + ground)
    }

    fn moving_turns(turns: &Formula) -> Formula {
        turns.clone() - Formula::number(Self::RAMP)
    }
}

impl PlannedMechanical {
    pub(super) fn solid(&self, step: &Step<'_>, p: &Parameters) -> Result<Solid, RebuildError> {
        let plane = self.plane().resolve(p).map_err(|e| step.frame(e))?;
        let value = |f, dimension| {
            p.as_kind(f, dimension)
                .map_err(|why| RebuildError::Formula {
                    of: step.to_string(),
                    why,
                })
        };
        let mm = |f| value(f, Dimension::LENGTH);
        let number = |f| value(f, Dimension::NONE);
        let failed = |why: &dyn std::fmt::Display| RebuildError::Mechanical {
            of: step.to_string(),
            why: why.to_string(),
        };
        let solid = match self {
            Self::ThreadedRod {
                diameter,
                pitch,
                length,
                clearance,
                left_hand,
                profile,
                ..
            }
            | Self::ThreadCutter {
                diameter,
                pitch,
                length,
                clearance,
                left_hand,
                profile,
                ..
            } => {
                let size = ThreadSize {
                    diameter: mm(diameter)?,
                    pitch: mm(pitch)?,
                    length: mm(length)?,
                    clearance: mm(clearance)?,
                };
                let options = ThreadOptions {
                    crest: number(&profile.crest)?,
                    root: number(&profile.root)?,
                    depth: profile.depth.as_ref().map(mm).transpose()?,
                    hand: if *left_hand { Hand::Left } else { Hand::Right },
                    lead_in: profile.lead_in,
                    ..Default::default()
                };
                let build = if matches!(self, Self::ThreadedRod { .. }) {
                    threaded_rod
                } else {
                    thread_cutter
                };
                build(size, &options).map_err(|e| failed(&e))?
            }
            Self::Gear(gear) => gear.solid(step, p)?,
            Self::Spring {
                wire_diameter,
                coil_diameter,
                turns,
                pitch,
                ..
            } => compression_spring(&CompressionSpec {
                wire: SpringWire::Round(mm(wire_diameter)?),
                coil: mm(coil_diameter)?,
                turns: number(turns)?,
                rise: SpringRise::Pitch(mm(pitch)?),
                shape: SpringShape::Even,
                ends: SpringEnds::ClosedGround,
                hand: Hand::Right,
                tolerance: Default::default(),
            })
            .and_then(|spring| spring.solid())
            .map_err(|e| failed(&e))?,
        };
        solid.moved(Affine::onto(plane)).map_err(step.shape())
    }
}
