//! The graph engine, in shadow mode (engine-architecture.md step 13).
//!
//! Loads every file's [`FileIr`] into one in-memory dataflow graph (one node per IR value, single
//! thread, file order), applies the embedded spec (sources, sinks with `arg`/`when`, sanitizers,
//! propagators), runs the origin fixpoint along its edges, and returns one [`CallRow`] per call:
//! the shape the adapters read from the old engine (`CallInfo`: callee, arguments with their
//! [`OriginSet`], result origin, spans).
//!
//! Spec application happens while the graph is built:
//!
//! - a source seeds the value of a call result (or a parameter) that starts an origin;
//! - a sink call selects its arguments in its row;
//! - a sanitizer's result never carries origins;
//! - a propagator becomes flow edges from its `from` inputs to the call result.
//!
//! Origin bits live beside the graph (one `OriginSet` per value node). The graph is plain vectors,
//! not the Grafeo store: no rule queries it (Cypher rules read the CLI facts graph), and on a
//! large project the store cost seconds and hundreds of MB.
//!
//! shortcut: a sanitizer clears every origin whatever its `clears` kinds (as the old engine
//! does; a per-sink-kind mask needs bits per kind). `head: true` is not applied to sink
//! arguments. Sinks match the resolved callee and unambiguous method names only (no producer
//! type tracking), so a method on a constructed object (`conn.cursor().execute`) is found only
//! when its name is unambiguous. Returns, attribute assignments and secrets stay with the old
//! engine; only call-argument origins are replaced.

use std::collections::{HashMap, HashSet, VecDeque};

use agentcanary_core::diagnostic::Confidence;
use agentcanary_core::graph::NodeIdx;
use agentcanary_core::ir::{FlowKind, LoopBound, Origin, OriginSet, Sink};
use agentcanary_core::model::{SourceId, Span};
use agentcanary_core::spec::{self, KwValue, SinkRule, Spec};

use crate::credential_shape::{has_provider_prefix, is_secret_shaped_name};
use crate::flow;
use crate::ir_lower::{
    ArgIr, CallIr, Export, FileIr, FunctionIr, ParamKind, ScopeKindIr, Template, ValueId,
    ValueKind, dict_sources,
};
use crate::module::Module;
use crate::module_resolver::ModuleResolver;
use crate::summaries::{self, CallSite, FnFacts, RefSite};
use ruff_python_ast::{Expr, ExprContext};
use ruff_text_size::Ranged;
use std::ops::ControlFlow;

/// One file to load: its lowered form, display path and text.
#[derive(Clone, Copy, Debug)]
pub struct GraphFile<'a> {
    /// The lowered file.
    pub ir: &'a FileIr,
    /// Display path.
    pub path: &'a str,
    /// Source text (literal keyword values and locations).
    pub text: &'a str,
    /// The parsed file (template dictionaries are checked for mutation on its AST).
    pub module: &'a Module,
}

/// Facts the framework adapters decided, keyed by source and span.
#[derive(Clone, Debug, Default)]
pub struct Marks {
    /// Origin of the result of the call at this span.
    pub call_origins: HashMap<(SourceId, Span), Origin>,
    /// Definition spans of functions marked as tools.
    pub tool_functions: HashSet<(SourceId, Span)>,
    /// Definition spans of HTTP route handlers.
    pub http_handlers: HashSet<(SourceId, Span)>,
    /// Qualified callee of a call the per-file typing resolved (`chain = LLMChain(..)` then
    /// `chain.predict(..)`) where the import-only lowering found none.
    pub typed_callees: HashMap<(SourceId, Span), String>,
}

/// One argument of a call row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArgRow {
    /// Keyword name, `None` for a positional argument.
    pub name: Option<String>,
    /// Positional index, -1 for a keyword argument.
    pub pos: i32,
    /// Byte range of the argument expression.
    pub span: Span,
    /// Origins that reach the argument.
    pub origins: OriginSet,
    /// True when the spec's `arg`/`when` select this argument of a sink call.
    pub sink_arg: bool,
    /// True for the receiver of a method call, selected by `arg: { receiver: true }`.
    pub receiver: bool,
    /// How the value travels from its origin to this argument.
    pub flow: FlowKind,
}

/// One call, in the shape the adapters read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallRow {
    /// File of the call.
    pub source: SourceId,
    /// Byte range of the call expression.
    pub span: Span,
    /// Resolved callee, or the written path of an unbound name (`open`).
    pub callee: Option<String>,
    /// Loop context.
    pub in_loop: LoopBound,
    /// The sink kind the spec assigns to the call.
    pub sink: Option<Sink>,
    /// Arguments in source order (positional first).
    pub args: Vec<ArgRow>,
    /// Origins of the call result.
    pub result: OriginSet,
    /// Confidence of the sink hint that classified this unresolved call (`spec: hints`).
    pub sink_hint: Option<Confidence>,
    /// Written path of an unresolved call the spec's source hints made a model call.
    pub source_hint: Option<String>,
}

/// The rows of every call of every file.
#[derive(Debug, Default)]
pub struct GraphRows {
    rows: Vec<CallRow>,
    by_span: HashMap<(SourceId, Span), usize>,
    /// Origins of each `return <expr>` value, by the expression's span.
    returns: HashMap<(SourceId, Span), (OriginSet, FlowKind)>,
    /// Statement spans of `name = <secret>` per function (source, function span).
    secrets: HashMap<(SourceId, Span), Vec<Span>>,
    /// Origins of the value assigned to a dotted target, by (statement span, target text).
    attributes: HashMap<(SourceId, Span, String), OriginSet>,
    /// Non-empty origins of every value, by its expression span (`validate_expression`).
    values: HashMap<(SourceId, Span), OriginSet>,
    /// Argument spans of calls whose result is fully described by the graph (a network call,
    /// whose response is external content whatever the URL was, or a call into a project
    /// function, whose summary says what its arguments contribute).
    closed_args: HashMap<SourceId, Vec<Span>>,
    /// Calls into a project function that denies one of the passed arguments by raising (its
    /// validator summary guards the parameter the argument binds).
    validator_calls: HashSet<(SourceId, Span)>,
    /// Calls inside a tool function whose callee is picked at run time and was not resolved.
    pub unresolved_tool_dispatch: Vec<(SourceId, Span)>,
    /// Functions (by definition span) that a call passing model output to a method picked at
    /// run time may reach: the frameworks mark them as tools and solve again.
    pub model_dispatch_targets: Vec<(SourceId, Span)>,
    /// Nodes in the graph (diagnostics).
    pub nodes: usize,
}

/// Value nodes the facts read after the fixpoint.
#[derive(Default)]
struct FactNodes {
    /// Source, expression span, value node, (global function, value id) for the flow kind.
    returns: Vec<(SourceId, Span, NodeIdx, (usize, ValueId))>,
    assigns: Vec<(SourceId, Span, Span, NodeIdx)>,
    attributes: Vec<(SourceId, Span, String, NodeIdx)>,
    values: Vec<(SourceId, Span, NodeIdx)>,
}

impl GraphRows {
    /// The row of the call at `span` in `source`.
    #[must_use]
    pub fn call(&self, source: SourceId, span: Span) -> Option<&CallRow> {
        self.by_span
            .get(&(source, span))
            .and_then(|&i| self.rows.get(i))
    }

    /// Origins of the values whose expression covers exactly `span`; empty when untracked.
    #[must_use]
    pub fn value_origins(&self, source: SourceId, span: Span) -> OriginSet {
        self.values
            .get(&(source, span))
            .copied()
            .unwrap_or_else(OriginSet::empty)
    }

    /// True when `span` lies inside an argument of a call whose result the graph already
    /// accounts for, so a leaf-by-leaf walk must not credit it with the argument's origins.
    #[must_use]
    pub fn inside_closed_call_arg(&self, source: SourceId, span: Span) -> bool {
        self.closed_args.get(&source).is_some_and(|args| {
            args.iter()
                .any(|a| a.start <= span.start && span.end <= a.end)
        })
    }

    /// Origins of the returned expression at `span` (`None` when no `return` has it).
    #[must_use]
    pub fn return_origins(&self, source: SourceId, span: Span) -> Option<(OriginSet, FlowKind)> {
        self.returns.get(&(source, span)).copied()
    }

    /// True when the call at `span` passes an argument to a project function that denies it by
    /// raising (a validator).
    #[must_use]
    pub fn is_validator_call(&self, source: SourceId, span: Span) -> bool {
        self.validator_calls.contains(&(source, span))
    }

    /// Statement spans of `name = <secret read>` in the function defined at `function`.
    #[must_use]
    pub fn secret_assignments(&self, source: SourceId, function: Span) -> &[Span] {
        self.secrets
            .get(&(source, function))
            .map_or(&[], Vec::as_slice)
    }

