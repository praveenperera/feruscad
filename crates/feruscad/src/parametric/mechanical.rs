use feruscad_files::parametric::{
    Formula, PlannedMechanical, PlannedPlane, PlannedPrintSettings, PlannedSupports,
};
use feruscad_units::Length;

use super::{Dim, SolidRecipe, sketch::Dimensions};
use crate::part::Stock;
use crate::{
    Brim, CompressionSpring, GearOptions, Hand, Part, Relief, Solid, SpringEnds, SpringRise,
    SpringShape, SpringWire, Supports, ThreadOptions, ThreadSize,
};

#[derive(Debug)]
pub(crate) enum Mechanical {
    Thread {
        size: ThreadSize,
        left_hand: bool,
        cutter: bool,
    },
    Gear {
        options: GearOptions,
        thickness: Length,
        rim: Option<Length>,
    },
    Spring {
        wire: Length,
        coil: Length,
        turns: f64,
        rise: SpringRise,
    },
}

impl Solid {
    pub(crate) fn record_thread(
        self,
        size: ThreadSize,
        options: &ThreadOptions,
        cutter: bool,
    ) -> Self {
        if *options
            != (ThreadOptions {
                hand: options.hand,
                ..Default::default()
            })
        {
            return self;
        }
        self.with_recipe(SolidRecipe::Mechanical(Mechanical::Thread {
            size,
            left_hand: options.hand == Hand::Left,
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
        let supported = GearOptions {
            pressure_angle: options.pressure_angle,
            root_clearance: options.root_clearance,
            undercut: options.undercut,
            ..GearOptions::new(options.teeth, options.module, Length::ZERO)
        };
        if bore.is_some() || *options != supported {
            return self;
        }
        self.with_recipe(SolidRecipe::Mechanical(Mechanical::Gear {
            options: *options,
            thickness,
            rim,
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
            wire,
            coil,
            turns,
            rise,
        }))
    }
}

impl Mechanical {
    pub(super) fn lower(&self, on: PlannedPlane, sizes: &mut Dimensions) -> PlannedMechanical {
        match *self {
            Self::Thread {
                size,
                left_hand,
                cutter,
            } => {
                let diameter = sizes.size(self, "diameter", &Dim::fixed(size.diameter));
                let pitch = sizes.size(self, "pitch", &Dim::fixed(size.pitch));
                let length = sizes.size(self, "length", &Dim::fixed(size.length));
                let clearance = sizes.size(self, "clearance", &Dim::fixed(size.clearance));
                if cutter {
                    PlannedMechanical::ThreadCutter {
                        on,
                        diameter,
                        pitch,
                        length,
                        clearance,
                        left_hand,
                    }
                } else {
                    PlannedMechanical::ThreadedRod {
                        on,
                        diameter,
                        pitch,
                        length,
                        clearance,
                        left_hand,
                    }
                }
            }
            Self::Gear {
                options,
                thickness,
                rim,
            } => {
                let module = sizes.size(self, "module", &Dim::fixed(options.module));
                let teeth = sizes.size(self, "teeth", &Dim::fixed(options.teeth as f64));
                let thickness = sizes.size(self, "thickness", &Dim::fixed(thickness));
                let pressure_angle =
                    sizes.size(self, "pressure_angle", &Dim::fixed(options.pressure_angle));
                let clearance = sizes.size(self, "clearance", &Dim::fixed(options.root_clearance));
                if let Some(rim) = rim {
                    // SDK rim starts at the root. The IR wall starts at the pitch circle.
                    let pitch = teeth.clone() * module.clone() / 2.;
                    let root =
                        pitch.clone() + module.clone() * (Formula::number(1.) + clearance.clone());
                    let rim =
                        root - pitch + sizes.size(self, "rim", &Dim::fixed(rim)).positive_length();
                    PlannedMechanical::InternalGear {
                        on,
                        module,
                        teeth,
                        thickness,
                        pressure_angle,
                        clearance,
                        rim,
                    }
                } else {
                    PlannedMechanical::ExternalGear {
                        on,
                        module,
                        teeth,
                        thickness,
                        pressure_angle,
                        clearance,
                    }
                }
            }
            Self::Spring {
                wire,
                coil,
                turns,
                rise,
            } => {
                let wire_diameter = sizes.size(self, "wire_diameter", &Dim::fixed(wire));
                let coil_diameter = sizes.size(self, "coil_diameter", &Dim::fixed(coil));
                let turns = sizes.size(self, "turns", &Dim::fixed(turns));
                let pitch = match rise {
                    SpringRise::Pitch(pitch) => sizes.size(self, "pitch", &Dim::fixed(pitch)),
                    SpringRise::Length(length) => {
                        // Mirror kernel spring/compression.rs for closed ground ends.
                        // The fused turns and ground tips depend only on wire height.
                        const FUSE: f64 = 0.9;
                        const RAMP: f64 = 0.5;
                        const FLAT: f64 = 0.75;
                        let fused = wire_diameter.clone() * FUSE;
                        let fixed = fused.clone() * 2. + fused * RAMP;
                        let ends = wire_diameter.clone() * (0.5 - FLAT * FUSE) * 2.;
                        let length = sizes.size(self, "length", &Dim::fixed(length));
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
            Some(Brim::Off) => Some(Formula::mm(0.)),
            Some(Brim::Auto) | None => None,
        },
        first_layer_relief: match options.relief {
            Some(Relief::By(width)) => {
                Some(sizes.size(part, "first_layer_relief", &Dim::fixed(width)))
            }
            Some(Relief::ByPrinter) | None => None,
        },
    };
    (settings != PlannedPrintSettings::default()).then_some(settings)
}

pub(super) fn represented(settings: Option<&PlannedPrintSettings>, name: &str) -> bool {
    settings.is_some_and(|s| match name {
        "supports" => s.supports.is_some(),
        "pieces" => s.pieces.is_some(),
        "brim" => s.brim.is_some(),
        "relief" => s.first_layer_relief.is_some(),
        _ => false,
    })
}
