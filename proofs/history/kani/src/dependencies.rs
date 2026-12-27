//! Keep the production scans. Use small sets and already collected lists of dependencies

use std::borrow::Borrow;
use std::marker::PhantomData;

include!(concat!(env!("OUT_DIR"), "/dependencies.rs"));

type Key = usize;
type Worked = ();
type ModelError = ();
fn formula_error(_: Key, _: ()) {}

struct BTreeMap<K, V>([Option<V>; 3], PhantomData<K>);
impl<K: Borrow<Key>, V> BTreeMap<K, V> {
    fn get(&self, k: &Key) -> Option<&V> {
        self.0[*k].as_ref()
    }
    fn contains_key(&self, k: &Key) -> bool {
        self.get(k).is_some()
    }
    fn insert(&mut self, k: K, v: V) {
        self.0[*k.borrow()] = Some(v);
    }
}

enum FormulaError {
    Circle { names: Vec<Key> },
    Unknown { name: Key },
}

struct Term;
impl Term {
    fn worked(&self, _: &BTreeMap<Key, Worked>) -> Result<Worked, FormulaError> {
        Ok(())
    }
}

#[derive(Default, Copy, Clone)]
struct BTreeSet<T = Key>(T);
impl From<[Key; 1]> for BTreeSet {
    fn from([name]: [Key; 1]) -> Self {
        Self(1 << name)
    }
}
impl BTreeSet {
    fn insert(&mut self, k: Key) {
        self.0 |= 1 << k;
    }
    fn is_disjoint(&self, other: &Self) -> bool {
        self.0 & other.0 == 0
    }
    fn len(&self) -> u32 {
        self.0.count_ones()
    }
}
impl IntoIterator for BTreeSet {
    type Item = Key;
    type IntoIter = std::option::IntoIter<Key>;
    fn into_iter(self) -> Self::IntoIter {
        // solve sees at most one edge per formula in the two-node graph
        assert!(self.len() <= 1);
        (self.0 != 0)
            .then_some(self.0.trailing_zeros() as Key)
            .into_iter()
    }
}

struct Formula(Term, usize);
impl Formula {
    fn parameters(&self) -> BTreeSet {
        BTreeSet(self.1)
    }
}

