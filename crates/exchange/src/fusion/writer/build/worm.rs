//! The worm that a section with involute flanks makes when it is swept up while it turns

use std::f64::consts::{FRAC_PI_2, PI};

use eyre::{OptionExt, Result, ensure};
use feruscad_kernel::trig::{atan, sin};
use feruscad_kernel::{
    GearHand, Hand, Solid, Tolerance, ToothPlane, WormSizes, WormSpec, worm_drive,
};

use super::super::write::FINER;
use super::SPECK;

/// How far the kernel takes each flank of a worm back with the standard facets, in mm
pub const CHORD: f64 = 0.01;

/// The turn in degrees of the standard facets
const TURN: f64 = 8.0;

/// The least teeth of the wheel that the engine makes with a worm. They leave no trace on the worm
const TEETH: f64 = 40.0;

/// The thickness of that wheel, in mm
const THIN: f64 = 1.0;

/// How often a search halves the range of a size
const HALVINGS: usize = 100;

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
    /// Half the angle that the thread has at its root, in radians
    pub root: f64,
    /// How far the thread rises in a turn
    pub lead: f64,
    pub length: f64,
    pub hand: Hand,
}

/// Where a falling function of a size in a range is 0
fn crossing([mut low, mut high]: [f64; 2], of: impl Fn(f64) -> f64) -> f64 {
    for _ in 0..HALVINGS {
        let middle = f64::midpoint(low, high);
        if of(middle) > 0.0 {
            low = middle;
        } else {
            high = middle;
        }
    }
    f64::midpoint(low, high)
}

/// How far an involute has rolled off its base circle at a radius
fn roll(radius: f64, base: f64) -> f64 {
    ((radius - base) * (radius + base)).max(0.0).sqrt() / base
}

/// The angle by which an involute has turned away from its start at a radius
fn turned(radius: f64, base: f64) -> f64 {
    let roll = roll(radius, base);
    roll - atan(roll)
}

impl Worm {
    /// The circle on which the involutes of both flanks start
    fn base(&self) -> Result<f64> {
        let wider = |base: f64| {
            turned(self.outer, base) - turned(self.inner, base) - (self.root - self.crest)
        };
        ensure!(
            wider(self.inner) < 0.0,
            "the flanks of a thread start outside of its root"
        );
        Ok(crossing([SPECK, self.inner], wider))
    }

    /// The module of the worm with this lead whose tip lies one module above where it rolls. The module
    /// counts square to the thread, which fits any lead and tip
    fn module(&self) -> f64 {
        let most = self.lead / PI;
        crossing([0.0, most], |module| {
            self.outer - module - self.rolling(module)
        })
    }

    /// The radius where a worm with a module rolls, for its lead to come out
    fn rolling(&self, module: f64) -> f64 {
        module / (2.0 * self.sine(module))
    }

    /// The sine of the angle at which the thread rises
    fn sine(&self, module: f64) -> f64 {
        let most = self.lead / PI;
        ((most - module) * (most + module)).max(0.0).sqrt() / most
    }

    /// The solid of the engine whose section and lead are these. Fails for any other thread
    pub fn solid(self, facets: Tolerance) -> Result<Solid> {
        let base = self.base()?;
        let module = self.module();
        let radius = self.rolling(module);
        let clearance = (radius - self.inner) / module - 1.0;
        ensure!(
            clearance > -SPECK,
            "the root of the thread is {} mm too high for a worm",
            -clearance * module
        );
        let pressure = atan(roll(radius, base) * self.sine(module));
        let angle = self.crest + turned(self.outer, base) - turned(radius, base);
        let taken = (FRAC_PI_2 - angle) * self.lead / (2.0 * PI);
        let thinning = taken - chord(facets)?;
        ensure!(
            thinning > -SPECK,
            "the thread is {thinning} mm thicker than a worm that has no play"
        );
        let across = atan(roll(radius, base));
        let teeth = (2.0 / (sin(pressure) * sin(across))).ceil().max(TEETH);
        let sizes = WormSizes {
            worm_diameter: 2.0 * radius,
            worm_length: self.length,
            wheel_thickness: THIN,
        };
        let spec = WormSpec {
            plane: ToothPlane::Normal,
            pressure_angle: pressure.to_degrees(),
            clearance: clearance.max(0.0),
            hand: match self.hand {
                Hand::Right => GearHand::Right,
                Hand::Left => GearHand::Left,
            },
            flank_thinning: thinning.max(0.0),
            tolerance: facets,
            ..WormSpec::new(teeth as usize, module, sizes)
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
    use super::{CHORD, FINER, FRAC_PI_2, Hand, PI, Tolerance, Worm, chord, turned};
    use feruscad_kernel::trig::{hypot, tan};
    use feruscad_kernel::{ToothPlane, WormSizes, WormSpec, worm_drive};

    #[test]
    fn the_chords_of_all_facets_are_known() {
        assert_eq!(chord(Tolerance::STANDARD).unwrap(), CHORD);
        for [own, degrees] in FINER {
            assert_eq!(chord(Tolerance::new(own, degrees).unwrap()).unwrap(), own);
        }
    }

    #[test]
    fn a_section_gives_the_worm_that_it_was_cut_from() {
        for (plane, degrees, clearance) in [
            (ToothPlane::Normal, 20.0, 0.25),
            (ToothPlane::Transverse, 20.0, 0.25),
            (ToothPlane::Transverse, 25.0, 0.1),
        ] {
            let (module, radius, thinning) = (2.0, 9.0, 0.1);
            let sizes = WormSizes {
                worm_diameter: 2.0 * radius,
                worm_length: 20.0,
                wheel_thickness: 8.0,
            };
            let spec = WormSpec {
                plane,
                pressure_angle: degrees,
                clearance,
                flank_thinning: thinning,
                ..WormSpec::new(30, module, sizes)
            };
            let made = worm_drive(spec).unwrap();
            let base = radius / hypot(1.0, tan(degrees.to_radians()) * 2.0 * radius / module);
            let middle =
                FRAC_PI_2 - (thinning + CHORD) * 2.0 * PI / made.lead + turned(radius, base);
            let (outer, inner) = (radius + module, radius - module * (1.0 + clearance));
            let worm = Worm {
                outer,
                inner,
                crest: middle - turned(outer, base),
                root: middle - turned(inner, base),
                lead: made.lead,
                length: 20.0,
                hand: Hand::Right,
            };
            assert!((worm.base().unwrap() - base).abs() < 1e-6, "{plane:?}");
            let again = worm.solid(Tolerance::STANDARD).unwrap();
            let [source, again] = [&made.drive.second, &again].map(|own| own.volume());
            assert!(source > 1000.0);
            assert!(
                (source - again).abs() < 1e-4 * source,
                "{plane:?}: {source} and {again}"
            );
        }
    }
}
