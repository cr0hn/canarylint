//! Kani proofs for `OriginSet` (exhaustive over all 2^6 sets).

use crate::ir::{Origin, OriginSet};

const KNOWN: [Origin; 6] = [
    Origin::ModelOutput,
    Origin::ToolResult,
    Origin::Secret,
    Origin::ExternalContent,
    Origin::UserInput,
    Origin::HttpInput,
];

fn any_set() -> OriginSet {
    let bits: u8 = kani::any();
    kani::assume(bits < 128 && bits & OriginSet::INFERRED.bits() == 0);
    OriginSet::from_bits_retain(bits)
}

/// Union is a join-semilattice operation with the empty set as identity.
#[kani::proof]
fn origin_set_union_is_a_semilattice() {
    let (a, b, c) = (any_set(), any_set(), any_set());
    assert_eq!(a.union(b), b.union(a));
    assert_eq!(a.union(b).union(c), a.union(b.union(c)));
    assert_eq!(a.union(a), a);
    assert_eq!(a.union(OriginSet::empty()), a);
    // Least upper bound: contains both, and is contained in any upper bound.
    assert!(a.union(b).contains(a) && a.union(b).contains(b));
    if c.contains(a) && c.contains(b) {
        assert!(c.contains(a.union(b)));
    }
}

/// `has`, `of` and `first` agree for every set and every origin.
#[kani::proof]
#[kani::unwind(7)]
fn origin_set_has_of_first_are_consistent() {
    let set = any_set();
    for origin in KNOWN {
        assert!(OriginSet::of(origin).has(origin));
        assert_eq!(set.has(origin), set.contains(OriginSet::of(origin)));
    }
    assert!(!set.has(Origin::Unknown));
    assert_eq!(OriginSet::of(Origin::Unknown), OriginSet::empty());
    let first = set.first();
    assert_eq!(first == Origin::Unknown, set.is_empty());
    if !set.is_empty() {
        assert!(set.has(first));
        // No origin that sorts before `first` is in the set.
        for origin in KNOWN {
            if origin < first {
                assert!(!set.has(origin));
            }
        }
    }
}

/// `origins()` yields exactly the members, in order; rebuilding gives the set back.
#[kani::proof]
#[kani::unwind(8)]
fn origin_set_origins_round_trip() {
    let set = any_set();
    let mut rebuilt = OriginSet::empty();
    let mut count = 0;
    let mut last: Option<Origin> = None;
    for origin in set.origins() {
        assert!(set.has(origin));
        if let Some(previous) = last {
            assert!(previous < origin);
        }
        last = Some(origin);
        rebuilt |= OriginSet::of(origin);
        count += 1;
    }
    assert_eq!(rebuilt, set);
    assert_eq!(count, set.bits().count_ones());
}
