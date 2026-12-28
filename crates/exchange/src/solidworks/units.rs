//! Writes the units of the document, so that a reader need not assume millimetres

use super::archive::Archive;

/// The decimal places of a displayed length, which is the most that the program offers. Fewer would hide the exact
/// result of an equation
const PLACES: u32 = 8;
/// The number for millimetres
const MILLIMETRE: u16 = 0;

/// The bytes that a unit adds after the fields that all units have
#[derive(Debug, Clone, Copy)]
enum Tail {
    Nothing,
    Word,
    Percent,
    Density,
}

/// The unit classes that the format notes name, besides length
const OTHERS: [(&str, Tail); 9] = [
    ("moAngleUserUnits_c", Tail::Word),
    ("moDensityUnits_c", Tail::Density),
    ("moPercentUserUnits_c", Tail::Percent),
    ("moNumberUserUnits_c", Tail::Nothing),
    ("moUnitSysUnits_c", Tail::Word),
    ("moForceUnits_c", Tail::Word),
    ("moPowerUnits_c", Tail::Word),
    ("moEnergyUnits_c", Tail::Word),
    ("moTimeUnits_c", Tail::Word),
];

/// Writes the table, with the length unit first
pub fn table(archive: &mut Archive) {
    archive.open("moUnitsTable_c");
    archive.u16(1 + OTHERS.len() as u16);
    unit(archive, "moLengthUserUnits_c");
    archive.u16(MILLIMETRE);
    // no second unit to show beside the first
    archive.u16(0);
    for (class, tail) in OTHERS {
        unit(archive, class);
        archive.zeros(match tail {
            Tail::Nothing => 0,
            Tail::Word => 2,
            Tail::Percent => 4,
            // two words, a flag for a length unit of its own, a word and a number
            Tail::Density => 11,
        });
    }
}

/// Only the decimal places and the value have a known meaning. The rest is zero
fn unit(archive: &mut Archive, class: &str) {
    archive.open(class);
    archive.words(&[PLACES, 0]);
    archive.f64s([1.0]);
    archive.zeros(46);
}
