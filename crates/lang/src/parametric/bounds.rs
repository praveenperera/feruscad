//! Ranges of integers that follow the selections they depend on.
use super::{BTreeMap, Binary, Key};

const MOST_CASES: usize = 64;

/// The integers that a value can be, for each combination of selections that it depends on
///
/// Two values of one selection never meet, so `20 x 2` or `2 x 20` copies are at most 40
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Bounds(Vec<Case>);

#[derive(Clone, Debug, PartialEq)]
struct Case {
    when: BTreeMap<Key, String>,
    range: [i64; 2],
}

impl Case {
    fn meets(&self, other: &Self) -> Option<BTreeMap<Key, String>> {
        let mut when = self.when.clone();
        for (choice, label) in &other.when {
            if when.get(choice).is_some_and(|own| own != label) {
                return None;
            }
            when.insert(choice.clone(), label.clone());
        }
        Some(when)
    }
}

impl Bounds {
    pub(super) fn new(range: [i64; 2]) -> Self {
        Self(vec![Case {
            when: BTreeMap::new(),
            range,
        }])
    }

    /// The range over all selections
    pub(super) fn hull(&self) -> [i64; 2] {
        let ranges = self.0.iter().map(|case| case.range);
        let hull = |a: [i64; 2], b: [i64; 2]| [a[0].min(b[0]), a[1].max(b[1])];
        ranges.reduce(hull).expect("at least one case")
    }

    /// The range of a table with these arms
    pub(super) fn table<'a>(
        choice: &Key,
        arms: impl IntoIterator<Item = (&'a String, Self)>,
    ) -> Self {
        let mut cases = vec![];
        for (label, arm) in arms {
            let selected = Case {
                when: BTreeMap::from([(choice.clone(), label.clone())]),
                range: arm.hull(),
            };
            let reached = arm.0.iter().filter_map(|case| {
                Some(Case {
                    when: case.meets(&selected)?,
                    range: case.range,
                })
            });
            let before = cases.len();
            cases.extend(reached);
            if cases.len() == before {
                cases.push(selected);
            }
        }
        Self(cases).limited()
    }

    fn limited(self) -> Self {
        if self.0.len() > MOST_CASES {
            Self::new(self.hull())
        } else {
            self
        }
    }

    /// Bounds prove both exact integer arithmetic in f64 and the placement budget
    pub(super) fn combine(&self, op: Binary, other: &Self) -> Option<Self> {
        if self.0.len() * other.0.len() > MOST_CASES * MOST_CASES {
            return Some(Self::new(arithmetic(self.hull(), op, other.hull())?));
        }
        let mut cases = vec![];
        for a in &self.0 {
            for b in &other.0 {
                if let Some(when) = a.meets(b) {
                    let range = arithmetic(a.range, op, b.range)?;
                    cases.push(Case { when, range });
                }
            }
        }
        Some(Self(cases).limited())
    }
}

fn arithmetic(a: [i64; 2], op: Binary, b: [i64; 2]) -> Option<[i64; 2]> {
    let mut range = [i64::MAX, i64::MIN];
    for x in a {
        for y in b {
            let z = match op {
                Binary::Add => x.checked_add(y)?,
                Binary::Subtract => x.checked_sub(y)?,
                Binary::Multiply => x.checked_mul(y)?,
                _ => return None,
            };
            if z.unsigned_abs() > 1 << 53 {
                return None;
            }
            range = [range[0].min(z), range[1].max(z)];
        }
    }
    Some(range)
}
