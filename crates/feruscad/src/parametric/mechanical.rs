use feruscad_files::parametric::{
    Formula, PlannedGear, PlannedGearKind, PlannedLean, PlannedMechanical, PlannedPart,
    PlannedPlane, PlannedPrintSettings, PlannedSupports, PlannedThreadProfile, PlannedTooth,
    PlannedUndercut,
};
use feruscad_units::Length;

use super::{Dim, ScopeTag, SolidRecipe, sketch::Dimensions};
use crate::fault::InStep;
use crate::part::{Berth, Stock};
use crate::{
    Brim, CompressionSpring, GearOptions, Hand, Part, Relief, Solid, SpringEnds, SpringRise,
    SpringShape, SpringWire, Supports, ThreadOptions, ThreadSize, ToothLean, Undercut,
};

#[derive(Debug)]
pub(crate) enum Mechanical {
    Thread {
        sizes: [Dim<Length>; 4],
        options: ThreadOptions,
        cutter: bool,
    },
    Gear {
        teeth: Dim<f64>,
        module: Dim<Length>,
        thickness: Dim<Length>,
        rim: Option<Dim<Length>>,
        /// Everything about the teeth but their number and module
        options: Box<GearOptions>,
    },
    Spring {
        wire: Dim<Length>,
        coil: Dim<Length>,
        turns: Dim<f64>,
        rise: Rise,
    },
}

#[derive(Debug)]
pub(crate) enum Rise {
    Pitch(Dim<Length>),
    Length(Dim<Length>),
}

impl Solid {
    /// A threaded rod with dimensions that can share parameters with its mating cutter.
    pub fn threaded_rod_dim(
        diameter: impl Into<Dim<Length>>,
        pitch: impl Into<Dim<Length>>,
        length: impl Into<Dim<Length>>,
        clearance: impl Into<Dim<Length>>,
        options: &ThreadOptions,
    ) -> crate::Result<Self> {
        Self::thread_dim(
            [
                diameter.into(),
                pitch.into(),
                length.into(),
                clearance.into(),
            ],
            options,
            false,
        )
    }

    /// A thread cutter with the same dimensions as [`Self::threaded_rod_dim`].
    pub fn thread_cutter_dim(
        diameter: impl Into<Dim<Length>>,
        pitch: impl Into<Dim<Length>>,
        length: impl Into<Dim<Length>>,
        clearance: impl Into<Dim<Length>>,
        options: &ThreadOptions,
    ) -> crate::Result<Self> {
        Self::thread_dim(
            [
                diameter.into(),
                pitch.into(),
                length.into(),
                clearance.into(),
            ],
            options,
            true,
        )
    }

    fn thread_dim(
        sizes: [Dim<Length>; 4],
        options: &ThreadOptions,
        cutter: bool,
    ) -> crate::Result<Self> {
        ScopeTag::all(sizes.iter().map(Dim::tag))
            .unmixed()
            .step("thread")?;
        let [diameter, pitch, length, clearance] = sizes.each_ref().map(Dim::value);
        let size = ThreadSize {
            diameter,
            pitch,
            length,
            clearance,
        };
        let make = if cutter {
            Self::thread_cutter
        } else {
            Self::threaded_rod
        };
        Ok(
            make(size, options)?.with_recipe(SolidRecipe::Mechanical(Mechanical::Thread {
                sizes,
                options: *options,
                cutter,
            })),
        )
    }

    /// A standard spur gear, or a ring gear when a rim thickness is supplied.
    pub fn gear_dim(
        teeth: impl Into<Dim<f64>>,
        module: impl Into<Dim<Length>>,
        thickness: impl Into<Dim<Length>>,
        rim: Option<Dim<Length>>,
    ) -> crate::Result<Self> {
        let (module, thickness) = (module.into(), thickness.into());
        let teeth = teeth.into();
        let count = crate::pattern::checked_count(&teeth).map_err(|_| {
            crate::Fault::new(
                crate::FaultCode::BadTeeth,
                "gear",
                "expected a positive integer tooth count",
            )
        })?;
        let options = GearOptions::new(count, module.value(), Length::ZERO);
        let width = thickness.value();
        let wall = rim.as_ref().map(Dim::value);
        let recipe = Mechanical::Gear {
            teeth,
            module,
            thickness,
            rim,
            options: Box::new(options),
        };
        recipe.tag().unmixed().step("gear")?;
        let gear = match wall {
            Some(rim) => crate::Gear::ring(&options, width, rim)?,
            None => crate::Gear::external(&options, width, None)?,
        };
        Ok(gear
            .solid()
            .clone()
            .with_recipe(SolidRecipe::Mechanical(recipe)))
    }

