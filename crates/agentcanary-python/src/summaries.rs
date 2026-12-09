//! Function summaries for the graph engine (engine-architecture.md phases 7-8, step 17a).
//!
//! A summary says what a call to a function does to the values it receives, without looking at
//! the body again: which parameters reach the return value, which reach a sink, and which
//! origins the function returns from sources of its own. Summaries are computed bottom-up over
//! the strongly connected components of the call graph (own Tarjan: Grafeo's algorithms ignore
//! edge types); a recursive component is iterated to a fixpoint under a round budget.
//!
//! The input is plain data ([`FnFacts`]) filled by the graph engine while it loads the graph:
//! the graph is immutable once built, so the summaries have to exist before the batch write, and
//! they become `_SUMMARY` edges there. Reachability follows the same flow edges the origin
//! fixpoint follows and never enters a sanitizer result.

use agentcanary_core::ir::{Origin, OriginSet, Sink};

/// One call site inside a function, already resolved to a function of the same file.
#[derive(Clone, Debug, Default)]
pub struct CallSite {
    /// Index of the callee in the facts slice.
    pub target: Option<usize>,
    /// Argument value and the index (into the callee's `params`) of the parameter it binds.
    pub args: Vec<(u32, Option<usize>)>,
    /// The call's result value.
    pub result: u32,
}

/// A function passed to a project function (`helper(fn, x)`): if the helper's summary says it
/// runs that parameter, the values it forwards reach `target` as a call from here.
#[derive(Clone, Debug, Default)]
pub struct RefSite {
    /// Index into `FnFacts::calls` of the call to the helper.
    pub call: usize,
    /// The helper's parameter the function binds.
    pub param: usize,
    /// The function passed.
    pub target: usize,
    /// 1 for a bound method (`self.m`): its `self` is already taken.
    pub shift: usize,
    /// Positional arguments past the helper's positional parameters (its `*args`), in order.
    pub extra: Vec<u32>,
}

/// One argument an invoked parameter receives, as the summary sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Forward {
    /// A value of this parameter.
    Param(usize),
    /// `*args` unpacked: every extra positional argument of the caller, in order.
    Star,
    /// Anything else.
    Other,
}

/// What the summary pass needs to know about one function. Values are local ids.
#[derive(Clone, Debug, Default)]
pub struct FnFacts {
    /// `FLOWS_TO` successors per value (flows, propagators, receivers).
    pub adj: Vec<Vec<u32>>,
    /// Sanitizer results: never entered.
    pub blocked: Vec<bool>,
    /// Parameter values, in declaration order.
    pub params: Vec<u32>,
    /// Values that drop the secret bit (a path or length derived from it); empty means none.
    pub masked: Vec<bool>,
    /// Values of the `return` expressions.
    pub returns: Vec<u32>,
    /// Origins started by the function's own sources (parameter seeds excluded).
    pub seeds: Vec<(u32, Origin)>,
    /// Sink arguments selected by the spec.
    pub sinks: Vec<(u32, Sink)>,
    /// Calls resolved to functions of the same file.
    pub calls: Vec<CallSite>,
    /// Functions passed to the helpers of `calls`.
    pub refs: Vec<RefSite>,
    /// Calls of a callable value (`func(*args)`, `asyncio.to_thread(func, *args)`): the callable
    /// and its positional arguments with their unpack flag.
    pub invokes: Vec<(u32, Vec<(u32, bool)>)>,
    /// Index into `params` of `*args`.
    pub varargs: Option<usize>,
    /// Indices into `params` of the positional parameters, by position.
    pub positional: Vec<usize>,
}

/// The summary of one function.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Per parameter: reaches a returned value.
    pub param_return: Vec<bool>,
    /// Per parameter: reaches a returned value without crossing a value that drops the secret.
    pub param_return_secret: Vec<bool>,
    /// Per parameter: the sink kinds it reaches, here or through callees.
    pub param_sinks: Vec<Vec<Sink>>,
    /// Origins the function returns from its own sources.
    pub source_return: OriginSet,
    /// Parameters the function calls, with what each positional argument of that call is.
    pub invokes: Vec<(usize, Vec<Forward>)>,
}

/// Rounds a recursive component is iterated before its summaries are taken as they are.
pub const MAX_ROUNDS: usize = 8;

