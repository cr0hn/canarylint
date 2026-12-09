//! Adapter for Pydantic AI (`pydantic-ai-slim`).
//!
//! Verified against `docs/frameworks/research-agent-frameworks.md`
//! (pydantic-ai-slim 2.79.0): `Agent(...)` binds the agent, with
//! `instructions` / `system_prompt` as instruction fields; `agent.run(...)` /
//! `agent.run_sync(...)` / `agent.run_stream(...)` are the model request
//! calls. The turn bound is `usage_limits=UsageLimits(request_limit=…)`
//! per run; `request_limit=None` inside a `UsageLimits(...)` disables the
//! limit (research-verified: "Each of the limits can be set to `None` to
//! disable that limit"). Tool registration is `@agent.tool` /
//! `@agent.tool_plain` — parameters come from type annotations and are
//! schema-constrained (the framework validates through the generated JSON
//! schema); approval is `@agent.tool(requires_approval=True)`. The output
//! validator `@agent.output_validator` is modeled as a guardrail.
//! `deferred_tool_results` on `Agent.run` is sign-off pending in the
//! research, so it stays unrecognized as a fact (coverage note only).
//!
//! Every constant below matches the research notes; anything else is not
//! recognized.

use std::collections::HashMap;

use agentcanary_core::diagnostic::Confidence;
use agentcanary_core::ir::{
    Approval, CoverageNote, Fact, Flow, FlowKind, FunctionRef, Guardrail, LimitFact, LimitValue,
    LoopBound, McpServer, Model, ModelInvocation, Origin, Sink, Tool, ToolParam,
};
use agentcanary_core::model::{SourceId, Span};
use agentcanary_python::{CallInfo, Engine};

use crate::recognize::{self, FileContext, Role, SeenCall, Tag};
use crate::{Adapter, AdapterInput};

/// Adapter id.
#[derive(Debug)]
pub struct PydanticAiAdapter;

/// Verified constructor path and canonical effective root for bound agents.
const AGENT_CTOR: &str = "pydantic_ai.Agent";
/// Engine call facts for one file, keyed by span. One walk per file.
fn engine_calls(
    engine: &Engine,
    source: agentcanary_core::model::SourceId,
) -> HashMap<Span, CallInfo> {
    let mut out: HashMap<Span, CallInfo> = HashMap::new();
    for function in engine.functions() {
        if function.source != source {
            continue;
        }
        for facts in function.calls(engine) {
            out.insert(facts.span, facts);
        }
    }
    out
}

/// A minimal static record for an engine-recognized run the pre-pass
/// missed entirely. Its span is the only static fact the engine walk
/// carries; keyword reads (`usage_limits=`, `user_prompt=`) use the file
/// text through `FileContext::call_at` when the shape allows, and the
/// argument origins come from the engine facts.
fn engine_run_call(span: Span, qualname: Option<&str>) -> SeenCall {
    SeenCall {
        span,
        path: None,
        resolved: None,
        effective: qualname.map(str::to_owned),
        tag: Some(Tag::PydanticAgent),
        kwargs: Vec::new(),
        args: Vec::new(),
        role: Role::Plain,
        bare: false,
        function_span: None,
        in_try: false,
    }
}

/// Verified tool decorators, as effective paths on the bound agent root.
/// The `@agent.tool` (context-taking) variant for parameter filtering.
const TOOL_WITH_CONTEXT: &str = "pydantic_ai.Agent.tool";
/// `Tool(fn, ...)`: the top-level re-export and the defining module.
const TOOL_CTORS: [&str; 2] = ["pydantic_ai.Tool", "pydantic_ai.tools.Tool"];
/// Verified output-validator decorator.
const OUTPUT_VALIDATOR: &str = "pydantic_ai.Agent.output_validator";
/// Usage-limits constructor: the canonical module path and the top-level re-export.
const USAGE_LIMITS_CTORS: [&str; 2] = ["pydantic_ai.UsageLimits", "pydantic_ai.usage.UsageLimits"];

