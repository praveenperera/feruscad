//! Finds the part of a long formula that gets a size of its own
//!
//! To write out every part of a chain takes time with the cube of its length, so a part with too many
//! operations to be short is never written

use super::Expr;

/// Whether a formula has more characters than this, where `words` writes one
pub(super) fn is_longer(expr: &Expr, most: usize, words: impl Fn(&Expr) -> String) -> bool {
    add_parts(expr, &mut Vec::new()) > most || words(expr).chars().count() > most
}

/// The longest part with no more characters than this that can have a size of its own, or the last one
/// of several
pub(super) fn longest_part(
    expr: &Expr,
    most: usize,
    words: impl Fn(&Expr) -> String,
    can_be_size: impl Fn(&Expr) -> bool,
) -> Option<&Expr> {
    let mut parts = Vec::new();
    add_parts(expr, &mut parts);
    let written = parts.into_iter().filter(|(part, weight)| {
        *weight <= most && !matches!(part, Expr::Amount(_) | Expr::Size(_))
    });
    let written = written.map(|(part, _)| (words(part).chars().count(), part));
    let able = written.filter(|(long, part)| *long <= most && can_be_size(part));
    able.max_by_key(|(long, _)| *long).map(|(_, part)| part)
}

/// Adds every part within a formula with its weight, in the order of [`Expr::parts`], and gives the
/// weight of the whole. That is how many numbers, names and operations there are, each of which has at
/// least one character
fn add_parts<'a>(expr: &'a Expr, all: &mut Vec<(&'a Expr, usize)>) -> usize {
    let own: Vec<&Expr> = match expr {
        Expr::Amount(_) | Expr::Size(_) => Vec::new(),
        Expr::Negative(part) | Expr::Of(_, part) => vec![part],
        Expr::Both(a, _, b) | Expr::One(_, a, b) => vec![a, b],
    };
    let first = all.len();
    all.extend(own.iter().map(|part| (*part, 0)));
    let mut whole = 1;
    for (place, part) in (first..).zip(own) {
        let weight = add_parts(part, all);
        all[place].1 = weight;
        whole += weight;
    }
    whole
}

#[cfg(test)]
mod tests {
    use super::super::super::formula::{Extreme, Kind};
    use super::*;

    fn words(expr: &Expr) -> String {
        expr.text(&|_| unreachable!())
    }

    #[test]
    fn the_longest_short_part_wins() {
        let places = (0..400).map(|n| Expr::amount(f64::from(n) + 0.5, Kind::Length).unwrap());
        let chain = places.reduce(|a, b| a.or(Extreme::Least, b)).unwrap();
        assert!(is_longer(&chain, 240, words));
        let part = longest_part(&chain, 240, words, |_| true).unwrap();
        let all = chain.parts().into_iter();
        let all = all.filter(|part| !matches!(part, Expr::Amount(_)));
        let all = all.filter(|part| !is_longer(part, 240, words));
        let wanted = all.max_by_key(|part| words(part).len()).unwrap();
        assert_eq!(words(part), words(wanted));
        assert!(words(part).len() > 200);
        assert_eq!(longest_part(&chain, 240, words, |_| false), None);
    }
}
