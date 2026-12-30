//! The worm that a section with involute flanks makes when it is swept up while it turns

use std::f64::consts::{FRAC_PI_2, PI};

use eyre::{OptionExt, Result, ensure};
use feruscad_kernel::trig::{atan, hypot, pow, tan};
use feruscad_kernel::{
    GearHand, Hand, Solid, Tolerance, ToothPlane, WormSizes, WormSpec, worm_drive,
};

use super::super::write::FINER;
use super::SPECK;

/// The pressure angle of all worms of the source, in degrees
pub const PRESSURE: f64 = 20.0;

/// How far the root of a worm lies below the circle that rolls, in modules
pub const FOOT: f64 = 1.25;

/// How far the kernel takes each flank of a worm back with the standard facets, in mm
pub const CHORD: f64 = 0.01;

/// The turn in degrees of the standard facets
const TURN: f64 = 8.0;

/// The teeth of a wheel that the engine needs for a worm. They leave no trace on the worm
const TEETH: usize = 40;

/// The thickness of that wheel, in mm
const THIN: f64 = 1.0;

/// A worm with one thread that stands on the origin, with the middle of its crest over x at the
/// bottom
#[derive(Clone, Copy, Debug)]
pub(super) struct Worm {
    /// The radius over the crest
    pub outer: f64,
    /// The radius at the root
    pub inner: f64,
    /// Half the angle of the crest, in radians
    pub crest: f64,
    /// How far the thread rises in a turn
    pub lead: f64,
    pub length: f64,
    pub hand: Hand,
}

impl Worm {
    /// The solid of the engine whose section and lead are these. Fails for any other thread
    pub fn solid(self, facets: Tolerance) -> Result<Solid> {
        let module = (self.outer - self.inner) / (1.0 + FOOT);
        let radius = self.outer - module;
        ensure!(
            (self.lead - PI * module).abs() < SPECK,
            "a thread rises by {} mm in a turn, and a worm of its depth by {} mm",
            self.lead,
            PI * module
        );
        let steep = tan(PRESSURE.to_radians()) * 2.0 * radius / module;
        let base = radius / hypot(steep, 1.0);
        let roll = (pow(self.outer / base, 2.0) - 1.0).max(0.0).sqrt();
        let unrolled = |own: f64| own - atan(own);
        let middle = self.crest + unrolled(roll) - unrolled(steep);
        let taken = (FRAC_PI_2 - middle) * module / 2.0;
        let thinning = taken - chord(facets)?;
        ensure!(
            thinning > -SPECK,
            "the thread is {thinning} mm thicker than a worm that has no play"
        );
        let sizes = WormSizes {
            worm_diameter: 2.0 * radius,
            worm_length: self.length,
            wheel_thickness: THIN,
        };
        let spec = WormSpec {
            plane: ToothPlane::Transverse,
            hand: match self.hand {
                Hand::Right => GearHand::Right,
                Hand::Left => GearHand::Left,
            },
            flank_thinning: thinning.max(0.0),
            tolerance: facets,
            ..WormSpec::new(TEETH, module, sizes)
        };
        Ok(worm_drive(spec)?.drive.second)
    }
}

/// The chord of facets, which the kernel keeps private
fn chord(facets: Tolerance) -> Result<f64> {
    let known = [[CHORD, TURN]].into_iter().chain(FINER);
    let mut chords = known.filter_map(|[chord, degrees]| {
        let is_same = Tolerance::new(chord, degrees).is_ok_and(|own| own == facets);
        is_same.then_some(chord)
    });
    chords
        .next()
        .ok_or_eyre("the chord of the facets is not known")
}

#[cfg(test)]
mod tests {
    use super::{CHORD, FINER, Tolerance, chord};

    #[test]
    fn the_chords_of_all_facets_are_known() {
        assert_eq!(chord(Tolerance::STANDARD).unwrap(), CHORD);
        for [own, degrees] in FINER {
            assert_eq!(chord(Tolerance::new(own, degrees).unwrap()).unwrap(), own);
        }
    }
}