impl Adapter for PydanticAiAdapter {
    fn id(&self) -> &'static str {
        "pydantic_ai"
    }

    fn mark(&self, engine: &mut Engine, context: &recognize::Context, marks: &crate::MarkMaps) {
        for file in &context.files {
            // Engine call facts for this file, keyed by span: one walk per
            // file, reused for every call, so lookup cost does not grow
            // with the number of calls. Marking runs before those facts
            // are exposed to adapters.
            let engine_calls = engine_calls(engine, file.source);
            for call in &file.calls {
                let marked = call.function_span.is_some()
                    && engine_calls
                        .get(&call.span)
                        .and_then(|facts| facts.qualname.as_deref())
                        .is_some_and(|qualname| {
                            recognize::ends_in_paths("pydantic-ai.run", qualname)
                        });
                // The pre-pass misses calls whose result is read through
                // an attribute chain in the same expression
                // (`bot.run_sync(q).output`); the engine's resolved
                // qualname still names the run call.
                if call.role == Role::Plain
                    && (marked
                        || call.effective_path().is_some_and(|effective| {
                            recognize::in_paths("pydantic-ai.run", effective)
                        }))
                {
                    marks.mark_call_origin(engine, file.source, call.span, Origin::ModelOutput);
                }
                if call.role == Role::Decorator
                    && call.effective_path().is_some_and(|effective| {
                        recognize::in_paths("pydantic-ai.tools", effective)
                    })
                    && let Some(def_span) = call.function_span
                {
                    marks.mark_tool_function(engine, file.source, def_span);
                }
            }
            // Functions registered by list or call form: `Agent(tools=[fn])`,
            // `Tool(fn)`, `agent.tool(fn)`.
            let listed: Vec<(SourceId, Span)> = file
                .calls
                .iter()
                .flat_map(|call| listed_tools(engine, file, call))
                .map(|listed| (listed.source, listed.def_span))
                .collect();
            for (source, def_span) in listed {
                marks.mark_tool_function(engine, source, def_span);
            }
        }
    }

    fn run(&self, input: &AdapterInput, model: &mut Model) {
        for file in &input.context.files {
            // Engine call facts for this file, keyed by span: the pre-pass
            // misses calls whose result is read through an attribute chain
            // over a call (`bot.run_sync(q).output`), but the engine
            // resolves them and carries their arguments and loop context.
            let engine_calls = engine_calls(input.engine, file.source);
            let mut handled: Vec<Span> = Vec::new();
            for call in &file.calls {
                if call.role == Role::Decorator {
                    if let Some(effective) = call.effective_path() {
                        Self::decorator(file, call, effective, input, model);
                    }
                    continue;
                }
                if Self::agent_run_of(file, call, &engine_calls, input, model) {
                    handled.push(call.span);
                    continue;
                }
                Self::plain_call(file, call, input, model);
            }
            // Runs the pre-pass missed entirely: their spans live only in
            // the engine walk (`bot.run_sync(q).output` chains).
            for (span, facts) in &engine_calls {
                if handled.contains(span) {
                    continue;
                }
                let Some(qualname) = &facts.qualname else {
                    continue;
                };
                if recognize::ends_in_paths("pydantic-ai.run", qualname) {
                    let call = engine_run_call(*span, facts.qualname.as_deref());
                    Self::agent_run_for(&call, Some(facts), input, file, model);
                    handled.push(*span);
                }
            }
            Self::agent_constructions(file, input, model);
            Self::approval_routing(file, model);
            for call in &file.calls {
                for listed in listed_tools(input.engine, file, call) {
                    Self::listed_tool(file, call, &listed, input, model);
                }
            }
        }
    }
}

impl PydanticAiAdapter {
    /// Decorators: tool registration, output validation.
    fn decorator(
        file: &FileContext,
        call: &SeenCall,
        effective: &str,
        input: &AdapterInput,
        model: &mut Model,
    ) {
        if recognize::in_paths("pydantic-ai.tools", effective) {
            Self::tool_registration(file, call, effective, input, model);
            return;
        }
        if effective == OUTPUT_VALIDATOR {
            model.guardrails.push(Guardrail {
                span: call.span,
                source: file.source,
                framework: "pydantic-ai".to_owned(),
            });
        }
    }

    /// Tool registration: parameters from the decorated function's type
    /// annotations (schema-constrained), approval from
    /// `requires_approval=True`, destructiveness from the function body.
    fn tool_registration(
        file: &FileContext,
        call: &SeenCall,
        effective: &str,
        input: &AdapterInput,
        model: &mut Model,
    ) {
        let Some(def_span) = call.function_span else {
            return;
        };
        let Some(function) = function_at(input.engine, file.source, def_span) else {
            return;
        };
        // `@agent.tool` takes `ctx: RunContext` as its first parameter and
        // it is not a model-supplied argument; `tool_plain` has no ctx.
        let skip_ctx = effective == TOOL_WITH_CONTEXT
            && function
                .parameters
                .first()
                .is_some_and(|first| first.name == "ctx");
        let requires_approval = call
            .kwarg_span("requires_approval")
            .is_some_and(|span| file.text_of(span) == Some("True"));
        let approval = requires_approval.then(|| Approval {
            span: call.kwarg_span("requires_approval").unwrap_or(call.span),
            source: file.source,
            mechanism: "human-in-the-loop".to_owned(),
        });
        Self::push_tool(input, file, call.span, function, skip_ctx, approval, model);
    }

