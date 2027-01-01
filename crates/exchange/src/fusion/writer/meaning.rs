//! Which formulas always have the same value, and the bounds that are known for them
//!
//! The source states a limit for the distance between two places. The file divides by that distance
//! in other words: long equations are split into helping sizes, names stand for formulas, and terms
//! come in another order. Here every size stands for its own formula and every sum and product has
//! one order, so a limit holds for all formulas that compute the same thing

use std::collections::{BTreeMap, HashMap};

use super::formula::{Extreme, Formula, Function, Sign};
use super::range::Range;
use super::recipe::SizeId;

/// The share of two numbers by which rounding may make them different
const ROUNDING: f64 = 1e-12;

/// The difference of two numbers, which is 0 if only rounding keeps them apart
fn difference(a: f64, b: f64) -> f64 {
    let off = a - b;
    if off.abs() <= ROUNDING * a.abs().max(b.abs()) {
        0.0
    } else {
        off
    }
}

/// A [`Term`] in the order in which [`Meanings`] first met it
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct TermId(usize);

/// Something that is no sum, with its operands by their meaning. Lengths count in mm and angles in
/// degrees, so units make no difference
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Term {
    /// A size that a person can set to anything
    Input(SizeId),
    /// A product of things that sizes change, in the order of their ids
    Product(Vec<TermId>),
    /// The first divided by the second
    Quotient([TermId; 2]),
    Of(Function, TermId),
    One(Extreme, [TermId; 2]),
    /// A sum as an operand, by the bits of its numbers
    Sum(u64, Vec<(TermId, u64)>),
}

/// A number and some terms, each once with the number of times that it counts
#[derive(Clone, Debug, Default, PartialEq)]
struct Sum {
    fixed: f64,
    terms: Vec<(TermId, f64)>,
}

impl Sum {
    fn number(fixed: f64) -> Self {
        Self {
            fixed,
            terms: Vec::new(),
        }
    }

    /// The value if no size changes it
    fn constant(&self) -> Option<f64> {
        self.terms.is_empty().then_some(self.fixed)
    }

    /// The only term, without a number beside it
    fn single(&self) -> Option<(TermId, f64)> {
        match self.terms.as_slice() {
            [own] if self.fixed == 0.0 => Some(*own),
            _ => None,
        }
    }

    fn each(mut self, change: impl Fn(f64) -> f64) -> Self {
        self.fixed = change(self.fixed);
        for (_, by) in &mut self.terms {
            *by = change(*by);
        }
        self
    }

    fn times(self, by: f64) -> Self {
        if by == 0.0 {
            return Self::default();
        }
        self.each(|own| own * by)
    }

    fn plus(mut self, other: Self) -> Self {
        self.fixed = difference(self.fixed, -other.fixed);
        for (term, by) in other.terms {
            match self.terms.binary_search_by_key(&term, |own| own.0) {
                Ok(place) => self.terms[place].1 = difference(self.terms[place].1, -by),
                Err(place) => self.terms.insert(place, (term, by)),
            }
        }
        self.terms.retain(|(_, by)| *by != 0.0);
        self
    }

    /// Which of the two signs lets a sum and its opposite look the same
    fn sign(&self) -> f64 {
        let lead = self.terms.first().map_or(self.fixed, |own| own.1);
        if lead < 0.0 { -1.0 } else { 1.0 }
    }

    /// How often another sum goes into this one without the numbers beside both, if it does
    fn multiple_of(&self, other: &Self) -> Option<f64> {
        let times = self.terms.first()?.1 / other.terms.first()?.1;
        let is_same =
            self.terms.len() == other.terms.len()
                && self.terms.iter().zip(&other.terms).all(|(own, other)| {
                    own.0 == other.0 && difference(own.1, times * other.1) == 0.0
                });
        is_same.then_some(times)
    }
}

/// Bounds of a sum that no edit of the source leaves
#[derive(Clone, Debug, PartialEq)]
struct Fact {
    of: Sum,
    bounds: Range,
}

/// What the sizes of a recipe mean, and the facts about them
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meanings {
    terms: Vec<Term>,
    ids: HashMap<Term, TermId>,
    /// The sizes that follow others. All others are inputs
    sizes: BTreeMap<SizeId, Sum>,
    /// Facts by the terms that they name
    facts: HashMap<Vec<TermId>, Vec<Fact>>,
}

