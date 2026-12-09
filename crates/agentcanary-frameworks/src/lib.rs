//! Framework adapters for `agentcanary`.
//!
//! Each adapter recognizes the API surface of one agent-framework family in
//! the facts produced by `agentcanary-python` and writes normalized IR
//! entities into `agentcanary_core::ir::Model`. Adapters never emit
//! diagnostics; a construct that is recognized but not modeled becomes a
//! `CoverageNote`. Every recognized API constant must appear as Verified in
//! `docs/frameworks/`; call paths not listed there are never classified as
//! framework calls.
//!
//! # Pipeline
//!
//! [`run_all`] builds a per-file recognition pre-pass (`recognize`): written
//! dotted call paths with import resolution, constructor bindings
//! (`client = OpenAI(...)`), decorated definitions, class definitions and
//! `try` statements. Every adapter then sets engine marks
//! (`mark_call_origin`, `mark_tool_function`) for its family, call facts
//! are read once with all marks applied, and adapters fill the model;
//! family-independent passes fill sink flows, secret facts, validation and
//! fail-open facts, and hardcoded credentials.
//!
//! # Known engine limitations, surfaced rather than hidden
//!
//! - The engine exposes call facts (`CallId`) only for calls inside
//!   functions. Module-level calls are recognized by the pre-pass but
//!   carry no call facts and cannot receive origin marks.
//! - Sources that define no functions cannot be enumerated from the
//!   engine; they are invisible to recognition and absent from
//!   `Model.sources`.
//! - The engine does not expose the registered path of a source, so
//!   `ModelSource::path` stays empty in this crate's output.
//! - The engine's credential report carries no source id, so
//!   `Fact::HardcodedCredential` attaches a source by containment
//!   heuristics (`credential_source`): the first source whose text, sliced
//!   at the literal span, is still quoted and covers the holder span, else
//!   the first source whose text covers the holder span, else source zero.
//! - `ConfigInput` files have no `SourceId`; facts derived from them use
//!   `SourceId(0)` and a span covering the whole file text.

pub mod anthropic_agents;
pub mod autogen_sk;
mod builtin_tools;
pub mod controls;
pub mod crewai;
pub mod exposure;
pub mod langchain;
pub mod limits_config;
pub mod llamaindex;
pub mod mcp;
pub mod nvidia;
pub mod openai_agents;
pub mod openai_direct;
pub mod param_types;
pub mod pydantic_ai;
pub mod recognize;
pub mod smolagents;
pub mod tool_capability;
pub mod tool_classes;
pub mod tool_scope;
pub mod web;

use std::collections::{HashMap, HashSet};

use agentcanary_core::diagnostic::Confidence;
use agentcanary_core::ir::{
    CoverageNote, Fact, Flow, FlowKind, FunctionRef, Model, ModelSource, Origin, Policy, Sink,
};
use agentcanary_core::model::{SourceId, Span};
use agentcanary_core::spec::{self, KwValue, SinkRule};
use agentcanary_python::{CallInfo, Engine, Function};
use ruff_python_ast::{Expr, Stmt};
use ruff_text_size::Ranged;

use crate::recognize::{Context, FileContext};

/// One JSON configuration file the CLI passes in alongside the Python
/// sources, used by the `mcp` adapter to derive `McpServer` facts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigInput {
    /// Path the file was read from, as configured or discovered.
    pub path: String,
    /// Full file text.
    pub text: String,
}

impl ConfigInput {
    /// Builds a configuration input from a path and its full text.
    #[must_use]
    pub fn new(path: &str, text: &str) -> ConfigInput {
        ConfigInput {
            path: path.to_owned(),
            text: text.to_owned(),
        }
    }
}

/// Everything one adapter run sees: the engine with all marks applied, the
/// shared recognition context, per-span call facts and the configuration
/// inputs.
#[derive(Debug)]
pub struct AdapterInput<'a> {
    pub engine: &'a Engine,
    pub context: &'a Context,
    /// Engine call facts keyed by call span, with every adapter's marks
    /// applied. Calls inside functions only.
    pub calls: &'a HashMap<(SourceId, Span), CallInfo>,
    pub config: &'a [ConfigInput],
}

/// One framework family: recognizes its API surface and fills the model.
pub trait Adapter {
    /// Stable family id, e.g. `openai_direct`.
    fn id(&self) -> &'static str;

    /// Sets engine marks for this family. Called for every family before
    /// any run, so every later call-fact read sees the marks.
    fn mark(&self, engine: &mut Engine, context: &Context, marks: &MarkMaps);

    /// Reads recognition facts from `input` and adds entities to `model`.
    fn run(&self, input: &AdapterInput, model: &mut Model);
}

/// Source-and-span-keyed handles for setting engine marks. Built once per run before
/// any mark is set; marking changes origins but never handles.
#[derive(Debug)]
pub struct MarkMaps {
    call_ids: HashMap<(SourceId, Span), agentcanary_python::CallId>,
    function_ids: HashMap<(SourceId, Span), Function>,
}

impl MarkMaps {
    /// Builds source-and-span-to-handle maps by reading every function once.
    fn new(engine: &Engine) -> MarkMaps {
        let mut call_ids = HashMap::new();
        let mut function_ids = HashMap::new();
        for function in engine.functions() {
            function_ids.insert((function.source, function.span), function.clone());
            for call in function.calls(engine) {
                call_ids.insert((function.source, call.span), call.id);
            }
        }
        MarkMaps {
            call_ids,
            function_ids,
        }
    }

    /// Marks the call at `span` with `origin`. Module-level calls have no
    /// `CallId`, so a span outside any function marks nothing.
    pub fn mark_call_origin(
        &self,
        engine: &mut Engine,
        source: SourceId,
        span: Span,
        origin: Origin,
    ) {
        if let Some(id) = self.call_ids.get(&(source, span)) {
            engine.mark_call_origin(*id, origin);
        }
    }

    /// Marks the function defined at `span` as an HTTP route handler.
    pub fn mark_http_handler(&self, engine: &mut Engine, source: SourceId, span: Span) {
        if let Some(function) = self.function_ids.get(&(source, span)) {
            engine.mark_http_handler(function.id);
        }
    }

    /// Marks the function defined at `span` as a tool implementation.
    pub fn mark_tool_function(&self, engine: &mut Engine, source: SourceId, span: Span) {
        if let Some(function) = self.function_ids.get(&(source, span)) {
            engine.mark_tool_function(function.id);
        }
    }
}

/// Runs every family adapter in pipeline order over `engine` and `config`.
#[must_use]
pub fn run_all(engine: &mut Engine, config: &[ConfigInput]) -> Model {
    engine.begin_marks();
    let context = recognize::Recognition::recognize(engine);
    let marks = MarkMaps::new(engine);

    // Marking phase: every family sets its marks before any mark-dependent
    // call fact is read.
    for adapter in all_adapters() {
        adapter.mark(engine, &context, &marks);
    }
    engine.end_marks();
    mark_dispatched_tools(engine, &marks);

    // Call facts, read after every mark is set.
    let call_map: HashMap<(SourceId, Span), CallInfo> = engine
        .functions()
        .iter()
        .flat_map(|function| {
            function
                .calls(engine)
                .into_iter()
                .map(|call| ((function.source, call.span), call))
        })
        .collect();

    let mut model = Model {
        sources: model_sources(engine),
        flows: Vec::new(),
        agents: Vec::new(),
        tools: Vec::new(),
        model_invocations: Vec::new(),
        mcp_servers: Vec::new(),
        guardrails: Vec::new(),
        coverage: Vec::new(),
        facts: Vec::new(),
        policy: Policy::default(),
    };

    let input = AdapterInput {
        engine,
        context: &context,
        calls: &call_map,
        config,
    };
    for adapter in all_adapters() {
        adapter.run(&input, &mut model);
    }
    // Evidence-based recognition runs last: a call that a family adapter
    // recognized is already in the model and is skipped here.
    openai_agents::OpenAiAgentsAdapter::recognize_unidentified_model_calls(&input, &mut model);
    attr_instruction_flows(&input, &mut model);
    fill_sink_flows(engine, &mut model);
    fill_namespace_lookup_flows(engine, &mut model);
    fill_secret_facts(engine, &mut model);
    fill_validation_facts(engine, &context, &mut model);
    fill_fail_open_facts(engine, &context, &mut model);
    fill_credential_facts(engine, &mut model);
    fill_dispatch_notes(engine, &mut model);
    builtin_tools::fill(&input, &mut model);
    tool_capability::fill(engine, &mut model);
    crewai::delegation_risks(&input, &mut model);
    model
}

