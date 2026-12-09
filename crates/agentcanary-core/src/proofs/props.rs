//! Property tests for the same cores the Kani proofs cover, at larger sizes.

#![allow(clippy::unwrap_used, clippy::match_same_arms)]

use proptest::prelude::*;

use crate::graph::{NodeIdx, witness_bfs};
use crate::ir::{Origin, OriginSet};
use crate::spec::{ArgSpec, KwValue, WhenSpec};

const ORIGINS: [Origin; 7] = [
    Origin::ModelOutput,
    Origin::ToolResult,
    Origin::Secret,
    Origin::ExternalContent,
    Origin::UserInput,
    Origin::HttpInput,
    Origin::Unknown,
];

fn set(bits: u8) -> OriginSet {
    OriginSet::from_bits_truncate(bits)
}

/// A graph of 1..=50 nodes: adjacency (`adj[a]` lists successors of a), allow and source flags, start.
fn graph() -> impl Strategy<Value = (Vec<Vec<usize>>, Vec<bool>, Vec<bool>, usize)> {
    (1usize..=50).prop_flat_map(|n| {
        (
            prop::collection::vec(prop::collection::vec(0..n, 0..4), n),
            prop::collection::vec(any::<bool>(), n),
            prop::collection::vec(any::<bool>(), n),
            0..n,
        )
    })
}

/// Reference: Floyd-style relaxation of the backward distance through allowed nodes.
fn reference_distance(adj: &[Vec<usize>], allowed: &[bool], from: usize) -> Vec<Option<usize>> {
    let n = adj.len();
    let mut dist = vec![None; n];
    dist[from] = Some(0);
    for _ in 0..n {
        for a in 0..n {
            for p in 0..n {
                if let Some(d) = dist[a]
                    && adj[p].contains(&a)
                    && allowed[p]
                    && dist[p].is_none_or(|old| d + 1 < old)
                {
                    dist[p] = Some(d + 1);
                }
            }
        }
    }
    dist
}

fn run(adj: &[Vec<usize>], allowed: &[bool], sources: &[bool], from: usize) -> Option<Vec<usize>> {
    let incoming = |node: NodeIdx| -> Result<Vec<NodeIdx>, ()> {
        let to = node.0 as usize;
        Ok((0..adj.len())
            .filter(|&p| adj[p].contains(&to))
            .map(|p| NodeIdx(u32::try_from(p).unwrap()))
            .collect())
    };
    witness_bfs(
        adj.len(),
        NodeIdx(u32::try_from(from).unwrap()),
        incoming,
        |n| allowed[n.0 as usize],
        |n| sources[n.0 as usize],
    )
    .unwrap()
    .map(|path| path.iter().map(|n| n.0 as usize).collect())
}

proptest! {
    #[test]
    fn witness_matches_reference_and_is_deterministic((adj, allowed, sources, from) in graph()) {
        let result = run(&adj, &allowed, &sources, from);
        prop_assert_eq!(&result, &run(&adj, &allowed, &sources, from));
        let dist = reference_distance(&adj, &allowed, from);
        let best = (0..adj.len()).filter(|&s| sources[s]).filter_map(|s| dist[s]).min();
        match result {
            None => prop_assert_eq!(best, None),
            Some(path) => {
                prop_assert_eq!(Some(path.len() - 1), best);
                prop_assert!(sources[path[0]]);
                prop_assert_eq!(path[path.len() - 1], from);
                for pair in path.windows(2) {
                    prop_assert!(adj[pair[0]].contains(&pair[1]));
                    prop_assert!(allowed[pair[0]]);
                }
            }
        }
    }

    #[test]
    fn origin_set_union_laws(a in 0u8..32, b in 0u8..32, c in 0u8..32) {
        let (a, b, c) = (set(a), set(b), set(c));
        prop_assert_eq!(a.union(b), b.union(a));
        prop_assert_eq!(a.union(b).union(c), a.union(b.union(c)));
        prop_assert_eq!(a.union(a), a);
        prop_assert_eq!(a.union(OriginSet::empty()), a);
    }

    #[test]
    fn origin_set_origins_round_trip(bits in 0u8..32) {
        let s = set(bits);
        let members: Vec<Origin> = s.origins().collect();
        prop_assert!(members.windows(2).all(|w| w[0] < w[1]));
        let rebuilt = members.iter().fold(OriginSet::empty(), |acc, &o| acc | OriginSet::of(o));
        prop_assert_eq!(rebuilt, s);
        prop_assert_eq!(s.first(), members.first().copied().unwrap_or(Origin::Unknown));
        for o in ORIGINS {
            prop_assert_eq!(s.has(o), members.contains(&o));
        }
    }

    #[test]
    fn arg_selects_matches_reference(
        pos in prop::collection::vec(0usize..8, 0..6),
        kw in prop::collection::vec("[a-d]", 0..4),
        qp in prop::option::of(0usize..8),
        qn in prop::option::of("[a-d]"),
    ) {
        let spec = ArgSpec { pos: pos.clone(), kw: kw.clone(), head: false, receiver: false };
        let expected = qp.is_some_and(|p| pos.contains(&p))
            || qn.as_deref().is_some_and(|n| kw.iter().any(|k| k == n));
        prop_assert_eq!(spec.selects(qp, qn.as_deref()), expected);
    }

    #[test]
    fn when_holds_matches_reference(
        equals in prop::option::of(any::<bool>()),
        absent_or in prop::option::of(any::<bool>()),
        value in prop_oneof![
            Just(None),
            Just(Some(None)),
            "[A-Za-z]{0,6}".prop_map(|s| Some(Some(s))),
            prop_oneof![Just("True".to_owned()), Just("False".to_owned())].prop_map(|s| Some(Some(s))),
        ],
    ) {
        let spec = WhenSpec { kw: "k".into(), equals, absent_or };
        let kw = match &value {
            None => KwValue::Absent,
            Some(None) => KwValue::Dynamic,
            Some(Some(text)) => KwValue::Literal(text),
        };
        let truth = match &value {
            Some(Some(t)) if t == "True" => Some(true),
            Some(Some(t)) if t == "False" => Some(false),
            _ => None,
        };
        let expected = match (equals, absent_or, &value) {
            (Some(_), _, None) => false,
            (Some(w), _, Some(None)) => w,
            (Some(w), _, Some(Some(_))) => truth.map_or(w, |g| g == w),
            (None, Some(_), None) => true,
            (None, Some(_), Some(None)) => false,
            (None, Some(w), Some(Some(_))) => truth == Some(w),
            (None, None, _) => true,
        };
        prop_assert_eq!(spec.holds(kw), expected);
    }
}