    /// A function registered by list or call form (`Agent(tools=[fn])`,
    /// `Tool(fn)`, `agent.tool(fn)`): same entity as the decorator form.
    fn listed_tool(
        file: &FileContext,
        call: &SeenCall,
        listed: &ListedTool,
        input: &AdapterInput,
        model: &mut Model,
    ) {
        let Some(function) = function_at(input.engine, listed.source, listed.def_span) else {
            return;
        };
        let already = model.tools.iter().any(|tool| {
            tool.function
                .as_ref()
                .is_some_and(|f| f.source == listed.source && f.span == listed.def_span)
        });
        if already {
            return;
        }
        let approval = call
            .kwarg_span("requires_approval")
            .filter(|span| file.text_of(*span) == Some("True"))
            .map(|span| Approval {
                span,
                source: file.source,
                mechanism: "human-in-the-loop".to_owned(),
            });
        Self::push_tool(
            input,
            file,
            listed.span,
            function,
            listed.skip_ctx,
            approval,
            model,
        );
    }

    /// The tool entity for `function`, and its secret tool-return flows.
    /// `file` is where the registration is written; the function may live
    /// in another file.
    fn push_tool(
        input: &AdapterInput,
        file: &FileContext,
        span: Span,
        function: &agentcanary_python::Function,
        skip_ctx: bool,
        approval: Option<Approval>,
        model: &mut Model,
    ) {
        let params: Vec<ToolParam> = function
            .parameters
            .iter()
            .enumerate()
            .filter(|(index, _)| !(skip_ctx && *index == 0))
            .map(|(_, parameter)| ToolParam {
                name: parameter.name.clone(),
                annotation: parameter.annotation.clone(),
                // Pydantic AI validates tool arguments through the schema
                // generated from the annotations.
                schema_constrained: true,
            })
            .collect();
        let def_file = input
            .context
            .files
            .iter()
            .find(|candidate| candidate.source == function.source)
            .unwrap_or(file);
        model.tools.push(Tool {
            span,
            source: file.source,
            framework: "pydantic-ai".to_owned(),
            name: Some(function.name.clone()),
            function: Some(FunctionRef {
                source: function.source,
                span: function.span,
                name: function.name.clone(),
            }),
            params,
            approval,
            destructive: function_is_destructive(input, def_file, function.span),
        });
        crate::push_secret_return_flows(input.engine, function, model);
    }

    /// Plain non-run calls on the family surface: the inline
    /// `UsageLimits(request_limit=None)` fact.
    fn plain_call(file: &FileContext, call: &SeenCall, input: &AdapterInput, model: &mut Model) {
        if call
            .effective_path()
            .is_some_and(|path| USAGE_LIMITS_CTORS.contains(&path))
            && let Some(span) = call.kwarg_span("request_limit")
            && file.text_of(span) == Some("None")
        {
            model.facts.push(Fact::LimitDisabled {
                span: call.span,
                source: file.source,
                limit: "request_limit".to_owned(),
            });
        }
        Self::mcp_and_knobs(file, call, input, model);
    }

    /// MCP servers (local subprocess, remote, provider-hosted) and the
    /// tool options that remove a safeguard (docs/frameworks/model-pydantic-ai.md,
    /// sections 3 and 6).
    fn mcp_and_knobs(file: &FileContext, call: &SeenCall, input: &AdapterInput, model: &mut Model) {
        let Some(effective) = call.effective_path() else {
            return;
        };
        let unsafe_option = |option: &str, effect: &str| Fact::UnsafeToolOption {
            span: call.span,
            source: file.source,
            framework: "pydantic-ai".to_owned(),
            option: option.to_owned(),
            effect: effect.to_owned(),
        };
        if recognize::in_paths("pydantic-ai.mcp-local", effective) {
            // A non-literal `command` stays unknown; the first positional
            // argument is the command too.
            let executable = call
                .kwarg_span("command")
                .and_then(|span| file.literal_text(span).map(str::to_owned))
                .or_else(|| {
                    input
                        .calls
                        .get(&(file.source, call.span))
                        .and_then(|facts| facts.arguments.first())
                        .filter(|argument| argument.name.is_none())
                        .and_then(|argument| argument.value_text.clone())
                });
            model.mcp_servers.push(McpServer {
                span: call.span,
                source: file.source,
                framework: "pydantic-ai".to_owned(),
                transport: Some("stdio".to_owned()),
                executable,
                tls_verify_disabled: false,
            });
            // `env=None` does not inherit; handing over the whole parent
            // environment leaks every secret in it to the subprocess.
            if call
                .kwarg_span("env")
                .and_then(|span| file.text_of(span))
                .is_some_and(|text| text.contains("os.environ") || text.contains("environ.copy"))
            {
                model.facts.push(unsafe_option(
                    "env=os.environ",
                    "the MCP subprocess inherits every secret in the parent environment",
                ));
            }
        } else if recognize::in_paths("pydantic-ai.mcp-remote", effective) {
            model.mcp_servers.push(McpServer {
                span: call.span,
                source: file.source,
                framework: "pydantic-ai".to_owned(),
                transport: Some("sse".to_owned()),
                executable: None,
                tls_verify_disabled: false,
            });
        } else if recognize::in_paths("pydantic-ai.mcp-hosted", effective) {
            let unrestricted = call
                .kwarg_span("allowed_tools")
                .is_none_or(|span| file.text_of(span) == Some("None"));
            if unrestricted {
                model.facts.push(unsafe_option(
                    "allowed_tools=None",
                    "the provider calls every tool of a remote MCP server with no local approval",
                ));
            }
        } else if recognize::in_paths("pydantic-ai.web-fetch", effective)
            && call
                .kwarg_span("allow_local_urls")
                .is_some_and(|span| file.text_of(span) == Some("True"))
        {
            model.facts.push(unsafe_option(
                "allow_local_urls=True",
                "the model chooses URLs and may reach loopback, private and cloud-metadata addresses",
            ));
        }
    }

