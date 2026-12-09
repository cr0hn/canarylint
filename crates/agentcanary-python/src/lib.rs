//! Python parsing and raw fact extraction for the `agentcanary` analyzer.
//!
//! This crate turns Python source text into raw facts: a parsed AST with
//! byte-accurate spans, resolved import bindings, collected call sites and
//! function signatures, and the v2 per-call engine with IR origins, one
//! scope per function plus one synthetic `<module>` scope per file. It
//! knows nothing about frameworks; adapters live in `agentcanary-frameworks`.

mod const_params;
mod const_sets;
mod credential_shape;
mod dispatch;
pub mod engine;
mod facts;
pub mod flow;
pub mod graph_engine;
mod instances;
mod loops;
pub mod module;
pub mod module_resolver;
pub mod resolve;
pub mod semantic;
pub mod source;
pub mod summaries;
pub mod types;
pub(crate) mod walk;

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests;

use std::fmt;

use agentcanary_core::model::Span;

pub use crate::module::{CallSite, FunctionInfo, Module};
pub use crate::source::SourceManager;

pub use crate::engine::{
    ArgInfo, AttributeAssignment, CallId, CallInfo, Engine, Function, FunctionId,
    HardcodedCredential, MODULE_FUNCTION_NAME, Parameter, ReturnInfo, SyntaxIssue,
};

/// Maps `f` over `items` on worker threads (16 MiB stacks for deep trees); results in input
/// order. A worker panic is resumed on the caller.
pub fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(items.len());
    let run = |out: &mut Vec<(usize, R)>| loop {
        let i = next.fetch_add(1, Ordering::Relaxed);
        let Some(item) = items.get(i) else { break };
        out.push((i, f(item)));
    };
    let mut done: Vec<(usize, R)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .filter_map(|_| {
                std::thread::Builder::new()
                    .stack_size(16 * 1024 * 1024)
                    .spawn_scoped(scope, || {
                        let mut out = Vec::new();
                        run(&mut out);
                        out
                    })
                    .ok()
            })
            .collect();
        // Whatever no worker took (none could be spawned) runs here.
        let mut done = Vec::new();
        run(&mut done);
        for handle in handles {
            done.extend(
                handle
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            );
        }
        done
    });
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, r)| r).collect()
}

/// Result of static call-target resolution: the qualified name, or `None`
/// when the target is shadowed or dynamic.
pub type Resolved = Option<String>;

/// A binding entry for one local name: what it refers to, where in the
/// source the binding happens, and the scope it is visible in. Positions
/// make lexical scoping decidable: a use site only sees bindings that
/// happen textually before it inside their scope, and a re-binding
/// (shadowing) takes over from its position onward.
#[derive(Debug, Clone)]
pub struct Binding {
    /// Half-open byte range of the binding (the import alias or the bound
    /// target name).
    pub at: Span,
    /// Qualified name the local name resolves to, when statically known.
    /// `None` means the name is rebinding to a value that cannot be resolved
    /// statically, which shadows any earlier import binding.
    pub qualified: Option<String>,
    /// End of the scope the binding is visible in (`None` for module scope).
    pub scope_end: Option<usize>,
}

/// One import binding, kept for reporting.
#[derive(Debug, Clone)]
pub struct ImportBinding {
    /// Name visible in the module's namespace.
    pub local: String,
    /// Qualified name it resolves to.
    pub qualified: String,
}

/// Binding facts used by [`resolve::resolve_call_target`], built by
/// [`Module::from_parts`] from the module's statements in source order.
#[derive(Debug, Clone, Default)]
pub struct ImportTable {
    /// Per local name, bindings ordered by source position.
    timeline: std::collections::HashMap<String, Vec<Binding>>,
    /// Import bindings in source order, for inspection and tests.
    bindings: Vec<ImportBinding>,
}

