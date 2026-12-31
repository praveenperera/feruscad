//! What is known of a printer without measuring it

/// A printer that somebody can name
pub struct Preset {
    /// As a caller writes it
    pub id: &'static str,
    /// As its maker writes it
    pub name: &'static str,
    /// Width, depth and height that it can print in, in mm, as its maker says
    pub bed: [u16; 3],
    /// Where its maker lets nothing print
    pub blocked: &'static [Blocked],
    /// What a reader has to know about the bed
    pub note: Option<&'static str>,
}

/// A rectangle of the bed, in mm from its front left corner
pub struct Blocked {
    /// Where it begins and ends from the left edge
    pub x: [u16; 2],
    /// Where it begins and ends from the front edge
    pub y: [u16; 2],
}

/// The front left corner of a P1S and an X1 Carbon, where the head cuts the filament
///
/// It is `bed_exclude_area` of their machine profiles in OrcaSlicer, `0x0`, `18x0`, `18x28` and
/// `0x28`. The profiles of the other printers here have no such area
const FILAMENT_CUTTER: Blocked = Blocked {
    x: [0, 18],
    y: [0, 28],
};

/// The nozzle that all of them come with, in mm. The preset records the stock size
pub const NOZZLE: f64 = 0.4;

/// The first layer for that nozzle, in mm, which is the default of a profile too
pub const FIRST_LAYER: f64 = 0.2;

/// Gaps, holes and the spread of the first layer are not here. They differ from one printer to the next of the same kind, and with the
/// filament, so a number would only look as if somebody had measured it
pub const PRESETS: [Preset; 10] = [
    Preset::new("bambu-a1", "Bambu Lab A1", [256, 256, 256]),
    Preset::new("bambu-a1-mini", "Bambu Lab A1 mini", [180, 180, 180]),
    Preset {
        blocked: &[FILAMENT_CUTTER],
        ..Preset::new("bambu-p1s", "Bambu Lab P1S", [256, 256, 256])
    },
    Preset {
        blocked: &[FILAMENT_CUTTER],
        ..Preset::new("bambu-x1c", "Bambu Lab X1 Carbon", [256, 256, 256])
    },
    Preset {
        note: Some("the space that both nozzles reach. With the left one alone it is 325 mm wide"),
        ..Preset::new("bambu-h2d", "Bambu Lab H2D", [300, 320, 325])
    },
    Preset::new("prusa-mk4", "Original Prusa MK4", [250, 210, 220]),
    Preset::new("prusa-core-one", "Prusa CORE One", [250, 220, 270]),
    Preset::new("prusa-mini", "Original Prusa MINI", [180, 180, 180]),
    Preset {
        note: Some(
            "the smallest of its three sizes. Write the bed of a larger one into printer.json",
        ),
        ..Preset::new("voron-2.4", "Voron 2.4", [250, 250, 220])
    },
    Preset::new("ender-3", "Creality Ender 3", [220, 220, 250]),
];

impl Preset {
    const fn new(id: &'static str, name: &'static str, bed: [u16; 3]) -> Self {
        Self {
            id,
            name,
            bed,
            blocked: &[],
            note: None,
        }
    }