    /// A right-handed compression spring of round wire with closed, ground ends.
    pub fn compression_spring_dim(
        wire: impl Into<Dim<Length>>,
        coil: impl Into<Dim<Length>>,
        turns: impl Into<Dim<f64>>,
        pitch: impl Into<Dim<Length>>,
    ) -> crate::Result<Self> {
        let (wire, coil, turns, pitch) = (wire.into(), coil.into(), turns.into(), pitch.into());
        let spec = CompressionSpring::new(
            SpringWire::Round(wire.value()),
            coil.value(),
            turns.value(),
            SpringRise::Pitch(pitch.value()),
        );
        let recipe = Mechanical::Spring {
            wire,
            coil,
            turns,
            rise: Rise::Pitch(pitch),
        };
        recipe.tag().unmixed().step("spring")?;
        Ok(spec
            .wind()?
            .solid()?
            .with_recipe(SolidRecipe::Mechanical(recipe)))
    }

    pub(crate) fn record_thread(
        self,
        size: ThreadSize,
        options: &ThreadOptions,
        cutter: bool,
    ) -> Self {
        self.with_recipe(SolidRecipe::Mechanical(Mechanical::Thread {
            sizes: [size.diameter, size.pitch, size.length, size.clearance].map(Dim::fixed),
            options: *options,
            cutter,
        }))
    }

    pub(crate) fn record_gear(
        self,
        options: &GearOptions,
        thickness: Length,
        rim: Option<Length>,
        bore: Option<Length>,
    ) -> Self {
        if bore.is_some() {
            return self;
        }
        self.with_recipe(SolidRecipe::Mechanical(Mechanical::Gear {
            teeth: (options.teeth as f64).into(),
            module: options.module.into(),
            thickness: thickness.into(),
            rim: rim.map(Dim::fixed),
            options: Box::new(*options),
        }))
    }

    pub(crate) fn record_spring(self, spec: Option<CompressionSpring>) -> Self {
        let Some(CompressionSpring {
            wire: SpringWire::Round(wire),
            coil,
            turns,
            rise,
            shape: SpringShape::Even,
            ends: SpringEnds::ClosedGround,
            hand: Hand::Right,
        }) = spec
        else {
            return self;
        };
        self.with_recipe(SolidRecipe::Mechanical(Mechanical::Spring {
            wire: wire.into(),
            coil: coil.into(),
            turns: turns.into(),
            rise: match rise {
                SpringRise::Length(l) => Rise::Length(l.into()),
                SpringRise::Pitch(p) => Rise::Pitch(p.into()),
            },
        }))
    }
}

impl Mechanical {
    pub(super) fn tag(&self) -> ScopeTag {
        match self {
            Self::Thread { sizes, .. } => ScopeTag::all(sizes.iter().map(Dim::tag)),
            Self::Gear {
                teeth,
                module,
                thickness,
                rim,
                ..
            } => teeth
                .tag()
                .with(module.tag())
                .with(thickness.tag())
                .with(rim.as_ref().map_or(ScopeTag::Literal, Dim::tag)),
            Self::Spring {
                wire,
                coil,
                turns,
                rise: Rise::Pitch(rise) | Rise::Length(rise),
            } => ScopeTag::all([wire.tag(), coil.tag(), turns.tag(), rise.tag()]),
        }
    }

    fn thread_profile(
        &self,
        options: &ThreadOptions,
        sizes: &mut Dimensions,
    ) -> PlannedThreadProfile {
        let usual = ThreadOptions {
            hand: options.hand,
            ..Default::default()
        };
        if *options == usual {
            return PlannedThreadProfile::default();
        }
        PlannedThreadProfile {
            crest: sizes.size(self, "crest", &Dim::fixed(options.crest)),
            root: sizes.size(self, "root", &Dim::fixed(options.root)),
            depth: options
                .depth
                .map(|depth| sizes.size(self, "depth", &Dim::fixed(depth))),
            lead_in: options.lead_in,
        }
    }

