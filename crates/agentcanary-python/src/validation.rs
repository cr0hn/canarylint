//! Sanitizer-by-validation: which reads of a name are constrained by a guard.
//!
//! A read of `x` is clean for every sink when every control-flow path from the entry to it
//! passes a validating event for `x` after the last definition of `x`. Events are:
//!
//! - the passing edge of a condition (`if x not in ALLOWED: raise` validates the false edge,
//!   `if x in ALLOWED: sink(x)` the true edge, `assert`, `and`/`or`/`not` composed);
//! - a call that raises on bad input (a `validators:` entry with `raises: true`, or a local
//!   function whose body guards its own parameter on every non-raising path).
//!
//! This is dominance of an edge (or of a node) computed as reachability over the function's CFG
//! with a two-state flag, "validated" or not, so a guard on one branch only, or a reassignment
//! after the guard, leaves the read unvalidated. Which guards count is the spec's `validators:`
//! section plus the syntactic forms (`in`, `==` against a literal). Unknown guard functions
//! never validate.
//!
//! shortcut: a validator call inside a `try` whose handler swallows the error is still treated
//! as raising; upgrade with exception edges from the call block.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use agentcanary_core::spec::{Spec, ValidatorSpec};

use crate::ir_lower::{
    BlockId, BlockKind, CallIr, EdgeKind, FunctionIr, GuardExpr, ValueId, ValueKind,
};

/// Work cap: blocks times validated names per function. Past it nothing is validated.
const MAX_WORK: usize = 4_000_000;

/// The names `expr` validates when it evaluates to `truth`.
#[must_use]
pub fn names_when(expr: &GuardExpr, truth: bool, spec: &Spec) -> BTreeSet<String> {
    names_when_with(expr, truth, spec, &|_| false)
}

/// [`names_when`] where a call `denial` accepts also validates its positional argument names
/// when true (a project predicate as the condition of a denial, see [`validated_params`]).
fn names_when_with(
    expr: &GuardExpr,
    truth: bool,
    spec: &Spec,
    denial: &dyn Fn(&GuardExpr) -> bool,
) -> BTreeSet<String> {
    match expr {
        GuardExpr::Not(inner) => names_when_with(inner, !truth, spec, denial),
        GuardExpr::And(parts) | GuardExpr::Or(parts) => {
            let is_and = matches!(expr, GuardExpr::And(_));
            let mut sets = parts
                .iter()
                .map(|p| names_when_with(p, truth, spec, denial));
            // `a and b` true and `a or b` false hold every part; the other two outcomes
            // only guarantee what every part guarantees.
            if is_and == truth {
                sets.flatten().collect()
            } else {
                let first = sets.next().unwrap_or_default();
                sets.fold(first, |acc, set| acc.intersection(&set).cloned().collect())
            }
        }
        GuardExpr::Member { name, negated } | GuardExpr::Equals { name, negated } => {
            // `in`/`==` validate when true, `not in`/`!=` when false.
            if truth == *negated {
                BTreeSet::new()
            } else {
                BTreeSet::from([name.clone()])
            }
        }
        GuardExpr::Confined { name } if truth => BTreeSet::from([name.clone()]),
        GuardExpr::Call { args, .. } if truth => match call_validated(expr, spec) {
            Some(name) => BTreeSet::from([name]),
            None if denial(expr) => args.iter().flatten().cloned().collect(),
            None => BTreeSet::new(),
        },
        _ => BTreeSet::new(),
    }
}

/// The name a call used as a condition validates when true, from the non-raising entries.
fn call_validated(expr: &GuardExpr, spec: &Spec) -> Option<String> {
    let GuardExpr::Call {
        callee,
        method,
        receiver,
        args,
        types,
    } = expr
    else {
        return None;
    };
    spec.validators.iter().filter(|v| !v.raises).find_map(|v| {
        validated_by(
            v,
            callee.as_deref(),
            method.as_deref(),
            receiver.as_ref(),
            args,
            types,
        )
    })
}

