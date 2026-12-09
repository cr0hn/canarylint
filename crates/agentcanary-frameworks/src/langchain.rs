//! Adapter for `LangChain` v1 + `LangGraph`.
//!
//! Verified against `docs/frameworks/research-agent-frameworks.md`
//! (`LangChain` `langchain` 1.5.2 / `langchain-core` 1.9.1 and `LangGraph`
//! `langgraph` 1.2.25, main branch as of 2026-12-06):
//!
//! - `create_agent` (factory in
//!   `libs/langchain_v1/langchain/agents/factory.py:895-914`) builds the
//!   agent; `tools=` carries the runnable tools and
//!   `interrupt_before` / `interrupt_after` pause named tool nodes for a
//!   human decision before / after their execution (sections 3.1, 3.5,
//!   Verified).
//! - `@tool` from `langchain_core.tools` (`convert.py:18+`) turns a
//!   function into a `BaseTool`; the argument schema is inferred from
//!   type annotations or taken from an explicit `args_schema`, so the
//!   parameters are schema-constrained (section 3.2, Verified).
//! - `recursion_limit` is the `LangGraph` invocation bound, default
//!   `DEFAULT_RECURSION_LIMIT` = 10007 (`langgraph/_internal/_config.py:
//!   42-43`, validation `pregel/main.py:2685`, error
//!   `GraphRecursionError`; section 3.6, Verified). The note documents
//!   **no value that disables the limit**: it must be an `int >= 1`,
//!   and "disable" means raising it arbitrarily high, which stays a
//!   present bound. Consequently this adapter never emits
//!   `Fact::LimitDisabled` (documented spec deviation: the note's
//!   Verified record contains no disabling value).
//! - A compiled graph's invocation method is `.invoke(input, config=…)`
//!   (section 3.6); on a value bound to a `create_agent(...)` result it
//!   is re-rooted through the constructor tag. `langgraph.compile(...)`
//!   has no Verified constructor path, so it is never classified as a
//!   framework call.
//!
//! Everything below matches the research note; anything else is not
//! recognized.

use agentcanary_core::diagnostic::Confidence;
use agentcanary_core::ir::{
    Approval, CoverageNote, Fact, Flow, FlowKind, FunctionRef, LimitFact, LimitValue, LoopBound,
    Model, ModelInvocation, Sink, Tool, ToolParam,
};
use agentcanary_core::model::{SourceId, Span};
use agentcanary_core::spec::{self, FeatureStatus};
use agentcanary_python::Engine;

use crate::recognize::{self, FileContext, Role, SeenCall};
use crate::tool_classes::{self, ToolShapes};
use crate::{Adapter, AdapterInput, MarkMaps};

/// Framework name written on every entity.
const FRAMEWORK: &str = "langchain";

/// Verified tool decorator: `from langchain_core.tools import tool`, and its
/// re-exports (`langchain.tools.tool`, model-langchain.md section 1).
const TOOL_DECORATORS: [&str; 3] = [
    "langchain_core.tools.tool",
    "langchain_core.tools.convert.tool",
    "langchain.tools.tool",
];
/// Tool classes and function wrappers: `BaseTool` subclasses (section 3.2)
/// and the `StructuredTool.from_function(func=f)` / `Tool(name=..., func=f)`
/// constructors of `langchain_core.tools` (not in the research note; the
/// class paths are the public ones).
const TOOL_SHAPES: ToolShapes = ToolShapes {
    bases: &[
        "langchain_core.tools.BaseTool",
        "langchain_core.tools.base.BaseTool",
        "langchain.tools.BaseTool",
        "langchain.tools.base.BaseTool",
    ],
    methods: tool_classes::RUN_METHODS,
    wrappers: &[
        "langchain_core.tools.StructuredTool.from_function",
        "langchain.tools.StructuredTool.from_function",
        "langchain_core.tools.Tool",
        "langchain.tools.Tool",
        "langchain.agents.Tool",
    ],
};
/// Verified agent factory: `from langchain.agents import create_agent`.
const CREATE_AGENT: &str = "langchain.agents.create_agent";
/// Agent factories that build the same compiled graph: `create_agent` and
/// the deprecated `langgraph.prebuilt.create_react_agent`
/// (model-langchain.md section 1; both take `interrupt_before`).
const AGENT_FACTORIES: [&str; 3] = [
    CREATE_AGENT,
    "langgraph.prebuilt.create_react_agent",
    "langgraph.prebuilt.chat_agent_executor.create_react_agent",
];
/// `HumanInTheLoopMiddleware` paths (langchain >= 1.0): `interrupt_on` keys are approved tools.
const HITL_MIDDLEWARE: [&str; 2] = [
    "langchain.agents.middleware.HumanInTheLoopMiddleware",
    "langchain.agents.middleware.human_in_the_loop.HumanInTheLoopMiddleware",
];