/// Rounds of re-solving for tools reached through the project's own dispatch: each round can only
/// follow one more hop (`registry -> __call__ -> execute`).
const DISPATCH_ROUNDS: usize = 4;

/// Methods that receive model output through a call picked at run time become tools, and the
/// graph is solved again with their parameters as model-supplied arguments, until no new one.
fn mark_dispatched_tools(engine: &mut Engine, marks: &MarkMaps) {
    let mut seen: HashSet<(SourceId, Span)> = HashSet::new();
    for _ in 0..DISPATCH_ROUNDS {
        let rows = engine.graph_rows();
        let fresh: Vec<(SourceId, Span)> = rows
            .model_dispatch_targets
            .iter()
            .copied()
            .filter(|target| seen.insert(*target))
            .collect();
        if fresh.is_empty() {
            return;
        }
        engine.begin_marks();
        for (source, span) in fresh {
            marks.mark_tool_function(engine, source, span);
        }
        engine.end_marks();
    }
}

/// A coverage note for every call inside a tool whose callee is picked at run time and could not
/// be resolved to candidates: what the handler does is not analyzed.
fn fill_dispatch_notes(engine: &Engine, model: &mut Model) {
    for &(source, span) in &engine.graph_rows().unresolved_tool_dispatch {
        model.coverage.push(CoverageNote {
            source,
            span: Some(span),
            framework: None,
            message: "tool dispatch not resolved; findings inside it may be missing".to_owned(),
        });
    }
}

/// Instruction fields that can be assigned after construction, per agent
/// class: `agent.instructions = x` is the same sink as the constructor
/// keyword. `create_agent` returns a compiled graph with no such field.
fn instruction_attrs(tag: recognize::Tag) -> &'static [&'static str] {
    match tag {
        recognize::Tag::AgentsAgent => &["instructions"],
        recognize::Tag::PydanticAgent => &["instructions", "system_prompt"],
        recognize::Tag::CrewAgent => &["role", "goal", "backstory"],
        recognize::Tag::CrewTask => &["description", "expected_output"],
        _ => &[],
    }
}

/// One `Instruction` flow per tracked origin of a value assigned to an
/// instruction attribute of a recognized agent instance, or passed as the
/// same keyword to its constructor (pydantic-ai emits its own).
fn attr_instruction_flows(input: &AdapterInput, model: &mut Model) {
    for file in &input.context.files {
        for call in file
            .calls_in_role(recognize::Role::Plain)
            .chain(file.calls_in_role(recognize::Role::BareExpr))
        {
            let Some(tag) = call.effective_path().and_then(recognize::ctor_tag) else {
                continue;
            };
            if tag == recognize::Tag::PydanticAgent {
                continue;
            }
            for name in instruction_attrs(tag) {
                if let Some(span) = call.kwarg_span(name) {
                    push_instruction_flows(input, file, call.span, span, model);
                }
            }
            // `instructions=fn`: the function's return value is the prompt.
            for (span, reference) in file.function_refs(call, 0, instruction_attrs(tag)) {
                let Some(function) = file.resolve_function(input.engine, &reference, span.start)
                else {
                    continue;
                };
                for returned in function.returns(input.engine) {
                    push_origin_flows(input, function.source, call.span, returned.span, model);
                }
            }
        }
        for assign in &file.attr_assigns {
            let Some(tag) = file.ctor_tag_at(&assign.receiver, assign.span.start) else {
                continue;
            };
            if !instruction_attrs(tag).contains(&assign.attr.as_str()) {
                continue;
            }
            push_instruction_flows(input, file, assign.span, assign.value, model);
        }
    }
}

fn push_instruction_flows(
    input: &AdapterInput,
    file: &recognize::FileContext,
    site: Span,
    value: Span,
    model: &mut Model,
) {
    for leaf in file.leaves_of(value) {
        // Leaves nested in a network or project call's arguments are skipped: the call's own
        // origin (response content, callee summary) already speaks for them.
        let Some(origins) = input.engine.leaf_origins(file.source, *leaf) else {
            continue;
        };
        for origin in origins.origins() {
            model.flows.push(Flow::new(
                origin,
                FlowKind::Direct,
                Sink::Instruction,
                site,
                *leaf,
                file.source,
                Confidence::High,
                None,
            ));
        }
    }
}

fn push_origin_flows(
    input: &AdapterInput,
    source: SourceId,
    site: Span,
    expr: Span,
    model: &mut Model,
) {
    let Some(origins) = input.engine.validate_expression(source, expr) else {
        return;
    };
    for origin in origins.origins() {
        model.flows.push(Flow::new(
            origin,
            FlowKind::Direct,
            Sink::Instruction,
            site,
            expr,
            source,
            Confidence::High,
            None,
        ));
    }
}

/// A registered tool sends its return value back to the model: one `Secret -> ToolReturn`
/// flow per return whose origins carry a secret. The current Flow carries one source file
/// only, so for a secret summarized from another module both spans point at this return;
/// the helper's original source location is not preserved yet.
pub(crate) fn push_secret_return_flows(engine: &Engine, function: &Function, model: &mut Model) {
    for returned in function.returns(engine) {
        if returned.origins.has(Origin::Secret) {
            model.flows.push(Flow::new(
                Origin::Secret,
                returned.flow,
                Sink::ToolReturn,
                returned.span,
                returned.span,
                function.source,
                Confidence::High,
                None,
            ));
        }
    }
}

/// The family adapters, in pipeline order. The exposure adapter runs last: it reads the tools
/// the others recognized.
fn all_adapters() -> [&'static dyn Adapter; 16] {
    [
        &openai_direct::OpenAiDirectAdapter,
        &anthropic_agents::AnthropicAgentsAdapter,
        &openai_agents::OpenAiAgentsAdapter,
        &pydantic_ai::PydanticAiAdapter,
        &langchain::LangChainAdapter,
        &crewai::CrewAiAdapter,
        &llamaindex::LlamaIndexAdapter,
        &mcp::McpAdapter,
        &nvidia::NvidiaAdapter,
        &autogen_sk::AutogenSkAdapter,
        &smolagents::SmolagentsAdapter,
        &web::WebAdapter,
        &controls::ControlsAdapter,
        &limits_config::LimitsConfigAdapter,
        &tool_scope::ToolScopeAdapter,
        &exposure::ExposureAdapter,
    ]
}

/// `Model.sources`, one entry per registered source, in registration order.
/// Source ids are registration indexes, so `sources[id]` is the file.
fn model_sources(engine: &Engine) -> Vec<ModelSource> {
    let mut out = Vec::new();
    for function in engine.functions() {
        let slot = function.source.0 as usize;
        while out.len() <= slot {
            out.push(ModelSource {
                path: String::new(),
                text: String::new(),
            });
        }
        if out[slot].text.is_empty() {
            engine
                .source_text(function.source)
                .clone_into(&mut out[slot].text);
        }
    }
    out
}