impl ImportTable {
    /// Records a binding of `local` at `at`, visible up to `scope_end`
    /// (`None` for module scope). For imports this carries the qualified
    /// name; a rebinding to a statically opaque value records `None`, which
    /// shadows any earlier binding from that position onward.
    pub fn record(
        &mut self,
        local: &str,
        at: Span,
        qualified: Option<String>,
        scope_end: Option<usize>,
    ) {
        self.timeline
            .entry(local.to_owned())
            .or_default()
            .push(Binding {
                at,
                qualified,
                scope_end,
            });
    }

    /// Registers an import binding for inspection (does not affect lookup).
    #[must_use]
    pub fn bindings(&self) -> &[ImportBinding] {
        &self.bindings
    }

    /// Resolves `root` at byte offset `at`: the latest visible binding of
    /// `root`. `None` when the name is unbound there, shadowed, or bound
    /// only later in the source (use-before-binding).
    #[must_use]
    pub fn binding_at(&self, root: &str, at: usize) -> Option<&str> {
        let timeline = self.timeline.get(root)?;
        let mut resolved = None;
        for binding in timeline {
            if binding.at.start >= at {
                break;
            }
            if binding.scope_end.is_some_and(|scope_end| at >= scope_end) {
                continue;
            }
            resolved = binding.qualified.as_deref();
        }
        resolved
    }

    /// Like [`ImportTable::binding_anywhere`] but distinguishing three root
    /// states: `None` when the root is unbound at `at`, `Some(None)` when
    /// it is bound to a statically opaque value, and
    /// `Some(Some(qualified))` for an import binding or re-export chain.
    #[must_use]
    pub fn binding_target_at(&self, root: &str, at: usize) -> Option<Option<&str>> {
        let timeline = self.timeline.get(root)?;
        let mut resolved: Option<&str> = None;
        let mut bound = false;
        for binding in timeline {
            if binding.at.start >= at {
                break;
            }
            if binding.scope_end.is_some_and(|scope_end| at >= scope_end) {
                continue;
            }
            bound = true;
            resolved = binding.qualified.as_deref();
        }
        bound.then_some(resolved)
    }

    /// Like [`ImportTable::binding_at`] but ignores positions and scopes;
    /// the last positioned binding with a target wins. Used to follow
    /// re-export chains to their source name.
    #[must_use]
    pub fn binding_anywhere(&self, root: &str) -> Option<&str> {
        let timeline = self.timeline.get(root)?;
        timeline
            .iter()
            .filter_map(|binding| binding.qualified.as_deref())
            .next_back()
    }
}

/// Error payload for files that fail to parse. The AST is still usable for
/// recovery-based analysis; this type only carries the error messages and
/// their byte ranges.
#[derive(Debug)]
pub struct ParseErrors {
    /// Every syntax error, in source order.
    pub errors: Vec<SyntaxError>,
}

impl fmt::Display for ParseErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, error) in self.errors.iter().enumerate() {
            if index > 0 {
                writeln!(f)?;
            }
            write!(f, "{error}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ParseErrors {}

/// One syntax error: its message, its byte range and the file it came from.
#[derive(Debug, Clone)]
pub struct SyntaxError {
    /// Human-readable parser message.
    pub message: String,
    /// Half-open byte offsets into the source text.
    pub range: Span,
    /// Path of the parsed file, for diagnostics.
    pub path: String,
}

impl fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.path, self.range, self.message)
    }
}

/// Result of parsing one file: a fully usable [`Module`], or the module
/// together with its syntax errors. Parsing recovers instead of failing, so
/// `Errors` still carries a complete module for best-effort analysis.
#[derive(Debug)]
pub enum ParsedFile {
    /// The file parsed cleanly.
    Ok(Module),
    /// The file has syntax errors; the module is still usable.
    Errors(Box<ParseErrors>, Module),
}
pub mod control_flow;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod graph_engine_tests;
pub mod ir_lower;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod ir_lower_tests;
pub mod validation;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod validation_tests;
