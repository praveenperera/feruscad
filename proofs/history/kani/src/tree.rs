//! Induction over the fold of the children, then the decision at its root
use std::sync::Arc;

include!(concat!(env!("OUT_DIR"), "/tree.rs"));

struct Node {
    depth: usize,
    features: usize,
}
struct History(Node);
type Step = History;
type Solid = ();
enum FixedReason {
    TooLong,
}

impl History {
    fn of(step: Step) -> Self {
        step
    }
    fn fixed(_: Arc<Solid>, _: FixedReason) -> Self {
        let (depth, features) = initial();
        Self(Node { depth, features })
    }
}

#[kani::proof]
fn fold_child() {
    let (d, n, child, count): (usize, usize, usize, usize) = kani::any();
    kani::assume(d <= 201 && n >= 1 && child <= 200 && (1..=1000).contains(&count));
    let (depth, features) = add(
        d,
        n,
        History(Node {
            depth: child,
            features: count,
        }),
    );
    let exact = n as u128 + count as u128;
    assert!(
        initial() == (0, 1)
            && depth == d.max(child + 1)
            && depth <= 201
            && features as u128 == exact.min(usize::MAX as u128),
        "wrong child count"
    );
}

#[kani::proof]
#[kani::unwind(3)]
fn truncate() {
    let (depth, features): (usize, usize) = kani::any();
    let step = History(Node { depth, features });
    let result = History::within(step, &Arc::new(())).0;
    let expected = if depth <= 200 && features <= 1000 {
        (depth, features)
    } else {
        (0, 1)
    };
    assert!(
        (result.depth, result.features) == expected,
        "history escaped bounds"
    );
}