impl Meanings {
    /// Takes in a new size with its formula
    pub fn add_size(&mut self, id: SizeId, formula: &Formula) {
        if !formula.is_fixed() {
            let sum = self.learned(formula);
            self.sizes.insert(id, sum);
        }
    }

    /// Notes bounds that a formula never leaves
    pub fn note(&mut self, formula: &Formula, bounds: Range) {
        let sum = self.learned(formula);
        if let Some((root, by)) = sum.single()
            && let Term::Of(Function::Sqrt, area) = self.terms[root.0]
        {
            let root = (bounds * Range::point(1.0 / by)).and(Range::NOT_BELOW_ZERO);
            self.keep(Reader::new(self).sum_of(area), root.squared());
        }
        self.keep(sum, bounds);
    }

    fn keep(&mut self, of: Sum, bounds: Range) {
        let names: Vec<_> = of.terms.iter().map(|own| own.0).collect();
        if names.is_empty() {
            return;
        }
        let facts = self.facts.entry(names).or_default();
        match facts.iter_mut().find(|own| own.of == of) {
            Some(own) => own.bounds = own.bounds.and(bounds),
            None => facts.push(Fact { of, bounds }),
        }
    }

    /// The bounds that facts give a formula
    pub fn bounds(&self, formula: &Formula) -> Range {
        if self.facts.is_empty() {
            return Range::ANY;
        }
        let sum = Reader::new(self).read(formula);
        let names: Vec<_> = sum.terms.iter().map(|own| own.0).collect();
        let facts = self.facts.get(&names).into_iter().flatten();
        facts.fold(Range::ANY, |all, fact| {
            let Some(times) = sum.multiple_of(&fact.of) else {
                return all;
            };
            let own = fact.bounds * Range::point(times);
            let beside = difference(sum.fixed, times * fact.of.fixed);
            all.and(if beside == 0.0 {
                own
            } else {
                own + Range::point(beside)
            })
        })
    }

    /// Whether a formula is a number of times the root of a sum of squares, as the distance between
    /// two points is
    pub fn is_distance(&self, formula: &Formula) -> bool {
        let mut reader = Reader::new(self);
        let sum = reader.read(formula);
        let Some((root, _)) = sum.single() else {
            return false;
        };
        let Term::Of(Function::Sqrt, area) = *reader.term(root) else {
            return false;
        };
        let area = reader.sum_of(area);
        let is_square = |(term, by): &(TermId, f64)| {
            *by > 0.0
                && matches!(reader.term(*term), Term::Product(own) if matches!(own[..], [a, b] if a == b))
        };
        area.fixed >= 0.0 && !area.terms.is_empty() && area.terms.iter().all(is_square)
    }

    /// How many times the other formula one always is, if that number is fixed
    pub fn multiple(&self, formula: &Formula, other: &Formula) -> Option<f64> {
        let mut reader = Reader::new(self);
        let (own, other) = (reader.read(formula), reader.read(other));
        let times = own.multiple_of(&other)?;
        (difference(own.fixed, times * other.fixed) == 0.0).then_some(times)
    }

    fn learned(&mut self, formula: &Formula) -> Sum {
        let mut reader = Reader::new(self);
        let sum = reader.read(formula);
        let Reader { new, ids, .. } = reader;
        self.terms.extend(new);
        self.ids.extend(ids);
        sum
    }
}

/// Reads formulas without a change of what is known
struct Reader<'a> {
    known: &'a Meanings,
    /// Terms that are not known yet. Their ids go on after those of the known ones
    new: Vec<Term>,
    ids: HashMap<Term, TermId>,
}

impl<'a> Reader<'a> {
    fn new(known: &'a Meanings) -> Self {
        Self {
            known,
            new: Vec::new(),
            ids: HashMap::new(),
        }
    }

    fn read(&mut self, formula: &Formula) -> Sum {
        match formula {
            Formula::Amount(own) => Sum::number(own.number()),
            Formula::Size(id) => match self.known.sizes.get(id) {
                Some(own) => own.clone(),
                None => self.once(Term::Input(*id)),
            },
            Formula::Negative(part) => self.read(part).times(-1.0),
            Formula::Of(function, part) => {
                let part = self.read(part);
                self.through(*function, part)
            }
            Formula::One(which, a, b) => {
                let (a, b) = (self.read(a), self.read(b));
                self.extreme(*which, a, b)
            }
            Formula::Both(a, sign, b) => {
                let (a, b) = (self.read(a), self.read(b));
                match sign {
                    Sign::Plus => a.plus(b),
                    Sign::Minus => a.plus(b.times(-1.0)),
                    Sign::Times => self.product(a, b),
                    Sign::Over => self.quotient(a, b),
                }
            }
        }
    }

