//! The print cut at every bead face, so a check sees all layers that share a height

use super::check::{ROUNDING, ZRange};
use super::{BeadSegment, FeatureKind, Layer, Toolpath};

/// Faces closer than this many micrometers are one, since G-code rounds them
const SNAP: i64 = 10;
/// Most pairs of a slab and a layer in it
const MOST_CROSSINGS: usize = 10_000_000;

fn micrometers(mm: f64) -> i64 {
    (mm * 1000.0).round() as i64
}

fn span(top: f64, height: f64) -> (i64, i64) {
    (micrometers(top - height), micrometers(top))
}

/// The space between two neighboring faces
pub(super) struct Slab {
    low: i64,
    high: i64,
    /// Thickest bead across this height in mm
    pub(super) layer_height: f64,
    /// Positions of the layers with beads across this height, in print order
    pub(super) layers: Vec<usize>,
}

impl Slab {
    pub(super) fn low(&self) -> f64 {
        self.low as f64 / 1000.0
    }

    pub(super) fn high(&self) -> f64 {
        self.high as f64 / 1000.0
    }

    pub(super) fn covered_by(&self, layer: &Layer, bead: &BeadSegment) -> bool {
        self.reached_by(layer.z_mm, bead.height_mm)
    }

    /// Whether plastic of a thickness under a height goes across
    pub(super) fn reached_by(&self, top: f64, height: f64) -> bool {
        let (low, high) = span(top, height);
        low < self.high && self.high <= high
    }

    /// The layer whose top is nearest above this height
    pub(super) fn owner<'a>(&self, path: &'a Toolpath) -> Option<&'a Layer> {
        self.layers
            .iter()
            .map(|&k| &path.layers[k])
            .min_by(|a, b| a.z_mm.total_cmp(&b.z_mm))
    }
}

/// All slabs from the lowest face to the highest
pub(super) struct Stack(pub(super) Vec<Slab>);

/// The print is too large to cut
pub(super) struct TooManyCrossings;

impl Stack {
    pub(super) fn new(
        path: &Toolpath,
        keep: impl Fn(FeatureKind) -> bool,
    ) -> Result<Self, TooManyCrossings> {
        let mut spans = Vec::new();
        for (k, layer) in path.layers.iter().enumerate() {
            let first = spans.len();
            for bead in layer.segments.iter().filter(|b| keep(b.feature)) {
                let (low, high) = span(layer.z_mm, bead.height_mm);
                if spans.last() != Some(&(low, high, k)) {
                    spans.push((low, high, k));
                }
            }
            spans[first..].sort_unstable();
            let mut kept = first;
            for i in first..spans.len() {
                if i == first || spans[i] != spans[kept - 1] {
                    spans[kept] = spans[i];
                    kept += 1;
                }
            }
            spans.truncate(kept);
        }
        let mut faces: Vec<_> = spans.iter().flat_map(|s| [s.0, s.1]).collect();
        faces.sort_unstable();
        let mut first = None;
        faces.retain(|&face| {
            let fresh = first.is_none_or(|own| face - own > SNAP);
            if fresh {
                first = Some(face);
            }
            fresh
        });
        let mut slabs: Vec<_> = faces
            .windows(2)
            .map(|w| Slab {
                low: w[0],
                high: w[1],
                layer_height: 0.0,
                layers: Vec::new(),
            })
            .collect();
        let mut crossings = 0;
        for (low, high, k) in spans {
            // every face is at most the snap distance above the one that stands for it
            let at = |z| faces.partition_point(|&face| face <= z).saturating_sub(1);
            for slab in slabs.get_mut(at(low)..at(high)).unwrap_or_default() {
                slab.layer_height = slab.layer_height.max((high - low) as f64 / 1000.0);
                if slab.layers.last() != Some(&k) {
                    slab.layers.push(k);
                }
                crossings += 1;
                if crossings > MOST_CROSSINGS {
                    return Err(TooManyCrossings);
                }
            }
        }
        Ok(Self(slabs))
    }

    /// The slabs with beads that share some height with a range, from the lowest, by the rule of [`ZRange::overlaps`]
    ///
    /// That is also a slab which is only partly in the range at either end
    pub(super) fn within(&self, range: ZRange) -> impl Iterator<Item = &Slab> {
        self.0
            .iter()
            .filter(move |s| !s.layers.is_empty() && range.overlaps(s.low(), s.high()))
    }

    /// Heights in a range that no bead reaches. A rest at an end that is thinner than a layer is no missing layer
    pub(super) fn gaps(&self, range: ZRange) -> Vec<(f64, f64)> {
        let mut gaps = Vec::new();
        let mut reached = range.low;
        let mut above = None;
        for slab in self.within(range) {
            // a layer that ends where the range starts has to continue without a break
            if slab.high() <= range.low + ROUNDING {
                above = Some(slab.layer_height);
                continue;
            }
            let rest = slab.low() - reached;
            let least = if above.is_none() {
                slab.layer_height - ROUNDING
            } else {
                ROUNDING
            };
            if rest > ROUNDING && rest >= least {
                gaps.push((reached, slab.low()));
            }
            reached = slab.high();
            above = Some(slab.layer_height);
        }
        if let Some(height) = above {
            let rest = range.high - reached;
            if rest > ROUNDING && rest >= height - ROUNDING {
                gaps.push((reached, range.high));
            }
        }
        gaps
    }
}
