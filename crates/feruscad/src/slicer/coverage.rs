//! Evidence that OrcaSlicer printed each object in the packed order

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
    printed: Vec<bool>,
    labels: Labels,
    beside_body: bool,
    relative: [bool; 3],
    position: [f64; 3],
}

enum Labels {
    Unseen { extruded: bool },
    Printing(usize),
    BetweenObjects,
}

impl PackedPlate {
    pub fn coverage(&self) -> Coverage<'_> {
        Coverage {
            names: &self.0,
            printed: vec![false; self.0.len()],
            labels: Labels::Unseen { extruded: false },
            beside_body: false,
            relative: [false; 3],
            position: [0.0; 3],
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
        let mut words = line
            .split(';')
            .next()
            .unwrap_or_default()
            .split_ascii_whitespace();
        let Some(command) = words.next() else { return };
        match command {
            "M82" | "M83" => {
                self.relative[2] = command == "M83";
                return;
            }
            "G90" | "G91" => {
                self.relative[..2].fill(command == "G91");
                return;
            }
            "G0" | "G1" | "G2" | "G3" | "G92" => {}
            _ => return,
        }
        let mut next = self.position;
        for word in words {
            let axis = match word.as_bytes()[0] {
                b'X' => 0,
                b'Y' => 1,
                b'E' => 2,
                _ => continue,
            };
            let Ok(value) = word[1..].parse::<f64>() else {
                return;
            };
            next[axis] = if self.relative[axis] && command != "G92" {
                self.position[axis] + value
            } else {
                value
            };
            if !next[axis].is_finite() {
                return;
            }
        }
        // priming in place and travel moves do not print the part
        if command != "G92" && next[..2] != self.position[..2] && next[2] > self.position[2] {
            match &mut self.labels {
                Labels::Unseen { extruded } => *extruded = true,
                Labels::Printing(id) if !self.beside_body => self.printed[*id] = true,
                _ => {}
            }
        }
        self.position = next;
    }

    pub fn finish(self, file: &str) -> Result<(), Error> {
        if matches!(self.labels, Labels::Unseen { extruded: true }) {
            return Err(Error::Output(format!(
                "{file} has extrusion but no object labels. Enable gcode_label_objects in the process preset"
            )));
        }
        if let Some(id) = self.printed.iter().position(|printed| !printed) {
            return Err(Error::Output(format!(
                "{file} has no extrusion for part {}",
                self.names[id]
            )));
        }
        Ok(())
    }
}