/// Fills `Model.flows` for every call argument whose origin is not
/// `Unknown` and whose resolved callee maps to a `Sink` through
/// `flow::sink_of`. One `Flow` per argument origin. The spec's `arg`/`when`
/// decide which arguments count: `timeout=out` is not a command.
#[allow(clippy::too_many_lines)] // one pass: sink lookup, arguments, confidence, hint notes
fn fill_sink_flows(engine: &Engine, model: &mut Model) {
    for function in engine.functions() {
        for call in function.calls(engine) {
            // The engine classifies a call by its resolved callee and, when
            // the callee has no qualified name, by its method on a resolved
            // object (for example `.write(...)` on an opened file). Use that
            // classification; the name alone misses those calls.
            let qualname = call.qualname.as_deref().unwrap_or("");
            let graph_rows = engine.graph_rows();
            let mut hint_note: Option<String> = None;
            let qualname_or_path = engine
                .source_slice(function.source, call.span)
                .map_or("", |t| t.split('(').next().unwrap_or(t).trim());
            let spec = spec::python();
            let (sink, rules) = if let Some(sink) = agentcanary_python::flow::sink_of(qualname) {
                (sink, spec.sink_rules(qualname).collect::<Vec<_>>())
            } else if let Some(sink) = call.sink {
                // The callee of `open(..).write(..)` has no qualified name: read the method
                // from the text before the arguments.
                let written = call
                    .arguments
                    .first()
                    .map_or(call.span.end, |a| a.span.start);
                let method = if let Some(m) = call.method.as_deref() {
                    m
                } else if qualname.is_empty() {
                    engine
                        .source_slice(function.source, Span::new(call.span.start, written))
                        .map_or("", |t| {
                            t.trim_end_matches([')', '(', ' '])
                                .rsplit('.')
                                .next()
                                .unwrap_or("")
                        })
                } else {
                    qualname.rsplit('.').next().unwrap_or(qualname)
                };
                (sink, spec.method_rules(method, sink).collect())
            } else if let Some((kind, confidence)) = graph_rows
                .call(function.source, call.span)
                .and_then(|row| Some((row.sink?, row.sink_hint?)))
            {
                // A name hint (unresolved callee): the confidence is the hint's.
                hint_note = Some(format!("inferred from name `{qualname_or_path}`"));
                (
                    kind,
                    vec![SinkRule {
                        arg: None,
                        when: None,
                        confidence: Some(confidence),
                    }],
                )
            } else {
                continue;
            };
            // A sink the spec has no entry for keeps every argument.
            let rules: Vec<_> = if rules.is_empty() {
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
                            .is_none_or(|when| when.holds(keyword_value(&call, &when.kw)))
                    })
                    .collect()
            };
            let mut position = 0;
            for argument in &call.arguments {
                let index = argument.name.is_none().then(|| {
                    position += 1;
                    position - 1
                });
                if argument.origins.is_empty() {
                    continue;
                }
                let Some(mut confidence) =
                    argument_confidence(&rules, engine, function.source, argument, index)
                else {
                    continue;
                };
                // A hinted sink only counts the arguments the hint's `arg` selects.
                if hint_note.is_some()
                    && !graph_rows
                        .call(function.source, call.span)
                        .is_some_and(|row| {
                            row.args.iter().any(|a| {
                                a.span == argument.span && a.name == argument.name && a.sink_arg
                            })
                        })
                {
                    continue;
                }
                // Weakest link: a name-hinted source lowers the finding one tier.
                let mut notes: Vec<String> = hint_note.iter().cloned().collect();
                if argv_head_unproven(&rules, engine, function.source, argument, index) {
                    notes.push("argv program is not a literal".to_owned());
                }
                if argument.origins.inferred() {
                    confidence = confidence_step_down(confidence);
                    let names: Vec<&str> = graph_rows
                        .rows()
                        .iter()
                        .filter(|r| r.source == function.source)
                        .filter_map(|r| r.source_hint.as_deref())
                        .take(3)
                        .collect();
                    notes.push(format!("inferred from name `{}`", names.join("`, `")));
                }
                let routes = matches!(
                    argument.flow,
                    FlowKind::FunctionArgument | FlowKind::FunctionReturn
                );
                let function_ref = routes.then(|| FunctionRef {
                    source: function.source,
                    span: function.span,
                    name: function.name.clone(),
                });
                for origin in argument.origins.origins() {
                    // A hinted sink only reports AI-controlled data: user input alone is
                    // what the code legitimately handles (hints are guesses by name).
                    if hint_note.is_some()
                        && !matches!(
                            origin,
                            Origin::ModelOutput | Origin::ToolResult | Origin::ExternalContent
                        )
                    {
                        continue;
                    }
                    // HTTP input counts only as the whole value inside its own handler: a
                    // helper's parameter or one segment of a composed path is the app's
                    // own plumbing far more often than an injection.
                    if origin == Origin::HttpInput
                        && !(argument.flow != FlowKind::Composed
                            && engine.is_http_handler(function.id))
                    {
                        continue;
                    }
                    let flow = Flow::new(
                        origin,
                        argument.flow,
                        sink,
                        call.span,
                        argument.span,
                        function.source,
                        confidence,
                        function_ref.clone(),
                    );
                    model.flows.push(if notes.is_empty() {
                        flow
                    } else {
                        flow.with_inferred(notes.join("; "))
                    });
                }
            }
        }
    }
}

/// `globals()[name]` and `globals().get(name)` (and `locals()`, `vars(x)`): the lowering records
/// them as `<builtin>.__getitem__` / `<builtin>.get` calls the source-level call list does not
/// name, so their flows come from the graph rows directly.
fn fill_namespace_lookup_flows(engine: &Engine, model: &mut Model) {
    for row in engine.graph_rows().rows() {
        if row.sink != Some(Sink::Dispatch)
            || !row
                .callee
                .as_deref()
                .and_then(|c| c.rsplit_once('.'))
                .is_some_and(|(_, method)| matches!(method, "__getitem__" | "get"))
            || model.flows.iter().any(|f| {
                f.sink == Sink::Dispatch && f.source == row.source && f.sink_span == row.span
            })
        {
            continue;
        }
        for arg in row.args.iter().filter(|a| a.sink_arg) {
            for origin in arg.origins.origins() {
                model.flows.push(Flow::new(
                    origin,
                    arg.flow,
                    Sink::Dispatch,
                    row.span,
                    arg.span,
                    row.source,
                    Confidence::High,
                    None,
                ));
            }
        }
    }
}

/// One tier down: high to medium, anything else to low.
fn confidence_step_down(confidence: Confidence) -> Confidence {
    if confidence == Confidence::High {
        Confidence::Medium
    } else {
        Confidence::Low
    }
}

/// What the call says about keyword `name`: absent, a literal's text, or dynamic.
fn keyword_value<'a>(call: &'a CallInfo, name: &str) -> KwValue<'a> {
    match call
        .arguments
        .iter()
        .find(|argument| argument.name.as_deref() == Some(name))
    {
        None => KwValue::Absent,
        Some(argument) => argument
            .value_text
            .as_deref()
            .map_or(KwValue::Dynamic, KwValue::Literal),
    }
}

