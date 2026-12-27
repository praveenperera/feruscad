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

struct FormulaExpr;
impl FormulaExpr {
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
    fn extend(&mut self, other: Self) {
        self.0 |= other.0;
    }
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

struct Formula(FormulaExpr, usize);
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
    let a = Formula(FormulaExpr, 2);
    let b = Formula(FormulaExpr, if back { 1 } else { 0 });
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
            (
                2,
                Formula(FormulaExpr, usize::from(ac) | usize::from(bc) << 1),
            ),
            (1, Formula(FormulaExpr, usize::from(ab))),
            (0, Formula(FormulaExpr, 0)),
        ],
    };
    let wanted = 1 | usize::from(ab) << 1 | usize::from(ac || (ab && bc)) << 2;
    assert!(p.driven_by(&0).0 == wanted, "missed dependency");
}

mod assembly {
    use super::{BTreeSet, Formula, FormulaExpr, Key, ModelError, Parameters, formula_error};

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
    use steps::{Part, Step};
    mod steps {
        use super::{BTreeSet, FaceName, Key};
        include!(concat!(env!("OUT_DIR"), "/steps.rs"));

        pub(super) struct Part {
            pub(super) name: Key,
            pub(super) first: Step,
            pub(super) then: [Step; 1],
        }
        pub(super) struct Step {
            pub(super) name: Key,
            pub(super) inputs: BTreeSet,
            pub(super) face: Option<FaceName>,
        }
        impl Step {
            fn sizes(&self) -> BTreeSet {
                self.inputs
            }
            fn sketch(&self) {}
            fn faces(&self) -> Vec<&FaceName> {
                self.face.iter().collect()
            }
        }
        fn driving(inputs: BTreeSet, _: ()) -> BTreeSet {
            inputs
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
    enum Check {
        Measured {
            part: Key,
            limit: Formula,
        },
        Diameter {
            part: Key,
            face: FaceName,
            limit: Formula,
        },
        Distance {
            part: Key,
            between: [FaceName; 2],
            limit: Formula,
        },
        Formula {
            limit: Formula,
        },
        Outside,
    }
    impl Check {
        fn formulas(&self) -> Vec<&Formula> {
            match self {
                Self::Measured { limit, .. }
                | Self::Diameter { limit, .. }
                | Self::Distance { limit, .. }
                | Self::Formula { limit } => Vec(limit),
                Self::Outside => unreachable!(),
            }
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
        let (size, tool, gap, limit): (bool, bool, bool, bool) = kani::any();
        let direct = |b: bool| usize::from(b) << 2;
        let parameters = Parameters {
            formulas: [
                (2, Formula(FormulaExpr, 2)),
                (1, Formula(FormulaExpr, 1)),
                (0, Formula(FormulaExpr, 0)),
            ],
        };
        let part = Part {
            name: 3,
            first: Step {
                name: 4,
                inputs: BTreeSet(direct(size)),
                face: None,
            },
            then: [Step {
                name: 5,
                inputs: BTreeSet(direct(tool)),
                face: kani::any::<bool>().then_some(FaceName(4)),
            }],
        };
        let side = |of| Side {
            of,
            face: FaceName(5),
        };
        let mate = Mate {
            name: 8,
            moves: side(6),
            stays: side(7),
            gap: Formula(FormulaExpr, direct(gap)),
        };
        let whole: bool = kani::any();
        let bound = Formula(FormulaExpr, direct(limit));
        let check = if whole {
            Check::Measured {
                part: 3,
                limit: bound,
            }
        } else {
            Check::Diameter {
                part: 3,
                face: FaceName(4),
                limit: bound,
            }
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
        } else if tool {
            [Some((3, 5)), None]
        } else {
            [None; 2]
        };
        let mates = if size || tool || gap { 1 << 8 } else { 0 };
        let checks = if size || (whole && tool) || limit {
            1 << 9
        } else {
            0
        };
        assert!(
            found.parameters.0 == 7
                && found.features.0 == steps
                && found.mates.0 == mates
                && found.requirements.0 == checks,
            "lost downstream item"
        );
    }
}