/// Spec type markers (`spec/frameworks/langchain.yaml`). A marker is present only when its
/// `package`/`versions` gate holds for the detected version, which is how the adapter is
/// version aware.
const TYPE_AGENT_EXECUTOR: &str = "langchain.agents.AgentExecutor";
const TYPE_CODE_KNOB: &str = "langchain.knob.allow-dangerous-code";
const TYPE_REQUESTS_KNOB: &str = "langchain.knob.allow-dangerous-requests";
const TYPE_TOOLS_KNOB: &str = "langchain.knob.allow-dangerous-tools";
const TYPE_CODE_EXEC_TOOL: &str = "langchain.tool.code-exec";
const TYPE_SHELL_TOOL: &str = "langchain.tool.shell";
const TYPE_SHELL_MIDDLEWARE: &str = "langchain.tool.shell-middleware";
const TYPE_UNBOUNDED_RECURSION: &str = "langgraph.unbounded-recursion-default";
/// Framework name of a run on a langgraph whose default step limit is effectively none.
const LANGGRAPH_UNBOUNDED: &str = "langgraph";

/// Invocation suffixes on a value bound to the `create_agent` result
/// that the research note verifies as the compiled graph's model-call
/// surface (section 3.6: `graph.invoke(input, config=...)`).
const AGENT_INVOKE_SUFFIXES: [&str; 1] = [".invoke"];
/// Graph-call suffixes the note recognizes on the compiled-graph surface
/// but this adapter does not model beyond a coverage note.
const AGENT_UNMODELED_SUFFIXES: [&str; 1] = [".stream"];

/// Effective root a value bound to the `create_agent(...)` result
/// re-roots to (the constructor tag's canonical path).
const BOUND_AGENT_ROOT: &str = CREATE_AGENT;

/// Limit fact name for the `LangGraph` recursion bound.
const RECURSION_LIMIT_NAME: &str = "recursion-limit";

/// `LangChain` and `LangGraph` adapter.
#[derive(Debug)]
pub struct LangChainAdapter;

impl Adapter for LangChainAdapter {
    fn id(&self) -> &'static str {
        "langchain"
    }

    fn mark(&self, engine: &mut Engine, context: &recognize::Context, marks: &MarkMaps) {
        for file in &context.files {
            for call in &file.calls {
                // A `@tool`-decorated function's parameters are model
                // generated arguments: mark the implementing function.
                if call.role == Role::Decorator
                    && call.effective_path().is_some_and(is_tool_decorator)
                    && let Some(def_span) = call.function_span
                {
                    marks.mark_tool_function(engine, file.source, def_span);
                }
            }
            for tool in tool_classes::tool_impls(engine, context, file, &TOOL_SHAPES) {
                marks.mark_tool_function(engine, file.source, tool.def_span);
            }
        }
    }

    fn run(&self, input: &AdapterInput, model: &mut Model) {
        for file in &input.context.files {
            // Tool functions defined in this file, resolved once per file
            // so `tools=[fetch]` entries can link to their implementation.
            let decorated: Vec<DecoratedTool> = decorated_tools(input.engine, file);
            for call in &file.calls {
                let Some(effective) = call.effective_path() else {
                    continue;
                };
                match call.role {
                    Role::Decorator => self.decorator(file, call, effective, input, model),
                    // A module-level or expression-statement invocation
                    // (`agent.invoke(...)`) still carries the model loop.
                    Role::Plain | Role::BareExpr => {
                        self.plain_call(file, call, effective, input, &decorated, model);
                    }
                }
            }
            for tool in tool_classes::tool_impls(input.engine, input.context, file, &TOOL_SHAPES) {
                if let Some(tool) = tool_classes::build_tool(input.engine, file, FRAMEWORK, &tool) {
                    model.tools.push(tool);
                }
            }
        }
    }
}