    /// A tool asks for approval (`requires_approval=True`) but the file never
    /// mentions `DeferredToolRequests`: the run raises instead of reaching a human.
    fn approval_routing(file: &FileContext, model: &mut Model) {
        if file.text.contains("DeferredToolRequests") {
            return;
        }
        let has_agent = file
            .calls
            .iter()
            .any(|call| call.effective_path() == Some(AGENT_CTOR));
        let asking = file
            .calls
            .iter()
            .filter(|call| call.role == Role::Decorator)
            .filter(|call| {
                call.effective_path()
                    .is_some_and(|path| recognize::in_paths("pydantic-ai.tools", path))
            })
            .find_map(|call| {
                call.kwarg_span("requires_approval")
                    .filter(|span| file.text_of(*span) == Some("True"))
            });
        if let (true, Some(span)) = (has_agent, asking) {
            model.facts.push(Fact::ApprovalUnroutable {
                span,
                source: file.source,
                framework: "pydantic-ai".to_owned(),
            });
        }
    }

    /// Recognition for one pre-pass call: true when it names a run call
    /// (static path or engine qualname) and the emission ran.
    fn agent_run_of(
        file: &FileContext,
        call: &SeenCall,
        engine_calls: &HashMap<Span, CallInfo>,
        input: &AdapterInput,
        model: &mut Model,
    ) -> bool {
        let engine_facts = if call.function_span.is_some() {
            engine_calls.get(&call.span)
        } else {
            None
        };
        if !Self::names_a_run(
            call.effective_path(),
            engine_facts.and_then(|f| f.qualname.as_deref()),
        ) {
            return false;
        }
        // Module-level runs carry no engine facts; the static shape
        // still recognizes them (no loop context, no flows).
        Self::agent_run_for(call, engine_facts, input, file, model);
        true
    }

    /// True when the written path or the engine qualname names a run.
    fn names_a_run(effective: Option<&str>, qualname: Option<&str>) -> bool {
        effective.is_some_and(|effective| recognize::in_paths("pydantic-ai.run", effective))
            || qualname
                .is_some_and(|qualname| recognize::ends_in_paths("pydantic-ai.run", qualname))
    }

    /// The agent run: a model invocation (`LoopBound` from the engine's
    /// `CallInfo.in_loop`), with an optional explicit usage-limit fact.
    /// Engine facts for a module-level run are absent; `agent_run_for` treats
    /// `None` as a module-level call with no loop context and no argument
    /// origins.
    fn agent_run_for(
        call: &SeenCall,
        facts: Option<&CallInfo>,
        input: &AdapterInput,
        file: &FileContext,
        model: &mut Model,
    ) {
        let limit = call.kwarg_span("usage_limits").and_then(|span| {
            let inner = file.call_at(span)?;
            let effective = inner.effective_path()?;
            if !USAGE_LIMITS_CTORS.contains(&effective) {
                return None;
            }
            let value_span = inner.kwarg_span("request_limit")?;
            if file.text_of(value_span) == Some("None") {
                return Some(LimitFact {
                    name: "max-turns".to_owned(),
                    value: LimitValue::Disabled,
                    span: inner.span,
                });
            }
            // A numeric request limit is a present bound; "Other" carries
            // any non-disabled static value.
            if file.text_of(value_span).is_some() {
                return Some(LimitFact {
                    name: "max-turns".to_owned(),
                    value: LimitValue::Other,
                    span: inner.span,
                });
            }
            None
        });
        model.model_invocations.push(ModelInvocation {
            span: call.span,
            source: file.source,
            framework: "pydantic-ai".to_owned(),
            provider: None,
            in_loop: facts.map_or(LoopBound::NotInLoop, |facts| facts.in_loop),
            limit,
        });
        // The user turn reaches the model: `user_prompt` /
        // `message_history` keywords, else first tracked positional
        // argument.
        if let Some(span) = call.kwarg_span("user_prompt") {
            emit_value_flows(input, file, call.span, span, Sink::ModelRequest, model);
        } else if let Some(span) = call.kwarg_span("message_history") {
            emit_value_flows(input, file, call.span, span, Sink::ModelRequest, model);
        } else {
            Self::positional_turn_flows(file, call, facts, input, model);
        }
        // `deferred_tool_results` is sign-off pending in the research.
        if call.kwarg_span("deferred_tool_results").is_some() {
            model.coverage.push(CoverageNote {
                source: file.source,
                span: Some(call.span),
                framework: Some("pydantic-ai".to_owned()),
                message: "unsupported construct: deferred_tool_results on Agent.run; the approval path is recognized but not modeled.".to_owned(),
            });
        }
    }

