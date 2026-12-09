//! Interprocedural constant parameters (false positives on helpers like
//! `delete(table, ..)` that every caller passes `"documents"`).
//!
//! A parameter of an ordinary function is not user input when every call site in the scanned
//! code binds it to a literal or a module constant. Tool functions, decorated functions (routes,
//! tools: something outside the scan calls them) and functions with no call site keep their
//! parameter origins.
//!
//! Call sites are the calls the engine resolved to the function, plus, for a method, every
//! unresolved `x.m(..)` call whose arguments fit the method's signature (the receiver's type is
//! not tracked, so a same-named method elsewhere adds sites: it can only make a parameter
//! non-constant, never constant).
//!
//! shortcut: a function reached only through a callback, `getattr` or another module outside the
//! scan looks constant; upgrade by treating a function whose name is read other than as a callee
//! as an entry point.

use std::collections::{HashMap, HashSet};

use crate::ir_lower::{CallIr, FileIr, FunctionIr, ParamKind, ScopeKindIr, ValueId, ValueKind};

/// (file, function, parameter) indexes.
pub type ParamKey = (usize, usize, usize);

/// Resolves a call (in file `.0`) to the (file, function) it runs.
type Resolve<'a> = &'a dyn Fn(usize, &CallIr) -> Option<(usize, usize)>;

/// One call: file, caller function, call index.
type Site = (usize, usize, usize);

/// The constant parameters. `target_of` resolves a call to its callee; `is_entry` marks the
/// functions that something outside the scan calls (tools).
pub fn constant_params(
    files: &[&FileIr],
    target_of: Resolve<'_>,
    is_entry: &dyn Fn(usize, usize) -> bool,
) -> HashSet<ParamKey> {
    let mut resolved: HashMap<(usize, usize), Vec<Site>> = HashMap::new();
    let mut by_method: HashMap<&str, Vec<Site>> = HashMap::new();
    for (f, file) in files.iter().enumerate() {
        for (g, function) in file.functions.iter().enumerate() {
            for (c, call) in function.calls.iter().enumerate() {
                if let Some((tf, tl)) = target_of(f, call) {
                    resolved.entry((tf, tl)).or_default().push((f, g, c));
                } else if let Some(method) = call.method.as_deref() {
                    by_method.entry(method).or_default().push((f, g, c));
                }
            }
        }
    }
    let mut out = HashSet::new();
    for (f, file) in files.iter().enumerate() {
        for (l, function) in file.functions.iter().enumerate() {
            let is_method = function
                .parent
                .is_some_and(|p| file.functions[p].kind == ScopeKindIr::Class);
            if function.kind != ScopeKindIr::Function
                || function.decorated
                || is_entry(f, l)
                || function.name.starts_with("__")
            {
                continue;
            }
            let mut sites: Vec<Site> = resolved.get(&(f, l)).cloned().unwrap_or_default();
            if is_method && let Some(named) = by_method.get(function.name.as_str()) {
                sites.extend(named.iter().filter(|&&(sf, sg, sc)| {
                    fits(function, is_method, &files[sf].functions[sg].calls[sc])
                }));
            }
            if sites.is_empty() {
                continue;
            }
            'param: for (p, param) in function.params.iter().enumerate() {
                if !matches!(param.kind, ParamKind::Positional | ParamKind::KeywordOnly)
                    || (is_method && p == 0)
                {
                    continue;
                }
                for &(sf, sg, sc) in &sites {
                    let caller = &files[sf].functions[sg];
                    let call = &caller.calls[sc];
                    if call.args.iter().any(|a| a.unpack) {
                        continue 'param;
                    }
                    let shift = i32::from(is_method && call.receiver.is_some());
                    let bound = call.args.iter().find(|arg| match &arg.keyword {
                        Some(name) => *name == param.name,
                        None => param.kind == ParamKind::Positional && param.pos == arg.pos + shift,
                    });
                    if let Some(arg) = bound
                        && !is_const(files[sf], caller, arg.value, &mut HashSet::new())
                    {
                        continue 'param;
                    }
                }
                out.insert((f, l, p));
            }
        }
    }
    out
}

/// True when a call `x.m(..)` could be a call of `function` by its arguments alone.
fn fits(function: &FunctionIr, is_method: bool, call: &CallIr) -> bool {
    let skip = usize::from(is_method);
    let params = &function.params[skip.min(function.params.len())..];
    let has = |kind| params.iter().any(|p| p.kind == kind);
    let positional = params
        .iter()
        .filter(|p| p.kind == ParamKind::Positional)
        .count();
    let given = call
        .args
        .iter()
        .filter(|a| !a.unpack && a.keyword.is_none())
        .count();
    if given > positional && !has(ParamKind::VarArgs) {
        return false;
    }
    let named = |name: &str| {
        params.iter().any(|p| {
            p.name == name && matches!(p.kind, ParamKind::Positional | ParamKind::KeywordOnly)
        })
    };
    if call
        .args
        .iter()
        .any(|a| a.keyword.as_deref().is_some_and(|k| !named(k)))
        && !has(ParamKind::VarKwargs)
    {
        return false;
    }
    if call.args.iter().any(|a| a.unpack) {
        return true;
    }
    // Every parameter without a default must be bound.
    params.iter().all(|p| {
        p.has_default
            || !matches!(p.kind, ParamKind::Positional | ParamKind::KeywordOnly)
            || call.args.iter().any(|a| match &a.keyword {
                Some(k) => *k == p.name,
                None => {
                    p.kind == ParamKind::Positional
                        && usize::try_from(p.pos).is_ok_and(|pos| pos < given + skip)
                }
            })
    })
}

/// A literal, a composition of constants, or a name every definition of which is one (local
/// flows, else the module scope's bindings of the name).
fn is_const(
    file: &FileIr,
    function: &FunctionIr,
    value: ValueId,
    seen: &mut HashSet<(usize, usize, ValueId)>,
) -> bool {
    if !seen.insert((function.span.start, function.span.end, value)) {
        return true;
    }
    let v = &function.values[value as usize];
    let preds: Vec<ValueId> = function
        .flows
        .iter()
        .filter(|&&(_, to)| to == value)
        .map(|&(from, _)| from)
        .collect();
    match v.kind {
        ValueKind::Const => true,
        ValueKind::Param | ValueKind::CallResult => false,
        ValueKind::Expr if preds.is_empty() => v.composed,
        _ if !preds.is_empty() => preds.iter().all(|&p| is_const(file, function, p, seen)),
        ValueKind::Use => {
            let (Some(name), Some(module)) = (v.name.as_deref(), file.functions.first()) else {
                return false;
            };
            if function.kind == ScopeKindIr::Module || name.contains('.') {
                return false;
            }
            let defs: Vec<ValueId> = module
                .values
                .iter()
                .enumerate()
                .filter(|(_, m)| m.kind == ValueKind::Binding && m.name.as_deref() == Some(name))
                .map(|(i, _)| u32::try_from(i).unwrap_or(u32::MAX))
                .collect();
            !defs.is_empty() && defs.iter().all(|&d| is_const(file, module, d, seen))
        }
        _ => false,
    }
}