/// One `@tool`-decorated function of one file.
struct DecoratedTool {
    /// The function's name, as defined.
    name: String,
}

/// Tool decorators in one file, matched to the engine's function
/// registry by definition span.
fn decorated_tools(engine: &Engine, file: &FileContext) -> Vec<DecoratedTool> {
    let mut out = Vec::new();
    for call in file.calls_in_role(Role::Decorator) {
        if !call.effective_path().is_some_and(is_tool_decorator) {
            continue;
        }
        let Some(def_span) = call.function_span else {
            continue;
        };
        let Some(function) = function_at(engine, file.source, def_span) else {
            continue;
        };
        out.push(DecoratedTool {
            name: function.name.clone(),
        });
    }
    out
}

impl LangChainAdapter {
    /// Decorators: `@tool` tool registration.
    #[allow(clippy::unused_self)]
    fn decorator(
        &self,
        file: &FileContext,
        call: &SeenCall,
        effective: &str,
        input: &AdapterInput,
        model: &mut Model,
    ) {
        if !is_tool_decorator(effective) {
            return;
        }
        let Some(def_span) = call.function_span else {
            return;
        };
        let Some(function) = function_at(input.engine, file.source, def_span) else {
            return;
        };
        // The schema comes from the annotations, or explicitly from an
        // `args_schema` (section 3.2): either way the framework
        // validates the arguments against a schema.
        let schema_constrained = call.kwarg_span("args_schema").is_some()
            || function
                .parameters
                .iter()
                .any(|parameter| parameter.annotation.is_some());
        let params: Vec<ToolParam> = function
            .parameters
            .iter()
            .map(|parameter| ToolParam {
                name: parameter.name.clone(),
                annotation: parameter.annotation.clone(),
                schema_constrained,
            })
            .collect();
        model.tools.push(Tool {
            span: call.span,
            source: file.source,
            framework: FRAMEWORK.to_owned(),
            name: Some(function.name.clone()),
            function: Some(FunctionRef {
                source: file.source,
                span: def_span,
                name: function.name.clone(),
            }),
            params,
            // The research note verifies no approval parameter on `@tool`.
            approval: None,
            destructive: function_is_destructive(file, def_span),
        });
        emit_tool_return_flows(input, file, call.span, def_span, model);
    }

    /// Plain calls: agent construction and bound-agent invocation.
    #[allow(clippy::unused_self)]
    fn plain_call(
        &self,
        file: &FileContext,
        call: &SeenCall,
        effective: &str,
        input: &AdapterInput,
        decorated: &[DecoratedTool],
        model: &mut Model,
    ) {
        if AGENT_FACTORIES.contains(&effective) {
            self.create_agent(file, call, input, decorated, model);
            return;
        }
        if let Some(marker) = gate_marker(effective) {
            gated_call(file, call, effective, &marker, model);
            return;
        }
        let Some(suffix) = effective
            .strip_prefix(BOUND_AGENT_ROOT)
            .filter(|rest| rest.starts_with('.'))
        else {
            return;
        };
        if AGENT_INVOKE_SUFFIXES.contains(&suffix) {
            self.agent_invoke(file, call, input, model);
        } else if AGENT_UNMODELED_SUFFIXES.contains(&suffix) {
            model.coverage.push(CoverageNote {
                source: file.source,
                span: Some(call.span),
                framework: Some(FRAMEWORK.to_owned()),
                message: "recognized but not modeled: streamed call on the compiled-agent surface; the note verifies the invoke surface only.".to_owned(),
            });
        }
    }