fn validated_by(
    v: &ValidatorSpec,
    callee: Option<&str>,
    method: Option<&str>,
    receiver: Option<&String>,
    args: &[Option<String>],
    types: &[String],
) -> Option<String> {
    let by_call = callee.is_some_and(|c| v.call.iter().any(|n| n == c));
    let by_method = method.is_some_and(|m| v.method.iter().any(|n| n == m));
    if !(by_call || by_method) || types.iter().any(|t| v.except_types.contains(t)) {
        return None;
    }
    match v.arg {
        Some(position) => args.get(position).cloned().flatten(),
        None => receiver.cloned(),
    }
}

/// Edges `(from, to)` that start the validated state, per name.
type Events = BTreeMap<String, Vec<(BlockId, BlockId)>>;

/// `denial` says whether the condition call of a guard block is a project predicate.
fn guard_events(
    function: &FunctionIr,
    spec: &Spec,
    denial: &dyn Fn(BlockId, &GuardExpr) -> bool,
) -> Events {
    let mut events = Events::new();
    for guard in &function.guards {
        for (truth, kind) in [(true, EdgeKind::True), (false, EdgeKind::False)] {
            for name in names_when_with(&guard.expr, truth, spec, &|e| denial(guard.block, e)) {
                let edges = function
                    .edges
                    .iter()
                    .filter(|e| e.from == guard.block && e.kind == kind)
                    .map(|e| (e.from, e.to));
                events.entry(name).or_default().extend(edges);
            }
        }
    }
    events
}

/// The two-state search: per block, whether it is reachable while not validated. `skip` removes
/// edges (the raising exits of a validator function).
fn unvalidated(
    function: &FunctionIr,
    name: &str,
    events: &[(BlockId, BlockId)],
    skip: &HashSet<(BlockId, BlockId)>,
) -> Vec<bool> {
    let count = function.blocks.len();
    let mut defines = vec![false; count];
    for &(block, value) in &function.defs {
        if let Some(defined) = function
            .values
            .get(value as usize)
            .and_then(|v| v.name.as_deref())
            && (name == defined
                || name
                    .strip_prefix(defined)
                    .is_some_and(|r| r.starts_with('.')))
        {
            defines[block as usize] = true;
        }
    }
    let mut out: Vec<Vec<BlockId>> = vec![Vec::new(); count];
    for edge in &function.edges {
        out[edge.from as usize].push(edge.to);
    }
    let event_set: HashSet<(BlockId, BlockId)> = events.iter().copied().collect();
    let entry = function
        .blocks
        .iter()
        .position(|b| b.kind == BlockKind::Entry)
        .unwrap_or(0);
    let mut seen = vec![[false; 2]; count];
    let mut stack = vec![(entry, 0usize)];
    seen[entry][0] = true;
    while let Some((block, state)) = stack.pop() {
        let from = u32::try_from(block).unwrap_or(u32::MAX);
        for &next in &out[block] {
            if skip.contains(&(from, next)) {
                continue;
            }
            let after = if event_set.contains(&(from, next)) {
                1
            } else if defines[block] {
                0
            } else {
                state
            };
            if !seen[next as usize][after] {
                seen[next as usize][after] = true;
                stack.push((next as usize, after));
            }
        }
    }
    seen.iter().map(|s| s[0]).collect()
}

/// Adds the calls that raise on bad input: the spec's `raises` entries and the callee
/// parameters `local` reports. Every normal edge out of the call's block validates the argument.
fn call_events(
    function: &FunctionIr,
    spec: &Spec,
    local: &dyn Fn(&CallIr) -> Vec<ValueId>,
    events: &mut Events,
) {
    for call in &function.calls {
        let Some(block) = call.block else { continue };
        let positional = |position: usize| {
            call.args
                .iter()
                .find(|a| a.pos == i32::try_from(position).unwrap_or(-1) && !a.unpack)
                .and_then(|a| function.values[a.value as usize].name.clone())
        };
        let effective = call.callee.as_deref().or(call.callee_path.as_deref());
        let mut names: Vec<String> = Vec::new();
        for v in spec.validators.iter().filter(|v| v.raises) {
            let by_call = effective.is_some_and(|c| v.call.iter().any(|n| n == c));
            let by_method = call
                .method
                .as_deref()
                .is_some_and(|m| v.method.iter().any(|n| n == m));
            if by_call || by_method {
                names.extend(v.arg.and_then(positional));
                // No argument position: the receiver is the validated value, and
                // `relative_to` only confines a path that was resolved first.
                if v.arg.is_none()
                    && let Some(name) = call
                        .receiver
                        .and_then(|r| function.values[r as usize].name.clone())
                    && (v.id != "path.relative-to" || function.resolved.contains(&name))
                {
                    names.push(name);
                }
            }
        }
        names.extend(
            local(call)
                .into_iter()
                .filter_map(|v| function.values[v as usize].name.clone()),
        );
        for name in names {
            let edges = function
                .edges
                .iter()
                .filter(|e| e.from == block && e.kind != EdgeKind::Exception)
                .map(|e| (e.from, e.to));
            events.entry(name).or_default().extend(edges);
        }
    }
}

