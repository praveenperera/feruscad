//! Bead thickness where the slicer gives none, or gives the nozzle size for a line over air

use std::collections::HashMap;

use super::{Layer, ObjectId, Toolpath};

// a larger step than this many usual ones is a missing layer, not a thick one
const MOST_STEPS: f64 = 1.5;

/// Distinct layer heights in increasing order
#[derive(Default)]
struct Tops(Vec<f64>);

impl Tops {
    fn sort(&mut self) {
        self.0.sort_unstable_by(f64::total_cmp);
        self.0.dedup_by(|a, b| *a - *b < 1e-6);
    }

    fn step(&self, z: f64) -> f64 {
        let below = self.0.partition_point(|&top| top < z - 1e-6);
        z - below.checked_sub(1).map_or(0.0, |i| self.0[i])
    }

    fn usual(&self) -> Option<f64> {
        let mut steps: Vec<_> = self.0.windows(2).map(|w| w[1] - w[0]).collect();
        let middle = steps.len() / 2;
        (!steps.is_empty()).then(|| *steps.select_nth_unstable_by(middle, f64::total_cmp).1)
    }
}

/// Gives every bead a thickness. The parser leaves an unknown one at zero
pub(super) fn settle(path: &mut Toolpath) {
    let mut parts: HashMap<Option<ObjectId>, Tops> = HashMap::new();
    let mut every = Tops::default();
    for layer in &path.layers {
        every.0.push(layer.z_mm);
        for bead in layer.segments.iter().filter(|b| b.feature.part()) {
            let tops = &mut parts.entry(bead.object).or_default().0;
            if tops.last() != Some(&layer.z_mm) {
                tops.push(layer.z_mm);
            }
        }
    }
    every.sort();
    let mut usual: HashMap<_, f64> = HashMap::new();
    for (object, tops) in &mut parts {
        tops.sort();
        if let Some(step) = tops.usual() {
            usual.insert(*object, step);
        }
    }
    for Layer { z_mm, segments, .. } in &mut path.layers {
        // the same object prints many beads in a row
        let mut last = None;
        for bead in segments {
            let known = bead.height_mm > 0.0;
            if known && !bead.over_air {
                continue;
            }
            let part = bead.feature.part();
            let key = (part, bead.object);
            let (step, most) = match last {
                Some((own, step, most)) if own == key => (step, most),
                _ => {
                    let tops = if part { &parts[&bead.object] } else { &every };
                    let most = usual.get(&bead.object).map(|step| step * MOST_STEPS);
                    let step = tops.step(*z_mm);
                    last = Some((key, step, most));
                    (step, most)
                }
            };
            if known {
                // a thick bridge hangs into the air below it and closes nothing there
                if step > 0.0 {
                    bead.height_mm = bead.height_mm.min(step);
                }
            } else {
                path.coverage.inferred_heights += 1;
                bead.height_mm = step.min(most.unwrap_or(bead.width_mm)).max(0.0);
            }
        }
    }
}