    pub(super) fn lower(&self, on: PlannedPlane, sizes: &mut Dimensions) -> PlannedMechanical {
        match self {
            Self::Thread {
                sizes: [diameter, pitch, length, clearance],
                options,
                cutter,
            } => {
                let diameter = sizes.size(self, "diameter", diameter);
                let pitch = sizes.size(self, "pitch", pitch);
                let length = sizes.size(self, "length", length);
                let clearance = sizes.size(self, "clearance", clearance);
                let left_hand = options.hand == Hand::Left;
                let profile = self.thread_profile(options, sizes);
                if *cutter {
                    PlannedMechanical::ThreadCutter {
                        on,
                        diameter,
                        pitch,
                        length,
                        clearance,
                        left_hand,
                        profile,
                    }
                } else {
                    PlannedMechanical::ThreadedRod {
                        on,
                        diameter,
                        pitch,
                        length,
                        clearance,
                        left_hand,
                        profile,
                    }
                }
            }
            Self::Gear {
                teeth,
                module,
                thickness,
                rim,
                options,
            } => {
                let module = sizes.size(self, "module", module);
                let teeth = sizes.size(self, "teeth", teeth);
                let thickness = sizes.size(self, "thickness", thickness);
                let pressure_angle =
                    sizes.size(self, "pressure_angle", &Dim::fixed(options.pressure_angle));
                let clearance = sizes.size(self, "clearance", &Dim::fixed(options.root_clearance));
                let rim = rim
                    .as_ref()
                    .map(|rim| sizes.size(self, "rim", rim).positive_length());
                let shift = sizes.size(self, "shift", &Dim::fixed(options.shift));
                let mut lean = |by| sizes.size(self, "lean", &Dim::fixed(by));
                let lean = match options.lean {
                    ToothLean::Straight => PlannedLean::Straight,
                    ToothLean::Helical { by, hand } => PlannedLean::Helical { by: lean(by), hand },
                    ToothLean::Herringbone { by, hand } => {
                        PlannedLean::Herringbone { by: lean(by), hand }
                    }
                };
                let tooth = PlannedTooth {
                    pressure_angle,
                    backlash: sizes.size(self, "backlash", &Dim::fixed(options.backlash)),
                    clearance,
                    tip_cut: sizes.size(self, "tip_cut", &Dim::fixed(options.tip_cut)),
                    lean,
                    measured: options.measured,
                    undercut: match options.undercut {
                        Undercut::Refused => PlannedUndercut::Refused,
                        Undercut::Allowed => PlannedUndercut::Allowed,
                    },
                    module,
                };
                let kind = match rim {
                    None => PlannedGearKind::External { teeth, shift },
                    Some(rim) => PlannedGearKind::Internal {
                        // the SDK measures the rim from the root, the shared model from the
                        // pitch circle
                        rim: rim + tooth.root_depth(&shift),
                        teeth,
                        shift,
                    },
                };
                PlannedMechanical::Gear(Box::new(PlannedGear {
                    on,
                    thickness,
                    tooth,
                    kind,
                }))
            }
            Self::Spring {
                wire,
                coil,
                turns,
                rise,
            } => {
                let wire_diameter = sizes.size(self, "wire_diameter", wire);
                let coil_diameter = sizes.size(self, "coil_diameter", coil);
                let turns = sizes.size(self, "turns", turns);
                let pitch = match rise {
                    Rise::Pitch(pitch) => sizes.size(self, "pitch", pitch),
                    Rise::Length(length) => {
                        // Mirror kernel spring/compression.rs for closed ground ends.
                        // The fused turns and ground tips depend only on wire height.
                        const FUSE: f64 = 0.9;
                        const RAMP: f64 = 0.5;
                        const FLAT: f64 = 0.75;
                        let fused = wire_diameter.clone() * FUSE;
                        let fixed = fused.clone() * 2. + fused * RAMP;
                        let ends = wire_diameter.clone() * (0.5 - FLAT * FUSE) * 2.;
                        let length = sizes.size(self, "length", length);
                        (length - fixed - ends) / (turns.clone() - Formula::number(RAMP))
                    }
                };
                PlannedMechanical::Spring {
                    on,
                    wire_diameter,
                    coil_diameter,
                    turns,
                    pitch,
                }
            }
        }
    }
}

