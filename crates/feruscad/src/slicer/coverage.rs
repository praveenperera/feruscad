//! Evidence that OrcaSlicer printed each object in the packed order

use feruscad_files::gcode::{Extrusion, Flavor, Nozzle};

use super::Error;
use crate::print;

/// Retain the identities that went into the 3MF without retaining its meshes
pub(super) struct PackedPlate(Vec<String>);

impl From<&print::Plate> for PackedPlate {
    fn from(plate: &print::Plate) -> Self {
        Self(plate.parts().iter().map(|p| p.id().to_owned()).collect())
    }
}

pub(super) struct Coverage<'a> {
    names: &'a [String],
    /// The best evidence for each part
    printed: Vec<Extrusion>,
    labels: Labels,
    beside_body: bool,
    nozzle: Nozzle,
}

enum Labels {
    Unseen { extruded: bool },
    Printing(usize),
    BetweenObjects,
}

impl PackedPlate {
    pub fn coverage(&self, flavor: Flavor) -> Coverage<'_> {
        Coverage {
            names: &self.0,
            printed: vec![Extrusion::Nothing; self.0.len()],
            labels: Labels::Unseen { extruded: false },
            beside_body: false,
            nozzle: Nozzle::new(flavor),
        }
    }
}

impl Coverage<'_> {
    pub fn comment(&mut self, text: &str) -> Result<(), Error> {
        if let Some(object) = text.strip_prefix("printing object ") {
            let invalid = || Error::Output(format!("unexpected G-code object: {object}"));
            let (name, id) = object
                .strip_suffix(" copy 0")
                .and_then(|s| s.rsplit_once(" id:"))
                .ok_or_else(invalid)?;
            let id: usize = id.parse().map_err(|_| invalid())?;
            if self.names.get(id).is_none_or(|expected| expected != name) {
                return Err(invalid());
            }
            self.labels = Labels::Printing(id);
        } else if text.starts_with("stop printing object ") {
            if matches!(self.labels, Labels::Printing(_)) {
                self.labels = Labels::BetweenObjects;
            }
        } else if let Some(feature) = text
            .strip_prefix("TYPE:")
            .or_else(|| text.strip_prefix("FEATURE:"))
        {
            self.beside_body = [
                "Support",
                "Raft",
                "Brim",
                "Skirt",
                "Ironing",
                "Custom",
                "Prime tower",
            ]
            .iter()
            .any(|prefix| feature.trim_start().starts_with(prefix));
        }
        Ok(())
    }

    pub fn command(&mut self, line: &str) {
        // priming in place and travel moves do not print the part
        let extrusion = self.nozzle.run(line);
        match &mut self.labels {
            Labels::Unseen { extruded } => *extruded |= extrusion == Extrusion::Deposits,
            Labels::Printing(id) if !self.beside_body => {
                let best = &mut self.printed[*id];
                *best = extrusion.max(*best);
            }
            _ => {}
        }
    }

    pub fn finish(self, file: &str) -> Result<(), Error> {
        if matches!(self.labels, Labels::Unseen { extruded: true }) {
            return Err(Error::Output(format!(
                "{file} has extrusion but no object labels. Enable gcode_label_objects in the process preset"
            )));
        }
        for (name, printed) in self.names.iter().zip(&self.printed) {
            let why = match printed {
                Extrusion::Deposits => continue,
                Extrusion::Nothing => format!("{file} has no extrusion for part {name}"),
                Extrusion::Uncertain => format!(
                    "{file} has no certain extrusion for part {name}, since firmwares disagree on when E is relative. \
                     Set gcode_flavor in the machine profile to marlin2, klipper or reprapfirmware"
                ),
            };
            return Err(Error::Output(why));
        }
        Ok(())
    }
}