    fn through(&mut self, function: Function, part: Sum) -> Sum {
        let value = part.constant().map(|own| function.value(own));
        if let Some(value) = value.filter(|own| own.is_finite()) {
            return Sum::number(value);
        }
        let part = if function == Function::Abs {
            let sign = part.sign();
            part.times(sign)
        } else {
            part
        };
        let part = self.operand(part);
        self.once(Term::Of(function, part))
    }

    fn extreme(&mut self, which: Extreme, a: Sum, b: Sum) -> Sum {
        if let (Some(a), Some(b)) = (a.constant(), b.constant()) {
            return Sum::number(match which {
                Extreme::Least => a.min(b),
                Extreme::Most => a.max(b),
            });
        }
        let mut both = [self.operand(a), self.operand(b)];
        both.sort_unstable();
        self.once(Term::One(which, both))
    }

    fn product(&mut self, a: Sum, b: Sum) -> Sum {
        if let Some(by) = a.constant() {
            return b.times(by);
        }
        if let Some(by) = b.constant() {
            return a.times(by);
        }
        let ((m, a), (n, b)) = (self.factor(a), self.factor(b));
        let mut factors = Vec::new();
        for own in [a, b] {
            match self.term(own) {
                Term::Product(own) => factors.extend_from_slice(own),
                _ => factors.push(own),
            }
        }
        factors.sort_unstable();
        self.once(Term::Product(factors)).times(m * n)
    }

    fn quotient(&mut self, a: Sum, b: Sum) -> Sum {
        if let Some(by) = b.constant().filter(|by| *by != 0.0) {
            return a.each(|own| own / by);
        }
        let ((m, a), (n, b)) = (self.factor(a), self.factor(b));
        self.once(Term::Quotient([a, b])).times(m / n)
    }

    /// A number and the term that it multiplies, which is the same for a sum and its opposite
    fn factor(&mut self, own: Sum) -> (f64, TermId) {
        if let Some((term, by)) = own.single() {
            return (by, term);
        }
        let sign = own.sign();
        (sign, self.operand(own.times(sign)))
    }

    /// The term that stands for a sum
    fn operand(&mut self, own: Sum) -> TermId {
        if let Some((term, 1.0)) = own.single() {
            return term;
        }
        // the two zeros have different bits
        let bits = |own: f64| (own + 0.0).to_bits();
        let terms = own.terms.iter().map(|(term, by)| (*term, bits(*by)));
        self.id(Term::Sum(bits(own.fixed), terms.collect()))
    }

    /// The sum that a term stands for
    fn sum_of(&self, id: TermId) -> Sum {
        match self.term(id) {
            Term::Sum(fixed, terms) => {
                let terms = terms.iter().map(|(term, by)| (*term, f64::from_bits(*by)));
                Sum {
                    fixed: f64::from_bits(*fixed),
                    terms: terms.collect(),
                }
            }
            _ => Sum {
                fixed: 0.0,
                terms: vec![(id, 1.0)],
            },
        }
    }

    fn once(&mut self, term: Term) -> Sum {
        Sum {
            fixed: 0.0,
            terms: vec![(self.id(term), 1.0)],
        }
    }

    fn term(&self, id: TermId) -> &Term {
        let known = &self.known.terms;
        known
            .get(id.0)
            .unwrap_or_else(|| &self.new[id.0 - known.len()])
    }

    fn id(&mut self, term: Term) -> TermId {
        if let Some(id) = self.known.ids.get(&term).or_else(|| self.ids.get(&term)) {
            return *id;
        }
        let id = TermId(self.known.terms.len() + self.new.len());
        self.new.push(term.clone());
        self.ids.insert(term, id);
        id
    }
}

#[cfg(test)]
mod tests {
    use super::super::domain::Known;
    use super::super::formula::Kind;
    use super::super::range::Side;
    use super::super::recipe::Recipe;
    use super::{Extreme, Formula, Function, Range, Sign};

    fn mm(value: f64) -> Formula {
        Formula::amount(value, Kind::Length).unwrap()
    }

    fn number(value: f64) -> Formula {
        Formula::amount(value, Kind::Number).unwrap()
    }