pub(super) fn print_settings(part: &Part, sizes: &mut Dimensions) -> Option<PlannedPrintSettings> {
    let Stock::Printed(own) = part.stock() else {
        return None;
    };
    let options = &own.options;
    let settings = PlannedPrintSettings {
        supports: options.supports.map(|support| match support {
            Supports::Off => PlannedSupports::Off,
            Supports::FromBed => PlannedSupports::FromBed,
            Supports::Everywhere => PlannedSupports::Everywhere,
        }),
        pieces: (options.pieces != 1
            && options.pieces < usize::MAX
            && options.pieces as f64 as usize == options.pieces)
            .then(|| sizes.size(part, "pieces", &Dim::fixed(options.pieces as f64))),
        brim: match options.brim {
            Some(Brim::Width(width)) => Some(sizes.size(part, "brim", &Dim::fixed(width))),
            Some(Brim::Off | Brim::On | Brim::Auto) | None => None,
        },
        first_layer_relief: match options.relief {
            Some(Relief::By(width)) => {
                Some(sizes.size(part, "first_layer_relief", &Dim::fixed(width)))
            }
            Some(Relief::ByPrinter) | None => None,
        },
        walls: options
            .walls
            .map(|own| sizes.size(part, "walls", &Dim::fixed(f64::from(own.get())))),
        infill: options
            .infill
            .map(|own| sizes.size(part, "infill", &Dim::fixed(f64::from(own.in_percent())))),
    };
    (settings != PlannedPrintSettings::default()).then_some(settings)
}

pub(super) fn manufacturing(
    planned: &mut PlannedPart,
    part: &Part,
    sizes: &mut Dimensions,
) -> Result<(), super::ParametricError> {
    use super::sketch::exact;
    let Stock::Printed(own) = part.stock() else {
        return Ok(());
    };
    let o = &own.options;
    let (plate, spot) = match o.berth {
        Berth::Anywhere => (None, None),
        Berth::On(plate) => (Some(plate as u32), None),
        Berth::At { plate, spot } => (
            Some(plate as u32),
            Some(match &o.spot_dim {
                Some(dim) => [exact(&dim.x), exact(&dim.y)],
                None => [spot.x, spot.y].map(|v| Formula::mm(v.in_mm())),
            }),
        ),
    };
    let body_gap = if o.explicit_gap {
        Some(match o.body_gap {
            crate::Gap::Exact(gap) => Formula::mm(gap.gap().in_mm()),
            crate::Gap::Fit(class) => Formula::of(&sizes.printer_gap(class)?),
        })
    } else {
        None
    };
    let m = &mut planned.manufacturing;
    m.auto_supports = o.auto_supports;
    m.auto_brim = o.brim == Some(Brim::Auto);
    m.auto_relief = o.relief == Some(Relief::ByPrinter);
    m.brim = match o.brim {
        Some(Brim::Off) => Some(false),
        Some(Brim::On) => Some(true),
        _ => None,
    };
    m.plate = plate;
    m.spot = spot;
    m.body_gap = body_gap;
    m.least_contact = o.explicit_contact.then(|| Formula::fixed(o.least_contact));
    m.most_overhang = o.most_overhang.map(Formula::fixed);
    m.most_reach = o.most_reach.map(|v| Formula::mm(v.in_mm()));
    Ok(())
}

pub(super) fn represented(settings: Option<&PlannedPrintSettings>, name: &str) -> bool {
    if matches!(
        name,
        "plate"
            | "spot"
            | "body_gap"
            | "least_contact"
            | "most_overhang"
            | "most_reach"
            | "supports"
            | "brim"
            | "relief"
    ) {
        return true;
    }
    settings.is_some_and(|s| match name {
        "pieces" => s.pieces.is_some(),
        "walls" => s.walls.is_some(),
        "infill" => s.infill.is_some(),
        _ => false,
    })
}
