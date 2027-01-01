//! The words that Fusion has for itself, and the places where it takes one of them for a unit
//!
//! Fusion opens a file with an equation that it cannot read, keeps the old values of everything that
//! follows from it, and gives no warning. So [`check`] reads the text of the finished file

use eyre::{Result, WrapErr, ensure};

use super::structure::{parameter, segment::Segment};

/// Constants, functions and operators of the Autodesk Parameters reference
/// <https://help.autodesk.com/cloudhelp/ENU/Fusion-Model/files/GUID-76272551-3275-46C4-AE4D-10D58B408C20.htm>
const WORDS: &str = "
    PI E Gravity SpeedOfLight true false if and or not
    max min abs sin cos tan asin acos atan atan2 sinh cosh tanh asinh acosh atanh
    sqrt pow floor ceil round ln log log10 exp sign random mod truncate trunc isolate
";

/// Units without prefixes, and common names of others
/// <https://help.autodesk.com/cloudhelp/ENU/Fusion-Model/files/DSN-REF-PARAMETERS-UNITS.htm>
const UNITS: &str = "
    unitless ul
    rad deg grad rpm acre circular_mil farad coulomb S mho dol A J erg
    calorie Btu V ccs cis cfm cmh gpm lph N dyne lbforce ounceforce tonforce
    Hz lx H mm cm m hm micron in ft yd mi nauticalMile mil cd EV lm Wb
    maxwell T gamma gauss oersted g kg slug lbmass ouncemass tonmass pcs
    W hp Pa psi psf ksi bar atm inH2O ftH2O mH2O mmHg inHg ohm sr mps fps
    mph knots mmpm mpm inpm ftpm mole K C F R s min hr poise l gal qt pt cup fl_oz
    dm km um nm inch rev gon mg lb lbm oz ton tonne ms sec day mL kN lbf
    kPa MPa GPa kJ kW kHz degC degF degR
    foot yard mile minute hour degree radian gallon quart pint horsepower
    celsius rankine percent dollar
";

/// The prefixes that Fusion 2707.1.38 takes before all units of [`SPELLED`] and [`SYMBOLS`]
const PREFIXES: &str = "
    p n m c d da h k M G T P E a f
    pico nano micro milli centi deci hecto kilo femto atto
";

/// The prefixes that it takes before those of [`SPELLED`] alone. `petal` is a free name
const LARGE_PREFIXES: &str = "deca mega giga tera peta exa";

const SPELLED: &str = "
    ampere bar candela ccs cfm cis cmh coulomb farad gpm gram henry hertz joule kelvin
    liter lph lumen lux mH2O meter mho Mole newton oersted ohm pascal poise rpm second
    siemens steradian tesla volt watt weber
";

const SYMBOLS: &str = "
    A CCS CFM CIS CMH EV GPM H Hz J K LPH N Pa S T V W Wb cd g l lm lx m mole mps s sr
";

/// Whether a list has a word. Case makes no difference, as a precaution
fn has(list: &str, word: &str) -> bool {
    let mut words = list.split_ascii_whitespace();
    words.any(|own| own.eq_ignore_ascii_case(word))
}

/// Whether a word is one of the units that take prefixes, with or without one. Case counts, as
/// Fusion has `mPa` and `dT` and leaves `mpa` and `dt` to others
fn is_scaled(word: &str) -> bool {
    let is_one = |units: &str, word: &str| units.split_ascii_whitespace().any(|own| own == word);
    let follows = |prefixes: &str, units: &str| {
        let mut prefixes = prefixes.split_ascii_whitespace();
        prefixes.any(|own| {
            word.strip_prefix(own)
                .is_some_and(|unit| is_one(units, unit))
        })
    };
    [SPELLED, SYMBOLS]
        .into_iter()
        .any(|units| is_one(units, word) || follows(PREFIXES, units))
        || follows(LARGE_PREFIXES, SPELLED)
}

fn is_unit(word: &str) -> bool {
    has(UNITS, word) || is_scaled(word)
}

/// Whether Fusion has a meaning of its own for a word, so that it refuses it as a name
pub fn is_reserved(word: &str) -> bool {
    has(WORDS, word) || is_unit(word)
}

