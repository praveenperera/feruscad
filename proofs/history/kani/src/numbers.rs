//! Substitute a small linear table for the ordered map on distinct keys

use std::fmt;
use std::num::NonZeroU32;
// Allocation identity does not affect the numeric freshness property.
type Lineage = ();
include!(concat!(env!("OUT_DIR"), "/numbers.rs"));

#[derive(Clone, Debug)]
struct BTreeMap<N, I>(Vec<(N, I)>);
impl<N, I> BTreeMap<N, I> {
    fn new() -> Self {
        Self(Vec::new())
    }
}
impl<N: Ord, I> BTreeMap<N, I> {
    fn get(&self, key: &N) -> Option<&I> {
        self.0.iter().find(|(n, _)| n == key).map(|p| &p.1)
    }
    fn insert(&mut self, key: N, id: I) {
        assert!(self.get(&key).is_none());
        self.0.push((key, id));
    }
    fn remove(&mut self, key: &N) -> Option<I> {
        self.0
            .iter()
            .position(|(n, _)| n == key)
            .map(|i| self.0.swap_remove(i).1)
    }
}
impl<N, I> FromIterator<(N, I)> for BTreeMap<N, I> {
    fn from_iter<T: IntoIterator<Item = (N, I)>>(iter: T) -> Self {
        Self(iter.into_iter().collect())
    }
}

#[kani::proof]
#[kani::unwind(5)]
fn fresh_ids() {
    let (next, old): (u32, u32) = kani::any();
    kani::assume(0 < old && old < next && next <= u32::MAX - 2);
    let id = |number: u32| ParamId::from(NonZeroU32::new(number).unwrap());
    let mut table: Numbered<u8, ParamId> = Numbered {
        known: BTreeMap::new(),
        next: NonZeroU32::new(next).unwrap(),
    };
    table.known.insert(0, (id(old), ()));
    let renamed = table.renamed(&0, 1);
    let new = renamed.with([0, 1, 2]);
    let read = |k| new.known.get(&k).map(|pair| pair.0);
    let (a, b, c) = (read(0), read(1), read(2));
    assert!(
        a == Some(id(next))
            && b == Some(id(old))
            && c == Some(id(next + 1))
            && a != b
            && a != c
            && b != c
            && new.next.get() == next + 2,
        "reused an id"
    );
}