/// The reads of `function` that a guard constrains. `local` gives, for a call, the positional
/// argument values its (local) callee validates.
#[must_use]
pub fn validated_reads(
    function: &FunctionIr,
    spec: &Spec,
    local: &dyn Fn(&CallIr) -> Vec<ValueId>,
) -> HashSet<ValueId> {
    let mut events = guard_events(function, spec, &|_, _| false);
    call_events(function, spec, local, &mut events);
    if events.is_empty() || events.len() * function.blocks.len() > MAX_WORK {
        return HashSet::new();
    }
    let mut by_name: HashMap<&str, Vec<ValueId>> = HashMap::new();
    for (id, value) in function.values.iter().enumerate() {
        if let (ValueKind::Use, Some(name)) = (value.kind, value.name.as_deref())
            && events.contains_key(name)
        {
            by_name
                .entry(name)
                .or_default()
                .push(u32::try_from(id).unwrap_or(u32::MAX));
        }
    }
    let none = HashSet::new();
    let mut clean = HashSet::new();
    for (name, reads) in by_name {
        let open = unvalidated(function, name, &events[name], &none);
        clean.extend(reads.into_iter().filter(|&id| {
            function.values[id as usize]
                .block
                .is_some_and(|block| !open[block as usize])
        }));
    }
    clean
}

/// Per parameter: true when every normal return of `function` passes a guard on it (a `raise`
/// leaving the function does not count as a return): the function denies bad values by raising.
///
/// Besides the inline guards, two events count here: a condition calling a project function
/// (`project` accepts the call) on the parameter, so `if not allowed(x): raise` is a denial of
/// `x` (an inline guard on an unknown predicate is not trusted, a function whose every normal
/// return is gated on it is), and a call that `local` says validates its argument, so a wrapper
/// around a validator is one too. An unconditional raise or a re-raise in a handler is no
/// condition over the parameter and validates nothing.
#[must_use]
pub fn validated_params(
    function: &FunctionIr,
    spec: &Spec,
    project: &dyn Fn(&CallIr) -> bool,
    local: &dyn Fn(&CallIr) -> Vec<ValueId>,
) -> Vec<bool> {
    let denial = |block: BlockId, expr: &GuardExpr| {
        let GuardExpr::Call { callee, method, .. } = expr else {
            return false;
        };
        function.calls.iter().any(|c| {
            c.block == Some(block)
                && c.method == *method
                && (c.callee == *callee || c.callee_path == *callee)
                && project(c)
        })
    };
    let mut events = guard_events(function, spec, &denial);
    call_events(function, spec, local, &mut events);
    let mut result = vec![false; function.params.len()];
    if events.is_empty() || events.len() * function.blocks.len() > MAX_WORK {
        return result;
    }
    let Some(exit) = function
        .blocks
        .iter()
        .position(|b| b.kind == BlockKind::Exit)
    else {
        return result;
    };
    let exit_id = u32::try_from(exit).unwrap_or(u32::MAX);
    let skip: HashSet<(BlockId, BlockId)> = function
        .raises
        .iter()
        .map(|&block| (block, exit_id))
        .collect();
    for (slot, param) in function.params.iter().enumerate() {
        if let Some(found) = events.get(&param.name) {
            result[slot] = !unvalidated(function, &param.name, found, &skip)[exit];
        }
    }
    result
}
