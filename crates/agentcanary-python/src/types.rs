//! The seam to an external type checker: qualified type and call-target names by byte range.
//!
//! The engine asks only when its own resolution (imports, factories) left a call unresolved. An
//! empty answer means unknown, never safe. The implementation (ty) lives in `agentcanary-types`.

/// Type facts of a scanned file, keyed by the path the engine registered and byte offsets.
pub trait TypeOracle: std::fmt::Debug + Send + Sync {
    /// Qualified class names (`module.Class`) of the expression at `start..end`: its own class
    /// first, then every base, breadth-first, without `builtins.object`. Empty when unknown.
    fn receiver_types(&self, path: &str, start: usize, end: usize) -> Vec<String>;

    /// Qualified names (`module.Class.method`, `module.function`) of every definition the name at
    /// `offset` resolves to; overloads give several. Empty when unresolved.
    fn call_targets(&self, path: &str, offset: usize) -> Vec<String>;
}

use crate::ir_lower::FileIr;
use agentcanary_core::model::{SourceId, Span};
use agentcanary_core::spec::{self, Spec};
use std::collections::HashMap;

/// Names the oracle's classes in the spec's vocabulary: `openai._client.OpenAI` is the spec's
/// `openai.OpenAI` (same class name, spec module a dot-prefix of the defining module).
#[derive(Debug, Default)]
struct SpecClasses(HashMap<String, Vec<String>>);

impl SpecClasses {
    fn of(spec: &Spec) -> SpecClasses {
        let names = spec
            .sinks
            .iter()
            .flat_map(|s| &s.call)
            .chain(spec.features.iter().flat_map(|f| &f.call))
            .chain(spec.sources.iter().flat_map(|s| &s.call))
            .chain(spec.types.iter().map(|t| &t.type_path))
            .chain(spec.adapter_paths.values().flatten());
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        for name in names {
            let segments: Vec<&str> = name.split('.').collect();
            for end in 2..=segments.len() {
                let path = segments[..end].join(".");
                let entry = map.entry(segments[end - 1].to_owned()).or_default();
                if !entry.contains(&path) {
                    entry.push(path);
                }
            }
        }
        SpecClasses(map)
    }

    /// Spec paths naming the qualified class `module.Class`.
    fn names<'a>(&'a self, qualified: &'a str) -> impl Iterator<Item = &'a String> + 'a {
        let (module, class) = qualified.rsplit_once('.').unwrap_or(("", qualified));
        self.0.get(class).into_iter().flatten().filter(move |path| {
            let spec_module = path.rsplit_once('.').map_or("", |(m, _)| m);
            module == spec_module
                || module
                    .strip_prefix(spec_module)
                    .is_some_and(|rest| rest.starts_with('.'))
        })
    }
}

/// What a call's `rest` must look like for some `{class}.{rest}` to pass `spec_knows`: a dotted
/// suffix of a sink, model-call source or adapter path, or ending in a model-call source entry.
#[derive(Debug)]
struct MethodNames {
    suffixes: std::collections::HashSet<String>,
    sources: Vec<String>,
}

impl MethodNames {
    fn of(spec: &Spec) -> MethodNames {
        let sources: Vec<String> = spec
            .sources
            .iter()
            .filter(|s| s.model_call)
            .flat_map(|s| s.call.iter().cloned())
            .collect();
        let suffixes = spec
            .sinks
            .iter()
            .flat_map(|s| &s.call)
            .chain(&sources)
            .chain(spec.adapter_paths.values().flatten())
            .flat_map(|name| {
                name.match_indices('.')
                    .map(|(i, _)| name[i + 1..].to_owned())
                    .collect::<Vec<_>>()
            })
            .collect();
        MethodNames { suffixes, sources }
    }

    /// False only when no `{class}.{rest}` can be a spec sink, model-call source or adapter path.
    fn may_know(&self, rest: &str) -> bool {
        self.suffixes.contains(rest) || self.sources.iter().any(|c| spec::boundary_suffix(rest, c))
    }
}

/// True when `name` is a spec sink, model-call source or adapter path.
fn spec_knows(spec: &Spec, name: &str) -> bool {
    spec.sink_of(name).is_some()
        || spec
            .sources
            .iter()
            .any(|s| s.model_call && s.call.iter().any(|c| spec::boundary_suffix(name, c)))
        || spec.adapter_paths.values().flatten().any(|p| p == name)
}

