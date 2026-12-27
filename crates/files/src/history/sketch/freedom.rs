//! Counts in how many ways the elements of a sketch can still move
//!
//! A rule holds back one or two of them. One that holds back nothing new would be redundant, and
//! FreeCAD refuses a sketch with such a rule. So each rule is looked at beside all before it: its
//! equation, made linear around the drawing, has to be independent of theirs

/// What is left of an equation of length one below which it follows from the others
const DEPENDENT: f64 = 1e-6;

/// How an equation changes with the numbers of the elements: each number once, in rising order
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Row(Vec<(usize, f64)>);

impl Row {
    pub(super) fn of(parts: impl IntoIterator<Item = (usize, f64)>) -> Self {
        parts.into_iter().fold(Self::default(), |sum, part| {
            sum.plus(&Self(vec![part]), 1.0)
        })
    }

    /// This one and so many times another one
    pub(super) fn plus(&self, other: &Self, times: f64) -> Self {
        let mut sum = Vec::with_capacity(self.0.len() + other.0.len());
        let (mut a, mut b) = (self.0.iter().peekable(), other.0.iter().peekable());
        loop {
            let next = match (a.peek(), b.peek()) {
                (Some(&&(i, x)), Some(&&(j, y))) if i == j => {
                    a.next();
                    b.next();
                    (i, x + y * times)
                }
                (Some(&&(i, x)), Some(&&(j, _))) if i < j => {
                    a.next();
                    (i, x)
                }
                (Some(&&own), None) => {
                    a.next();
                    own
                }
                (_, Some(&&(j, y))) => {
                    b.next();
                    (j, y * times)
                }
                (None, None) => break,
            };
            if next.1 != 0.0 {
                sum.push(next);
            }
        }
        Self(sum)
    }

    pub(super) fn times(&self, by: f64) -> Self {
        Self(self.0.iter().map(|&(i, x)| (i, x * by)).collect())
    }

    fn at(&self, number: usize) -> f64 {
        let found = self.0.binary_search_by_key(&number, |own| own.0);
        found.map_or(0.0, |i| self.0[i].1)
    }

    fn len(&self) -> f64 {
        self.0.iter().map(|own| own.1 * own.1).sum::<f64>().sqrt()
    }

    /// The number that it depends on the most
    fn widest(&self) -> Option<(usize, f64)> {
        let widest = |a: &&(usize, f64), b: &&(usize, f64)| a.1.abs().total_cmp(&b.1.abs());
        self.0.iter().max_by(widest).copied()
    }
}

/// The equations that hold already, each with a number that it settles and no other one has
#[derive(Clone, Debug, Default)]
pub(super) struct Held {
    rows: Vec<(usize, Row)>,
}

impl Held {
    /// Takes all equations of a rule, or none when one of them says nothing new
    pub(super) fn take(&mut self, rule: &[Row]) -> bool {
        let before = self.rows.len();
        for row in rule {
            if !self.take_one(row) {
                self.rows.truncate(before);
                return false;
            }
        }
        true
    }

    fn take_one(&mut self, row: &Row) -> bool {
        let long = row.len();
        if long <= DEPENDENT {
            return false;
        }
        // each one that is there settles a number, which goes out of this one in their order
        let left = self
            .rows
            .iter()
            .fold(row.times(1.0 / long), |left, (number, own)| {
                match left.at(*number) {
                    0.0 => left,
                    share => {
                        let mut left = left.plus(own, -share);
                        left.0.retain(|part| part.0 != *number);
                        left
                    }
                }
            });
        match left.widest() {
            Some((number, share)) if share.abs() > DEPENDENT => {
                self.rows.push((number, left.times(1.0 / share)));
                true
            }
            _ => false,
        }
    }

    pub(super) fn count(&self) -> usize {
        self.rows.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_equation_that_follows_from_others_is_not_taken() {
        let mut held = Held::default();
        assert!(held.take(&[Row::of([(0, 1.0), (1, -1.0)])]));
        assert!(held.take(&[Row::of([(1, 2.0), (2, -2.0)])]));
        // a = b and b = c make a = c
        assert!(!held.take(&[Row::of([(0, 5.0), (2, -5.0)])]));
        // one new equation does not carry one that is known
        assert!(!held.take(&[Row::of([(3, 1.0)]), Row::of([(0, 1.0), (2, -1.0)])]));
        assert_eq!(held.count(), 2);
        assert!(held.take(&[Row::of([(3, 1.0)]), Row::of([(0, 1.0), (2, 1.0)])]));
        assert_eq!(held.count(), 4);
    }
}