/// Fails for a design with a name or an equation that Fusion reads as something else
pub fn check(design: &Segment) -> Result<()> {
    for (_, own) in parameter::all(design)? {
        let name = &own.name;
        ensure!(
            !is_reserved(name),
            "Fusion has a meaning of its own for the name {name}"
        );
        check_equation(&own.equation).wrap_err_with(|| format!("the equation of {name}"))?;
    }
    Ok(())
}

/// What the words before a place in an equation mean for the next one
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// After a number, where a unit belongs
    Number,
    /// After a number with its unit
    Amount,
    /// After the sign of a product that began with an amount, where Fusion goes on with the unit
    UnitGoesOn,
    Other,
}

/// Fails where Fusion takes a word for a part of the unit before it
///
/// `14 mm * min(a; b)` is the one that the writer could produce. Fusion takes `min` for minutes there,
/// whatever spaces and opening parentheses stand between
fn check_equation(text: &str) -> Result<()> {
    let mut place = Place::Other;
    let mut left = text;
    while let Some(first) = left.chars().next() {
        let length = match first {
            '0'..='9' | '.' => number(left),
            _ if is_of_name(first) => end(left, is_of_name),
            _ => first.len_utf8(),
        };
        let (token, rest) = left.split_at(length);
        left = rest;
        place = match (place, first) {
            (same, ' ') | (same @ Place::UnitGoesOn, '(') => same,
            (_, '0'..='9' | '.') => Place::Number,
            (Place::Amount, '*' | '/') => Place::UnitGoesOn,
            (Place::Number, _) if is_unit(token) => Place::Amount,
            (Place::UnitGoesOn, _) => {
                ensure!(!is_unit(token), "Fusion takes {token} for a unit in {text}");
                Place::Other
            }
            _ => Place::Other,
        };
    }
    Ok(())
}

fn is_of_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn end(text: &str, is_part: impl Fn(char) -> bool) -> usize {
    text.find(|c| !is_part(c)).unwrap_or(text.len())
}

/// How long the number at the start of a text is, with its power of ten
fn number(text: &str) -> usize {
    let digits = end(text, |c| c.is_ascii_digit() || c == '.');
    let Some(power) = text[digits..].strip_prefix(['e', 'E']) else {
        return digits;
    };
    let sign = usize::from(power.starts_with(['+', '-']));
    match end(&power[sign..], |c| c.is_ascii_digit()) {
        0 => digits,
        more => digits + 1 + sign + more,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fusion 2707.1.38 was asked for a parameter with each of these names
    #[test]
    fn names_that_fusion_refuses_are_reserved() {
        let refused = "foot inch degree second kelvin celsius percent min MIN H c dT mPa kilometer \
            nanosecond megawatt petameter dam cl Ps hectoPa kilog fl_oz PI cos";
        for word in refused.split_ascii_whitespace() {
            assert!(is_reserved(word), "{word}");
        }
        let free = "feet inches metre Kilometer dt ha hh mpl petal decal exam width min_value \
            m2 s12 d1 point pitch teeth";
        for word in free.split_ascii_whitespace() {
            assert!(!is_reserved(word), "{word}");
        }
    }

    #[test]
    fn a_unit_ends_before_a_function() {
        for text in [
            "14 mm * min(1; many)",
            "14 mm*min(1; many)",
            "14 mm / min(1; many)",
            "14 mm * ( (min(1; many) - 1) )",
            "wide / 1 mm * min(1; many) * 1 mm",
            "360.0 deg * min(1; many)",
            "1e-3 mm * min(1; many)",
            "1 mm * 1 mm / 1 mm * min(1; many)",
            "max(0 mm; wide + 14 mm * min(1; many))",
        ] {
            let error = check_equation(text).unwrap_err().to_string();
            assert!(error.contains("takes min for a unit"), "{text}: {error}");
        }
        for text in [
            "(14 mm) * min(1; many)",
            "( 14 mm ) / min(1; many)",
            "min(1; many) * 14 mm",
            "14 * min(1; many) * 1 mm",
            "14 mm * 1 * min(1; many)",
            "14 mm * -min(1; many)",
            "14 mm * (1 - min(1; many))",
            "14 mm + min(wide; 3 mm)",
            "14 mm * max(1; many)",
            "14 mm * minimum",
            "14 mm * min_value",
            "wide * min(1; many)",
            "360 deg / many * min(1; many)",
            "",
        ] {
            check_equation(text).unwrap();
        }
    }
}