/// Fills the callee of calls the engine left unresolved when the oracle types a receiver (or a
/// prefix of the written path) as a spec class or a subclass of one. Unknown types change nothing,
/// so a ty-typed callee ranks with an import-resolved one and above the spec's name hints.
pub fn resolve_with_oracle(
    irs: &mut [FileIr],
    paths: &[&str],
    texts: &[&str],
    oracle: &dyn TypeOracle,
) {
    let spec = spec::python();
    let classes = SpecClasses::of(&spec);
    let last = MethodNames::of(&spec);
    let workers = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let per = irs.len().div_ceil(workers).max(1);
    std::thread::scope(|scope| {
        for (chunk_index, chunk) in irs.chunks_mut(per).enumerate() {
            let (spec, classes, last) = (&spec, &classes, &last);
            scope.spawn(move || {
                for (offset, ir) in chunk.iter_mut().enumerate() {
                    let index = chunk_index * per + offset;
                    if let (Some(path), Some(text)) = (paths.get(index), texts.get(index)) {
                        resolve_file(ir, path, text, oracle, spec, classes, last);
                    }
                }
            });
        }
    });
}

fn resolve_file(
    ir: &mut FileIr,
    path: &str,
    text: &str,
    oracle: &dyn TypeOracle,
    spec: &Spec,
    classes: &SpecClasses,
    last: &MethodNames,
) {
    for function in &mut ir.functions {
        for call in &mut function.calls {
            if call.callee.is_some() {
                continue;
            }
            // (receiver byte range, the rest of the call path after it), outermost root first.
            let mut candidates: Vec<(usize, usize, String)> = Vec::new();
            // shortcut: the written path is matched against the source text, so a callee split
            // over lines or with spaces around dots falls back to the receiver value alone.
            if let Some(written) = &call.callee_path
                && text
                    .get(call.span.start..)
                    .is_some_and(|t| t.starts_with(written.as_str()))
            {
                let segments: Vec<&str> = written.split('.').collect();
                for k in 1..segments.len() {
                    let len = segments[..k].join(".").len();
                    candidates.push((
                        call.span.start,
                        call.span.start + len,
                        segments[k..].join("."),
                    ));
                }
            } else if let (Some(receiver), Some(method)) = (call.receiver, &call.method) {
                let span = function.values[receiver as usize].span;
                candidates.push((span.start, span.end, method.clone()));
            }
            'found: for (start, end, rest) in candidates {
                // Typing the receiver is the costly part of ty: skip it when `spec_knows` would
                // reject `{class}.{rest}` whatever the class.
                if !last.may_know(&rest) {
                    continue;
                }
                for qualified in oracle.receiver_types(path, start, end) {
                    for class in classes.names(&qualified) {
                        let name = format!("{class}.{rest}");
                        if spec_knows(spec, &name) {
                            call.callee = Some(name);
                            break 'found;
                        }
                    }
                }
            }
        }
    }
}

/// Fills the callee of calls the engine left unresolved from the per-file typing of the facts
/// layer (`s = requests.Session()` then `s.get(url)` is `requests.Session.get`) when the spec
/// knows that method. Runs before the oracle, which is asked only for what typing left open.
pub fn resolve_with_typing<S: std::hash::BuildHasher>(
    irs: &mut [FileIr],
    sources: &[SourceId],
    typed: &HashMap<(SourceId, Span), String, S>,
) {
    let spec = spec::python();
    // The typed name must start at a library the spec names: model-call entries are suffixes
    // (`responses.create`), which would also match `unknown_pkg.OpenAI.responses.create`.
    let roots: std::collections::HashSet<&str> = spec
        .sinks
        .iter()
        .flat_map(|s| &s.call)
        .chain(spec.types.iter().flat_map(|t| &t.ctor))
        .chain(spec.adapter_paths.values().flatten())
        .filter_map(|name| name.split_once('.').map(|(root, _)| root))
        .collect();
    for (ir, source) in irs.iter_mut().zip(sources) {
        for call in ir.functions.iter_mut().flat_map(|f| &mut f.calls) {
            if call.callee.is_none()
                && let Some(name) = typed.get(&(*source, call.span))
                && call.callee_path.as_ref() != Some(name)
                && name
                    .split('.')
                    .next()
                    .is_some_and(|root| roots.contains(root))
                && spec_knows(&spec, name)
            {
                call.callee = Some(name.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::MethodNames;

    #[test]
    fn method_names_keep_spec_suffixes_and_drop_unknown_methods() {
        let names = MethodNames::of(&agentcanary_core::spec::python());
        assert!(names.may_know("chat.completions.create"));
        assert!(names.may_know("completions.create"));
        assert!(!names.may_know("frobnicate_widgets"));
    }
}