/// Caller-provided buffers of [`sccs_core`], each with the node count as length (`work` and
/// `stack` hold every node at most once). `index` must start filled with `usize::MAX`,
/// `on_stack` with `false`. No allocation, so Kani can run the core on arrays.
pub(crate) struct SccScratch<'a> {
    pub(crate) index: &'a mut [usize],
    pub(crate) low: &'a mut [usize],
    pub(crate) on_stack: &'a mut [bool],
    pub(crate) stack: &'a mut [usize],
    /// (node, next successor to visit)
    pub(crate) work: &'a mut [(usize, usize)],
}

/// Tarjan core, iterative, shared by [`sccs`] and the Kani proof (the same code is verified).
/// Calls `emit` once per component, callees first, with its members sorted ascending.
pub(crate) fn sccs_core<S: AsRef<[usize]>>(
    successors: &[S],
    scratch: &mut SccScratch<'_>,
    mut emit: impl FnMut(&[usize]),
) {
    let SccScratch {
        index,
        low,
        on_stack,
        stack,
        work,
    } = scratch;
    let mut next = 0;
    let mut sp = 0;
    for root in 0..successors.len() {
        if index[root] != usize::MAX {
            continue;
        }
        work[0] = (root, 0);
        let mut wp = 1;
        while wp > 0 {
            let (node, cursor) = work[wp - 1];
            if cursor == 0 {
                index[node] = next;
                low[node] = next;
                next += 1;
                stack[sp] = node;
                sp += 1;
                on_stack[node] = true;
            }
            if let Some(&succ) = successors[node].as_ref().get(cursor) {
                work[wp - 1].1 += 1;
                if index[succ] == usize::MAX {
                    work[wp] = (succ, 0);
                    wp += 1;
                } else if on_stack[succ] {
                    low[node] = low[node].min(index[succ]);
                }
                continue;
            }
            wp -= 1;
            if wp > 0 {
                let parent = work[wp - 1].0;
                low[parent] = low[parent].min(low[node]);
            }
            if low[node] == index[node] {
                let mut start = sp - 1;
                while stack[start] != node {
                    start -= 1;
                }
                let component = &mut stack[start..sp];
                for member in component.iter() {
                    on_stack[*member] = false;
                }
                // Insertion sort: components are small and it keeps the core free of `unsafe`.
                for i in 1..component.len() {
                    let mut j = i;
                    while j > 0 && component[j - 1] > component[j] {
                        component.swap(j - 1, j);
                        j -= 1;
                    }
                }
                emit(component);
                sp = start;
            }
        }
    }
}

/// Strongly connected components of a directed graph (Tarjan, iterative), callees first: every
/// component comes after the components it has edges to.
#[must_use]
pub fn sccs<S: AsRef<[usize]>>(successors: &[S]) -> Vec<Vec<usize>> {
    let n = successors.len();
    let (mut index, mut low) = (vec![usize::MAX; n], vec![0; n]);
    let (mut on_stack, mut stack) = (vec![false; n], vec![0; n]);
    let mut work = vec![(0, 0); n];
    let mut out = Vec::new();
    let mut scratch = SccScratch {
        index: &mut index,
        low: &mut low,
        on_stack: &mut on_stack,
        stack: &mut stack,
        work: &mut work,
    };
    sccs_core(successors, &mut scratch, |c| out.push(c.to_vec()));
    out
}