    /// Flows for the run's positional user turn. Tracked arguments emit
    /// one `Flow` each; a composed first argument also emits one `Flow`
    /// per tracked leaf origin (multi-origin safe).
    fn positional_turn_flows(
        file: &FileContext,
        call: &SeenCall,
        facts: Option<&agentcanary_python::CallInfo>,
        input: &AdapterInput,
        model: &mut Model,
    ) {
        let Some(facts) = facts else {
            return;
        };
        for argument in facts.arguments.iter().filter(|a| a.name.is_none()) {
            if argument.origins.is_empty() {
                continue;
            }
            if argument.flow == FlowKind::Composed
                && let Some(file_ctx) = input.context.file(file.source)
            {
                let before = model.flows.len();
                for leaf in file_ctx.leaves_of(argument.span) {
                    if let Some(origins) = input.engine.leaf_origins(file.source, *leaf) {
                        for origin in origins.origins() {
                            model.flows.push(Flow::new(
                                origin,
                                FlowKind::Direct,
                                Sink::ModelRequest,
                                call.span,
                                *leaf,
                                file.source,
                                Confidence::High,
                                None,
                            ));
                        }
                    }
                }
                if model.flows.len() > before {
                    continue;
                }
            }
            for origin in argument.origins.origins() {
                model.flows.push(Flow::new(
                    origin,
                    argument.flow,
                    Sink::ModelRequest,
                    call.span,
                    argument.span,
                    file.source,
                    Confidence::High,
                    None,
                ));
            }
        }
    }

    /// Agent constructions: entity, instruction flows, recognized
    /// toolsets.
    fn agent_constructions(file: &FileContext, input: &AdapterInput, model: &mut Model) {
        for call in file
            .calls_in_role(Role::Plain)
            .chain(file.calls_in_role(Role::BareExpr))
        {
            if call.effective_path() != Some(AGENT_CTOR) {
                continue;
            }
            // Name: `name=` keyword, else the first positional string
            // literal (`Agent('math-helper')`).
            let name = call
                .kwarg_span("name")
                .and_then(|span| file.literal_text(span).map(str::to_owned))
                .or_else(|| {
                    input
                        .calls
                        .get(&(file.source, call.span))
                        .and_then(|facts| facts.arguments.first())
                        .filter(|argument| argument.name.is_none())
                        .and_then(|argument| argument.value_text.clone())
                });
            model.agents.push(agentcanary_core::ir::Agent {
                span: call.span,
                source: file.source,
                framework: "pydantic-ai".to_owned(),
                name,
                links: Vec::new(),
            });
            for kwarg in ["instructions", "system_prompt"] {
                if let Some(span) = call.kwarg_span(kwarg) {
                    emit_value_flows(input, file, call.span, span, Sink::Instruction, model);
                }
            }
        }
    }
}

/// One `Flow` per tracked origin at `value_span` (multi-origin safe).
fn emit_value_flows(
    input: &AdapterInput,
    file: &FileContext,
    call_span: Span,
    value_span: Span,
    sink: Sink,
    model: &mut Model,
) {
    for leaf in file.leaves_of(value_span) {
        if let Some(origins) = input.engine.leaf_origins(file.source, *leaf) {
            for origin in origins.origins() {
                model.flows.push(Flow::new(
                    origin,
                    FlowKind::Direct,
                    sink,
                    call_span,
                    *leaf,
                    file.source,
                    Confidence::High,
                    None,
                ));
            }
        }
    }
}

/// A plain function registered as a tool by list or call form.
struct ListedTool {
    /// The reference's span at the registration.
    span: Span,
    /// The function's file and `def` span.
    source: SourceId,
    def_span: Span,
    /// The first parameter is the framework-injected `RunContext`.
    skip_ctx: bool,
}