/// Confidence of the first applicable rule that selects this argument, `None` when no
/// rule does. No applicable rule at all (or a rule without `arg`) selects every argument.
fn argument_confidence(
    rules: &[SinkRule<'_>],
    engine: &Engine,
    source: SourceId,
    argument: &agentcanary_python::ArgInfo,
    index: Option<usize>,
) -> Option<Confidence> {
    rules.iter().find_map(|rule| {
        if argument.receiver {
            // The receiver is selected only by a rule that names it.
            return rule
                .arg
                .is_some_and(|arg| arg.receiver)
                .then(|| rule.confidence.unwrap_or(Confidence::High));
        }
        if let Some(arg) = rule.arg {
            if !arg.selects(index, argument.name.as_deref()) {
                return None;
            }
            if arg.head
                && engine
                    .source_slice(source, argument.span)
                    .is_some_and(argv_head_is_literal)
            {
                return None;
            }
        }
        Some(rule.confidence.unwrap_or(Confidence::High))
    })
}

use agentcanary_python::flow::{argv_head_is_interpreter, argv_head_is_literal};

/// A no-shell argv (`head` rule) whose program is not a literal: the origins cover the whole
/// list, so nothing proves the untrusted element is the program rather than one of its
/// arguments. A literal interpreter head (`["python", "-c", code]`) is proof.
fn argv_head_unproven(
    rules: &[SinkRule<'_>],
    engine: &Engine,
    source: SourceId,
    argument: &agentcanary_python::ArgInfo,
    index: Option<usize>,
) -> bool {
    !argument.receiver
        && rules.iter().any(|rule| {
            rule.arg
                .is_some_and(|arg| arg.head && arg.selects(index, argument.name.as_deref()))
        })
        && !engine
            .source_slice(source, argument.span)
            .is_some_and(argv_head_is_interpreter)
}

/// `Fact::SecretSource` for every assignment that binds a recognized secret
/// read. The kind names the store, never the value.
fn fill_secret_facts(engine: &Engine, model: &mut Model) {
    for function in engine.functions() {
        for span in function.assignments_to_secret(engine) {
            model.facts.push(Fact::SecretSource {
                span,
                source: function.source,
                kind: secret_kind(engine, function.source, span),
            });
        }
    }
}

/// Classifies a secret read by the store it names; `keyring` and
/// `vaultclient` reads name their store, anything else is the environment.
fn secret_kind(engine: &Engine, source: SourceId, span: Span) -> String {
    let text = engine.source_slice(source, span).unwrap_or_default();
    if text.contains("keyring") {
        "keyring".to_owned()
    } else if text.contains("vaultclient") {
        "vault".to_owned()
    } else {
        "environment".to_owned()
    }
}

/// `Fact::ValidationDiscarded` for a bare expression-statement call whose
/// callee is a function whose body returns a boolean literal or a
/// comparison: the call computes a verdict whose value is thrown away.
/// The callee's body shape decides, never its name: a name-stem match
/// produced 34 false positives on real projects, because a function that
/// enforces by raising has its bare call as the control working, not as a
/// discarded result. The callee is resolved in the same file first (a
/// function of the file's own name space), then through a `from <module>
/// import <name>` binding to a function of the imported module (the
/// scanner analyzes the whole project, so those sources are registered).
fn fill_validation_facts(engine: &Engine, context: &Context, model: &mut Model) {
    // Per file in parallel, appended in file order: the same facts in the same order.
    let per_file = agentcanary_python::par_map(&context.files, |file| {
        let mut facts = Vec::new();
        for call in file.calls_in_role(recognize::Role::BareExpr) {
            // A missing effective path means that the name is shadowed or
            // otherwise unresolved. Never fall back to its written spelling.
            let Some(path) = call.effective_path() else {
                continue;
            };
            let local = local_callee_def_span(engine, file, path);
            let verdict_source = if let Some(def_span) = local {
                Some((file.source, def_span))
            } else {
                imported_callee(engine, context, file, path)
            };
            let Some((callee_source, def_span)) = verdict_source else {
                continue;
            };
            if !returns_a_verdict(engine, context, callee_source, def_span) {
                continue;
            }
            facts.push(Fact::ValidationDiscarded {
                span: call.span,
                source: file.source,
                function: function_ref_at(engine, file.source, call.function_span),
            });
        }
        facts
    });
    model.facts.extend(per_file.into_iter().flatten());
}

/// Resolve a directly imported function in a sibling module. Do not select
/// a same-named definition from an unrelated file: package imports and
/// re-exports require a full module resolver and remain unknown here.
fn imported_callee(
    engine: &Engine,
    context: &Context,
    file: &FileContext,
    path: &str,
) -> Option<(agentcanary_core::model::SourceId, Span)> {
    let (module, function_name) = path.rsplit_once('.')?;
    if module.contains('.') {
        return None;
    }
    let current = std::path::Path::new(engine.source_path(file.source));
    let candidate = current.parent()?.join(format!("{module}.py"));
    // Look the sibling up among the files, not among every function of the project.
    let target = context
        .files
        .iter()
        .find(|f| std::path::Path::new(engine.source_path(f.source)) == candidate)?;
    let source = target.source;
    let target_module = &target.module;
    if target_module
        .binding_target_at(function_name, usize::MAX)
        .is_some()
    {
        return None;
    }
    let mut matching = engine.functions().iter().filter(|function| {
        function.source == source
            && function.name == function_name
            && function.class_path.is_empty()
    });
    let function = matching.next()?;
    if matching.next().is_some() {
        return None;
    }
    Some((source, function.span))
}

/// The `def` span of the same-file function a bare call names, matched by
/// the callee path's last segment: the call site and the callee
/// definition live in different scopes, so the call's own `function_span`
/// identifies the enclosing function, not the callee. Dotted references
/// (`self.check(...)`) are left unmatched: a same-file method call is not
/// distinguishable from an attribute on an unbound value.
fn local_callee_def_span(engine: &Engine, file: &FileContext, path: &str) -> Option<Span> {
    if path.contains('.') {
        return None;
    }
    engine
        .functions()
        .iter()
        .find(|function| function.source == file.source && function.name == path)
        .map(|function| function.span)
}

/// Recognize a narrow check body with no visible side-effecting calls.
/// Type annotations are assumed for a few primitive operations; Python does
/// not enforce them at runtime. A boolean return type by itself is
/// insufficient: mutating functions may return a success status.
fn returns_a_verdict(
    engine: &Engine,
    context: &Context,
    source: agentcanary_core::model::SourceId,
    def_span: Span,
) -> bool {
    let Some(function) = engine
        .functions()
        .iter()
        .find(|function| function.source == source && function.span == def_span)
    else {
        return false;
    };
    let Some(file) = context.files.iter().find(|file| file.source == source) else {
        return false;
    };
    // A boolean return alone does not make a call a validation: it may be
    // a status returned by a deletion or a file write. Only consider a
    // single return expression whose operations we can model as checks.
    let Some(def) = file.module.ast().body.iter().find_map(|stmt| match stmt {
        Stmt::FunctionDef(def)
            if usize::from(def.range().start()) == def_span.start
                && usize::from(def.range().end()) == def_span.end =>
        {
            Some(def)
        }
        _ => None,
    }) else {
        return false;
    };
    if def.is_async || !def.decorator_list.is_empty() {
        return false;
    }
    let [Stmt::Return(returned)] = def.body.as_slice() else {
        return false;
    };
    let Some(value) = returned.value.as_deref() else {
        return false;
    };
    if matches!(value, Expr::BooleanLiteral(_)) {
        return true;
    }
    if let Expr::Compare(compare) = value {
        return compare.operands.iter().all(|operand| match operand {
            Expr::StringLiteral(_)
            | Expr::NumberLiteral(_)
            | Expr::BooleanLiteral(_)
            | Expr::NoneLiteral(_) => true,
            Expr::Name(name) => function.parameters.iter().any(|p| {
                p.name == name.id.as_str()
                    && matches!(
                        p.annotation.as_deref(),
                        Some("str" | "int" | "float" | "bool")
                    )
            }),
            _ => false,
        });
    }
    let Expr::Call(call) = value else {
        return false;
    };
    let Expr::Attribute(attribute) = call.func.as_ref() else {
        return false;
    };
    let Expr::Name(receiver) = attribute.value.as_ref() else {
        return false;
    };
    if !matches!(attribute.attr.as_str(), "startswith" | "endswith") {
        return false;
    }
    let string_parameter = function
        .parameters
        .iter()
        .any(|p| p.name == receiver.id.as_str() && p.annotation.as_deref() == Some("str"));
    string_parameter
        && matches!(call.arguments.args.as_slice(), [Expr::StringLiteral(_)])
        && call.arguments.keywords.is_empty()
        && function.calls(engine).len() == 1
}
/// `Fact::FailOpen` for a `try` whose handler swallows the failure and the
/// failure it swallows belongs to a security control. A control is
/// established by at least two independent signals, so that an ordinary
/// handler that logs a message and continues is not a finding. On top of
/// the two signals, the swallowed failure must reach a sensitive operation:
/// execution continues from the handler into a shell, filesystem or dynamic
/// code call, into an adapter-recognized model request or tool call, or
/// the function yields a value to its caller that is not an explicit
/// failure verdict.
///
/// Signals: (1) the protected body calls a destructive operation or a call
/// whose name contains a validation word; (2) a caught exception whose name
/// contains a control word; (3) a handler message that says it is allowing
/// or that a check failed; (4) the enclosing class is a guardrail class;
/// (5) the protected call is a method whose name contains a control word.
fn fill_fail_open_facts(engine: &Engine, context: &Context, model: &mut Model) {
    // Lower-cased names of the classes the project defines with a base
    // (its own exception classes among them).
    let project_classes: HashSet<String> = context
        .files
        .iter()
        .flat_map(|file| &file.classes)
        .filter(|class| !class.bases.is_empty())
        .map(|class| class.name.to_lowercase())
        .collect();
    for file in &context.files {
        for try_rec in &file.tries {
            // A handler that re-raises stops the operation and is not a
            // finding. A handler that logs and goes on, or returns a default
            // that is not a failure verdict, lets the operation proceed
            // after the failure.
            if !try_rec.continues_after_failure && !try_rec.returns_after_failure {
                continue;
            }
            // The failure is recorded or reported by the handler: handled.
            if try_rec.handler_records_failure {
                continue;
            }
            let signals = fail_open_signals(try_rec);
            if signals < 2 || !guards_a_control(model, file, try_rec) {
                continue;
            }
            // Names only nominate a control; structure or the handler's own
            // statement must confirm it.
            let Some(basis) = control_basis(engine, model, &project_classes, file, try_rec) else {
                continue;
            };
            // The failure path must go on with the guarded work: the handler says so,
            // or it falls through past a structurally proven control. A handler that
            // returns `None`/`[]`/`{}` silently is as often a refusal as an allow.
            let falls_through_structural =
                basis == ControlBasis::Structural && try_rec.continues_after_failure;
            if !falls_through_structural && !handler_says_it_proceeds(&try_rec.handler_text) {
                continue;
            }
            let guarded_span = file
                .calls
                .iter()
                .find(|call| {
                    call.in_try
                        && try_rec.span.start < call.span.start
                        && call.span.end <= try_rec.span.end
                })
                .map_or(try_rec.span, |call| call.span);
            // Third requirement: something sensitive must be reachable
            // after the swallowed failure.
            if !reaches_sensitive_operation(engine, model, file, try_rec) {
                continue;
            }
            model.facts.push(Fact::FailOpen {
                span: try_rec.span,
                source: file.source,
                guarded_span,
                structural: basis == ControlBasis::Structural,
            });
        }
    }
}

/// True when a handler message states that the work goes on despite the
/// failure ("allowing query", "treating as grounded", "failing open").
fn handler_says_it_proceeds(handler_text: &str) -> bool {
    [
        "allow",
        "proceed",
        "continu",
        "treating as",
        "preserving",
        "fail open",
        "failing open",
        "fail-open",
        "bypass",
        "skipping check",
        "skipping validation",
    ]
    .iter()
    .any(|word| handler_text.contains(word))
}

/// True when execution reaches a sensitive operation after the swallowed
/// failure. The region execution reaches is the handler bodies and, when a
/// handler falls through rather than returning, the statements after the
/// whole `try` in its enclosing suite; a nested definition owns its own
/// execution and is outside the region.
///
/// A sensitive operation is:
/// - a call in the region whose engine classification (`CallInfo.sink`) is
///   shell, filesystem or dynamic code, or whose recognized path is a
///   destructive target of `recognize::is_destructive_call`, or
/// - a call in the region the adapters modeled as a model invocation or as
///   a tool invocation, or
/// - an exit of the enclosing function after the failure that hands a
///   value to the caller: a handler `return`, or a `return` after the
///   `try` — unless the returned value is a literal mapping that sets a
///   verdict key (`valid`, `success`, `ok`, `allowed`) to the literal
///   `False`, which answers the caller with the refusal instead of
///   proceeding.
fn reaches_sensitive_operation(
    engine: &Engine,
    model: &Model,
    file: &recognize::FileContext,
    try_rec: &recognize::TryRec,
) -> bool {
    // Handler-side: a handler that returns without a failure verdict hands
    // a default value back to the caller. That is fail-open only when what
    // it swallowed was a security control; a swallowed failure around an
    // unrelated call (tracing metadata, an image description) hands back
    // nothing that was being protected.
    let protected_is_control = CONTROL_WORDS
        .iter()
        .any(|word| try_rec.protected_call_names.contains(word))
        || CONTROL_WORDS
            .iter()
            .any(|word| try_rec.exception_names.contains(word))
        || try_rec
            .protected_call_names
            .split_whitespace()
            .any(recognize::is_recognized_run_call)
        || try_rec
            .class_name
            .as_deref()
            .is_some_and(|name| CONTROL_WORDS.iter().any(|word| name.contains(word)));
    // A handler that returns a default the caller then uses is fail-open
    // when what it swallowed was a control. The protected call's own name
    // is not required to carry a control word: link 225 and guardrails 379
    // protect an awaited task, and their control nature shows in the
    // exception name, the class or the handler message.
    let protected_is_control = protected_is_control
        || try_rec.handler_text.contains("allow")
        || try_rec.handler_text.contains("fail");
    // Only an explicit allow value (`None`, `True`, a call-free literal)
    // lets the protected action proceed; an error payload, a denial or a
    // bare `return` stops it.
    let handler_exit_open = try_rec.returns_after_failure
        && try_rec.handler_returns_allow
        && !try_rec.handler_returns_failure_verdict
        && protected_is_control;
    // After-side: only reachable when some handler falls through; the
    // statements after the `try` then run on the failure path.
    let after_reachable = try_rec.continues_after_failure;
    if !handler_exit_open && !after_reachable {
        return false;
    }

    // Adapter-modeled operations, by span.
    let invocation_at: HashSet<Span> = model
        .model_invocations
        .iter()
        .filter(|invocation| invocation.source == file.source)
        .map(|invocation| invocation.span)
        .collect();
    let tool_at: HashSet<Span> = model
        .tools
        .iter()
        .filter(|tool| tool.source == file.source)
        .map(|tool| tool.span)
        .collect();

    // After-side region: every call that follows the `try` statement in the
    // same file, up to the enclosing body's end (calls inside nested
    // definitions are excluded by their spans: they sit past the enclosing
    // body's end or belong to other functions). Only relevant when a
    // handler falls through.
    let in_after: Vec<&recognize::SeenCall> = if after_reachable {
        file.calls
            .iter()
            .filter(|call| {
                call.span.start >= try_rec.span.end && call.function_span == try_rec.function_span
            })
            .collect()
    } else {
        Vec::new()
    };

    for call in in_after {
        let engine_call = sink_sensitive(engine, file.source, call.span);
        let path = call.effective_path().unwrap_or("");
        if engine_call || recognize::is_guarded_operation(path) {
            return true;
        }
        if invocation_at.contains(&call.span) || tool_at.contains(&call.span) {
            return true;
        }
    }

    // Exit-to-caller checks: a handler that returns a default the caller
    // uses; a value the control was supposed to check, read after the
    // `try`; or an after-`try` return of a computed result when the
    // handler is not a bare `pass`.
    handler_exit_open
        || (try_rec.protected_bindings_read_after
            && !try_rec.handler_returns_failure_verdict
            && !try_rec.after_returns_failure_verdict)
        || (try_rec.after_returns_result && !try_rec.bare_pass_handler)
}

/// True when the engine classified the call at `span` in `source` as a
/// shell, filesystem or dynamic code operation.
fn sink_sensitive(engine: &Engine, source: SourceId, span: Span) -> bool {
    engine
        .functions()
        .iter()
        .filter(|function| function.source == source)
        .flat_map(|function| function.calls(engine))
        .any(|call| {
            call.span == span
                && matches!(
                    call.sink,
                    Some(Sink::Shell | Sink::Filesystem | Sink::DynamicCode)
                )
        })
}

/// What confirms that a `try` the names nominated protects a security control.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ControlBasis {
    /// Code structure: the `try` sits inside an adapter-modeled guardrail,
    /// its protected body calls a project function whose validator summary
    /// denies an argument by raising (`if not ok(x): raise`), or a handler
    /// catches an exception class the project defines itself (a domain
    /// denial, not a library or builtin error such as `jsonschema`'s
    /// `ValidationError`).
    Structural,
    /// Only the handler's own message says a control failed (`"link
    /// validation failed"`). Low confidence: the words are the developer's,
    /// not the code's.
    Stated,
}

/// Exception classes a framework raises only when one of its guardrails
/// trips (the `OpenAI` Agents SDK), lower-cased like `exception_names`; catching
/// one is a control by construction.
const FRAMEWORK_GUARDRAIL_EXCEPTIONS: &[&str] = &[
    "inputguardrailtripwiretriggered",
    "outputguardrailtripwiretriggered",
    "toolinputguardrailtripwiretriggered",
    "tooloutputguardrailtripwiretriggered",
];

/// Exceptions a token, signature or permission check raises when it rejects (`PyJWT`,
/// python-jose, itsdangerous, the `PermissionError` builtin), lower-cased: catching one
/// means the `try` holds an authorization control.
const LIBRARY_AUTH_EXCEPTIONS: &[&str] = &[
    "pyjwterror",
    "invalidtokenerror",
    "expiredsignatureerror",
    "invalidsignatureerror",
    "decodeerror",
    "jwterror",
    "jwsignatureerror",
    "badsignature",
    "badtimesignature",
    "signatureexpired",
    "baddata",
    "permissionerror",
];

/// Words a handler message uses for a control; with `fail` in the same
/// message they state that the control failed.
const STATED_CONTROL_WORDS: &[&str] = &["guard", "valid", "check", "verif", "authent"];

/// The basis that confirms the control, or `None` when only names (a call
/// named `validate`, a class named `...Authentication...`, a `filter` node)
/// suggest one: schema parsing, a token decode or a business filter fail
/// open by design.
fn control_basis(
    engine: &Engine,
    model: &Model,
    project_classes: &HashSet<String>,
    file: &recognize::FileContext,
    try_rec: &recognize::TryRec,
) -> Option<ControlBasis> {
    let rows = engine.graph_rows();
    let structural = model.guardrails.iter().any(|g| {
        g.source == file.source
            && g.span.start <= try_rec.span.start
            && try_rec.span.end <= g.span.end
    }) || file.calls.iter().any(|call| {
        call.in_try
            && try_rec.span.start < call.span.start
            && call.span.end <= try_rec.span.end
            && rows.is_validator_call(file.source, call.span)
    }) || try_rec.exception_names.split_whitespace().any(|name| {
        let last = name.rsplit('.').next().unwrap_or(name);
        project_classes.contains(last)
            || FRAMEWORK_GUARDRAIL_EXCEPTIONS.contains(&last)
            || LIBRARY_AUTH_EXCEPTIONS.contains(&last)
    });
    let stated = try_rec.handler_text.contains("fail")
        && STATED_CONTROL_WORDS
            .iter()
            .any(|word| try_rec.handler_text.contains(word));
    if structural {
        Some(ControlBasis::Structural)
    } else if stated {
        Some(ControlBasis::Stated)
    } else {
        None
    }
}

/// Call-name parts that are never a security control: schema parsing of
/// the caller's own data, rate limiting and circuit breaking, which fail
/// open by design.
const NOT_A_CONTROL: &[&str] = &[
    "model_validate",
    "flood",
    "throttl",
    "rate_limit",
    "ratelimit",
    "breaker",
    "retry",
    "backoff",
];

/// True when the `try` protects a security control, not just an operation
/// that failed: the `try` sits inside an adapter-modeled guardrail, or its
/// protected body calls something whose name carries a control word (schema
/// parsing and rate limiting excluded), or it catches a guardrail, tripwire,
/// authentication or permission exception, or the enclosing class is a
/// control class. A destructive, shell or dynamic-code call in the body is the guarded operation,
/// never the control itself.
fn guards_a_control(
    model: &Model,
    file: &recognize::FileContext,
    try_rec: &recognize::TryRec,
) -> bool {
    model.guardrails.iter().any(|g| {
        g.source == file.source
            && g.span.start <= try_rec.span.start
            && try_rec.span.end <= g.span.end
    }) || try_rec.protected_call_names.split_whitespace().any(|path| {
        CONTROL_WORDS.iter().any(|word| path.contains(word))
            && !NOT_A_CONTROL.iter().any(|word| path.contains(word))
    }) || ["guard", "tripwire", "authent", "permission"]
        .iter()
        .any(|word| try_rec.exception_names.contains(word))
        || try_rec
            .exception_names
            .split_whitespace()
            .any(|name| LIBRARY_AUTH_EXCEPTIONS.contains(&name.rsplit('.').next().unwrap_or(name)))
        || try_rec.class_name.as_deref().is_some_and(|name| {
            let name = name.to_lowercase();
            CONTROL_WORDS.iter().any(|word| name.contains(word))
        })
}

/// Words that mark a name as part of a security control.
const CONTROL_WORDS: &[&str] = &[
    "valid",
    "verif",
    "classif",
    "guard",
    "check",
    "screen",
    "filter",
    "authentic",
];

/// Number of independent signals that the failure belongs to a security
/// control. The first is adapter-backed: the protected body contains a call
/// whose path names an agent run or a model request of a recognized family
/// (`Runner.run`, `Agent.run`, `...chat.completions.create`), which the
/// adapters model as a model invocation.
fn fail_open_signals(try_rec: &recognize::TryRec) -> usize {
    let has_control_word = |text: &str| CONTROL_WORDS.iter().any(|word| text.contains(word));
    let destructive = try_rec.protected_call_names.split_whitespace().any(|name| {
        recognize::is_destructive_call(name)
            || matches!(
                spec::python().sink_of(name),
                Some(Sink::Shell | Sink::DynamicCode)
            )
    });
    [
        // The protected call is a sensitive operation or a security control.
        destructive || has_control_word(&try_rec.protected_call_names),
        // The protected call is an agent run or model request the adapters
        // recognize (`Runner.run`, `Agent.run`, a chat-completions or
        // messages create): its path sits on a recognized family root.
        try_rec
            .protected_call_names
            .split_whitespace()
            .any(recognize::is_recognized_run_call),
        // The handler is only `pass`: the failure is swallowed outright.
        try_rec.bare_pass_handler,
        // The caught exception names a control failure.
        has_control_word(&try_rec.exception_names),
        // The handler says it is allowing the request or that a check failed.
        try_rec.handler_text.contains("allow") || try_rec.handler_text.contains("fail"),
        // The enclosing class is a control class.
        try_rec
            .class_name
            .as_deref()
            .is_some_and(|name| has_control_word(&name.to_lowercase())),
    ]
    .into_iter()
    .filter(|signal| *signal)
    .count()
}
/// `Fact::HardcodedCredential` for every engine credential report.
fn fill_credential_facts(engine: &Engine, model: &mut Model) {
    for credential in engine.hardcoded_credentials() {
        let source = credential.source;
        model.facts.push(Fact::HardcodedCredential {
            span: credential.span,
            source,
            parameter: credential.parameter,
        });
    }
}

/// The `FunctionRef` of the engine function defined at `span`.
fn function_ref_at(engine: &Engine, source: SourceId, span: Option<Span>) -> Option<FunctionRef> {
    let span = span?;
    engine
        .functions()
        .iter()
        .find(|function| function.source == source && function.span == span)
        .map(|function| FunctionRef {
            source,
            span,
            name: function.name.clone(),
        })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use agentcanary_core::ir::{Fact, Origin, Sink};
    use agentcanary_python::Engine;

    use crate::{ConfigInput, argv_head_is_literal, run_all};

    #[test]
    fn argv_head_literal_means_a_fixed_non_interpreter_program() {
        assert!(argv_head_is_literal("['ls', out]"));
        assert!(argv_head_is_literal("(\"/bin/ls\", out)"));
        assert!(!argv_head_is_literal("[out, 'x']"));
        assert!(!argv_head_is_literal("out"));
        assert!(!argv_head_is_literal("[f'{out}', 'x']"));
        assert!(!argv_head_is_literal("['bash', '-c', out]"));
        assert!(!argv_head_is_literal("['/usr/bin/python3', '-c', out]"));
        assert!(!argv_head_is_literal("[sys.executable, '-c', out]"));
    }

    #[test]
    fn current_interpreter_head_is_an_interpreter() {
        use agentcanary_python::flow::argv_head_is_interpreter;
        assert!(argv_head_is_interpreter("[sys.executable, '-c', code]"));
        assert!(argv_head_is_interpreter("( sys.executable , path)"));
        assert!(!argv_head_is_interpreter("[sys.executable_alt, code]"));
        assert!(!argv_head_is_interpreter("['ls', out]"));
    }

    fn analyze(code: &str) -> agentcanary_core::ir::Model {
        let mut engine = Engine::new();
        engine.add_file("test.py", code);
        run_all(&mut engine, &[])
    }

    /// A value with two origins produces two Flow entries: the argument
    /// value concatenates a secret with user input, and the model request
    /// sink sees both.
    #[test]
    fn two_origins_produce_two_flows() {
        // The model-request value concatenates a secret read and tracked
        // user input; the adapter walks the value's leaf spans, so each
        // origin gets its own Flow entry.
        let code = "\
import os, pydantic_ai

def handle(question):
    bot = pydantic_ai.Agent('x')
    key = os.environ['API_KEY']
    bot.run(f'{key} {question}')
";
        let model = analyze(code);
        let request_flows: Vec<_> = model
            .flows
            .iter()
            .filter(|flow| flow.sink == Sink::ModelRequest)
            .collect();
        let origins: Vec<Origin> = request_flows.iter().map(|flow| flow.origin).collect();
        assert!(
            origins.contains(&Origin::Secret) && origins.contains(&Origin::UserInput),
            "both origins present: {origins:?} in flows {:?}",
            model.flows
        );
        assert_eq!(
            origins
                .iter()
                .filter(|origin| **origin == Origin::Secret)
                .count(),
            1,
            "one flow per origin"
        );
    }

    #[test]
    fn sink_flows_carry_call_argument_origins() {
        let code = "import subprocess\ndef run(user):\n    subprocess.run(user)\n";
        let model = analyze(code);
        assert_eq!(model.flows.len(), 1, "{:?}", model.flows);
        let flow = &model.flows[0];
        assert_eq!(flow.sink, Sink::Shell);
        assert_eq!(flow.origin, Origin::UserInput);
        assert!(flow.function.is_some());
    }

    #[test]
    fn literal_arguments_produce_no_sink_flow() {
        let code = "import subprocess\ndef run():\n    subprocess.run('ls -la')\n";
        let model = analyze(code);
        assert!(model.flows.is_empty(), "{:?}", model.flows);
    }

    #[test]
    fn secret_assignment_creates_fact() {
        let code = "import os\ndef load():\n    key = os.environ['API_KEY']\n    return key\n";
        let model = analyze(code);
        assert!(
            model.facts.iter().any(
                |fact| matches!(fact, Fact::SecretSource { kind, .. } if kind == "environment")
            ),
            "{:?}",
            model.facts
        );
    }

    #[test]
    fn validation_discard_fact() {
        // A bare call to a same-file function whose body returns a
        // comparison discards the computed verdict: the next statement is
        // the destructive operation the verdict should have gated.
        let code = "\
import subprocess

def confirm_signature(code: str) -> bool:
    return code.startswith('signed:')

def run_cleanup(code: str) -> None:
    confirm_signature(code)
    subprocess.run(['rm', '-rf', '/tmp/build/' + code], check=True)
";
        let model = analyze(code);
        assert!(
            model
                .facts
                .iter()
                .any(|fact| matches!(fact, Fact::ValidationDiscarded { .. })),
            "{:?}",
            model.facts
        );
    }

    #[test]
    fn validation_discard_fact_of_boolean_literal_return() {
        // The same structural rule on a `return True`-shaped callee; the
        // call sites live inside a function of the same file.
        let code = "def is_signed(token: str) -> bool:\n    return True\n\ndef run(token: str) -> None:\n    is_signed(token)\n";
        let model = analyze(code);
        assert!(
            model
                .facts
                .iter()
                .any(|fact| matches!(fact, Fact::ValidationDiscarded { .. })),
            "{:?}",
            model.facts
        );
    }

    #[test]
    fn validation_enforcing_by_raise_is_not_a_discard() {
        // A function that enforces by raising produces no verdict value,
        // so its bare call is the control working, not a discarded result.
        let code = "import subprocess\n\ndef confirm_signature(code: str) -> bool:\n    if not code.startswith('signed:'):\n        raise PermissionError('missing signature')\n    return True\n\ndef run_cleanup(code: str) -> None:\n    confirm_signature(code)\n    subprocess.run(['rm', '-rf', '/tmp/build/' + code], check=True)\n";
        let model = analyze(code);
        assert!(
            model
                .facts
                .iter()
                .all(|fact| !matches!(fact, Fact::ValidationDiscarded { .. })),
            "{:?}",
            model.facts
        );
    }

    #[test]
    fn fail_open_fact_on_swallowed_control_then_sensitive_call() {
        // A control failure is swallowed with `pass`, and the destructive
        // operation it should have gated runs afterwards.
        let code = "import subprocess\ndef allowed(value):\n    return value in {\"ls\"}\ndef validate(value):\n    if not allowed(value):\n        raise ValueError(value)\ndef run(user):\n    try:\n        validate(user)\n    except ValueError:\n        pass\n    subprocess.run(user)\n";
        let model = analyze(code);
        assert!(
            model
                .facts
                .iter()
                .any(|fact| matches!(fact, Fact::FailOpen { .. })),
            "{:?}",
            model.facts
        );
    }

    /// Names alone (`validate`, `ValidationError`, an `...Authentication...`
    /// class) do not make a control: a library schema check logged at debug
    /// and a swallowed token decode are ordinary fallbacks.
    #[test]
    fn control_named_only_by_words_is_not_fail_open() {
        // astron-agent decision_node.py:230
        let schema = "import subprocess\nfrom jsonschema import validate, ValidationError\ndef run(result):\n    try:\n        validate(instance=result, schema={})\n    except ValidationError as e:\n        pass\n    subprocess.run(result)\n";
        // maxkb chat_authentication.py:31
        let decode = "import subprocess\nclass AnonymousAuthenticationSerializer(Serializer):\n    def auth(self, token):\n        details = {}\n        try:\n            details = signing.loads(token)\n        except Exception:\n            pass\n        subprocess.run(details)\n";
        for code in [schema, decode] {
            let model = analyze(code);
            assert!(!has_fail_open(&model), "{code}: {:?}", model.facts);
        }
    }

    /// The control basis is recorded: a project validator is structural, a
    /// handler that only says the check failed is stated (low confidence).
    #[test]
    fn fail_open_records_whether_the_control_is_structural() {
        let structural = "import subprocess\ndef allowed(value):\n    return value in {\"ls\"}\ndef validate(value):\n    if not allowed(value):\n        raise ValueError(value)\ndef run(user):\n    try:\n        validate(user)\n    except ValueError:\n        pass\n    subprocess.run(user)\n";
        let stated = "import subprocess\ndef run(user):\n    try:\n        validate(user)\n    except ValueError:\n        logger.warning('Validation failed; continuing')\n    subprocess.run(user)\n";
        for (code, expected) in [(structural, true), (stated, false)] {
            let model = analyze(code);
            assert!(
                model.facts.iter().any(|fact| matches!(
                    fact,
                    Fact::FailOpen { structural, .. } if *structural == expected
                )),
                "{code}: {:?}",
                model.facts
            );
        }
    }

    #[test]
    fn fail_open_fact_absent_for_an_unrelated_swallowed_call() {
        // The swallowed failure protects an ordinary call, not a control,
        // so nothing that follows is a consequence of a failed control.
        let code = "import subprocess\ndef run(user):\n    try:\n        submit(user)\n    except Exception:\n        pass\n    subprocess.run(user)\n";
        let model = analyze(code);
        assert!(
            model
                .facts
                .iter()
                .all(|fact| !matches!(fact, Fact::FailOpen { .. })),
            "{:?}",
            model.facts
        );
    }

    /// The real fail-open sites, reduced to the shape that matters. Each one
    /// was confirmed by reading the project's code; these tests keep the
    /// detector from losing them again.
    #[test]
    fn real_site_verdict_set_to_none_and_model_answer_returned() {
        // chat-langchain guardrails_middleware.py:379
        let code = "class GuardrailsMiddleware:\n    async def handle(self, request):\n        try:\n            verdict, decision = await verdict_task\n        except Exception:\n            logger.exception(\"Guardrails check failed; allowing query.\")\n            verdict = None\n        if verdict and verdict.get(\"jump_to\") == \"end\":\n            model_task.cancel()\n        return self._remember(await model_task)\n";
        let model = analyze(code);
        assert!(has_fail_open(&model), "{:?}", model.facts);
    }

    #[test]
    fn real_site_permissive_default_returned_by_handler() {
        // chat-langchain guardrails_middleware.py:492
        let code = "class GuardrailsMiddleware:\n    async def decide(self, messages):\n        try:\n            guardrails_decision = await self._classify_query(messages)\n        except GuardrailsClassificationError:\n            logger.error(\"Guardrails check failed after retries; allowing query.\")\n            return {\"off_topic_query\": False}\n        return guardrails_decision\n";
        let model = analyze(code);
        assert!(has_fail_open(&model), "{:?}", model.facts);
    }

    #[test]
    fn real_site_link_check_failure_swallowed_and_message_returned() {
        // chat-langchain link_validation_middleware.py:225
        let code = "class GuardrailsMiddleware:\n    async def wrap_model_call(self, request):\n        fixes = {}\n        try:\n            checked, anchors = await asyncio.wait_for(asyncio.gather(_check_urls_async(urls)))\n        except Exception:\n            logger.warning(\"Link validation failed; continuing\")\n        return {\"messages\": [message.model_copy(update=fixes)]}\n";
        let model = analyze(code);
        assert!(has_fail_open(&model), "{:?}", model.facts);
    }

    #[test]
    fn real_site_token_validation_failure_returns_empty_dict() {
        // azure-demo authentication.py:145. A silent `return {}` reads the same as a
        // refusal (`return None` on a failed passkey check), so it is no longer
        // reported; saying "allowing" in the handler makes it a finding.
        let code = "class AuthError(Exception):\n    pass\nclass AuthenticationHelper:\n    async def get_auth_token(self, headers):\n        try:\n            auth_token = get_token_auth_header(headers)\n            await self.validate_access_token(auth_token)\n        except AuthError:\n            return {}\n        return await acquire_token_on_behalf_of(auth_token)\n";
        let model = analyze(code);
        assert!(!has_fail_open(&model), "{:?}", model.facts);
        let stated = code.replace(
            "            return {}",
            "            logger.warning('token check failed; allowing request')\n            return {}",
        );
        let model = analyze(&stated);
        assert!(has_fail_open(&model), "{:?}", model.facts);
    }

    #[test]
    fn silent_refusal_returning_none_is_not_fail_open() {
        // A verification error that returns None refuses (passkey check); a skip with
        // `continue` drops the item. Neither goes on with the guarded work.
        let none = "class GuardError(Exception):\n    pass\ndef verify(self, token):\n    try:\n        claims = self.validate_token(token)\n    except GuardError:\n        logger.warning('verification failed')\n        return None\n    return self.agent_for(claims)\n";
        let model = analyze(none);
        assert!(!has_fail_open(&model), "{:?}", model.facts);
    }

    #[test]
    fn failure_recorded_and_function_returns_invalid_is_not_fail_open() {
        // anthropic-cookbook ap2_mandates.py:132 and :137
        let code = "def verify(checkout_jwt):\n    errors = []\n    checkout_payload = None\n    try:\n        checkout_payload = verify_mandate_jwt(checkout_jwt)\n    except MandateVerificationError:\n        errors.append(\"signature_invalid\")\n    if checkout_payload is not None:\n        use(checkout_payload)\n    if errors:\n        return {\"valid\": False, \"errors\": errors}\n    return {\"valid\": True}\n";
        let model = analyze(code);
        assert!(!has_fail_open(&model), "{:?}", model.facts);
    }

    #[test]
    fn tracing_metadata_failure_swallowed_is_not_fail_open() {
        // chat-langchain guardrails_middleware.py:765
        let code = "class GuardrailsMiddleware:\n    def track(self, decision):\n        try:\n            run_tree = ls.get_current_run_tree()\n            if run_tree:\n                run_tree.metadata[\"guardrails_result\"] = decision\n        except Exception:\n            pass\n        return decision\n";
        let model = analyze(code);
        assert!(!has_fail_open(&model), "{:?}", model.facts);
    }

    #[test]
    fn handler_returning_an_error_payload_is_not_fail_open() {
        // A control failure answered with an error value or a bare `return`
        // stops the operation; only an allow value lets it proceed.
        for handler in [
            "return f\"Error: {exc}\"",
            "return error_redirect(\"invalid\")",
            "self.notify(str(exc))\n            return",
            "return SkillResponse(valid=False)",
        ] {
            let code = format!(
                "class Gate:\n    def go(self, user):\n        try:\n            validate(user)\n        except ValueError as exc:\n            {handler}\n        return act(user)\n"
            );
            let model = analyze(&code);
            assert!(!has_fail_open(&model), "{handler}: {:?}", model.facts);
        }
    }

    #[test]
    fn handler_recording_the_failure_is_not_fail_open() {
        let code = "def check(user):\n    errors = []\n    try:\n        validate(user)\n    except ValueError as exc:\n        errors.append(str(exc))\n    return Result(ok=not errors, errors=errors)\n";
        let model = analyze(code);
        assert!(!has_fail_open(&model), "{:?}", model.facts);
    }

    #[test]
    fn swallowed_operation_without_a_control_is_not_fail_open() {
        // A destructive or shell call whose timeout is swallowed is the
        // guarded operation itself, not a control; schema parsing and rate
        // limiting are not controls either.
        for body in [
            "subprocess.run(cmd, timeout=5)",
            "shutil.rmtree(path)",
            "Model.model_validate(payload)",
            "breaker.check(tool)",
        ] {
            let code = format!(
                "import subprocess\ndef go(cmd, path, payload, tool):\n    try:\n        {body}\n    except Exception:\n        pass\n    return None\n"
            );
            let model = analyze(&code);
            assert!(!has_fail_open(&model), "{body}: {:?}", model.facts);
        }
    }

    #[test]
    fn fail_open_fact_absent_without_try() {
        let code = "import subprocess\ndef run(user):\n    subprocess.run(user)\n";
        let model = analyze(code);
        assert!(
            model
                .facts
                .iter()
                .all(|fact| !matches!(fact, Fact::FailOpen { .. })),
            "{:?}",
            model.facts
        );
    }

    const REAL_KEY: &str = "sk-live-abcdefghij0123456789";

    #[test]
    fn hardcoded_credential_fact_is_produced() {
        let code = format!("API_KEY = '{REAL_KEY}'\n");
        let mut engine = Engine::new();
        engine.add_file("test.py", &code);
        let model = run_all(&mut engine, &[]);
        assert!(
            model
                .facts
                .iter()
                .any(|fact| matches!(fact, Fact::HardcodedCredential { parameter, .. } if parameter == "API_KEY")),
            "{:?}",
            model.facts
        );
        // The literal value never appears in the facts.
        let rendered = format!("{:?}", model.facts);
        assert!(!rendered.contains(REAL_KEY));
        assert!(!rendered.contains("sk-live"));
    }

    #[test]
    fn credential_placeholder_is_not_a_fact() {
        let mut engine = Engine::new();
        engine.add_file("test.py", "API_KEY = 'changeme-changeme'\n");
        let model = run_all(&mut engine, &[]);
        assert!(
            model
                .facts
                .iter()
                .all(|fact| !matches!(fact, Fact::HardcodedCredential { .. })),
            "{:?}",
            model.facts
        );
    }

    #[test]
    fn model_sources_are_indexed_by_source_id() {
        let mut engine = Engine::new();
        engine.add_file("one.py", "a = 1\nimport subprocess\nsubprocess.run('ls')\n");
        let model = run_all(&mut engine, &[]);
        assert_ne!(model.sources, [] as [agentcanary_core::ir::ModelSource; 0]);
    }

    #[test]
    fn config_inputs_are_passed_through() {
        let mut engine = Engine::new();
        engine.add_file("test.py", "");
        let config = [ConfigInput::new("a.json", "{}")];
        let model = run_all(&mut engine, &config);
        assert_eq!(
            model.mcp_servers,
            [] as [agentcanary_core::ir::McpServer; 0]
        );
    }

    fn has_fail_open(model: &agentcanary_core::ir::Model) -> bool {
        model
            .facts
            .iter()
            .any(|fact| matches!(fact, Fact::FailOpen { .. }))
    }
}