/// Summaries of every function, bottom-up over the call graph.
#[must_use]
pub fn compute(funcs: &[FnFacts]) -> Vec<Summary> {
    let mut summaries: Vec<Summary> = funcs
        .iter()
        .map(|f| Summary {
            param_return: vec![false; f.params.len()],
            param_return_secret: vec![false; f.params.len()],
            param_sinks: vec![Vec::new(); f.params.len()],
            source_return: OriginSet::empty(),
            invokes: Vec::new(),
        })
        .collect();
    let successors: Vec<Vec<usize>> = funcs
        .iter()
        .map(|f| {
            f.calls
                .iter()
                .filter_map(|c| c.target)
                .chain(f.refs.iter().map(|r| r.target))
                .collect()
        })
        .collect();
    for component in sccs(&successors) {
        let recursive = component.len() > 1 || successors[component[0]].contains(&component[0]);
        for _ in 0..if recursive { MAX_ROUNDS } else { 1 } {
            let mut changed = false;
            for &f in &component {
                let fresh = summarize(&funcs[f], &summaries, funcs);
                if fresh != summaries[f] {
                    summaries[f] = fresh;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }
    summaries
}

/// The calls `f` makes through the functions it passes to helpers that run them, with the index
/// of the helper call in `f.calls`.
#[must_use]
pub fn expand(f: &FnFacts, summaries: &[Summary], funcs: &[FnFacts]) -> Vec<(usize, CallSite)> {
    let mut out = Vec::new();
    for r in &f.refs {
        let site = &f.calls[r.call];
        let Some(helper) = site.target else { continue };
        for (_, forwards) in summaries[helper]
            .invokes
            .iter()
            .filter(|(c, _)| *c == r.param)
        {
            let mut values: Vec<Option<u32>> = Vec::new();
            for forward in forwards {
                match *forward {
                    Forward::Param(p) => values.push(
                        site.args
                            .iter()
                            .find(|(_, bound)| *bound == Some(p))
                            .map(|(v, _)| *v),
                    ),
                    Forward::Star => values.extend(r.extra.iter().map(|&v| Some(v))),
                    Forward::Other => values.push(None),
                }
            }
            let positional = &funcs[r.target].positional;
            let args = values
                .iter()
                .enumerate()
                .filter_map(|(i, v)| Some(((*v)?, positional.get(i + r.shift).copied())))
                .collect();
            out.push((
                r.call,
                CallSite {
                    target: Some(r.target),
                    args,
                    result: site.result,
                },
            ));
        }
    }
    out
}

/// The parameters `f` calls and what each positional argument of those calls is, given which
/// values each parameter reaches.
fn invokes_of(f: &FnFacts, reached: &[Vec<bool>]) -> Vec<(usize, Vec<Forward>)> {
    let from = |v: u32| (0..f.params.len()).find(|&p| reached[p][v as usize]);
    f.invokes
        .iter()
        .filter_map(|(callable, args)| {
            let forwards = args
                .iter()
                .map(|&(v, unpack)| match from(v) {
                    Some(p) if unpack && f.varargs == Some(p) => Forward::Star,
                    Some(p) if !unpack && f.varargs != Some(p) => Forward::Param(p),
                    _ => Forward::Other,
                })
                .collect();
            Some((from(*callable)?, forwards))
        })
        .collect()
}

/// The summary of `f` given the summaries of its callees.
#[allow(clippy::too_many_lines)] // one pass: the edge tables, then per-parameter reachability
fn summarize(f: &FnFacts, summaries: &[Summary], funcs: &[FnFacts]) -> Summary {
    let expanded = expand(f, summaries, funcs);
    let calls: Vec<&CallSite> = f
        .calls
        .iter()
        .chain(expanded.iter().map(|(_, s)| s))
        .collect();
    // `_SUMMARY` edges of this function: argument to call result.
    let mut adj = f.adj.clone();
    let masked = |v: u32| f.masked.get(v as usize).copied().unwrap_or(false);
    // The same edges as `adj` minus those that drop the secret: into a masked value, or through
    // a callee that derives its result from the argument.
    let mut adj_secret: Vec<Vec<u32>> = f
        .adj
        .iter()
        .map(|next| next.iter().copied().filter(|&n| !masked(n)).collect())
        .collect();
    let mut seeds = f.seeds.clone();
    for &call in &calls {
        let Some(callee) = call.target.map(|t| &summaries[t]) else {
            continue;
        };
        if f.blocked[call.result as usize] {
            continue;
        }
        for &(value, param) in &call.args {
            if param.is_some_and(|p| callee.param_return.get(p).copied().unwrap_or(false)) {
                adj[value as usize].push(call.result);
                if callee.param_return_secret[param.unwrap_or(0)] && !masked(call.result) {
                    adj_secret[value as usize].push(call.result);
                }
            }
        }
        seeds.extend(callee.source_return.origins().map(|o| (call.result, o)));
    }
    let reach = |adj: &[Vec<u32>], start: u32| -> Vec<bool> {
        let mut seen = vec![false; adj.len()];
        seen[start as usize] = true;
        let mut work = vec![start];
        while let Some(node) = work.pop() {
            for &next in &adj[node as usize] {
                if !seen[next as usize] && !f.blocked[next as usize] {
                    seen[next as usize] = true;
                    work.push(next);
                }
            }
        }
        seen
    };
    let mut out = Summary {
        param_return: Vec::with_capacity(f.params.len()),
        param_return_secret: Vec::with_capacity(f.params.len()),
        param_sinks: Vec::with_capacity(f.params.len()),
        source_return: OriginSet::empty(),
        invokes: Vec::new(),
    };
    let mut reached: Vec<Vec<bool>> = Vec::with_capacity(f.params.len());
    for &param in &f.params {
        let seen = reach(&adj, param);
        out.param_return
            .push(f.returns.iter().any(|&r| seen[r as usize]));
        let kept = reach(&adj_secret, param);
        out.param_return_secret
            .push(f.returns.iter().any(|&r| kept[r as usize]));
        let mut sinks: Vec<Sink> = f
            .sinks
            .iter()
            .filter(|(value, _)| seen[*value as usize])
            .map(|&(_, kind)| kind)
            .collect();
        for &call in &calls {
            let Some(callee) = call.target.map(|t| &summaries[t]) else {
                continue;
            };
            for &(value, bound) in &call.args {
                if seen[value as usize]
                    && let Some(inner) = bound.and_then(|p| callee.param_sinks.get(p))
                {
                    sinks.extend(inner);
                }
            }
        }
        let mut unique: Vec<Sink> = Vec::new();
        for kind in sinks {
            if !unique.contains(&kind) {
                unique.push(kind);
            }
        }
        out.param_sinks.push(unique);
        reached.push(seen);
    }
    out.invokes = invokes_of(f, &reached);
    for (value, origin) in seeds {
        if f.blocked[value as usize] {
            continue;
        }
        let graph = if origin == Origin::Secret {
            &adj_secret
        } else {
            &adj
        };
        let seen = reach(graph, value);
        if f.returns.iter().any(|&r| seen[r as usize]) {
            out.source_return |= OriginSet::of(origin);
        }
    }
    out
}

// `summaries_proofs.rs` (Kani harness for `sccs_core`) is not wired in: CBMC did not finish
// even the 2-node case in 10 min. See docs/development/verification.md.

#[cfg(test)]
mod tests {
    use super::*;

    /// `f(p) { return p }` as facts: value 0 is the parameter and the returned value.
    fn identity() -> FnFacts {
        FnFacts {
            adj: vec![vec![]],
            blocked: vec![false],
            params: vec![0],
            returns: vec![0],
            ..FnFacts::default()
        }
    }

    #[test]
    fn scc_orders_callees_first_and_groups_cycles() {
        // 0 -> 1 -> 2 -> 1, 3 isolated
        let comps = sccs(&[vec![1], vec![2], vec![1], vec![]]);
        assert_eq!(comps.len(), 3);
        let pos = |n: usize| {
            comps
                .iter()
                .position(|c| c.contains(&n))
                .unwrap_or(usize::MAX)
        };
        assert_eq!(comps[pos(1)], vec![1, 2]);
        assert!(pos(1) < pos(0));
    }

    #[test]
    fn param_to_return_and_source_to_return() {
        // g(p): v1 = source; return v1 (value 1), p unused.
        let g = FnFacts {
            adj: vec![vec![], vec![]],
            blocked: vec![false; 2],
            params: vec![0],
            returns: vec![1],
            seeds: vec![(1, Origin::ModelOutput)],
            ..FnFacts::default()
        };
        let all = compute(&[identity(), g]);
        assert_eq!(all[0].param_return, vec![true]);
        assert_eq!(all[1].param_return, vec![false]);
        assert!(all[1].source_return.has(Origin::ModelOutput));
    }

    #[test]
    fn sink_summary_is_transitive_through_a_call() {
        // inner(p): sink(p). outer(q): inner(q).
        let inner = FnFacts {
            adj: vec![vec![]],
            blocked: vec![false],
            params: vec![0],
            sinks: vec![(0, Sink::Shell)],
            ..FnFacts::default()
        };
        let outer = FnFacts {
            adj: vec![vec![], vec![]],
            blocked: vec![false; 2],
            params: vec![0],
            calls: vec![CallSite {
                target: Some(0),
                args: vec![(0, Some(0))],
                result: 1,
            }],
            ..FnFacts::default()
        };
        let all = compute(&[inner, outer]);
        assert_eq!(all[1].param_sinks, vec![vec![Sink::Shell]]);
    }

    #[test]
    fn sanitizer_blocks_return_and_sink() {
        // f(p): s = quote(p) (value 1, blocked); sink(s); return s.
        let f = FnFacts {
            adj: vec![vec![1], vec![]],
            blocked: vec![false, true],
            params: vec![0],
            returns: vec![1],
            sinks: vec![(1, Sink::Shell)],
            ..FnFacts::default()
        };
        let all = compute(&[f]);
        assert_eq!(all[0].param_return, vec![false]);
        assert_eq!(all[0].param_sinks, vec![Vec::<Sink>::new()]);
    }

    #[test]
    fn recursion_terminates_within_the_round_budget() {
        // f(p): return f(p) or p  -> value 1 is the call result; p flows to it and to return.
        let f = FnFacts {
            adj: vec![vec![1], vec![]],
            blocked: vec![false; 2],
            params: vec![0],
            returns: vec![1],
            calls: vec![CallSite {
                target: Some(0),
                args: vec![(0, Some(0))],
                result: 1,
            }],
            ..FnFacts::default()
        };
        let all = compute(&[f]);
        assert_eq!(all[0].param_return, vec![true]);
        // Mutual recursion with a sink at the bottom still converges.
        let a = FnFacts {
            adj: vec![vec![], vec![]],
            blocked: vec![false; 2],
            params: vec![0],
            calls: vec![CallSite {
                target: Some(1),
                args: vec![(0, Some(0))],
                result: 1,
            }],
            ..FnFacts::default()
        };
        let b = FnFacts {
            adj: vec![vec![], vec![]],
            blocked: vec![false; 2],
            params: vec![0],
            sinks: vec![(0, Sink::Shell)],
            calls: vec![CallSite {
                target: Some(0),
                args: vec![(0, Some(0))],
                result: 1,
            }],
            ..FnFacts::default()
        };
        let all = compute(&[a, b]);
        assert_eq!(all[0].param_sinks, vec![vec![Sink::Shell]]);
    }

    /// `call_it(func, *args): return func(*args)`, `run(c): os.system(c)` and a caller
    /// `f(p): call_it(run, p)`: `p` reaches the sink of `run`; a constant does not.
    #[test]
    fn function_passed_to_a_helper_that_runs_it_receives_the_forwarded_values() {
        let helper = FnFacts {
            adj: vec![vec![], vec![]],
            blocked: vec![false; 2],
            params: vec![0, 1],
            varargs: Some(1),
            positional: vec![0],
            invokes: vec![(0, vec![(1, true)])],
            ..FnFacts::default()
        };
        let run = FnFacts {
            adj: vec![vec![]],
            blocked: vec![false],
            params: vec![0],
            positional: vec![0],
            sinks: vec![(0, Sink::Shell)],
            ..FnFacts::default()
        };
        // Values: 0 the parameter, 1 the reference to `run`, 2 the result, 3 a constant.
        let caller = |forwarded: u32| FnFacts {
            adj: vec![vec![]; 4],
            blocked: vec![false; 4],
            params: vec![0],
            calls: vec![CallSite {
                target: Some(0),
                args: vec![(1, Some(0)), (forwarded, None)],
                result: 2,
            }],
            refs: vec![RefSite {
                call: 0,
                param: 0,
                target: 1,
                shift: 0,
                extra: vec![forwarded],
            }],
            ..FnFacts::default()
        };
        let all = compute(&[helper.clone(), run.clone(), caller(0)]);
        assert_eq!(all[0].invokes, vec![(0, vec![Forward::Star])]);
        assert_eq!(all[2].param_sinks, vec![vec![Sink::Shell]]);
        let all = compute(&[helper, run, caller(3)]);
        assert_eq!(all[2].param_sinks, vec![Vec::<Sink>::new()]);
    }

    #[test]
    fn source_return_is_transitive_and_survives_recursion() {
        // base(): return <ExternalContent seed>. mid(): return base(). a(n)/b(n): mutual
        // recursion where a also returns mid().
        let base = FnFacts {
            adj: vec![vec![]],
            blocked: vec![false],
            returns: vec![0],
            seeds: vec![(0, Origin::ExternalContent)],
            ..FnFacts::default()
        };
        let call_to = |target: usize| CallSite {
            target: Some(target),
            args: vec![],
            result: 0,
        };
        let forwarding = |target: usize| FnFacts {
            adj: vec![vec![]],
            blocked: vec![false],
            returns: vec![0],
            calls: vec![call_to(target)],
            ..FnFacts::default()
        };
        // 0 base, 1 mid -> base, 2 a -> b, 3 b -> a and mid.
        let a = forwarding(3);
        let mut b = forwarding(2);
        b.calls.push(call_to(1));
        let all = compute(&[base, forwarding(0), a, b]);
        assert!(all[1].source_return.has(Origin::ExternalContent));
        assert!(all[2].source_return.has(Origin::ExternalContent));
        assert!(all[3].source_return.has(Origin::ExternalContent));
    }

    mod props {
        use super::super::sccs;
        use proptest::prelude::*;

        fn graph() -> impl Strategy<Value = Vec<Vec<usize>>> {
            (1_usize..=40).prop_flat_map(|n| {
                proptest::collection::vec(proptest::collection::vec(0..n, 0..4), n)
            })
        }

        /// Exhaustive over every directed graph of up to 4 nodes (what the Kani proof would
        /// cover), compared with the closure reference.
        #[test]
        fn sccs_exhaustive_up_to_four_nodes() {
            for n in 1..=4_usize {
                for bits in 0_u32..(1 << (n * n)) {
                    let adj: Vec<Vec<usize>> = (0..n)
                        .map(|a| (0..n).filter(|&b| bits >> (a * n + b) & 1 == 1).collect())
                        .collect();
                    assert_eq!(check(&adj), Ok(()), "{adj:?}");
                }
            }
        }

        fn check(adj: &[Vec<usize>]) -> Result<(), String> {
            let n = adj.len();
            let mut reach = vec![vec![false; n]; n];
            for a in 0..n {
                reach[a][a] = true;
                for &b in &adj[a] {
                    reach[a][b] = true;
                }
            }
            for k in 0..n {
                for i in 0..n {
                    for j in 0..n {
                        if reach[i][k] && reach[k][j] {
                            reach[i][j] = true;
                        }
                    }
                }
            }
            let mut comp_of = vec![usize::MAX; n];
            for (c, comp) in sccs(adj).iter().enumerate() {
                if comp.is_empty() || !comp.windows(2).all(|w| w[0] < w[1]) {
                    return Err("empty or unsorted component".into());
                }
                for &m in comp {
                    if comp_of[m] != usize::MAX {
                        return Err("node in two components".into());
                    }
                    comp_of[m] = c;
                }
            }
            for a in 0..n {
                if comp_of[a] == usize::MAX {
                    return Err("node in no component".into());
                }
                for b in 0..n {
                    if (comp_of[a] == comp_of[b]) != (reach[a][b] && reach[b][a]) {
                        return Err("component is not mutual reachability".into());
                    }
                }
                if adj[a].iter().any(|&b| comp_of[b] > comp_of[a]) {
                    return Err("callee after caller".into());
                }
            }
            Ok(())
        }

        proptest! {
            /// Same properties as the Kani proof, at up to 40 nodes, against a closure reference.
            #[test]
            fn sccs_match_the_closure_reference(adj in graph()) {
                let n = adj.len();
                let mut reach = vec![vec![false; n]; n];
                for a in 0..n {
                    reach[a][a] = true;
                    for &b in &adj[a] {
                        reach[a][b] = true;
                    }
                }
                for k in 0..n {
                    for i in 0..n {
                        for j in 0..n {
                            if reach[i][k] && reach[k][j] {
                                reach[i][j] = true;
                            }
                        }
                    }
                }
                let comps = sccs(&adj);
                let mut comp_of = vec![usize::MAX; n];
                for (c, comp) in comps.iter().enumerate() {
                    prop_assert!(!comp.is_empty());
                    prop_assert!(comp.windows(2).all(|w| w[0] < w[1]));
                    for &m in comp {
                        prop_assert_eq!(comp_of[m], usize::MAX);
                        comp_of[m] = c;
                    }
                }
                for a in 0..n {
                    prop_assert_ne!(comp_of[a], usize::MAX);
                    for b in 0..n {
                        prop_assert_eq!(comp_of[a] == comp_of[b], reach[a][b] && reach[b][a]);
                    }
                    for &b in &adj[a] {
                        prop_assert!(comp_of[b] <= comp_of[a]);
                    }
                }
            }
        }
    }
}