    /// Origins of the value assigned to `target` (`a.b`) by the statement at `statement`.
    #[must_use]
    pub fn attribute_origins(
        &self,
        source: SourceId,
        statement: Span,
        target: &str,
    ) -> Option<OriginSet> {
        self.attributes
            .get(&(source, statement, target.to_owned()))
            .copied()
    }

    /// Every row, files in load order, calls in lowering order.
    #[must_use]
    pub fn rows(&self) -> &[CallRow] {
        &self.rows
    }
}

/// What the spec says about one call.
struct CallPlan<'s> {
    effective: Option<String>,
    sink: Option<SinkPlan>,
    sanitizer: Option<(&'s str, Vec<String>)>,
    /// The result hides a secret (masking name): only the secret origin stops here.
    masks: bool,
    propagators: Vec<&'s spec::PropagatorSpec>,
    seed: Option<(Origin, String)>,
    /// Written path when `seed` came from a name hint.
    source_hint: Option<String>,
    tool_call: bool,
}

struct SinkPlan {
    kind: Sink,
    /// Set when a name hint classified the call: the hint's confidence.
    hint: Option<Confidence>,
    /// Per argument of the call: selected by `arg`/`when`.
    selected: Vec<bool>,
    /// The method receiver is a selected argument too (`arg: { receiver: true }`).
    receiver: bool,
}

/// Where a function's nodes start and its call nodes, for the summary edges.
struct FnMeta {
    first_value: u32,
}

/// The engine's dataflow graph: one node per IR value, and the edges the fixpoint walks.
/// Plain vectors: nothing queries it, so it carries no labels or properties.
#[derive(Debug, Default)]
struct FlowGraph {
    nodes: u32,
    /// `FLOWS_TO` and summary edges that carry every origin bit.
    flows: Vec<(NodeIdx, NodeIdx)>,
    /// Summary edges through a callee that derives its result (drop the secret bit).
    derived: Vec<(NodeIdx, NodeIdx)>,
}

impl FlowGraph {
    fn add_node(&mut self) -> NodeIdx {
        self.nodes += 1;
        NodeIdx(self.nodes - 1)
    }

    fn flow(&mut self, from: NodeIdx, to: NodeIdx) {
        self.flows.push((from, to));
    }

    /// Outgoing edges per node in compressed form: `(offsets, (target, derived))`.
    fn adjacency(&self) -> (Vec<u32>, Vec<(NodeIdx, bool)>) {
        let mut offsets = vec![0u32; self.nodes as usize + 1];
        let edges = || {
            self.flows
                .iter()
                .map(|&(a, b)| (a, b, false))
                .chain(self.derived.iter().map(|&(a, b)| (a, b, true)))
        };
        for (from, _, _) in edges() {
            offsets[from.0 as usize + 1] += 1;
        }
        for i in 1..offsets.len() {
            offsets[i] += offsets[i - 1];
        }
        let mut fill = offsets.clone();
        let mut targets = vec![(NodeIdx(0), false); edges().count()];
        for (from, to, derived) in edges() {
            let slot = &mut fill[from.0 as usize];
            targets[*slot as usize] = (to, derived);
            *slot += 1;
        }
        (offsets, targets)
    }
}

/// A call waiting for the fixpoint.
struct Pending {
    /// Global function index and the value of each argument, for the flow kinds.
    arg_values: Vec<(usize, ValueId)>,
    row: CallRow,
    arg_nodes: Vec<NodeIdx>,
    result_node: NodeIdx,
    tool_call: bool,
    /// See `GraphRows::closed_args`.
    closed: bool,
}