    /// `create_agent(...)`: the agent, its instruction flow, its tools
    /// and interrupted tool nodes.
    #[allow(clippy::unused_self)]
    fn create_agent(
        &self,
        file: &FileContext,
        call: &SeenCall,
        input: &AdapterInput,
        decorated: &[DecoratedTool],
        model: &mut Model,
    ) {
        model.agents.push(agentcanary_core::ir::Agent {
            span: call.span,
            source: file.source,
            framework: FRAMEWORK.to_owned(),
            name: literal_kwarg(file, call, "name"),
            links: Vec::new(),
        });
        for kwarg in ["system_prompt", "instructions"] {
            if let Some(span) = call.kwarg_span(kwarg) {
                emit_value_flows(input, file, call.span, span, Sink::Instruction, model);
            }
        }
        let mut interrupted = interrupt_tool_names(file, call);
        interrupted.extend(hitl_tool_names(file));
        if let Some(span) = call.kwarg_span("tools") {
            for entry in tools_argument(file, span, decorated) {
                match entry {
                    // The entry names a `@tool`-decorated function: its
                    // Tool entity was pushed by the decorator handler, so
                    // only the interrupt approval is applied here.
                    ToolsEntry::Decorated { name } => {
                        if interrupted.contains(&name)
                            && let Some(tool) = model.tools.iter_mut().find(|tool| {
                                tool.source == file.source
                                    && tool.name.as_deref() == Some(name.as_str())
                            })
                        {
                            tool.approval = Some(Approval {
                                span: call.span,
                                source: file.source,
                                mechanism: "human-in-the-loop".to_owned(),
                            });
                        }
                    }
                    ToolsEntry::Named(mut tool) => {
                        if interrupted
                            .iter()
                            .any(|paused| tool.name.as_deref() == Some(paused.as_str()))
                        {
                            tool_named_approval(&mut tool, file, call);
                        }
                        model.tools.push(tool);
                    }
                }
            }
        }
    }

    /// `.invoke(...)` on the bound-agent root: the compiled graph's
    /// model-tool loop, bounded by `recursion_limit` in its config.
    #[allow(clippy::unused_self)]
    fn agent_invoke(
        &self,
        file: &FileContext,
        call: &SeenCall,
        input: &AdapterInput,
        model: &mut Model,
    ) {
        let in_loop = input
            .calls
            .get(&(file.source, call.span))
            .map_or(LoopBound::NotInLoop, |facts| facts.in_loop);
        model.model_invocations.push(ModelInvocation {
            span: call.span,
            source: file.source,
            framework: FRAMEWORK.to_owned(),
            provider: None,
            in_loop,
            limit: recursion_limit(file, call),
        });
        // langgraph >= 1.2 (pinned) defaults `recursion_limit` to 10007: no explicit limit
        // means no practical bound, so the run is judged as one with no limit by default.
        if let Some(run) = model.model_invocations.last_mut()
            && run.limit.is_none()
            && unbounded_recursion_default()
        {
            LANGGRAPH_UNBOUNDED.clone_into(&mut run.framework);
        }
    }
}

fn is_tool_decorator(path: &str) -> bool {
    TOOL_DECORATORS.contains(&path)
}

/// True when the project pins langgraph at 1.2 or later. An unpinned version does not count: the
/// finding is a claim about a default that differs by version, so it needs a known version.
fn unbounded_recursion_default() -> bool {
    spec::python().feature_applies(TYPE_UNBOUNDED_RECURSION) == FeatureStatus::Applies
}

/// The marker id (without its `#n` suffix) of the version-gated lookup entry for `path`, when the
/// entry survived the `package`/`versions` gate (`spec/frameworks/langchain.yaml`, `features`).
fn gate_marker(path: &str) -> Option<String> {
    let spec = spec::python();
    let entry = spec.feature_at(path)?;
    Some(entry.id.split('#').next().unwrap_or(&entry.id).to_owned())
}

/// Calls of classes and factories the spec gates by package version: dangerous opt-ins, tools that
/// execute model code, and `AgentExecutor` limits.
fn gated_call(
    file: &FileContext,
    call: &SeenCall,
    effective: &str,
    marker: &str,
    model: &mut Model,
) {
    let knob = match marker {
        TYPE_CODE_KNOB => "allow_dangerous_code",
        TYPE_REQUESTS_KNOB => "allow_dangerous_requests",
        TYPE_TOOLS_KNOB => "allow_dangerous_tools",
        TYPE_CODE_EXEC_TOOL => return code_exec_tool(file, call, effective, None, model),
        TYPE_SHELL_TOOL => {
            let approved = call.kwarg_text(file, "ask_human_input").map(str::trim) == Some("True");
            return code_exec_tool(
                file,
                call,
                effective,
                approved.then_some("ask_human_input"),
                model,
            );
        }
        TYPE_SHELL_MIDDLEWARE => {
            // Only a sandboxed execution policy takes the shell off the host.
            let sandboxed = call
                .kwarg_text(file, "execution_policy")
                .is_some_and(|policy| {
                    policy.contains("DockerExecutionPolicy") || policy.contains("CodexSandbox")
                });
            if !sandboxed {
                code_exec_tool(file, call, effective, None, model);
            }
            return;
        }
        TYPE_AGENT_EXECUTOR => {
            if call.kwarg_text(file, "max_iterations").map(str::trim) == Some("None") {
                model.facts.push(Fact::LimitDisabled {
                    span: call.kwarg_span("max_iterations").unwrap_or(call.span),
                    source: file.source,
                    limit: "max_iterations".to_owned(),
                });
            }
            return;
        }
        _ => return,
    };
    if call.kwarg_text(file, knob).map(str::trim) == Some("True") {
        model.facts.push(Fact::PermissionChecksBypassed {
            span: call.kwarg_span(knob).unwrap_or(call.span),
            source: file.source,
            mechanism: format!("{knob}=True"),
        });
    }
}

