//! Keep the production scans. Use small sets and already collected lists of dependencies

use std::borrow::Borrow;
use std::marker::PhantomData;

include!(concat!(env!("OUT_DIR"), "/dependencies.rs"));

type Key = usize;
type Worked = ();
type ModelError = ();
fn formula_error(_: &Key, _: ()) {}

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
    fn new() -> Self {
        Self::default()
    }
    fn contains(&self, k: &Key) -> bool {
        self.0 & (1 << k) != 0
    }
    fn iter(&self) -> impl Iterator<Item = &Key> {
        [0, 1, 2].iter().filter(|k| self.contains(k))
    }
    fn extend(&mut self, other: impl IntoIterator<Item = Key>) {
        for k in other {
            self.insert(k);
        }
    }
    fn insert(&mut self, k: Key) -> bool {
        let fresh = !self.contains(&k);
        self.0 |= 1 << k;
        fresh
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

#[derive(Clone, Copy)]
struct Binding {
    choice: Key,
}

struct Parameters {
    formulas: [(Key, Formula); 3],
    bindings: BTreeMap<Key, Binding>,
}
impl Parameters {
    fn new(formulas: [(Key, Formula); 3]) -> Self {
        Self {
            formulas,
            bindings: BTreeMap([None; 3], PhantomData),
        }
    }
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
    let p = Parameters::new([
        (
            2,
            Formula(FormulaExpr, usize::from(ac) | usize::from(bc) << 1),
        ),
        (1, Formula(FormulaExpr, usize::from(ab))),
        (0, Formula(FormulaExpr, 0)),
    ]);
    let wanted = 1 | usize::from(ab) << 1 | usize::from(ac || (ab && bc)) << 2;
    assert!(p.driven_by(&0).0 == wanted, "missed dependency");
}

mod assembly {
    use super::{BTreeSet, Formula, FormulaExpr, Key, ModelError, Parameters, formula_error};

    include!(concat!(env!("OUT_DIR"), "/assembly.rs"));

    // One part, with no transformations of previously named faces.
    #[derive(Default)]
    struct BTreeMap(BTreeSet);
    impl BTreeMap {
        fn new() -> Self {
            Self::default()
        }
        fn entry(&mut self, _: &Key) -> &mut Self {
            self
        }
        fn or_insert_with(&mut self, _: fn() -> BTreeSet) -> &mut BTreeSet {
            &mut self.0
        }
        fn get(&self, _: &Key) -> Option<&BTreeSet> {
            Some(&self.0)
        }
    }

    trait Name {
        fn as_str(&self) -> &Key;
    }
    impl Name for Key {
        fn as_str(&self) -> &Key {
            self
        }
    }

    struct FaceName(Key);
    impl FaceName {
        fn feature_name(&self) -> &Key {
            &self.0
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
        impl Part {
            pub(super) fn placement_driven(&self, _: &BTreeSet) -> bool {
                false
            }
            pub(super) fn driven_recipes(&self, _: &BTreeSet) -> [(&Key, &Key); 0] {
                []
            }
            pub(super) fn bodies(&self) -> [&Self; 1] {
                [self]
            }
            pub(super) fn moved_faces(&self, _: &BTreeSet) -> BTreeSet {
                BTreeSet::default()
            }
        }
        impl Step {
            fn construction(&self) -> Option<&Part> {
                None
            }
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
    type PlannedMate = Mate;
    struct Occurrence {
        is_held: bool,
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
    struct Insert {
        part: Key,
        distance: Formula,
    }
    struct Motion {
        parts: [Key; 2],
        limit: Formula,
    }
    impl Motion {
        fn placed(&self) -> Vec<&Key> {
            vec![&self.parts[0], &self.parts[1]]
        }
    }
    enum Check {
        Motion(Motion),
        Clearance {
            between: [Key; 2],
            limit: Formula,
        },
        RestsOn {
            upper: Key,
            lower: Key,
            limit: Formula,
        },
        AssemblyOrder {
            base: [Key; 1],
            steps: [Insert; 1],
        },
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
        IndependentParts,
        Outside,
    }
    impl Check {
        fn parameters(&self) -> BTreeSet {
            let limit = match self {
                Self::Motion(m) => &m.limit,
                Self::AssemblyOrder { steps, .. } => &steps[0].distance,
                Self::Clearance { limit, .. }
                | Self::RestsOn { limit, .. }
                | Self::Measured { limit, .. }
                | Self::Diameter { limit, .. }
                | Self::Distance { limit, .. }
                | Self::Formula { limit } => limit,
                Self::IndependentParts | Self::Outside => return BTreeSet::new(),
            };
            limit.parameters()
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
    struct Assembly {
        inputs: BTreeSet,
        nested: bool,
    }
    impl Assembly {
        fn driven_by(&self, parameters: &BTreeSet, changed: impl Fn(&Key) -> bool) -> bool {
            !self.inputs.is_disjoint(parameters) || (self.nested && changed(&3))
        }
    }
    struct ParametricModel {
        assembly: Assembly,
        own: Parts,
    }
    #[derive(Default)]
    struct Features([Option<(Key, Key, Key)>; 2]);
    impl Features {
        fn insert(&mut self, k: (Key, Key, Key)) {
            self.0[usize::from(self.0[0].is_some())] = Some(k)
        }
        fn iter(&self) -> impl Iterator<Item = &(Key, Key, Key)> {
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
    #[kani::unwind(6)]
    fn downstream() {
        let (size, tool, gap, limit): (bool, bool, bool, bool) = kani::any();
        let direct = |b: bool| usize::from(b) << 2;
        let parameters = Parameters::new([
            (2, Formula(FormulaExpr, 2)),
            (1, Formula(FormulaExpr, 1)),
            (0, Formula(FormulaExpr, 0)),
        ]);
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
        let kind: u8 = kani::any();
        let held: bool = kani::any();
        let bound = Formula(FormulaExpr, direct(limit));
        let check = match kind {
            0 => Check::Diameter {
                part: 3,
                face: FaceName(4),
                limit: bound,
            },
            1 => Check::Measured {
                part: 3,
                limit: bound,
            },
            2 => Check::Clearance {
                between: [7, 6],
                limit: bound,
            },
            3 => Check::RestsOn {
                upper: 6,
                lower: 7,
                limit: bound,
            },
            4 => Check::Motion(Motion {
                parts: [7, 6],
                limit: bound,
            }),
            5 => Check::IndependentParts,
            6 => Check::Outside,
            _ => Check::AssemblyOrder {
                base: [7],
                steps: [Insert {
                    part: 6,
                    distance: bound,
                }],
            },
        };
        let (driven, nested): (bool, bool) = kani::any();
        let model = ParametricModel {
            assembly: Assembly {
                inputs: BTreeSet(direct(driven)),
                nested,
            },
            own: Parts {
                parameters,
                parts: [part],
                occurrences: [
                    Occurrence {
                        name: 6,
                        part: 3,
                        is_held: held,
                    },
                    Occurrence {
                        name: 7,
                        part: 3,
                        is_held: true,
                    },
                ],
                mates: [mate],
                requirements: [Requirement { name: 9, check }],
            },
        };
        let found = model.affected_by(&0).unwrap();
        let steps = if size {
            [Some((3, 3, 4)), Some((3, 3, 5))]
        } else if tool {
            [Some((3, 3, 5)), None]
        } else {
            [None; 2]
        };
        let mates = if size || tool || gap { 1 << 8 } else { 0 };
        let affected = match kind {
            5 => false,
            6 => driven || (nested && (size || tool)),
            _ => size || (kind != 0 && tool) || (kind >= 2 && gap && !held) || limit,
        };
        let checks = if affected { 1 << 9 } else { 0 };
        assert!(
            found.parameters.0 == 7
                && found.features.0 == steps
                && found.mates.0 == mates
                && found.requirements.0 == checks,
            "lost downstream item"
        );
    }
}