    pub fn named(id: &str) -> Option<&'static Self> {
        PRESETS.iter().find(|own| own.id == id)
    }

    /// Its file, with only what its maker says. All else stays a default that every report names
    pub fn profile(&self) -> String {
        self.profile_with(&self.blocked_field())
    }

    /// Its file as v0.3.0 wrote it, without blocked areas
    fn profile_of_0_3_0(&self) -> String {
        self.profile_with("")
    }

    /// The line with its blocked areas, or nothing without any
    fn blocked_field(&self) -> String {
        let area = |own: &Blocked| {
            let ([min_x, max_x], [min_y, max_y]) = (own.x, own.y);
            format!(
                r#"    {{ "min_x": {min_x}, "max_x": {max_x}, "min_y": {min_y}, "max_y": {max_y}, "source": "manufacturer_spec" }}"#
            )
        };
        let areas: Vec<String> = self.blocked.iter().map(area).collect();
        if areas.is_empty() {
            return String::new();
        }
        format!(
            "  \"bed_exclude_areas_mm\": [\n{}\n  ],\n",
            areas.join(",\n")
        )
    }

    fn profile_with(&self, blocked: &str) -> String {
        let [width, depth, height] = self.bed;
        format!(
            r#"{{
  "format": "kit-printer",
  "version": 1,
  "name": "{}, {NOZZLE} mm nozzle",
  "bed_mm": {{
    "width": {{ "value": {width}, "source": "manufacturer_spec" }},
    "depth": {{ "value": {depth}, "source": "manufacturer_spec" }},
    "height": {{ "value": {height}, "source": "manufacturer_spec" }}
  }},
{blocked}  "nozzle_mm": {{ "value": {NOZZLE}, "source": "manufacturer_spec" }},
  "first_layer": {{ "height_mm": {{ "value": {FIRST_LAYER}, "source": "default" }} }}
}}
"#,
            self.name
        )
    }

    /// Its file as v0.1.0 wrote it, without sources. Folders of that version still have it
    fn profile_of_0_1_0(&self) -> String {
        let [width, depth, height] = self.bed;
        format!(
            r#"{{
  "format": "kit-printer",
  "version": 1,
  "name": "{}, {NOZZLE} mm nozzle",
  "bed_mm": {{ "width": {width}, "depth": {depth}, "height": {height} }},
  "first_layer": {{ "height_mm": {FIRST_LAYER} }}
}}
"#,
            self.name
        )
    }
}

/// The file for a printer that nobody named. All values are defaults
pub fn unknown() -> &'static str {
    r#"{
  "format": "kit-printer",
  "version": 1,
  "name": "my printer"
}
"#
}

/// Whether a file is as this program or an earlier version writes it for one of these printers, so that nobody loses anything with it
pub fn is_untouched(text: &str) -> bool {
    text == unknown()
        || PRESETS.iter().any(|own| {
            own.profile() == text
                || own.profile_of_0_3_0() == text
                || own.profile_of_0_1_0() == text
        })
}

#[cfg(test)]
mod tests {
    use feruscad::{
        ManufacturingTolerance, PrintEffect, Printer, PrinterSource, ToleranceOrigin, mm,
    };

    use super::*;

    #[test]
    fn every_profile_is_one_that_a_model_takes_and_says_what_nobody_measured() {
        let unmeasured = [
            "fits_mm.press",
            "fits_mm.snug",
            "fits_mm.sliding",
            "fits_mm.loose",
            "hole_allowance_mm",
            "first_layer.relief_mm",
            "first_layer.height_mm",
        ];
        for preset in &PRESETS {
            let printer = Printer::parse(&preset.profile()).expect(preset.id);
            let bed = printer.bed();
            let sides = [bed.width, bed.depth, bed.height];
            assert_eq!(sides, preset.bed.map(|own| mm(f64::from(own))));
            assert_eq!(printer.defaults(), unmeasured, "{}", preset.id);
            assert!(
                printer.settings()[..3]
                    .iter()
                    .all(|s| s.source == PrinterSource::ManufacturerSpec)
            );
            for effect in PrintEffect::ALL {
                let origin = ManufacturingTolerance::of(effect, &printer).origin();
                assert!(
                    matches!(origin, ToleranceOrigin::Default { .. }),
                    "{} {effect:?}: {origin:?}",
                    preset.id
                );
            }
            assert!(is_untouched(&preset.profile()));
            let blocked = printer.blocked_areas().map(|own| [own.x(), own.y()]);
            let wanted = preset
                .blocked
                .iter()
                .map(|own| [own.x, own.y].map(|side| side.map(|by| mm(f64::from(by)))));
            assert!(blocked.eq(wanted), "{}", preset.id);
            for earlier in [preset.profile_of_0_1_0(), preset.profile_of_0_3_0()] {
                let printer = Printer::parse(&earlier).expect(preset.id);
                assert_eq!(printer.blocked_areas().len(), 0);
                assert!(is_untouched(&earlier));
            }
        }
        let printer = Printer::parse(unknown()).expect("a profile");
        assert_eq!(printer.defaults(), Printer::unmeasured().defaults());
        assert!(!is_untouched(r#"{"format": "kit-printer", "version": 1}"#));
    }
}