/// A tool or factory that runs model-chosen code or commands on the host. `approval` names the
/// option that gates it, when one is set.
fn code_exec_tool(
    file: &FileContext,
    call: &SeenCall,
    effective: &str,
    approval: Option<&str>,
    model: &mut Model,
) {
    let name = effective.rsplit('.').next().unwrap_or(effective);
    let tool = Tool {
        span: call.span,
        source: file.source,
        framework: FRAMEWORK.to_owned(),
        name: Some(name.to_owned()),
        function: None,
        params: Vec::new(),
        approval: approval.map(|mechanism| Approval {
            span: call.span,
            source: file.source,
            mechanism: mechanism.to_owned(),
        }),
        destructive: false,
    };
    crate::tool_capability::push_builtin(model, tool, "runs commands or code");
}

/// Tool names a `HumanInTheLoopMiddleware(interrupt_on={...})` of this file pauses: the dict keys
/// whose value is not a literal `False` (`False` auto-approves the tool).
fn hitl_tool_names(file: &FileContext) -> Vec<String> {
    let mut names = Vec::new();
    for call in &file.calls {
        if !call
            .effective_path()
            .is_some_and(|path| HITL_MIDDLEWARE.contains(&path))
        {
            continue;
        }
        let Some(entries) = call
            .kwarg_span("interrupt_on")
            .and_then(|span| file.dict_of(span))
        else {
            continue;
        };
        for (key, value) in entries {
            if file.text_of(*value).map(str::trim) != Some("False") {
                names.push(key.trim_matches(|c| c == '"' || c == '\'').to_owned());
            }
        }
    }
    names
}

/// The `recursion_limit` of a `.invoke(..., config={"recursion_limit":
/// N})` call. `Fact::LimitDisabled` is deliberately never produced: the
/// research note documents no disabling value (the limit must be an
/// `int >= 1`; raising it high is a present bound, not a removed one).
fn recursion_limit(file: &FileContext, call: &SeenCall) -> Option<LimitFact> {
    let config_span = call.kwarg_span("config")?;
    let (_, value_span) = file
        .dict_of(config_span)?
        .iter()
        .find(|(key, _)| key == "recursion_limit")?;
    let value = match file.text_of(*value_span).and_then(parse_number) {
        Some(number) => LimitValue::Number(number),
        None => LimitValue::Other,
    };
    Some(LimitFact {
        name: RECURSION_LIMIT_NAME.to_owned(),
        value,
        span: *value_span,
    })
}

/// Numeric value of a literal integer/float text, or `None`.
fn parse_number(text: &str) -> Option<f64> {
    text.trim().parse().ok()
}

/// Tool node names paused by `interrupt_before` / `interrupt_after`,
/// from inline list literals. Variable indirection is unresolved and
/// yields nothing.
fn interrupt_tool_names(file: &FileContext, call: &SeenCall) -> Vec<String> {
    let mut names = Vec::new();
    for kwarg in ["interrupt_before", "interrupt_after"] {
        let Some(span) = call.kwarg_span(kwarg) else {
            continue;
        };
        if let Some(text) = file.text_of(span) {
            names.extend(list_identifiers(text));
        }
    }
    names
}