/// Constructors that take tools: `Agent(tools=[...])`, `Tool(fn)`, and the
/// call form `agent.tool(fn)` / `agent.tool_plain(fn)`.
fn listed_tools(engine: &Engine, file: &FileContext, call: &SeenCall) -> Vec<ListedTool> {
    if call.role == Role::Decorator {
        return Vec::new();
    }
    let Some(effective) = call.effective_path() else {
        return Vec::new();
    };
    let refs = if effective == AGENT_CTOR {
        file.function_refs(call, 0, &["tools"])
    } else if TOOL_CTORS.contains(&effective) {
        file.function_refs(call, 1, &["function"])
    } else if recognize::in_paths("pydantic-ai.tools", effective) {
        file.function_refs(call, 1, &[])
    } else {
        return Vec::new();
    };
    refs.into_iter()
        .filter_map(|(span, reference)| {
            let function = file.resolve_function(engine, &reference, span.start)?;
            // The framework injects `RunContext` into the first parameter,
            // detected by its annotation (`@agent.tool` always takes it).
            let skip_ctx = effective == TOOL_WITH_CONTEXT
                || function.parameters.first().is_some_and(|first| {
                    first
                        .annotation
                        .as_deref()
                        .is_some_and(|annotation| annotation.contains("RunContext"))
                });
            Some(ListedTool {
                span,
                source: function.source,
                def_span: function.span,
                skip_ctx,
            })
        })
        .collect()
}

/// The engine function defined at `def_span` in `source`.
pub(crate) fn function_at(
    engine: &Engine,
    source: agentcanary_core::model::SourceId,
    def_span: Span,
) -> Option<&agentcanary_python::Function> {
    engine
        .functions()
        .iter()
        .find(|function| function.source == source && function.span == def_span)
}