/// Loads, applies the spec and solves.
///
/// # Errors
/// A backend failure of the graph layer.
#[allow(clippy::too_many_lines)] // one pass: nodes, labels and edges share the per-function ids
pub fn analyze(files: &[GraphFile<'_>], marks: &Marks) -> GraphRows {
    let t_collect = std::time::Instant::now();
    let spec = spec::python();
    let tools = tool_paths(files, marks);
    let mut graph = FlowGraph::default();
    let mut seeds: Vec<(NodeIdx, OriginSet)> = Vec::new();
    let mut sanitized: HashSet<NodeIdx> = HashSet::new();
    let mut masked: HashSet<NodeIdx> = HashSet::new();
    let mut pending: Vec<Pending> = Vec::new();
    let mut fact_nodes = FactNodes::default();
    let mut unresolved_tool_dispatch: Vec<(SourceId, Span)> = Vec::new();

    // Summary inputs and the nodes the second pass wires, per function in load order.
    let mut facts: Vec<FnFacts> = Vec::new();
    let mut metas: Vec<FnMeta> = Vec::new();
    // Global function ids: the files' functions in load order. Cross-file calls resolve through
    // the module resolver, so summaries run over the whole program's call graph.
    let mut bases = Vec::with_capacity(files.len());
    let mut total = 0;
    for file in files {
        bases.push(total);
        total += file.ir.functions.len();
    }
    let resolver = ModuleResolver::new(&files.iter().map(|f| (f.path, f.ir)).collect::<Vec<_>>());
    // `Class.method` of an imported class that is a `@classmethod`: the class binds `cls`.
    let bound_through_class = |file_idx: usize, callee: Option<&str>| -> bool {
        callee
            .and_then(|q| resolver.resolve_bound(file_idx, q))
            .is_some_and(|(_, _, bound)| bound)
    };
    let direct = |file_idx: usize, call: &CallIr| -> Option<(usize, usize)> {
        call.target
            .and_then(|t| local_function(files[file_idx].ir, t))
            .map(|local| (file_idx, local))
            .or_else(|| {
                let (other, span) = resolver.resolve(file_idx, call.callee.as_deref()?)?;
                Some((other, local_function(files[other].ir, span)?))
            })
    };
    // Project methods called on an instance (`T().run(x)`, `self.helper.run(x)`, a base class's
    // method through `self`): resolved once, keyed by call span.
    let instance_calls = crate::instances::resolve(
        &files.iter().map(|f| f.ir).collect::<Vec<_>>(),
        &resolver,
        &|file_idx, call| direct(file_idx, call).is_some() || call.callee.is_some(),
    );
    // Every callee a call may run: one, or each class a returned receiver may hold.
    let candidates_of = |file_idx: usize, call: &CallIr| -> Vec<(usize, usize)> {
        direct(file_idx, call).map_or_else(
            || {
                instance_calls
                    .get(&(file_idx, call.span))
                    .cloned()
                    .unwrap_or_default()
            },
            |t| vec![t],
        )
    };
    // The callee when it is the only candidate.
    let target_of = |file_idx: usize, call: &CallIr| -> Option<(usize, usize)> {
        match candidates_of(file_idx, call)[..] {
            [one] => Some(one),
            _ => None,
        }
    };
    // The callee's `self` is bound by the receiver: a `self.m(..)` or an instance call.
    let binds_receiver = |file_idx: usize, call: &CallIr| -> bool {
        call.receiver.is_some()
            && (call.target.is_some() || instance_calls.contains_key(&(file_idx, call.span)))
            || bound_through_class(file_idx, call.callee.as_deref())
    };
    // The argument values of `call` its callee validates, per the `guarded` flags.
    let guarded_args = |guarded: &[Vec<bool>], file_idx: usize, call: &CallIr| -> Vec<ValueId> {
        let Some((callee_file, local)) = target_of(file_idx, call) else {
            return Vec::new();
        };
        let Some(flags) = guarded.get(bases[callee_file] + local) else {
            return Vec::new();
        };
        bind_args(
            call,
            &files[callee_file].ir.functions[local],
            binds_receiver(file_idx, call),
        )
        .into_iter()
        .filter(|(_, param)| param.is_some_and(|p| flags.get(p) == Some(&true)))
        .map(|(value, _)| value)
        .collect()
    };
    // Sanitizer-by-validation: per function (global index), which parameters it guards on every
    // normal return (denies by raising), so `check(x)` validates `x` for the caller's later reads.
    // Flags only turn on, so a wrapper around a validator, across files or in a recursive
    // component, is reached by iterating to a fixpoint (bounded like the summaries).
    let functions: Vec<(usize, usize)> = files
        .iter()
        .enumerate()
        .flat_map(|(f, file)| (0..file.ir.functions.len()).map(move |local| (f, local)))
        .collect();
    let mut guarded: Vec<Vec<bool>> = Vec::new();
    for _ in 0..=crate::summaries::MAX_ROUNDS {
        let fresh: Vec<Vec<bool>> = functions
            .iter()
            .map(|&(file_idx, local)| {
                crate::validation::validated_params(
                    &files[file_idx].ir.functions[local],
                    &spec,
                    &|call| target_of(file_idx, call).is_some(),
                    &|call| guarded_args(&guarded, file_idx, call),
                )
            })
            .collect();
        if fresh == guarded {
            break;
        }
        guarded = fresh;
    }
    let validator_calls: HashSet<(SourceId, Span)> = functions
        .iter()
        .flat_map(|&(file_idx, local)| {
            let guarded = &guarded;
            files[file_idx].ir.functions[local]
                .calls
                .iter()
                .filter(move |call| !guarded_args(guarded, file_idx, call).is_empty())
                .map(move |call| (files[file_idx].ir.source, call.span))
        })
        .collect();
    // Parameters every in-scan call site binds to a constant are not user input.
    let constant_params = crate::const_params::constant_params(
        &files.iter().map(|f| f.ir).collect::<Vec<_>>(),
        &target_of,
        &|file_idx, local| {
            let f = &files[file_idx];
            marks
                .tool_functions
                .contains(&(f.ir.source, f.ir.functions[local].span))
        },
    );
    for (file_idx, file) in files.iter().enumerate() {
        let source = file.ir.source;
        // Module-scope bindings by name, in source order (the globals a function reads).
        let mut module_binds: HashMap<&str, Vec<(usize, ValueId)>> = HashMap::new();
        if let Some(module) = file.ir.functions.first() {
            for (id, value) in module.values.iter().enumerate() {
                if let (ValueKind::Binding, Some(name)) = (value.kind, value.name.as_deref())
                    && !name.contains('.')
                {
                    let id = u32::try_from(id).unwrap_or(u32::MAX);
                    module_binds
                        .entry(name)
                        .or_default()
                        .push((value.span.start, id));
                }
            }
            for binds in module_binds.values_mut() {
                binds.sort_unstable();
            }
        }
        let file_metas_start = metas.len();
        for (function_index, function) in file.ir.functions.iter().enumerate() {
            let file_metas = &metas[file_metas_start..];
            let plans: Vec<CallPlan> = function
                .calls
                .iter()
                .map(|call| plan_call(&spec, call, function, file.text, source, &tools, marks))
                .collect();
            let is_tool = marks.tool_functions.contains(&(source, function.span));
            let is_http = marks.http_handlers.contains(&(source, function.span));
            if is_tool {
                unresolved_tool_dispatch.extend(
                    function
                        .unresolved_dispatch
                        .iter()
                        .map(|&span| (source, span)),
                );
            }
            let mut fn_facts = FnFacts {
                adj: vec![Vec::new(); function.values.len()],
                blocked: vec![false; function.values.len()],
                params: function.params.iter().map(|p| p.value).collect(),
                returns: function.returns.clone(),
                varargs: function
                    .params
                    .iter()
                    .position(|p| p.kind == ParamKind::VarArgs),
                positional: positional_params(function),
                ..FnFacts::default()
            };
            // Values: seeds first, so each node gets its labels at creation.
            let mut value_seed: HashMap<ValueId, (Origin, String)> = HashMap::new();
            let mut preds: Vec<Vec<ValueId>> = vec![Vec::new(); function.values.len()];
            for &(from, to) in &function.flows {
                preds[to as usize].push(from);
            }
            let mut environ = vec![false; function.values.len()];
            for (id, value) in function.values.iter().enumerate() {
                // A string literal with a model-provider key prefix (the AGL201 shape) is a
                // credential wherever it is written.
                if value.kind == ValueKind::Const
                    && file
                        .text
                        .get(value.span.start..value.span.end)
                        .and_then(|t| t.strip_prefix(['"', '\'']))
                        .map(|t| t.trim_end_matches(['"', '\'']))
                        .is_some_and(has_provider_prefix)
                {
                    value_seed.insert(
                        u32::try_from(id).unwrap_or(u32::MAX),
                        (Origin::Secret, "literal".to_owned()),
                    );
                }
                // `os.environ` read through the standard library, not through a local `os`.
                if value.kind == ValueKind::Use
                    && value.name.as_deref() == Some("os.environ")
                    && preds[id].iter().all(|&root| {
                        preds[root as usize].is_empty()
                            && function.values[root as usize].name.as_deref() == Some("os")
                    })
                {
                    value_seed.insert(
                        u32::try_from(id).unwrap_or(u32::MAX),
                        (Origin::Secret, "secret-read".to_owned()),
                    );
                    environ[id] = true;
                }
            }
            // A subscript of the environment (also through an alias) is a secret only for a
            // secret-shaped literal key.
            let mut gated: HashSet<(ValueId, ValueId)> = HashSet::new();
            if environ.iter().any(|&e| e) {
                loop {
                    let mut changed = false;
                    for (id, value) in function.values.iter().enumerate() {
                        if !environ[id]
                            && (value.kind != ValueKind::Expr || value.merge)
                            && !preds[id].is_empty()
                            // Any environment branch: `os.environ if env is None else env`.
                            && preds[id].iter().any(|&p| environ[p as usize])
                        {
                            environ[id] = true;
                            changed = true;
                        }
                    }
                    // A copy of the environment (`dict(os.environ)`) is still the environment.
                    for call in &function.calls {
                        if matches!(
                            call.callee_path.as_deref(),
                            Some("dict" | "copy.copy" | "copy.deepcopy")
                        ) && !environ[call.result as usize]
                            && call
                                .args
                                .iter()
                                .any(|a| a.pos == 0 && !a.unpack && environ[a.value as usize])
                        {
                            environ[call.result as usize] = true;
                            changed = true;
                        }
                    }
                    if !changed {
                        break;
                    }
                }
                for (id, value) in function.values.iter().enumerate() {
                    if let Some((base, key)) = &value.subscript
                        && environ[*base as usize]
                        && !key.as_deref().is_some_and(is_secret_shaped_name)
                    {
                        gated.insert((*base, u32::try_from(id).unwrap_or(u32::MAX)));
                    }
                }
                // `environment.get("KEY")` is the same read as the subscript: a secret only for a
                // secret-shaped literal key.
                for call in &function.calls {
                    let key = call
                        .args
                        .iter()
                        .find(|a| a.pos == 0 && !a.unpack)
                        .map(|a| &function.values[a.value as usize])
                        .filter(|v| v.kind == ValueKind::Const)
                        .and_then(|v| file.text.get(v.span.start..v.span.end))
                        .map(|t| t.trim_matches(['"', '\'']));
                    if call.method.as_deref() == Some("get")
                        && call.receiver.is_some_and(|r| environ[r as usize])
                        && key.is_some_and(|k| !is_secret_shaped_name(k))
                        && let Some(receiver) = call.receiver
                    {
                        gated.insert((receiver, call.result));
                    }
                }
            }
            for (param_index, param) in function.params.iter().enumerate() {
                // A defaulted constructor parameter is operator configuration.
                let receiver = param_index == 0
                    && !function.decorated
                    && function
                        .parent
                        .is_some_and(|p| file.ir.functions[p].kind == ScopeKindIr::Class);
                if receiver
                    || (param.non_text && !is_tool)
                    || constant_params.contains(&(file_idx, function_index, param_index))
                    || (function.name == "__init__" && param.has_default)
                {
                    continue;
                }
                let origin = if is_tool {
                    Origin::ModelOutput
                } else if is_http {
                    // FastAPI fills `= Depends(..)` / `= Security(..)` from the app's own
                    // dependency, not from the request.
                    let span = function.values[param.value as usize].span;
                    let declared = file
                        .text
                        .get(span.end..)
                        .and_then(|rest| rest.split([',', ')']).next())
                        .unwrap_or_default();
                    if declared.contains("Depends(") || declared.contains("Security(") {
                        continue;
                    }
                    Origin::HttpInput
                } else {
                    Origin::UserInput
                };
                value_seed.insert(param.value, (origin, "parameter".to_owned()));
            }
            let mut arg_values: HashSet<ValueId> = HashSet::new();
            let mut sanitized_values: HashSet<ValueId> = HashSet::new();
            let mut masked_values: HashSet<ValueId> = HashSet::new();
            for (call, plan) in function.calls.iter().zip(&plans) {
                arg_values.extend(call.args.iter().map(|a| a.value));
                if plan.masks {
                    masked_values.insert(call.result);
                }
                if plan.sanitizer.is_some() {
                    sanitized_values.insert(call.result);
                } else if let Some(seed) = &plan.seed {
                    value_seed.insert(call.result, seed.clone());
                }
            }
            // `tool_call.function.arguments`: the documented shape of a Chat Completions tool call,
            // the model-chosen arguments whatever client produced the response.
            for (id, value) in function.values.iter().enumerate() {
                if value.kind == ValueKind::Use
                    && value
                        .name
                        .as_deref()
                        .is_some_and(|n| n.ends_with(".function.arguments"))
                {
                    let id = u32::try_from(id).unwrap_or(u32::MAX);
                    value_seed
                        .entry(id)
                        .or_insert((Origin::ModelOutput, "tool-call-arguments".to_owned()));
                }
            }
            for (id, (origin, spec_id)) in &value_seed {
                if spec_id != "parameter" {
                    fn_facts.seeds.push((*id, *origin));
                }
            }
            // Reads that every path reaches after a guard on the name never carry origins.
            let validated = crate::validation::validated_reads(function, &spec, &|call| {
                guarded_args(&guarded, file_idx, call)
            });
            sanitized_values.extend(validated);
            for id in &sanitized_values {
                fn_facts.blocked[*id as usize] = true;
            }
            let first_value = graph.nodes;
            let meta = FnMeta { first_value };
            for (id, value) in function.values.iter().enumerate() {
                let id = u32::try_from(id).unwrap_or(u32::MAX);
                let seed = value_seed.get(&id);
                let idx = graph.add_node();
                if let Some((origin, spec_id)) = seed {
                    let mut set = OriginSet::of(*origin);
                    if spec_id.starts_with("hint:") {
                        set |= OriginSet::INFERRED;
                    }
                    seeds.push((idx, set));
                }
                if sanitized_values.contains(&id) {
                    sanitized.insert(idx);
                } else if value.masked || masked_values.contains(&id) {
                    masked.insert(idx);
                }
            }
            let value_node = |id: ValueId| NodeIdx(first_value + id);
            for (id, value) in function.values.iter().enumerate() {
                let id = u32::try_from(id).unwrap_or(u32::MAX);
                fact_nodes.values.push((source, value.span, value_node(id)));
            }
            // A module-level name read inside a function: the module's last binding of it before
            // the `def` (the straight-line state at the definition).
            // shortcut: branches at module level keep only the last binding; upgrade with the
            // module CFG's reaching definitions at the `def`.
            if function.kind != ScopeKindIr::Module
                && let Some(module_meta) = file_metas.first()
            {
                let mut has_flow = vec![false; function.values.len()];
                for &(_, to) in &function.flows {
                    has_flow[to as usize] = true;
                }
                for (id, value) in function.values.iter().enumerate() {
                    let Some(name) = value.name.as_deref() else {
                        continue;
                    };
                    if value.kind != ValueKind::Use || has_flow[id] || name.contains('.') {
                        continue;
                    }
                    let Some(binds) = module_binds.get(name) else {
                        continue;
                    };
                    let at = binds.partition_point(|(start, _)| *start < function.span.start);
                    if let Some(&(_, bound)) = at.checked_sub(1).and_then(|i| binds.get(i)) {
                        let id = u32::try_from(id).unwrap_or(u32::MAX);
                        graph.flow(NodeIdx(module_meta.first_value + bound), value_node(id));
                    }
                }
            }
            for &id in &function.returns {
                fact_nodes.returns.push((
                    source,
                    function.values[id as usize].span,
                    value_node(id),
                    (bases[file_idx] + function_index, id),
                ));
            }
            for &(id, statement) in &function.assigns {
                fact_nodes
                    .assigns
                    .push((source, function.span, statement, value_node(id)));
            }
            for (id, value) in function.values.iter().enumerate() {
                let (Some(name), Some(block)) = (&value.name, value.block) else {
                    continue;
                };
                if value.kind == ValueKind::Binding
                    && name.contains('.')
                    && let Some(statement) = function.blocks[block as usize].span
                {
                    let id = u32::try_from(id).unwrap_or(u32::MAX);
                    fact_nodes
                        .attributes
                        .push((source, statement, name.clone(), value_node(id)));
                }
            }

            // A number-annotated parameter is never a path or a name: nothing leaves it.
            let numeric: HashSet<ValueId> = function
                .params
                .iter()
                .filter(|p| p.numeric)
                .map(|p| p.value)
                .collect();
            // Literal-keyed reads of a dict built here take only that key's entries.
            let mut keyed: HashMap<(ValueId, ValueId), Vec<ValueId>> = HashMap::new();
            for (id, value) in function.values.iter().enumerate() {
                if let Some((base, Some(key))) = &value.subscript
                    && let Some(sources) = dict_sources(function, &preds, *base, key)
                {
                    keyed.insert((*base, u32::try_from(id).unwrap_or(u32::MAX)), sources);
                }
            }
            for call in &function.calls {
                let key = call
                    .args
                    .iter()
                    .find(|a| a.pos == 0 && !a.unpack)
                    .map(|a| &function.values[a.value as usize])
                    .filter(|v| v.kind == ValueKind::Const)
                    .and_then(|v| file.text.get(v.span.start..v.span.end))
                    .and_then(|t| t.strip_prefix(['"', '\'']))
                    .and_then(|t| t.strip_suffix(['"', '\'']));
                if call.method.as_deref() == Some("get")
                    && call.callee.is_none()
                    && let (Some(receiver), Some(key)) = (call.receiver, key)
                    && !gated.contains(&(receiver, call.result))
                    && let Some(sources) = dict_sources(function, &preds, receiver, key)
                {
                    keyed.insert((receiver, call.result), sources);
                }
            }
            for &(from, to) in &function.flows {
                if gated.contains(&(from, to)) || numeric.contains(&from) {
                    continue;
                }
                if let Some(sources) = keyed.get(&(from, to)) {
                    for &source in sources {
                        graph.flow(value_node(source), value_node(to));
                        fn_facts.adj[source as usize].push(to);
                    }
                    continue;
                }
                graph.flow(value_node(from), value_node(to));
                fn_facts.adj[from as usize].push(to);
            }

            // Calls with their spec labels and edges.
            for (call, plan) in function.calls.iter().zip(plans) {
                let target = target_of(file_idx, call);
                if plan.sanitizer.is_none() {
                    // A method on an unresolved receiver keeps the receiver's origin
                    // (`page.read()`, `change.get(..)`), as the old engine does.
                    let receiver = (call.callee.is_none() && call.method.is_some())
                        .then_some(call.receiver)
                        .flatten()
                        .filter(|r| !gated.contains(&(*r, call.result)))
                        .filter(|r| !keyed.contains_key(&(*r, call.result)));
                    // `d.get("k")` of a dict built here: that key's entries instead.
                    let keyed_inputs = call
                        .receiver
                        .and_then(|r| keyed.get(&(r, call.result)))
                        .into_iter()
                        .flatten()
                        .copied();
                    // `"..{x}..".replace("{x}", new)`: `new` lands in the result.
                    let replaced = replace_input(call, file_idx, files, &resolver);
                    // Only the secret itself or a string embedding it carries the secret: a
                    // call result that is not a local function's return, a source, a keyed read
                    // or a string-building propagator is derived from it (a path, a length, a
                    // parsed object, a method result on it), so the secret stops here. A read
                    // of the environment (`env.get("API_KEY")`) is the secret itself.
                    if target.is_none()
                        && plan.seed.is_none()
                        && !call.receiver.is_some_and(|r| environ[r as usize])
                        && keyed_inputs.clone().next().is_none()
                        && replaced.is_none()
                        && plan.propagators.iter().all(|p| p.drops_secret)
                    {
                        masked.insert(value_node(call.result));
                    }
                    for input in propagator_inputs(call, &plan.propagators)
                        .into_iter()
                        .chain(receiver)
                        .chain(replaced)
                        .chain(keyed_inputs)
                    {
                        graph.flow(value_node(input), value_node(call.result));
                        fn_facts.adj[input as usize].push(call.result);
                    }
                }
                if let Some(selected) = &plan.sink {
                    for (arg, _) in call
                        .args
                        .iter()
                        .zip(&selected.selected)
                        .filter(|(_, picked)| **picked)
                    {
                        fn_facts.sinks.push((arg.value, selected.kind));
                    }
                    if let (true, Some(receiver)) = (selected.receiver, call.receiver) {
                        fn_facts.sinks.push((receiver, selected.kind));
                    }
                }
                // A function named as an argument (`helper(fn, x)`), resolved like a callee.
                let function_of = |arg: &ArgIr| -> Option<(usize, usize)> {
                    let (callee, def) = arg.function.clone()?;
                    let (f, local) = direct(
                        file_idx,
                        &CallIr {
                            callee: callee.clone(),
                            target: def,
                            receiver: None,
                            ..call.clone()
                        },
                    )?;
                    // A bound method (`self.m`) has its `self` taken already.
                    let shift = usize::from(
                        def.is_some()
                            && function.values[arg.value as usize]
                                .name
                                .as_deref()
                                .is_some_and(|n| n.contains('.'))
                            || bound_through_class(file_idx, callee.as_deref()),
                    );
                    Some((bases[f] + local, shift))
                };
                for (callee_file, local) in candidates_of(file_idx, call) {
                    let args = bind_args(
                        call,
                        &files[callee_file].ir.functions[local],
                        binds_receiver(file_idx, call),
                    );
                    let extra: Vec<ValueId> = call
                        .args
                        .iter()
                        .zip(&args)
                        .filter(|(a, (_, bound))| {
                            a.keyword.is_none() && !a.unpack && bound.is_none()
                        })
                        .map(|(a, _)| a.value)
                        .collect();
                    for (arg, &(_, bound)) in call.args.iter().zip(&args) {
                        if let (Some(param), Some((ref_target, shift))) = (bound, function_of(arg))
                        {
                            fn_facts.refs.push(RefSite {
                                call: fn_facts.calls.len(),
                                param,
                                target: ref_target,
                                shift,
                                extra: extra.clone(),
                            });
                        }
                    }
                    fn_facts.calls.push(CallSite {
                        target: Some(bases[callee_file] + local),
                        args,
                        result: call.result,
                    });
                }
                // A call that runs a callable argument (spec `invokers`) or a call of a
                // parameter (`func(*args)`): the forwarded arguments reach the callable.
                let positional: Vec<&ArgIr> =
                    call.args.iter().filter(|a| a.keyword.is_none()).collect();
                let invoked = spec
                    .invokers
                    .iter()
                    .find(|i| {
                        plan.effective
                            .as_deref()
                            .is_some_and(|n| i.call.iter().any(|c| c == n))
                            || (call.callee.is_none()
                                && call.receiver.is_some()
                                && call
                                    .method
                                    .as_deref()
                                    .is_some_and(|m| i.method.iter().any(|c| c == m)))
                    })
                    .and_then(|i| {
                        let keyword = |k: &Option<String>| {
                            call.args
                                .iter()
                                .find(|a| a.keyword.is_some() && a.keyword == *k)
                        };
                        if let Some(callable) = keyword(&i.callable_keyword) {
                            // `Process(target=f, args=(x, y))`: the display's elements in order.
                            let forwarded = keyword(&i.args_keyword)
                                .and_then(|a| a.elements.clone())
                                .unwrap_or_default();
                            return Some((
                                callable,
                                forwarded.into_iter().map(|v| (v, false)).collect(),
                            ));
                        }
                        let callable = positional.get(i.callable).filter(|a| !a.unpack)?;
                        let forwarded: Vec<(ValueId, bool)> = positional
                            .get(i.forward_from..)
                            .unwrap_or_default()
                            .iter()
                            .map(|a| (a.value, a.unpack))
                            .collect();
                        Some((*callable, forwarded))
                    });
                let param_call =
                    (target.is_none() && call.callee.is_none() && call.receiver.is_none())
                        .then(|| {
                            let name = call.callee_path.as_deref()?;
                            function.params.iter().find(|p| p.name == name)
                        })
                        .flatten();
                if let Some((callable, forwarded)) = invoked {
                    if let Some((ref_target, shift)) = function_of(callable) {
                        let params = &facts_positional(files, &bases, ref_target);
                        fn_facts.calls.push(CallSite {
                            target: Some(ref_target),
                            // shortcut: `*xs` forwarded to a resolved function binds nothing.
                            args: forwarded
                                .iter()
                                .enumerate()
                                .filter(|(_, (_, unpack))| !unpack)
                                .map(|(i, &(v, _))| (v, params.get(i + shift).copied()))
                                .collect(),
                            result: call.result,
                        });
                    } else {
                        fn_facts.invokes.push((callable.value, forwarded));
                    }
                } else if let Some(param) = param_call {
                    fn_facts.invokes.push((
                        param.value,
                        positional.iter().map(|a| (a.value, a.unpack)).collect(),
                    ));
                }
                let receiver_row = plan
                    .sink
                    .as_ref()
                    .is_some_and(|s| s.receiver)
                    .then_some(call.receiver)
                    .flatten();
                let mut args: Vec<ArgRow> = call
                    .args
                    .iter()
                    .enumerate()
                    .map(|(i, arg)| ArgRow {
                        name: arg.keyword.clone(),
                        pos: arg.pos,
                        span: function.values[arg.value as usize].span,
                        origins: OriginSet::empty(),
                        sink_arg: plan
                            .sink
                            .as_ref()
                            .is_some_and(|s| s.selected.get(i).copied().unwrap_or(false)),
                        receiver: false,
                        flow: FlowKind::Direct,
                    })
                    .collect();
                let mut arg_values: Vec<(usize, ValueId)> = call
                    .args
                    .iter()
                    .map(|a| (bases[file_idx] + function_index, a.value))
                    .collect();
                let mut arg_nodes: Vec<NodeIdx> =
                    call.args.iter().map(|a| value_node(a.value)).collect();
                if let Some(receiver) = receiver_row {
                    args.push(ArgRow {
                        name: None,
                        pos: -1,
                        span: function.values[receiver as usize].span,
                        origins: OriginSet::empty(),
                        sink_arg: true,
                        receiver: true,
                        flow: FlowKind::Direct,
                    });
                    arg_values.push((bases[file_idx] + function_index, receiver));
                    arg_nodes.push(value_node(receiver));
                }
                pending.push(Pending {
                    arg_values,
                    row: CallRow {
                        source,
                        span: call.span,
                        callee: plan.effective.clone(),
                        in_loop: call.in_loop,
                        sink: plan.sink.as_ref().map(|s| s.kind),
                        args,
                        result: OriginSet::empty(),
                        sink_hint: plan.sink.as_ref().and_then(|s| s.hint),
                        source_hint: plan.source_hint.clone(),
                    },
                    arg_nodes,
                    result_node: value_node(call.result),
                    tool_call: plan.tool_call,
                    closed: target.is_some()
                        || plan.sink.as_ref().is_some_and(|s| s.kind == Sink::Network),
                });
            }
            fn_facts.masked = (0..function.values.len())
                .map(|i| masked.contains(&value_node(u32::try_from(i).unwrap_or(u32::MAX))))
                .collect();
            facts.push(fn_facts);
            metas.push(meta);
        }
    }

    // Phases 7-8: summaries bottom-up over the call graph, then their edges. The graph is
    // immutable once built, so they are written into the batch: `CALLS` Call to Function,
    // `_SUMMARY` argument to call result (parameter reaches the return), argument to parameter
    // `FLOWS_TO` (the parameter reaches a sink: the callee's own sink then sees the caller's
    // origins and the flow lands on the inner sink), and a seed on the call result for origins
    // the callee returns from its own sources. No return edges: returns come only through
    // summaries, so a value never leaves a function by an unrealizable path.
    let summaries = summaries::compute(&facts);
    for (fact, meta) in facts.iter().zip(&metas) {
        let node = |value: u32| NodeIdx(meta.first_value + value);
        let expanded = summaries::expand(fact, &summaries, &facts);
        for site in fact.calls.iter().chain(expanded.iter().map(|(_, s)| s)) {
            let Some(t) = site.target else { continue };
            let callee = &summaries[t];
            for &(value, param) in &site.args {
                let Some(p) = param else { continue };
                if callee.param_return[p] {
                    // A callee that only derives a path or a length from the argument does
                    // not hand the secret back: that edge drops the secret bit.
                    if callee.param_return_secret[p] {
                        graph.flow(node(value), node(site.result));
                    } else {
                        graph.derived.push((node(value), node(site.result)));
                    }
                }
                if !callee.param_sinks[p].is_empty() {
                    let param_node = NodeIdx(metas[t].first_value + facts[t].params[p]);
                    graph.flow(node(value), param_node);
                }
            }
            if !callee.source_return.is_empty() {
                seeds.push((node(site.result), callee.source_return));
            }
        }
    }
    phase("collect-nodes", t_collect);
    let t_solve = std::time::Instant::now();
    let bits = solve(&graph, &seeds, &sanitized, &masked);
    phase("fixpoint", t_solve);
    let at = |n: NodeIdx| bits.get(n.0 as usize).copied().unwrap_or_default();
    let mut rows = GraphRows {
        nodes: graph.nodes as usize,
        validator_calls,
        unresolved_tool_dispatch,
        ..GraphRows::default()
    };
    // Tool dispatch through the project's own registry: a call that passes model output to a
    // method picked at run time (`tool.execute(**args)`, `tool(**args)` on a registry entry)
    // reaches every method of the override family of that name.
    let families = crate::instances::override_families(
        &files.iter().map(|f| f.ir).collect::<Vec<_>>(),
        &resolver,
    );
    let model_values = model_reach(&facts, &summaries, &metas, |n| {
        at(n).has(Origin::ModelOutput)
    });
    let mut dispatched: HashSet<(SourceId, Span)> = HashSet::new();
    for (global, &(file_idx, local)) in functions.iter().enumerate() {
        let function = &files[file_idx].ir.functions[local];
        for call in &function.calls {
            let model = |arg: &&crate::ir_lower::ArgIr| {
                model_values[global]
                    .get(arg.value as usize)
                    .copied()
                    .unwrap_or(false)
            };
            let target = target_of(file_idx, call);
            if let Some((f, l)) = target
                && call.args.iter().filter(|a| a.unpack).any(|a| model(&a))
            {
                // `f(**model_args)`: the model picks every argument of the callee.
                dispatched.insert((files[f].ir.source, files[f].ir.functions[l].span));
            }
            // A local value called directly (`tool(**args)`): its class's `__call__`.
            let called_local = || {
                let text = files[file_idx].text.get(call.span.start..call.span.end)?;
                let name = text.split('(').next()?.trim();
                function.values.iter().enumerate().find_map(|(id, v)| {
                    (v.kind == ValueKind::Binding && v.name.as_deref() == Some(name))
                        .then(|| u32::try_from(id).unwrap_or(u32::MAX))
                })
            };
            let source = files[file_idx].ir.source;
            let method = match (call.method.as_deref(), call.receiver) {
                // A registry entry, or `self.m(..)` inside a method already reached by dispatch.
                // A container method on a container entry (`args["x"].get(k)`) is a dict
                // operation, not a tool call.
                (Some(method), Some(receiver))
                    if (!REGISTRY_READS.contains(&method)
                        && from_registry(files[file_idx].text, function, receiver))
                        || (function.values[receiver as usize].name.as_deref() == Some("self")
                            && marks.tool_functions.contains(&(source, function.span))) =>
                {
                    method
                }
                (None, None) if target.is_none() => match called_local() {
                    Some(binding) if from_registry(files[file_idx].text, function, binding) => {
                        "__call__"
                    }
                    _ => continue,
                },
                _ => continue,
            };
            let Some(family) = families.get(method) else {
                continue;
            };
            // A call resolved outside the family is a static call, not a dispatch.
            if target.is_some_and(|t| !family.contains(&t)) {
                continue;
            }
            if call.args.iter().any(|a| model(&a)) {
                dispatched.extend(
                    family
                        .iter()
                        .map(|&(f, l)| (files[f].ir.source, files[f].ir.functions[l].span)),
                );
            }
        }
    }
    rows.model_dispatch_targets = dispatched.into_iter().collect();
    rows.model_dispatch_targets
        .sort_unstable_by_key(|(s, span)| (*s, span.start));
    // Flow kinds read the lowered functions' flows, so each function's predecessor table is
    // built once, on demand.
    let mut preds: HashMap<usize, Vec<Vec<ValueId>>> = HashMap::new();
    let mut flow_kind = |global: usize, value: ValueId| -> FlowKind {
        let file = bases.partition_point(|&base| base <= global) - 1;
        let function = &files[file].ir.functions[global - bases[file]];
        let table = preds.entry(global).or_insert_with(|| {
            let mut table = vec![Vec::new(); function.values.len()];
            for &(from, to) in &function.flows {
                table[to as usize].push(from);
            }
            table
        });
        let first = metas[global].first_value;
        flow_of(function, table, &bits, first, value, 0)
    };
    for (source, span, node, (global, value)) in &fact_nodes.returns {
        let entry = rows
            .returns
            .entry((*source, *span))
            .or_insert_with(|| (OriginSet::empty(), FlowKind::Direct));
        if !at(*node).is_empty() && entry.0.is_empty() {
            entry.1 = flow_kind(*global, *value);
        }
        entry.0 |= at(*node);
    }
    for (source, span, node) in &fact_nodes.values {
        let set = at(*node);
        if !set.is_empty() {
            *rows
                .values
                .entry((*source, *span))
                .or_insert_with(OriginSet::empty) |= set;
        }
    }
    for (source, function, statement, node) in &fact_nodes.assigns {
        if at(*node).has(Origin::Secret) {
            rows.secrets
                .entry((*source, *function))
                .or_default()
                .push(*statement);
        }
    }
    for (source, statement, name, node) in fact_nodes.attributes {
        *rows
            .attributes
            .entry((source, statement, name))
            .or_insert_with(OriginSet::empty) |= at(node);
    }
    for mut p in pending {
        for ((arg, node), (global, value)) in
            p.row.args.iter_mut().zip(&p.arg_nodes).zip(&p.arg_values)
        {
            arg.origins = if p.tool_call {
                OriginSet::MODEL_OUTPUT
            } else {
                at(*node)
            };
            if !arg.origins.is_empty() {
                arg.flow = flow_kind(*global, *value);
            }
        }
        p.row.result = at(p.result_node);
        if p.closed {
            rows.closed_args
                .entry(p.row.source)
                .or_default()
                .extend(p.row.args.iter().map(|a| a.span));
        }
        rows.by_span
            .insert((p.row.source, p.row.span), rows.rows.len());
        rows.rows.push(p.row);
    }
    rows
}

/// How the value reaches its position: a parameter is a function argument, a call result went
/// through a call, an f-string or a concatenation is a composition, and a name follows the first
/// definition that carries an origin.
fn flow_of(
    function: &FunctionIr,
    preds: &[Vec<ValueId>],
    bits: &[OriginSet],
    first: u32,
    value: ValueId,
    depth: usize,
) -> FlowKind {
    let item = &function.values[value as usize];
    match item.kind {
        ValueKind::Param => FlowKind::FunctionArgument,
        _ if item.composed => FlowKind::Composed,
        ValueKind::CallResult => FlowKind::ThroughCall,
        ValueKind::Use | ValueKind::Binding
            if depth < 32 && item.name.as_deref().is_some_and(|n| !n.contains('.')) =>
        {
            preds[value as usize]
                .iter()
                .find(|&&p| {
                    bits.get((first + p) as usize)
                        .is_some_and(|set| !set.is_empty())
                })
                .map_or(FlowKind::Direct, |&p| {
                    flow_of(function, preds, bits, first, p, depth + 1)
                })
        }
        _ => FlowKind::Direct,
    }
}

/// Prints the wall time of one phase to stderr when `AGENTCANARY_TIMING` is set.
pub fn phase(name: &str, since: std::time::Instant) {
    if std::env::var_os("AGENTCANARY_TIMING").is_some() {
        eprintln!("timing {name}: {:.2}s", since.elapsed().as_secs_f64());
    }
}

/// The origin fixpoint: bits flow along the graph's edges and never enter a sanitizer result; a
/// derived edge or a masked value (`key[:4]`, `mask_key(..)`) drops only the secret bit.
fn solve(
    graph: &FlowGraph,
    seeds: &[(NodeIdx, OriginSet)],
    sanitized: &HashSet<NodeIdx>,
    masked: &HashSet<NodeIdx>,
) -> Vec<OriginSet> {
    let entering = |node: NodeIdx, set: OriginSet| {
        if masked.contains(&node) {
            set - OriginSet::SECRET
        } else {
            set
        }
    };
    let (offsets, targets) = graph.adjacency();
    let mut bits = vec![OriginSet::empty(); graph.nodes as usize];
    let mut queue = VecDeque::new();
    for &(node, set) in seeds {
        if sanitized.contains(&node) {
            continue;
        }
        bits[node.0 as usize] |= entering(node, set);
        queue.push_back(node);
    }
    while let Some(node) = queue.pop_front() {
        let carried = bits[node.0 as usize];
        let out = offsets[node.0 as usize] as usize..offsets[node.0 as usize + 1] as usize;
        for &(next, derived) in &targets[out] {
            let set = if derived {
                carried - OriginSet::SECRET
            } else {
                carried
            };
            let set = entering(next, set);
            let slot = &mut bits[next.0 as usize];
            if sanitized.contains(&next) || slot.contains(set) {
                continue;
            }
            *slot |= set;
            queue.push_back(next);
        }
    }
    bits
}

/// Indices into `function.params` of its positional parameters, by position.
fn positional_params(function: &FunctionIr) -> Vec<usize> {
    let mut out: Vec<(i32, usize)> = function
        .params
        .iter()
        .enumerate()
        .filter(|(_, p)| p.kind == ParamKind::Positional)
        .map(|(i, p)| (p.pos, i))
        .collect();
    out.sort_unstable();
    out.into_iter().map(|(_, i)| i).collect()
}

/// [`positional_params`] of the function with global index `global`.
fn facts_positional(files: &[GraphFile<'_>], bases: &[usize], global: usize) -> Vec<usize> {
    let file = bases.partition_point(|&b| b <= global) - 1;
    positional_params(&files[file].ir.functions[global - bases[file]])
}

/// The function of `file` whose `def` contains the name at `target`: the innermost one.
pub(crate) fn local_function(file: &FileIr, target: Span) -> Option<usize> {
    file.functions
        .iter()
        .enumerate()
        .filter(|(_, f)| {
            f.kind == ScopeKindIr::Function
                && f.span.start <= target.start
                && target.end <= f.span.end
        })
        .min_by_key(|(_, f)| f.span.end - f.span.start)
        .map(|(i, _)| i)
}

/// The parameter of the callee each argument binds: a keyword by name, a positional by index
/// (a call through `self.` skips the callee's `self`). `*x` and `**x` bind nothing.
///
/// shortcut: a `staticmethod` called through `self.` is shifted by one; upgrade with decorator
/// kinds in the IR.
/// Per function, the values that carry model output, also through the parameters of project
/// helpers called with it: the graph only enters a callee whose parameter reaches a sink, and a
/// registry call is not one until it is resolved, so `parse -> helper(args) -> tool(**args)`
/// is followed here (context-insensitive: one model-output caller is enough).
fn model_reach(
    facts: &[summaries::FnFacts],
    sums: &[summaries::Summary],
    metas: &[FnMeta],
    is_model: impl Fn(NodeIdx) -> bool,
) -> Vec<Vec<bool>> {
    let mut marked: Vec<Vec<bool>> = facts
        .iter()
        .zip(metas)
        .map(|(f, m)| {
            (0..f.adj.len())
                .map(|v| {
                    is_model(NodeIdx(
                        m.first_value + u32::try_from(v).unwrap_or(u32::MAX),
                    ))
                })
                .collect()
        })
        .collect();
    let mut work: Vec<(usize, u32)> = marked
        .iter()
        .enumerate()
        .flat_map(|(g, vals)| {
            vals.iter()
                .enumerate()
                .filter(|(_, m)| **m)
                .map(move |(v, _)| (g, u32::try_from(v).unwrap_or(u32::MAX)))
        })
        .collect();
    while let Some((g, v)) = work.pop() {
        let mut next: Vec<(usize, u32)> =
            facts[g].adj[v as usize].iter().map(|&n| (g, n)).collect();
        for site in &facts[g].calls {
            let Some(t) = site.target else { continue };
            for &(value, param) in &site.args {
                if let (true, Some(p)) = (value == v, param) {
                    next.push((t, facts[t].params[p]));
                    if sums[t].param_return[p] {
                        next.push((g, site.result));
                    }
                }
            }
        }
        for (ng, nv) in next {
            let slot = &mut marked[ng][nv as usize];
            if !*slot && !facts[ng].blocked[nv as usize] {
                *slot = true;
                work.push((ng, nv));
            }
        }
    }
    marked
}

/// Dict methods that read an entry out of a registry (Python `dict` API).
const REGISTRY_READS: &[&str] = &["get", "pop", "values", "items"];

/// True when `value` is read out of a container: a subscript, a `.get`/`.pop` lookup, or a loop
/// over `.values()`/`.items()` or a list (`self.tools[name]`, `for tool in tools`).
fn from_registry(text: &str, function: &FunctionIr, value: ValueId) -> bool {
    let mut seen = vec![value];
    let mut next = 0;
    while next < seen.len() && seen.len() < 32 {
        let v = seen[next];
        next += 1;
        let ir = &function.values[v as usize];
        let produced = function.calls.iter().find(|c| c.result == v);
        if produced.is_some_and(|c| {
            c.method
                .as_deref()
                .is_some_and(|m| REGISTRY_READS.contains(&m))
        }) || (ir.kind != ValueKind::Const
            && produced.is_none()
            && text
                .get(ir.span.start..ir.span.end)
                .is_some_and(|t| t.trim_end().ends_with(']')))
        {
            return true;
        }
        for &(from, to) in &function.flows {
            if to == v && !seen.contains(&from) {
                seen.push(from);
            }
        }
    }
    false
}

fn bind_args(
    call: &CallIr,
    callee: &FunctionIr,
    binds_receiver: bool,
) -> Vec<(u32, Option<usize>)> {
    // Only a method call binds a receiver; `module.f(..)` has a module as its "receiver".
    let shift = i32::from(binds_receiver);
    call.args
        .iter()
        .map(|arg| {
            let param = (!arg.unpack)
                .then(|| {
                    callee.params.iter().position(|p| match &arg.keyword {
                        Some(name) => {
                            &p.name == name
                                && matches!(p.kind, ParamKind::Positional | ParamKind::KeywordOnly)
                        }
                        None => p.kind == ParamKind::Positional && p.pos == arg.pos + shift,
                    })
                })
                .flatten();
            (arg.value, param)
        })
        .collect()
}

/// Qualified-name segments of every function the adapters marked as a tool.
fn tool_paths(files: &[GraphFile<'_>], marks: &Marks) -> Vec<Vec<String>> {
    files
        .iter()
        .flat_map(|file| {
            file.ir
                .functions
                .iter()
                .filter(|f| marks.tool_functions.contains(&(file.ir.source, f.span)))
                .map(|f| f.qualname.split('.').map(str::to_owned).collect())
        })
        .collect()
}

fn plan_call<'s>(
    spec: &'s Spec,
    call: &CallIr,
    function: &FunctionIr,
    text: &str,
    source: SourceId,
    tools: &[Vec<String>],
    marks: &Marks,
) -> CallPlan<'s> {
    let effective = call.callee.clone().or_else(|| call.callee_path.clone());
    let name = effective.as_deref();
    let sanitizer = name.and_then(|n| {
        spec.sanitizers
            .iter()
            .find(|s| s.call.iter().any(|c| c == n))
            .map(|s| {
                let clears = match &s.clears {
                    spec::Clears::All(_) => vec!["all".to_owned()],
                    spec::Clears::Kinds(kinds) => {
                        kinds.iter().map(|k| k.as_str().to_owned()).collect()
                    }
                };
                (s.id.as_str(), clears)
            })
    });
    // shortcut: a call whose own name says it masks (`mask_key`, `redact`) hides a secret,
    // whatever it resolves to; only the secret origin is dropped, so a
    // command or path built from its result stays tainted. Upgrade by reading the local body.
    let hides_secret = sanitizer.is_none()
        && call
            .method
            .as_deref()
            .or_else(|| call.callee_path.as_deref()?.rsplit('.').next())
            .is_some_and(|last| {
                MASKING_WORDS
                    .iter()
                    .any(|word| crate::credential_shape::word_split_contains(last, word))
            });
    // `out.strip()` has no resolved callee: its method name is matched as `str.<method>`.
    let method_name = (call.callee.is_none() && call.receiver.is_some())
        .then(|| call.method.as_ref().map(|m| format!("str.{m}")))
        .flatten();
    let propagators = spec
        .propagators
        .iter()
        .filter(|p| {
            p.call
                .iter()
                .any(|c| Some(c.as_str()) == name || Some(c) == method_name.as_ref())
        })
        .collect();
    // A method on a call result (`Path(x).resolve().write_text(..)`) has no written path; its
    // method name still reaches the unambiguous-method table.
    let sink_name = effective.clone().or_else(|| {
        call.receiver
            .and(call.method.as_ref())
            .map(|m| format!("?.{m}"))
    });
    let tool_call = name.is_some_and(|n| {
        let segments: Vec<&str> = n.split('.').collect();
        tools.iter().any(|t| {
            let expected: Vec<&str> = t.iter().map(String::as_str).collect();
            segments.ends_with(&expected)
        })
    });
    let seed = plan_seed(spec, call, function, text, source, marks, tool_call);
    CallPlan {
        sink: plan_sink(spec, call, function, text, sink_name.as_deref()),
        seed: seed.clone(),
        source_hint: seed
            .as_ref()
            .filter(|(_, id)| id.starts_with("hint:"))
            .and_then(|_| call.callee_path.clone()),
        effective,
        sanitizer,
        masks: hides_secret,
        propagators,
        tool_call,
    }
}

/// Words in a callee name that mark it as hiding the value it receives.
const MASKING_WORDS: &[&str] = &["mask", "redact", "obfuscate", "censor", "scrub"];

/// The origin a call result starts: adapter marks first, then secret reads, network responses,
/// tool functions and the spec's model calls.
fn plan_seed(
    spec: &Spec,
    call: &CallIr,
    function: &FunctionIr,
    text: &str,
    source: SourceId,
    marks: &Marks,
    tool_call: bool,
) -> Option<(Origin, String)> {
    if let Some(origin) = marks.call_origins.get(&(source, call.span)) {
        return Some((*origin, "adapter".to_owned()));
    }
    let name = call.callee.as_deref().or(call.callee_path.as_deref())?;
    if matches!(name, "os.getenv" | "os.environ.get") {
        let first = call.args.iter().find(|a| a.pos == 0 && !a.unpack)?;
        let value = &function.values[first.value as usize];
        let literal = (value.kind == ValueKind::Const)
            .then(|| text.get(value.span.start..value.span.end))
            .flatten()?;
        let key = literal.trim_matches(['"', '\'']);
        return is_secret_shaped_name(key).then(|| (Origin::Secret, "env".to_owned()));
    }
    if flow::is_secret_read(name) {
        return Some((Origin::Secret, "secret-read".to_owned()));
    }
    if flow::sink_of(name) == Some(Sink::Network) {
        return Some((Origin::ExternalContent, "network".to_owned()));
    }
    if tool_call {
        return Some((Origin::ToolResult, "tool".to_owned()));
    }
    // A path that did not resolve through an import (`client.responses.create` on a local) is
    // typed by the adapters; the spec alone would also match a shadowed `client`.
    // A typed callee only counts when it differs from the written path (a real resolution
    // through a constructor) and then only against exact entries, never suffixes.
    let typed = marks
        .typed_callees
        .get(&(source, call.span))
        .filter(|t| Some(t.as_str()) != call.callee_path.as_deref());
    let by_suffix = call.callee.as_deref().and_then(|path| {
        spec.sources
            .iter()
            .find(|s| seeds_result(s) && s.call.iter().any(|c| spec::boundary_suffix(path, c)))
            .and_then(|s| s.origin.map(|o| (o, s.id.clone())))
    });
    let by_type = typed.and_then(|path| {
        spec.sources
            .iter()
            .find(|s| seeds_result(s) && s.call.contains(path))
            .and_then(|s| s.origin.map(|o| (o, s.id.clone())))
    });
    by_suffix.or(by_type).or_else(|| {
        // Name hint: only an unresolved callee, after every exact entry failed.
        let written = call
            .callee_path
            .as_deref()
            .filter(|_| call.callee.is_none() && typed.is_none())?;
        let (hint, origin) = spec.hint_source(written)?;
        Some((origin, format!("hint:{}", hint.id)))
    })
}

/// A spec source whose call result starts its origin: a model request, or a web framework's
/// request accessor (the other origin-only entries are read by the adapters).
fn seeds_result(source: &spec::SourceSpec) -> bool {
    source
        .origin
        .is_some_and(|o| source.model_call || o == Origin::HttpInput)
}

fn plan_sink(
    spec: &Spec,
    call: &CallIr,
    function: &FunctionIr,
    text: &str,
    name: Option<&str>,
) -> Option<SinkPlan> {
    let name = name?;
    let method = name.rsplit('.').next().unwrap_or(name);
    let mut hinted = None;
    let (kind, rules): (Sink, Vec<SinkRule<'_>>) = if let Some(kind) = spec.sink_of(name) {
        (kind, spec.sink_rules(name).collect())
    } else if call.callee.is_none()
        && name.contains('.')
        && let Some(kind) = spec.sink_of_unambiguous_method(method)
    {
        (kind, spec.method_rules(method, kind).collect())
    } else if call.callee.is_none()
        && let Some((hint, kind)) = spec.hint_sink(name)
    {
        hinted = Some(hint.confidence.unwrap_or(Confidence::Low));
        (
            kind,
            vec![SinkRule {
                arg: hint.arg.as_ref(),
                when: None,
                confidence: hint.confidence,
            }],
        )
    } else {
        return None;
    };
    let rules: Vec<SinkRule<'_>> = if rules.is_empty() {
        vec![SinkRule {
            arg: None,
            when: None,
            confidence: None,
        }]
    } else {
        rules
            .into_iter()
            .filter(|rule| {
                rule.when
                    .is_none_or(|when| when.holds(keyword_value(call, function, text, &when.kw)))
            })
            .collect()
    };
    let selected = call
        .args
        .iter()
        .map(|arg| {
            let index = (arg.keyword.is_none() && arg.pos >= 0)
                .then(|| usize::try_from(arg.pos).ok())
                .flatten();
            let value = function.values[arg.value as usize].span;
            rules.iter().any(|rule| {
                rule.arg.is_none_or(|a| {
                    a.selects(index, arg.keyword.as_deref())
                        // `head: true`: a fixed program in argv[0] is not a finding.
                        && !(a.head
                            && text
                                .get(value.start..value.end)
                                .is_some_and(flow::argv_head_is_literal))
                })
            })
        })
        .collect();
    Some(SinkPlan {
        kind,
        hint: hinted,
        selected,
        receiver: rules
            .iter()
            .any(|rule| rule.arg.is_some_and(|a| a.receiver)),
    })
}

