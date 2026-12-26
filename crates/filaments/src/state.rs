//! In which state bars were tested: treated after the print or not, dry or damp
//!
//! Heat after the print and water change what a plastic takes more than most settings do, so both are parsed here and
//! not left to whoever reads the words of a source

use feruscad_strength::{Known, Treated, Water};

/// Reads what the catalog says was done to bars. Words that are not known here count as a treatment, so an answer needs
/// somebody who read them
pub(crate) fn of_words(words: &str) -> (Known<Treated>, Known<Water>) {
    if words.starts_with("not annealed") {
        return (Known::Is(Treated::No), Known::NotSaid);
    }
    let water = match words.contains("dried") {
        true => Known::Is(Water::Dry),
        false => Known::NotSaid,
    };
    (Known::Is(Treated::Was(words.into())), water)
}