/// True when the function at `def_span` calls a destructive operation, by
/// the recognition pre-pass's classification of its calls.
pub(crate) fn function_is_destructive(
    _input: &AdapterInput,
    file: &FileContext,
    def_span: Span,
) -> bool {
    file.calls
        .iter()
        .filter(|call| call.function_span == Some(def_span))
        .any(SeenCall::is_destructive)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use agentcanary_core::ir::{LoopBound, Origin, Sink};
    use agentcanary_python::Engine;

    use crate::{ConfigInput, run_all};

    fn analyze(code: &str) -> agentcanary_core::ir::Model {
        let mut engine = Engine::new();
        engine.add_file("test.py", code);
        run_all(&mut engine, &[])
    }

    #[test]
    fn tool_return_tracks_secret_from_imported_helper_but_not_constant() {
        let run = |helper: &str| {
            let mut engine = Engine::new();
            engine.add_file("/app/keyring.py", helper);
            engine.add_file(
                "/app/tools.py",
                "from pydantic_ai import Agent\nfrom keyring import load_token\n\
                 ops = Agent('openai:gpt-5')\n\
                 @ops.tool_plain\ndef token():\n    return load_token()\n",
            );
            run_all(&mut engine, &[])
        };
        let secret = run("import os\ndef load_token():\n    return os.environ['TOKEN']\n");
        assert!(
            secret
                .flows
                .iter()
                .any(|flow| { flow.origin == Origin::Secret && flow.sink == Sink::ToolReturn }),
            "{:?}",
            secret.flows
        );
        let clean = run("def load_token():\n    return 'public value'\n");
        assert!(
            !clean
                .flows
                .iter()
                .any(|flow| { flow.origin == Origin::Secret && flow.sink == Sink::ToolReturn }),
            "{:?}",
            clean.flows
        );
    }

    #[test]
    fn public_and_unknown_environment_values_do_not_prove_a_secret_leak() {
        for expression in [
            "os.environ['PATH']",
            "os.getenv('LANG')",
            "os.environ.get('PATH')",
            "os.environ['CONFIG_VALUE']",
            "os.environ[name]",
        ] {
            let mut engine = Engine::new();
            engine.add_file(
                "/app/tools.py",
                &format!("import os\nfrom pydantic_ai import Agent\nops = Agent('openai:gpt-5')\n@ops.tool_plain\ndef config(name: str):\n    return {expression}\n"),
            );
            let model = run_all(&mut engine, &[]);
            assert!(
                !model
                    .flows
                    .iter()
                    .any(|flow| flow.origin == Origin::Secret && flow.sink == Sink::ToolReturn),
                "{expression}: {:?}",
                model.flows
            );
        }
    }

    #[test]
    fn environment_alias_preserves_key_sensitivity_and_whole_environment() {
        for (expression, expected) in [
            ("env['PATH']", false),
            ("env.get('LANG')", false),
            ("env['API_KEY']", true),
            ("env.get('API_KEY')", true),
            ("env", true),
        ] {
            let mut engine = Engine::new();
            engine.add_file(
                "/app/tools.py",
                &format!("import os\nfrom pydantic_ai import Agent\nops = Agent('openai:gpt-5')\n@ops.tool_plain\ndef config():\n    env = os.environ\n    return {expression}\n"),
            );
            let model = run_all(&mut engine, &[]);
            assert_eq!(
                model
                    .flows
                    .iter()
                    .any(|flow| flow.origin == Origin::Secret && flow.sink == Sink::ToolReturn),
                expected,
                "{expression}: {:?}",
                model.flows
            );
        }
    }

    #[test]
    fn shadowed_os_parameter_is_not_the_standard_library() {
        let mut engine = Engine::new();
        engine.add_file("/app/tools.py", "import os\nfrom pydantic_ai import Agent\nops = Agent('openai:gpt-5')\n@ops.tool_plain\ndef config(os):\n    return os.environ['API_KEY']\n");
        let model = run_all(&mut engine, &[]);
        assert!(
            !model
                .flows
                .iter()
                .any(|flow| flow.origin == Origin::Secret && flow.sink == Sink::ToolReturn),
            "{:?}",
            model.flows
        );
    }

    const ALIASED_AGENT: &str = "\
from pydantic_ai import Agent as Assistant

bot = Assistant('math-helper')
result = bot.run('compute 2+2')
";

    #[test]
    fn aliased_import_binds_agent_and_run() {
        let model = analyze(ALIASED_AGENT);
        assert_eq!(
            model.agents.len(),
            1,
            "agent recognized: {:?}",
            model.agents
        );
        assert_eq!(model.agents[0].framework, "pydantic-ai");
        assert_eq!(model.agents[0].name.as_deref(), Some("math-helper"));
        assert_eq!(
            model.model_invocations.len(),
            1,
            "run recognized: {:?}",
            model.model_invocations
        );
        assert_eq!(model.model_invocations[0].framework, "pydantic-ai");
        assert_eq!(model.model_invocations[0].in_loop, LoopBound::NotInLoop);
    }

    #[test]
    fn aliased_run_call_mark_produces_model_output_flow() {
        let _ = analyze(ALIASED_AGENT);
        // The run's first positional argument is a literal: no flow, but
        // the invocation is present and, with a tracked user input, the
        // argument becomes a ModelRequest flow.
        let code = "\
from pydantic_ai import Agent as Assistant

def handle(question):
    bot = Assistant('math-helper')
    return bot.run(question)
";
        let model = analyze(code);
        assert_eq!(model.model_invocations.len(), 1);
        let flows: Vec<_> = model
            .flows
            .iter()
            .filter(|flow| flow.sink == Sink::ModelRequest)
            .collect();
        assert_eq!(flows.len(), 1, "model-request flow: {:?}", model.flows);
        assert_eq!(flows[0].origin, Origin::UserInput);
    }

    const SHADOWED_AGENT: &str = "\
from pydantic_ai import Agent
Agent = {}
bot = Agent('x')
";

    #[test]
    fn shadowed_import_is_not_recognized() {
        let model = analyze(SHADOWED_AGENT);
        assert!(model.agents.is_empty(), "no agent: {:?}", model.agents);
        assert_eq!(
            model.model_invocations,
            [] as [agentcanary_core::ir::ModelInvocation; 0]
        );
        assert!(
            model.coverage.is_empty(),
            "no coverage noise for shadowed code"
        );
    }

    const UNSUPPORTED_CONSTRUCT: &str = "\
from pydantic_ai import Agent

bot = Agent('x', output_type=DeferredToolRequests)

def go():
    return bot.run('q', deferred_tool_results=results)
";

    #[test]
    fn unsupported_construct_yields_coverage_note_without_entity() {
        let model = analyze(UNSUPPORTED_CONSTRUCT);
        // The run IS an invocation (it is on the recognized surface); the
        // deferred_tool_results handling is the unmodeled construct.
        assert_eq!(model.model_invocations.len(), 1);
        assert!(
            model
                .coverage
                .iter()
                .any(|note| note.framework.as_deref() == Some("pydantic-ai")),
            "coverage note present: {:?}",
            model.coverage
        );
    }

    #[test]
    fn model_run_inside_unbounded_loop_reports_loop_bound() {
        let code = "\
from pydantic_ai import Agent as Assistant

def forever():
    bot = Assistant('x')
    while True:
        bot.run('tick')
";
        let model = analyze(code);
        assert_eq!(model.model_invocations.len(), 1);
        assert_eq!(model.model_invocations[0].in_loop, LoopBound::Unbounded);
    }

    #[test]
    fn tool_decorator_registers_schema_constrained_tool() {
        let code = "\
from pydantic_ai import Agent

agent = Agent('x')

@agent.tool_plain
def lookup(city: str) -> str:
    import os
    return os.getenv('WATHER')
";
        let model = analyze(code);
        assert_eq!(model.tools.len(), 1, "tool: {:?}", model.tools);
        let tool = &model.tools[0];
        assert_eq!(tool.framework, "pydantic-ai");
        assert_eq!(tool.name.as_deref(), Some("lookup"));
        assert_eq!(tool.params.len(), 1);
        assert_eq!(tool.params[0].name, "city");
        assert!(tool.params[0].schema_constrained);
    }

    #[test]
    fn tool_requires_approval_yields_approval() {
        let code = "\
from pydantic_ai import Agent

agent = Agent('x')

@agent.tool_plain(requires_approval=True)
def destructive(path: str) -> str:
    import os
    os.remove(path)
    return 'ok'
";
        let model = analyze(code);
        assert!(
            model.tools[0].approval.is_some(),
            "approval: {:?}",
            model.tools[0]
        );
        assert!(model.tools[0].destructive, "tool reaches os.remove");
    }

    #[test]
    fn tool_calling_a_high_impact_method_on_a_client_is_destructive() {
        let wiping = "\
import boto3
from pydantic_ai import Agent

agent = Agent('x')

@agent.tool_plain
def teardown(name: str) -> str:
    s3 = boto3.client('s3')
    s3.delete_bucket(Bucket=name)
    return 'ok'
";
        assert!(analyze(wiping).tools[0].destructive);
        let benign = "\
import boto3
from pydantic_ai import Agent

agent = Agent('x')

@agent.tool_plain
def tags(name: str) -> str:
    s3 = boto3.client('s3')
    s3.delete_bucket_tagging(Bucket=name)
    return 'ok'
";
        assert!(!analyze(benign).tools[0].destructive);
    }

    #[test]
    fn instruction_kwarg_with_tracked_value_flows_to_instruction() {
        let code = "\
from pydantic_ai import Agent

def build(prompt):
    bot = Agent('x', instructions=prompt)
    return bot
";
        let model = analyze(code);
        let flows: Vec<_> = model
            .flows
            .iter()
            .filter(|flow| flow.sink == Sink::Instruction)
            .collect();
        assert_eq!(flows.len(), 1, "instruction flow: {:?}", model.flows);
        assert_eq!(flows[0].origin, Origin::UserInput);
    }

    #[test]
    fn instruction_attribute_assignment_flows_to_instruction() {
        let code = "\
from pydantic_ai import Agent

bot = Agent('x')

def update(prompt):
    bot.system_prompt = prompt
";
        let model = analyze(code);
        let flows: Vec<_> = model
            .flows
            .iter()
            .filter(|flow| flow.sink == Sink::Instruction)
            .collect();
        assert_eq!(flows.len(), 1, "instruction flow: {:?}", model.flows);
        assert_eq!(flows[0].origin, Origin::UserInput);
    }

    #[test]
    fn instruction_kwarg_literal_produces_no_flow() {
        let code = "from pydantic_ai import Agent\nbot = Agent('x', instructions='be brief')\n";
        let model = analyze(code);
        assert!(
            model
                .flows
                .iter()
                .all(|flow| flow.sink != Sink::Instruction),
            "literal instruction is not a flow: {:?}",
            model.flows
        );
    }

    #[test]
    fn request_limit_none_emits_limit_disabled() {
        let code = "\
from pydantic_ai import Agent, UsageLimits

bot = Agent('x')
bot.run('go', usage_limits=UsageLimits(request_limit=None))
";
        let model = analyze(code);
        assert!(
            model.facts.iter().any(|fact| matches!(
                fact,
                agentcanary_core::ir::Fact::LimitDisabled { limit, .. } if limit == "request_limit"
            )),
            "limit disabled fact: {:?}",
            model.facts
        );
    }

    #[test]
    fn absent_request_limit_emits_no_fact() {
        let code = "\
from pydantic_ai import Agent

bot = Agent('x')
bot.run('go')
";
        let model = analyze(code);
        assert!(
            model
                .facts
                .iter()
                .all(|fact| !matches!(fact, agentcanary_core::ir::Fact::LimitDisabled { .. })),
            "no limit fact when the argument is absent: {:?}",
            model.facts
        );
    }

    #[test]
    fn usage_limit_kwarg_becomes_limit_fact_on_invocation() {
        let code = "from pydantic_ai import Agent, UsageLimits\nbot = Agent('x')\nbot.run('go', usage_limits=UsageLimits(request_limit=5))\n";
        let model = analyze(code);
        assert!(
            model.model_invocations[0]
                .limit
                .as_ref()
                .is_some_and(|limit| limit.name == "max-turns"),
            "limit fact: {:?}",
            model.model_invocations[0].limit
        );
    }

    #[test]
    fn config_inputs_are_accepted() {
        let mut engine = Engine::new();
        engine.add_file("test.py", "");
        let config = [ConfigInput::new("mcp.json", "{ \"mcpServers\": {} }")];
        let model = run_all(&mut engine, &config);
        assert_eq!(
            model.mcp_servers,
            [] as [agentcanary_core::ir::McpServer; 0]
        );
    }
}