fn keyword_value<'a>(
    call: &CallIr,
    function: &FunctionIr,
    text: &'a str,
    name: &str,
) -> KwValue<'a> {
    match call
        .args
        .iter()
        .find(|a| a.keyword.as_deref() == Some(name))
    {
        None => KwValue::Absent,
        Some(arg) => {
            let value = &function.values[arg.value as usize];
            (value.kind == ValueKind::Const)
                .then(|| text.get(value.span.start..value.span.end))
                .flatten()
                .map_or(KwValue::Dynamic, KwValue::Literal)
        }
    }
}

/// The `new` argument of `x.replace("old", new)` when `x` is statically a string that contains
/// `old`: a literal, or `NAME["key"]` of a module-level dictionary of literals (possibly imported
/// from another scanned file).
///
/// shortcut: the dictionary is not checked for later mutation; upgrade with escape analysis.
fn replace_input(
    call: &CallIr,
    file_idx: usize,
    files: &[GraphFile<'_>],
    resolver: &ModuleResolver<'_>,
) -> Option<ValueId> {
    let (template, old) = call.replace.as_ref()?;
    let text = match template {
        Template::Literal(text) => text.clone(),
        Template::Item { root, key } => {
            let own = &files[file_idx].ir;
            let (file, name, qualified) = if let Some(Export::Import(q)) = own.exports.get(root) {
                let (file, name) = resolver.resolve_const(file_idx, q)?;
                (file, name, q.as_str())
            } else {
                (file_idx, root.clone(), root.as_str())
            };
            if !dict_is_stable(files, file_idx, file, root, qualified) {
                return None;
            }
            files[file].ir.consts.get(&name)?.get(key)?.clone()
        }
    };
    text.contains(old.as_str())
        .then(|| call.args.iter().find(|a| a.pos == 1).map(|a| a.value))
        .flatten()
}

/// The values whose origins a propagator adds to the call result.
fn propagator_inputs(call: &CallIr, propagators: &[&spec::PropagatorSpec]) -> Vec<ValueId> {
    let mut inputs = Vec::new();
    for entry in propagators {
        for from in &entry.from {
            match from.as_str() {
                "receiver" => inputs.extend(call.receiver),
                "args" => inputs.extend(call.args.iter().filter(|a| a.pos >= 0).map(|a| a.value)),
                "kwargs" => inputs.extend(call.args.iter().filter(|a| a.pos < 0).map(|a| a.value)),
                other => {
                    if let Some(n) = other
                        .strip_prefix("arg")
                        .and_then(|n| n.parse::<i32>().ok())
                    {
                        inputs.extend(call.args.iter().filter(|a| a.pos == n).map(|a| a.value));
                    }
                }
            }
        }
    }
    inputs
}

/// True when the dictionary `root` (imported as `qualified`) is only ever read by direct
/// subscripts: a store, a method call or a bare read (an alias or an escape) in the importing
/// file, or any mention of it in a sibling module of the same directory, may change it, so its
/// literals are no longer evidence.
///
/// shortcut: loaded siblings only; mutation by modules outside the scan, or by reflection, is not
/// seen.
fn dict_is_stable(
    files: &[GraphFile<'_>],
    importer: usize,
    defined: usize,
    root: &str,
    qualified: &str,
) -> bool {
    let module = files[importer].module;
    let mut direct_reads = HashSet::new();
    let _ = crate::walk::walk(&module.ast().body, &mut |event| {
        if let crate::walk::Event::Node(crate::walk::Node::Expr(Expr::Subscript(item))) = event
            && item.ctx == ExprContext::Load
            && let Expr::Name(name) = &*item.value
            && name.id == root
        {
            direct_reads.insert(name.range());
        }
        ControlFlow::Continue(())
    });
    let changed = crate::walk::walk(&module.ast().body, &mut |event| {
        let crate::walk::Event::Node(crate::walk::Node::Expr(expr)) = event else {
            return ControlFlow::Continue(());
        };
        let mutates = match expr {
            Expr::Subscript(item) => {
                item.ctx != ExprContext::Load
                    && matches!(&*item.value, Expr::Name(name) if name.id == root)
            }
            Expr::Call(call) => matches!(&*call.func, Expr::Attribute(attr)
                if matches!(&*attr.value, Expr::Name(name) if name.id == root)),
            Expr::Name(name) => {
                name.id == root
                    && name.ctx == ExprContext::Load
                    && !direct_reads.contains(&name.range())
            }
            _ => false,
        };
        if mutates {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    });
    if changed.is_break() {
        return false;
    }
    if importer == defined {
        return true;
    }
    let module_name = qualified.rsplit_once('.').map_or(qualified, |(m, _)| m);
    let parent = std::path::Path::new(files[importer].path).parent();
    !files.iter().enumerate().any(|(other, file)| {
        if other == importer
            || other == defined
            || std::path::Path::new(file.path).parent() != parent
        {
            return false;
        }
        crate::walk::walk(&file.module.ast().body, &mut |event| {
            if let crate::walk::Event::Node(crate::walk::Node::Expr(Expr::Name(name))) = event
                && let Some(target) = file
                    .module
                    .binding_at(name.id.as_str(), usize::from(name.range().start()))
                && (target == qualified || target == module_name)
            {
                return ControlFlow::Break(());
            }
            ControlFlow::Continue(())
        })
        .is_break()
    })
}