struct Parameters {
    formulas: [(Key, Formula); 3],
}
impl Parameters {
    fn value(&self, _: &Key) -> Result<(), ()> {
        Ok(())
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn cycles() {
    let back = kani::any();
    let a = Formula(Term, 2);
    let b = Formula(Term, if back { 1 } else { 0 });
    let known = BTreeMap([Some(&a), Some(&b), None], PhantomData);
    let mut values = BTreeMap([None; 3], PhantomData);
    let result = solve(&0, &known, &mut values, &mut Vec::new());
    let right = match result {
        Ok(()) => !back && values.contains_key(&0) && values.contains_key(&1),
        Err(FormulaError::Circle { names }) => back && matches!(names.as_slice(), [0, 1]),
        Err(FormulaError::Unknown { .. }) => false,
    };
    assert!(right, "cycle accepted");
}

#[kani::proof]
#[kani::unwind(5)]
fn closure() {
    let (ab, ac, bc): (bool, bool, bool) = kani::any();
    let p = Parameters {
        formulas: [
            (2, Formula(Term, usize::from(ac) | usize::from(bc) << 1)),
            (1, Formula(Term, usize::from(ab))),
            (0, Formula(Term, 0)),
        ],
    };
    let wanted = 1 | usize::from(ab) << 1 | usize::from(ac || (ab && bc)) << 2;
    assert!(p.driven_by(&0).0 == wanted, "missed dependency");
}

mod assembly {
    use super::{BTreeSet, Formula, Key, ModelError, Parameters, Term, formula_error};

    include!(concat!(env!("OUT_DIR"), "/assembly.rs"));

    // the mate and the requirement each have exactly one formula
    struct Vec<T>(T);
    impl<T> FromIterator<T> for Vec<T> {
        fn from_iter<I: IntoIterator<Item = T>>(source: I) -> Self {
            let mut items = source.into_iter();
            let item = items.next().unwrap();
            assert!(items.next().is_none());
            Self(item)
        }
    }
    impl<T> IntoIterator for Vec<T> {
        type Item = T;
        type IntoIter = std::iter::Once<T>;
        fn into_iter(self) -> Self::IntoIter {
            std::iter::once(self.0)
        }
    }

    trait Name {
        fn as_str(&self) -> Key;
    }
    impl Name for Key {
        fn as_str(&self) -> Key {
            *self
        }
    }

    struct FaceName(Key);
    impl FaceName {
        fn feature_name(&self) -> Key {
            self.0
        }
    }
    struct Part {
        name: Key,
        first: Key,
        later: Key,
        face: FaceName,
        driving: BTreeSet,
    }
    impl Part {
        fn driven(&self) -> [(&Key, BTreeSet, Option<&FaceName>); 2] {
            [
                (&self.first, self.driving, None),
                (&self.later, BTreeSet(0), Some(&self.face)),
            ]
        }
    }
    struct Occurrence {
        name: Key,
        part: Key,
    }
    struct Side {
        of: Key,
        face: FaceName,
    }
    struct Size<'a> {
        formula: &'a Formula,
    }
    struct Mate {
        name: Key,
        stays: Side,
        moves: Side,
        gap: Formula,
    }
    impl Mate {
        fn sizes(&self) -> [Size<'_>; 1] {
            [Size { formula: &self.gap }]
        }
    }
    struct Check {
        part: Key,
        face: FaceName,
        limit: Formula,
    }
    impl Check {
        fn faces(&self) -> Option<(&Key, [&FaceName; 1])> {
            Some((&self.part, [&self.face]))
        }
        fn formulas(&self) -> Vec<&Formula> {
            Vec(&self.limit)
        }
    }
    struct Requirement {
        name: Key,
        check: Check,
    }
    struct Parts {
        parameters: Parameters,
        parts: [Part; 1],
        occurrences: [Occurrence; 2],
        mates: [Mate; 1],
        requirements: [Requirement; 1],
    }
    struct ParametricModel {
        own: Parts,
    }
    #[derive(Default)]
    struct Features([Option<(Key, Key)>; 2]);
    impl Features {
        fn insert(&mut self, k: (Key, Key)) {
            self.0[usize::from(self.0[0].is_some())] = Some(k)
        }
        fn iter(&self) -> impl Iterator<Item = &(Key, Key)> {
            self.0.iter().flatten()
        }
    }
    #[derive(Default)]
    struct Affected {
        parameters: BTreeSet,
        features: Features,
        mates: BTreeSet,
        requirements: BTreeSet,
    }

    impl FromIterator<Key> for BTreeSet {
        fn from_iter<I: IntoIterator<Item = Key>>(source: I) -> Self {
            let mut set = Self::default();
            for i in source {
                set.insert(i);
            }
            set
        }
    }

    #[kani::proof]
    #[kani::unwind(4)]
    fn downstream() {
        let (size, gap, limit): (bool, bool, bool) = kani::any();
        let direct = |b: bool| usize::from(b) << 2;
        let parameters = Parameters {
            formulas: [
                (2, Formula(Term, 2)),
                (1, Formula(Term, 1)),
                (0, Formula(Term, 0)),
            ],
        };
        let part = Part {
            name: 3,
            first: 4,
            later: 5,
            face: FaceName(4),
            driving: BTreeSet(direct(size)),
        };
        let side = |of| Side {
            of,
            face: FaceName(5),
        };
        let mate = Mate {
            name: 8,
            moves: side(6),
            stays: side(7),
            gap: Formula(Term, direct(gap)),
        };
        let check = Check {
            part: 3,
            face: FaceName(5),
            limit: Formula(Term, direct(limit)),
        };
        let model = ParametricModel {
            own: Parts {
                parameters,
                parts: [part],
                occurrences: [
                    Occurrence { name: 6, part: 3 },
                    Occurrence { name: 7, part: 3 },
                ],
                mates: [mate],
                requirements: [Requirement { name: 9, check }],
            },
        };
        let found = model.affected_by(&0).unwrap();
        let steps = if size {
            [Some((3, 4)), Some((3, 5))]
        } else {
            [None; 2]
        };
        let mates = if size || gap { 1 << 8 } else { 0 };
        let checks = if size || limit { 1 << 9 } else { 0 };
        assert!(
            found.parameters.0 == 7
                && found.features.0 == steps
                && found.mates.0 == mates
                && found.requirements.0 == checks,
            "lost downstream item"
        );
    }
}