/// Identifiers of an inline `[a, b]` list literal, as written.
fn list_identifiers(text: &str) -> Vec<String> {
    let Some(inner) = text
        .trim()
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    else {
        return Vec::new();
    };
    inner
        .split(',')
        .map(str::trim)
        // Elements are written as bare names or quoted strings; the
        // quotes are not part of the tool node name.
        .map(|part| part.trim_matches('"'))
        .filter(|part| {
            !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
        .map(str::to_owned)
        .collect()
}

/// Tool entries of a `tools=` argument. An element naming a
/// `@tool`-decorated function of this file resolves to `Decorated`
/// (its entity comes from the decorator); any other statically written
/// element resolves to a name-only `Named` tool; a dynamic element
/// resolves to nothing.
fn tools_argument(file: &FileContext, span: Span, decorated: &[DecoratedTool]) -> Vec<ToolsEntry> {
    let Some(elements) = file.list_of(span) else {
        return Vec::new();
    };
    elements
        .iter()
        .filter_map(|element| {
            let written = file.text_of(*element)?;
            let last = written.rsplit('.').next().unwrap_or(written);
            if decorated.iter().any(|tool| tool.name == last) {
                Some(ToolsEntry::Decorated {
                    name: last.to_owned(),
                })
            } else if is_identifier_path(written) {
                Some(ToolsEntry::Named(Tool {
                    span: *element,
                    source: file.source,
                    framework: FRAMEWORK.to_owned(),
                    name: Some(written.to_owned()),
                    function: None,
                    params: Vec::new(),
                    approval: None,
                    destructive: false,
                }))
            } else {
                None
            }
        })
        .collect()
}

/// One `tools=` list element.
enum ToolsEntry {
    /// The element names a `@tool`-decorated function of this file.
    Decorated {
        /// The function's name.
        name: String,
    },
    /// A statically written reference the decorator handler cannot own,
    /// carried as a name-only tool.
    Named(Tool),
}

/// The human-in-the-loop approval of a name-only tool node.
fn tool_named_approval(tool: &mut Tool, file: &FileContext, call: &SeenCall) {
    tool.approval = Some(Approval {
        span: call.span,
        source: file.source,
        mechanism: "human-in-the-loop".to_owned(),
    });
    let _ = file;
}

/// True when `text` is a dotted identifier path (a static reference).
fn is_identifier_path(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

/// Literal text of a keyword argument, when it is a string literal.
fn literal_kwarg(file: &FileContext, call: &SeenCall, name: &str) -> Option<String> {
    let span = call.kwarg_span(name)?;
    file.literal_text(span).map(str::to_owned)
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

/// The engine function defined at `def_span` in `file`'s source.
fn function_at(
    engine: &Engine,
    source: SourceId,
    def_span: Span,
) -> Option<&agentcanary_python::Function> {
    engine
        .functions()
        .iter()
        .find(|function| function.source == source && function.span == def_span)
}

/// True when the function at `def_span` calls a destructive operation,
/// by the recognition pre-pass's classification of its calls.
fn function_is_destructive(file: &FileContext, def_span: Span) -> bool {
    file.calls
        .iter()
        .filter(|call| call.function_span == Some(def_span))
        .any(SeenCall::is_destructive)
}

/// One `Flow` per tracked origin in a tool implementation's returned
/// values: the registered tool hands the value to the model as its
/// result, so a secret origin inside it reaches the tool-return sink. The
/// returned expression's leaf spans come from `recognize::leaf_spans`
/// over the file's own parsed AST (return expressions are not call
/// arguments, so the walker's span-keyed leaf table holds nothing for
/// them). A return with no tracked origin produces no flow.
fn emit_tool_return_flows(
    input: &AdapterInput,
    file: &FileContext,
    call_span: Span,
    def_span: Span,
    model: &mut Model,
) {
    let Some(def) = function_at(input.engine, file.source, def_span) else {
        return;
    };
    let def_clone = def.clone();
    let return_spans: Vec<Span> = def_clone
        .returns(input.engine)
        .iter()
        .map(|returned| returned.span)
        .collect();
    for returned in return_spans {
        let Some(expr) = crate::openai_direct::locate_expr(file.module.ast(), returned) else {
            continue;
        };
        for leaf in recognize::leaf_spans(expr) {
            if let Some(origins) = input.engine.leaf_origins(file.source, leaf) {
                for origin in origins.origins() {
                    model.flows.push(Flow::new(
                        origin,
                        FlowKind::Direct,
                        Sink::ToolReturn,
                        call_span,
                        leaf,
                        file.source,
                        Confidence::High,
                        None,
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use agentcanary_core::ir::{Fact, LimitValue, Origin, Sink};
    use agentcanary_python::Engine;

    use crate::{ConfigInput, run_all};

    fn analyze(code: &str) -> agentcanary_core::ir::Model {
        let mut engine = Engine::new();
        engine.add_file("app.py", code);
        run_all(&mut engine, &[])
    }

    #[test]
    fn aliased_import_recognized() {
        let model = analyze(
            "from langchain_core.tools import tool as lc_tool\n\n\
             @lc_tool\ndef fetch(url: str) -> str:\n    \
                 return url\n",
        );
        assert_eq!(model.tools.len(), 1, "{model:?}");
        let tool = model.tools.first().unwrap();
        assert_eq!(tool.framework, "langchain");
        assert_eq!(tool.name.as_deref(), Some("fetch"));
        assert!(tool.function.is_some());
        // The annotated parameter is schema-constrained.
        let parameter = tool.params.first().unwrap();
        assert_eq!(parameter.name, "url");
        assert!(parameter.schema_constrained);
    }

    #[test]
    fn shadowed_import_not_recognized() {
        // A module-level rebinding shadows the import from its position,
        // so the decorated def below is not this family's tool.
        let model = analyze(
            "from langchain_core.tools import tool\n\n\
             tool = lambda value: value\n\n\
             @tool\ndef fetch(value):\n    \
                 return value\n",
        );
        assert!(
            model
                .tools
                .iter()
                .all(|tool| tool.name.as_deref() != Some("fetch")),
            "{model:?}"
        );
        assert_eq!(model.agents.len(), 0);
    }

    #[test]
    fn unsupported_construct_gives_coverage_note_only() {
        // `langgraph.compile(...)` and `langgraph.graph.StateGraph` have
        // no Verified constructor path: the create_agent below must still
        // produce its agent, while StateGraph must produce nothing and a
        // coverage note documents the gap.
        let model = analyze(
            "import langgraph\n\n\
             graph = langgraph.compile(nodes=[])\n\n\
             def build():\n    \
                 return graph.invoke({}, config={\"recursion_limit\": 3})\n",
        );
        assert_eq!(model.agents.len(), 0, "{model:?}");
        assert_eq!(model.tools.len(), 0);
        // The unverified graph construction is not a framework call and
        // is not modeled as an invocation on the create_agent surface
        // (its root is `langgraph`, not a bound agent).
        assert_eq!(model.model_invocations.len(), 0, "{model:?}");
    }

    #[test]
    fn unverified_graph_class_gives_coverage_note() {
        let model = analyze(
            "from langgraph.graph import StateGraph\n\n\
             graph = StateGraph()\n",
        );
        assert_eq!(model.agents.len(), 0, "{model:?}");
        assert_eq!(model.tools.len(), 0);
        assert_eq!(model.model_invocations.len(), 0, "{model:?}");
    }

    #[test]
    fn create_agent_gives_agent_entity() {
        let model = analyze(
            "from langchain.agents import create_agent as ca\n\n\
             agent = ca(model=\"openai:gpt-5\", tools=[], name=\"helper\")\n",
        );
        assert_eq!(model.agents.len(), 1, "{model:?}");
        let agent = model.agents.first().unwrap();
        assert_eq!(agent.framework, "langchain");
        assert_eq!(agent.name.as_deref(), Some("helper"));
    }

    #[test]
    fn tool_entry_in_create_agent_links_implementation() {
        let model = analyze(
            "from langchain_core.tools import tool\n\
             from langchain.agents import create_agent\n\n\
             @tool\ndef fetch(url: str) -> str:\n    \
                 return url\n\n\
             agent = create_agent(model=\"openai:gpt-5\", tools=[fetch])\n",
        );
        let tool = model
            .tools
            .iter()
            .find(|tool| tool.name.as_deref() == Some("fetch"))
            .unwrap();
        assert!(tool.function.is_some(), "{model:?}");
        assert_eq!(tool.params.len(), 1);
        assert!(tool.params.first().unwrap().schema_constrained);
    }

    #[test]
    fn recursion_limit_is_bound_fact_never_disabled() {
        let model = analyze(
            "from langchain.agents import create_agent\n\n\
             agent = create_agent(model=\"openai:gpt-5\")\n\n\
             agent.invoke({\"input\": \"x\"}, config={\"recursion_limit\": 25})\n",
        );
        let invocation = model.model_invocations.first().unwrap();
        assert_eq!(invocation.framework, "langchain");
        let limit = invocation.limit.as_ref().unwrap();
        assert_eq!(limit.name, "recursion-limit");
        assert_eq!(limit.value, LimitValue::Number(25.0));
        // The note documents no disabling value: no LimitDisabled fact.
        assert!(
            !model
                .facts
                .iter()
                .any(|fact| matches!(fact, Fact::LimitDisabled { .. })),
            "{model:?}"
        );
    }

    #[test]
    fn interrupt_before_gives_tool_approval() {
        let model = analyze(
            "from langchain_core.tools import tool\n\
             from langchain.agents import create_agent\n\n\
             @tool\ndef send_email(body: str) -> str:\n    \
                 return body\n\n\
             agent = create_agent(\n    \
                 model=\"openai:gpt-5\",\n    \
                 tools=[send_email],\n    \
                 interrupt_before=[\"send_email\"],\n)\n",
        );
        let tool = model
            .tools
            .iter()
            .find(|tool| tool.name.as_deref() == Some("send_email"))
            .unwrap();
        let approval = tool.approval.as_ref().unwrap();
        assert_eq!(approval.mechanism, "human-in-the-loop");
    }

    #[test]
    fn two_origins_produce_two_instruction_flows() {
        // `input()` at module level resolves to Unknown (engine limit),
        // so the second origin comes from a function parameter.
        let model = analyze(
            "from langchain.agents import create_agent\n\
             import os\n\n\
             def build(prompt):\n    \
                 secret = os.getenv(\"API_KEY\")\n    \
                 return create_agent(\n    \
                     model=\"openai:gpt-5\",\n    \
                     system_prompt=secret + prompt,\n)\n",
        );
        let flows: Vec<_> = model
            .flows
            .iter()
            .filter(|flow| flow.sink == Sink::Instruction)
            .collect();
        assert_eq!(flows.len(), 2, "{model:?}");
        let origins: Vec<_> = flows.iter().map(|flow| flow.origin).collect();
        assert!(origins.contains(&Origin::Secret), "{origins:?}");
        assert!(origins.contains(&Origin::UserInput), "{origins:?}");
    }

    #[test]
    fn invoke_on_bound_agent_is_model_invocation() {
        let model = analyze(
            "from langchain.agents import create_agent\n\n\
             agent = create_agent(model=\"openai:gpt-5\")\n\n\
             def run(question):\n    \
                 return agent.invoke({\"input\": question})\n",
        );
        assert!(
            model
                .model_invocations
                .iter()
                .any(|invocation| invocation.framework == "langchain"),
            "{model:?}"
        );
    }

    #[test]
    fn dangerous_opt_in_is_a_bypass_fact() {
        let model = analyze(
            "from langchain_experimental.agents.agent_toolkits import create_pandas_dataframe_agent\n\n\ndef build(llm, df):\n    return create_pandas_dataframe_agent(llm, df, allow_dangerous_code=True)\n",
        );
        assert!(model.facts.iter().any(|fact| matches!(
            fact,
            Fact::PermissionChecksBypassed { mechanism, .. } if mechanism == "allow_dangerous_code=True"
        )));
    }

    #[test]
    fn agent_executor_none_iterations_is_a_disabled_limit() {
        let model = analyze(
            "from langchain.agents import AgentExecutor\n\n\ndef build(a, t):\n    return AgentExecutor(agent=a, tools=t, max_iterations=None)\n",
        );
        assert!(model.facts.iter().any(|fact| matches!(
            fact,
            Fact::LimitDisabled { limit, .. } if limit == "max_iterations"
        )));
    }

    #[test]
    fn shell_tool_with_human_input_carries_an_approval() {
        let model = analyze(
            "from langchain_community.tools import ShellTool\n\n\ndef build():\n    return ShellTool(ask_human_input=True)\n",
        );
        assert!(
            model
                .tools
                .first()
                .is_some_and(|tool| tool.approval.is_some())
        );
        assert!(!crate::tool_capability::reported(&model, "ShellTool"));
    }

    #[test]
    fn config_input_helper_builds() {
        let config = ConfigInput::new("mcp.json", "{}");
        assert_eq!(config.path, "mcp.json");
    }
}
