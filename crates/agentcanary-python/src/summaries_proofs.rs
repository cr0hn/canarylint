//! Kani proof for `sccs_core` (the Tarjan that `sccs` runs in production, generic over the
//! successor lists and over caller buffers, so the same code runs here on fixed arrays).

use super::{SccScratch, sccs_core};

/// For every directed graph of `N` nodes (self loops included): every node is in exactly one
/// component, no component is empty or unsorted, two nodes share a component iff they are
/// mutually reachable, and components come callees first (for every edge `u -> v`, the
/// component of `v` is not after the component of `u`).
fn check<const N: usize>() {
    let edge: [[bool; N]; N] = kani::any();
    let mut list = [[0usize; N]; N];
    let mut count = [0usize; N];
    for a in 0..N {
        for b in 0..N {
            if edge[a][b] {
                list[a][count[a]] = b;
                count[a] += 1;
            }
        }
    }
    let succ: [&[usize]; N] = core::array::from_fn(|a| &list[a][..count[a]]);

    let (mut index, mut low) = ([usize::MAX; N], [0; N]);
    let (mut on_stack, mut stack) = ([false; N], [0; N]);
    let mut work = [(0, 0); N];
    let mut scratch = SccScratch {
        index: &mut index,
        low: &mut low,
        on_stack: &mut on_stack,
        stack: &mut stack,
        work: &mut work,
    };
    let mut comp_of = [usize::MAX; N];
    let mut comps = 0;
    sccs_core(&succ, &mut scratch, |comp| {
        assert!(!comp.is_empty());
        for (i, &m) in comp.iter().enumerate() {
            assert!(m < N);
            assert_eq!(comp_of[m], usize::MAX, "node in exactly one component");
            comp_of[m] = comps;
            if i > 0 {
                assert!(comp[i - 1] < m, "members sorted");
            }
        }
        comps += 1;
    });

    // Reflexive transitive closure.
    let mut reach = edge;
    for i in 0..N {
        reach[i][i] = true;
    }
    for k in 0..N {
        for i in 0..N {
            for j in 0..N {
                if reach[i][k] && reach[k][j] {
                    reach[i][j] = true;
                }
            }
        }
    }

    for a in 0..N {
        assert_ne!(comp_of[a], usize::MAX, "every node is in a component");
        for b in 0..N {
            assert_eq!(
                comp_of[a] == comp_of[b],
                reach[a][b] && reach[b][a],
                "same component iff mutually reachable"
            );
            if edge[a][b] {
                assert!(comp_of[b] <= comp_of[a], "callees first");
            }
        }
    }
}

#[kani::proof]
#[kani::unwind(12)]
#[kani::solver(cadical)]
fn sccs_n3() {
    check::<3>();
}

#[kani::proof]
#[kani::unwind(16)]
#[kani::solver(cadical)]
fn sccs_n4() {
    check::<4>();
}

#[kani::proof]
#[kani::unwind(9)]
#[kani::solver(cadical)]
fn sccs_n2() {
    check::<2>();
}
