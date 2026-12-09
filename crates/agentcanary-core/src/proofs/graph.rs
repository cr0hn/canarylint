//! Kani proof for the witness BFS core (`witness_core`, the very function production runs
//! through `witness_bfs`), over fixed arrays: no heap, no Grafeo.

use crate::graph::{NodeIdx, Scratch, witness_core};
use std::convert::Infallible;

/// For every graph of `N` nodes (every edge set, `allow` set, source set and start): `None`
/// iff no source is reachable from `from` walking edges backwards through allowed nodes;
/// otherwise the path starts at a source, ends at `from`, follows real edges, passes only
/// allowed nodes (the start is exempt), repeats no node and has the minimum length.
/// `edge[a][b]` means a flows to b.
fn check<const N: usize>() {
    let edge: [[bool; N]; N] = kani::any();
    let allowed: [bool; N] = kani::any();
    let sources: [bool; N] = kani::any();
    let from: usize = kani::any();
    kani::assume(from < N);

    let mut seen = [false; N];
    let mut pred = [None; N];
    let mut queue = [NodeIdx(0); N];
    let mut path = [NodeIdx(0); N];
    let mut scratch = Scratch {
        seen: &mut seen,
        pred: &mut pred,
        queue: &mut queue,
        path: &mut path,
    };
    let result = witness_core::<Infallible, _>(
        NodeIdx(from as u32),
        &mut scratch,
        |node| {
            let to = node.0 as usize;
            Ok((0..N)
                .filter(move |&p| edge[p][to])
                .map(|p| NodeIdx(p as u32)))
        },
        |n| allowed[n.0 as usize],
        |n| sources[n.0 as usize],
    )
    .unwrap();

    // Brute force: distance from `from`, walking edges backwards through allowed nodes.
    let inf = N + 1;
    let mut dist = [inf; N];
    dist[from] = 0;
    for _ in 0..N {
        for a in 0..N {
            for p in 0..N {
                if dist[a] < inf && edge[p][a] && allowed[p] && dist[a] + 1 < dist[p] {
                    dist[p] = dist[a] + 1;
                }
            }
        }
    }
    let mut best = inf;
    for s in 0..N {
        if sources[s] && dist[s] < best {
            best = dist[s];
        }
    }

    match result {
        None => assert_eq!(best, inf, "None only when unreachable"),
        Some(len) => {
            assert!(best < inf, "Some only when reachable");
            assert_eq!(len, best + 1, "shortest");
            assert!(sources[path[0].0 as usize], "starts at a source");
            assert_eq!(path[len - 1].0 as usize, from, "ends at the start");
            for i in 0..len {
                let x = path[i].0 as usize;
                assert!(x < N);
                if i + 1 < len {
                    let y = path[i + 1].0 as usize;
                    assert!(edge[x][y], "consecutive nodes are joined by an edge");
                    assert!(allowed[x], "every node but the start is allowed");
                }
                for j in 0..i {
                    assert_ne!(path[j].0, path[i].0, "no repeated node");
                }
            }
        }
    }
}

#[kani::proof]
#[kani::unwind(6)]
fn witness_bfs_is_a_shortest_real_path_and_complete_n2() {
    check::<2>();
}

#[kani::proof]
#[kani::unwind(6)]
fn witness_bfs_is_a_shortest_real_path_and_complete_n3() {
    check::<3>();
}

#[kani::proof]
#[kani::unwind(7)]
fn witness_bfs_is_a_shortest_real_path_and_complete_n4() {
    check::<4>();
}

#[kani::proof]
#[kani::unwind(8)]
fn witness_bfs_is_a_shortest_real_path_and_complete_n5() {
    check::<5>();
}
