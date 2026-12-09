# Verification

Run `make kani` for the proofs and `make test` for the property tests. The code is in
`crates/agentcanary-core/src/proofs/` (Kani harnesses are `#[cfg(kani)]`; property tests are
`#[cfg(test)]`). Bounded proofs are not proofs of the whole analyzer.

## Proved with Kani (bounded, exhaustive within the bound)

| Harness | Property | Bound |
|---|---|---|
| `origin_set_union_is_a_semilattice` | `union` is commutative, associative, idempotent, empty is the identity, and it is the least upper bound | all 2^5 sets |
| `origin_set_has_of_first_are_consistent` | `has(o)` iff the set contains `of(o)`; `Unknown` is never a member and `of(Unknown)` is empty; `first` is `Unknown` iff empty, else a member with no smaller member | all 2^5 sets, all origins |
| `origin_set_origins_round_trip` | `origins()` yields exactly the members, strictly ordered; rebuilding from them gives the set; count equals the bit count | all 2^5 sets |
| `*_labels_round_trip` (7 enums) | `parse(as_str(x)) == Some(x)` for every variant of Origin, Sink, FlowKind, LoopBound, Severity, Confidence, Lifecycle | every variant |
| `when_spec_holds_matches_reference` | `WhenSpec::holds` equals the truth table of `equals` / `absent_or` / absent / dynamic / `True` / `False` / other literal | all combinations |
| `arg_spec_selects_by_position_matches_reference`, `arg_spec_selects_by_keyword_matches_reference` | `ArgSpec::selects` equals the written-out predicate; positions and keywords are proved in separate harnesses (a combined one with symbolic `Vec<String>` did not finish); that the result is their `or` is not proved by Kani | up to 2 positions / up to 2 keywords from 3 names |

## Witness BFS (`witness_core`)

Harnesses `witness_bfs_is_a_shortest_real_path_and_complete_n2` .. `_n5` in `src/proofs/graph.rs`.
The proof runs **the production function**: `witness_bfs` (the pure core of
`GraphSnapshot::witness_path`) allocates `Vec` buffers and calls `witness_core`, which works on
caller-provided slices and is generic over the neighbour iterator; the harness calls the same
`witness_core` with fixed arrays and an array-backed neighbour iterator. No adapter, no equivalence
argument needed. (The earlier harness, over `Vec` and a closure returning `Vec`, did not finish.)

Property, for every graph of N nodes (all `N*N` edge sets, every `allow` set, every source set,
every start), checked against a brute-force distance relaxation: result is `None` iff no source is
reachable from `from` walking edges backwards through allowed nodes; otherwise the path starts at a
source, ends at `from`, consecutive nodes are joined by an edge, every node but the start is allowed,
no node repeats, and its length is the minimum.

| Harness | Bound | Time |
|---|---|---|
| `..._n2` | 2 nodes | 12 s |
| `..._n3` | 3 nodes | 21 s |
| `..._n4` | 4 nodes | 50 s |
| `..._n5` | 5 nodes | 163 s |

Not covered by the proof: neighbour order (tie-breaking among equal shortest paths is covered by
the determinism proptest only), graphs above 5 nodes, the `Vec` buffer sizing in `witness_bfs`
(`len` slots each; the proof sizes the arrays the same way).

## Tarjan SCC (`sccs_core` in `agentcanary-python/src/summaries.rs`): not proved by Kani

`sccs` (callees-first components for the summaries) now runs through `sccs_core`, generic over the
successor lists and over caller buffers, so a harness can run the same code on arrays
(`src/summaries_proofs.rs`: every node in exactly one component, same component iff mutually
reachable, callees first). It is **not wired in**: CBMC did not finish even 2 nodes in 10 min
(with the default solver and with cadical), and 3 nodes did not finish either. The symbolic
`sp`/`wp` stack pointers and the nested loops are the likely cause; a leaner core is the next step.
Instead the same properties are checked by a regular test that is **exhaustive over every directed
graph of 1 to 4 nodes** (`sccs_exhaustive_up_to_four_nodes`) and a proptest up to 40 nodes against
a Floyd-Warshall closure. The refactor replaced `sort_unstable` with an insertion sort in the core
and found no bug.

## Only property-tested (proptest, random inputs, not exhaustive)

- Witness search vs a relaxation reference on random graphs of 1 to 50 nodes (beyond the 5-node proof): same reachability,
  same shortest length, real path, same result on repeated runs (determinism).
- The same OriginSet, `selects` and `holds` properties as above, on larger and random inputs
  (longer `pos`/`kw` lists, arbitrary literal text).

## Not verified

- Neighbour order from the Grafeo backend: the proof assumes `incoming` is a sorted list; the
  sorting in `GraphSnapshot::neighbours` and the tie-breaking by id are covered by regular tests only.
- The Python lowering, the graph engine, summaries, the framework adapters, the rules, the Cypher
  queries and the CLI: only regular tests and the evaluation corpus.
- Any size beyond the bounds above. Absence of bugs on larger graphs is evidence, not proof.
- Kani checks Rust semantics of these functions, not that the rules match what is dangerous in practice.