    fn square(own: Formula) -> Formula {
        own.clone() * own
    }

    /// Two coordinates of two places, all of which a person can set
    fn places() -> (Recipe, [Formula; 4]) {
        let mut recipe = Recipe::default();
        let all = [("ax", 1.), ("ay", 2.), ("bx", 9.), ("by", 7.)];
        let all = all.map(|(name, now)| Formula::Size(recipe.add_size(name, mm(now)).unwrap()));
        (recipe, all)
    }

    fn apart(recipe: &Recipe, [ax, ay, bx, by]: [Formula; 4]) -> Formula {
        let level = mm(3.) - mm(3.);
        let sum = square(ax - bx) + square(ay - by) + square(level);
        recipe.root(sum).unwrap()
    }

    #[test]
    fn a_limit_holds_in_other_words() {
        let (mut recipe, [ax, ay, bx, by]) = places();
        let long = apart(&recipe, [&ax, &ay, &bx, &by].map(Formula::clone));
        let at_least = Range::at_least(2.);
        assert!(recipe.declare(long.clone(), at_least).unwrap());

        let back = apart(&recipe, [&bx, &by, &ax, &ay].map(Formula::clone));
        let wide = Formula::Size(recipe.add_size("wide", bx.clone() - ax.clone()).unwrap());
        let tall = Formula::Size(recipe.add_size("tall", ay.clone() - by.clone()).unwrap());
        let split = recipe
            .root(square(tall.clone()) + square(wide.clone()))
            .unwrap();
        for own in [&long, &back, &split] {
            assert_eq!(recipe.range(own), at_least, "{}", recipe.words(own));
            assert!(
                recipe.is_multiple(own, &long).is_some(),
                "{}",
                recipe.words(own)
            );
        }
        assert_eq!(
            recipe.range(&(split.clone() / mm(4.))),
            Range::at_least(0.5)
        );
        let area = square(tall.clone()) + square(wide.clone());
        assert_eq!(recipe.range(&area), Range::at_least(4.));
        let more = split - mm(1.5);
        assert_eq!(recipe.is_multiple(&more, &long), None);
        assert_eq!(recipe.range(&more), Range::at_least(0.5));

        let other = recipe
            .root(square(tall) + square(wide * number(2.)))
            .unwrap();
        for own in [other, apart(&recipe, [ax.clone(), ay, ax, by])] {
            assert_eq!(recipe.range(&own).side(), None, "{}", recipe.words(&own));
        }
    }

    #[test]
    fn a_limit_between_choices_ignores_their_order() {
        let (mut recipe, [a, b, c, _]) = places();
        let choice = a.clone().or(Extreme::Least, b.clone()) - c.clone().through(Function::Abs);
        let below = -Range::ABOVE_ZERO;
        assert!(recipe.declare(choice, below).unwrap());
        let same = c.clone().through(Function::Abs) - b.clone().or(Extreme::Least, a.clone());
        assert_eq!(recipe.range(&same).side(), Some(Side::Above));
        let other = c.through(Function::Abs) - b.or(Extreme::Most, a);
        assert_eq!(recipe.range(&other).side(), None);
    }

    #[test]
    fn an_excluded_value_stays_excluded() {
        let (mut recipe, [a, b, ..]) = places();
        let apart = a.clone() - b.clone();
        assert!(recipe.declare(apart.clone(), Range::NOT_ZERO).unwrap());
        assert!(recipe.range(&(b.clone() - a.clone())).is_never_zero());
        assert!(!recipe.range(&(apart + mm(1.))).is_never_zero());
        assert!(
            !recipe
                .range(&a.clone().both(Sign::Plus, b.clone()))
                .is_never_zero()
        );
        let nearly = a - b * number(1. + 1e-9);
        assert!(!recipe.range(&nearly).is_never_zero());
    }

    #[test]
    fn only_a_root_of_squares_is_a_distance() {
        let (recipe, all) = places();
        let [a, b, ..] = all.clone();
        let long = apart(&recipe, all);
        let is_distance = |own: &Formula| recipe.is_distance(own);
        assert!(is_distance(&long));
        assert!(is_distance(&(long.clone() / mm(1.))));
        let mixed = recipe.root(square(a.clone()) - square(b.clone())).unwrap();
        for own in [a.clone() - b, mixed, long + a] {
            assert!(!is_distance(&own), "{}", recipe.words(&own));
        }
    }
}
