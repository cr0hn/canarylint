//! Adapter for the `OpenAI` Agents SDK (`openai-agents`).
//!
//! Verified against `docs/frameworks/research-agent-frameworks.md`
//! section 1 (openai-agents **0.26.2**, `main` branch as of 2026-12-06):
//!
//! - `agents.Agent(...)` binds the agent (`src/agents/agent.py:322`,
//!   Verified); its `name` field names the entity. `tools=[...]` carries
//!   the agent's tools: an element naming a `@function_tool` /
//!   `@tool`-decorated function (`src/agents/decorators.py` alias,
//!   Verified) resolves to the decorator's entity; a `FunctionTool`
//!   construction (`src/agents/tool.py:468`, Verified) or a plain function
//!   reference yields a tool entity with its implementing function.
//! - `Runner.run(...)` is a model invocation with the `max_turns` bound
//!   (`src/agents/run.py:~276`, Verified). `max_turns=None` disables the
//!   bound (`run_config.py:639-640`, enforced by the run loop at
//!   `run_internal/run_loop.py:1780`, Verified) and becomes
//!   `Fact::LimitDisabled`. `Runner.run_sync` / `Runner.run_streamed` are
//!   recognized as model invocations because the task directs it; the
//!   research note quotes only `Runner.run` in full, so this acceptance is
//!   documented as a deviation from the Verified-only rule.
//! - `@tool(..., needs_approval=True)` sets the tool's approval
//!   (`tool.py:513-524`, Verified; callable policies and the absent
//!   default produce no approval).
//! - `input_guardrails=` / `output_guardrails=` produce `Guardrail`
//!   entities (`agent.py:377/383`, Verified).
//!
//! Recognized but not modeled (each emits a `CoverageNote`):
//! `agent.as_tool(...)` (Verified), `handoff(...)` (Verified), the hosted
//! tool classes `web_search` / `file_search` / `code_interpreter`
//! (Verified), and `function_tool` used as a factory instead of a
//! decorator (the bound tool object is not tracked).
//!
//! The agent's `instructions=` field is not modeled: the task assigns
//! instruction flows to the direct-SDK adapter only.
//!
//! The AST helpers at the bottom live in `openai_direct` and are shared
//! within the `OpenAI` family.

use ruff_python_ast::{self as ast};
use ruff_text_size::Ranged;

use agentcanary_core::ir::{
    Agent, AgentLink, Approval, CoverageNote, Fact, FunctionRef, Guardrail, LimitFact, LimitValue,
    LoopBound, Model, ModelInvocation, Origin, Tool, ToolParam,
};
use agentcanary_core::model::{SourceId, Span};
use agentcanary_core::spec;
use agentcanary_python::{Engine, Function};

use crate::openai_direct::{
    dict_item, dotted_path_of, locate_expr, ranged_span, schema_params, string_value,
};
use crate::recognize::{self, FileContext, Role, SeenCall};
use crate::{Adapter, AdapterInput, MarkMaps};

/// Framework name written on every entity.
const FRAMEWORK: &str = "openai-agents";

/// The verified agent constructor.
const AGENT_CTOR: &str = "agents.Agent";

/// Verified constructs with no modeled behavior.
const AGENT_AS_TOOL: &str = "agents.Agent.as_tool";
const HANDOFF: &str = "agents.handoff";

/// Adapter id for the `OpenAI` Agents SDK.
#[derive(Debug)]
pub struct OpenAiAgentsAdapter;

impl Adapter for OpenAiAgentsAdapter {
    fn id(&self) -> &'static str {
        "openai_agents"
    }

    fn mark(&self, engine: &mut Engine, context: &recognize::Context, marks: &MarkMaps) {
        for file in &context.files {
            for call in &file.calls {
                let Some(effective) = call.effective_path() else {
                    continue;
                };
                if matches!(call.role, Role::Plain | Role::BareExpr)
                    && recognize::in_paths("openai-agents.run", effective)
                {
                    marks.mark_call_origin(engine, file.source, call.span, Origin::ModelOutput);
                }
                if call.role == Role::Decorator
                    && recognize::in_paths("openai-agents.tool-decorators", effective)
                    && let Some(def_span) = call.function_span
                {
                    marks.mark_tool_function(engine, file.source, def_span);
                }
            }
            // Plain functions registered by list or factory call:
            // `Agent(tools=[fn])`, `function_tool(fn)`.
            let listed: Vec<(SourceId, Span)> = file
                .calls
                .iter()
                .flat_map(|call| listed_functions(engine, file, call))
                .map(|function| (function.source, function.span))
                .collect();
            for (source, span) in listed {
                marks.mark_tool_function(engine, source, span);
            }
        }
    }

    fn run(&self, input: &AdapterInput, model: &mut Model) {
        // Decorator-registered tools first: every `@function_tool` /
        // `@tool` function owns its entity, and the agent construction pass
        // must not duplicate it for a `tools=[...]` element of the same name.
        let mut decorated: Vec<String> = Vec::new();
        for file in &input.context.files {
            for call in &file.calls {
                if call.role != Role::Decorator {
                    continue;
                }
                let Some(effective) = call.effective_path() else {
                    continue;
                };
                if !recognize::in_paths("openai-agents.tool-decorators", effective) {
                    continue;
                }
                let Some(def_span) = call.function_span else {
                    continue;
                };
                let Some(function) = function_at(input.engine, file.source, def_span) else {
                    continue;
                };
                Self::register_decorated_tool(file, call, input, function, model);
                decorated.push(function.name.clone());
            }
        }
        for file in &input.context.files {
            for call in &file.calls {
                if !matches!(call.role, Role::Plain | Role::BareExpr) {
                    continue;
                }
                let Some(effective) = call.effective_path() else {
                    continue;
                };
                if recognize::in_paths("openai-agents.run", effective) {
                    Self::agent_run(file, call, input, model);
                } else if effective == AGENT_CTOR {
                    Self::agent_construction(file, call, input, &decorated, model);
                } else if capability_class(effective).is_some() {
                    if let Some(ast::Expr::Call(expr)) = locate_expr(file.module.ast(), call.span) {
                        Self::capability_tool(file, expr, effective, model);
                    }
                } else if Self::modeled_call(effective) {
                    if recognize::in_paths("openai-agents.tool-decorators", effective) {
                        for function in listed_functions(input.engine, file, call) {
                            Self::register_listed_tool(call.span, file, function, input, model);
                        }
                    }
                    Self::unmodeled_call(file, call, effective, model);
                }
            }
        }
    }
}

impl OpenAiAgentsAdapter {
    /// True when `effective` names a verified construct of this family that
    /// the run pass handles itself (an unmodeled construct or a tool
    /// factory); those keep their own coverage and never reach the
    /// evidence-based fallback.
    #[must_use]
    fn modeled_call(effective: &str) -> bool {
        effective == AGENT_AS_TOOL
            || effective == HANDOFF
            || recognize::in_paths("openai-agents.tool-decorators", effective)
            || is_function_tool_ctor(effective)
            || is_hosted_tool(effective)
    }

    /// Recognition of an unidentified model call by evidence, per
    /// `docs/development/adr-unrecognized-sdk-calls.md`: a call with a
    /// `model` keyword whose value is a string literal shaped like a model
    /// name is a model invocation; a `model` keyword that meets neither
    /// rule in the document gives only a coverage note. Never keyed on the
    /// method name; verified-path calls never reach here.
    /// Recognition of unidentified model calls by evidence, for the whole
    /// project. It runs after every family adapter, so a call that a
    /// specific adapter recognized is never recorded a second time.
    pub(crate) fn recognize_unidentified_model_calls(input: &AdapterInput, model: &mut Model) {
        for file in &input.context.files {
            for call in &file.calls {
                if !matches!(call.role, Role::Plain | Role::BareExpr) {
                    continue;
                }
                if model.model_invocations.iter().any(|invocation| {
                    invocation.source == file.source && invocation.span == call.span
                }) {
                    continue;
                }
                // Evidence recognition is for a call whose object the
                // analyzer could not identify. When the recognizer resolved
                // the call's root to a value that is not an AI client (a
                // shadowed import, `OpenAI = dict`) or to an unsupported
                // client, the call was examined and rejected: it is not an
                // unidentified model call.
                let root_is_bound_not_client = call
                    .path
                    .as_deref()
                    .and_then(|path| path.split('.').next())
                    .is_some_and(|root| file.is_bound_to_non_client(root, call.span.start));
                let root_has_unsupported_tag = call.tag.is_some();
                if root_is_bound_not_client || root_has_unsupported_tag {
                    continue;
                }
                Self::unrecognized_model_evidence(file, call, input, model);
            }
        }
    }

    fn unrecognized_model_evidence(
        file: &FileContext,
        call: &SeenCall,
        input: &AdapterInput,
        model: &mut Model,
    ) {
        let Some(literal) = call
            .kwarg_span("model")
            .and_then(|span| file.literal_text(span))
        else {
            return;
        };
        if !looks_like_model_name(literal) {
            model.coverage.push(CoverageNote {
                source: file.source,
                span: Some(call.span),
                framework: Some(FRAMEWORK.to_owned()),
                message: UNSUPPORTED_MESSAGE_MODEL_ARGUMENT.to_owned(),
            });
            return;
        }
        model.model_invocations.push(ModelInvocation {
            span: call.span,
            source: file.source,
            framework: FRAMEWORK.to_owned(),
            provider: None,
            in_loop: input
                .calls
                .get(&(file.source, call.span))
                .map_or(LoopBound::NotInLoop, |facts| facts.in_loop),
            limit: None,
        });
    }

    /// The `@function_tool` / `@tool` decorator of one function: entity with
    /// the implementing function, parameters from annotations (the framework
    /// validates them through the generated JSON schema, Verified), and an
    /// approval when `needs_approval=True`.
    fn register_decorated_tool(
        file: &FileContext,
        call: &SeenCall,
        input: &AdapterInput,
        function: &Function,
        model: &mut Model,
    ) {
        let name = call
            .kwarg_span("name")
            .and_then(|span| file.literal_text(span).map(str::to_owned))
            .or_else(|| Some(function.name.clone()));
        let approval = tool_approval(file, call);
        model.tools.push(Tool {
            span: call.span,
            source: file.source,
            framework: FRAMEWORK.to_owned(),
            name,
            function: Some(FunctionRef {
                source: file.source,
                span: function.span,
                name: function.name.clone(),
            }),
            params: annotated_params(function, true),
            approval,
            destructive: function_is_destructive(input, file.source, function.span),
        });
        crate::push_secret_return_flows(input.engine, function, model);
    }

    /// A capability tool the model drives on the host. Shell and patch tools
    /// become destructive tools (approval from `needs_approval`, absent on
    /// `LocalShellTool`); a computer tool without `on_safety_check` and a
    /// hosted MCP tool with `require_approval` `never` become
    /// `Fact::PermissionChecksBypassed`.
    fn capability_tool(
        file: &FileContext,
        call: &ast::ExprCall,
        effective: &str,
        model: &mut Model,
    ) {
        let Some(class) = capability_class(effective) else {
            return;
        };
        let span = ranged_span(call);
        match class {
            Capability::Shell | Capability::Patch => {
                let local = effective.ends_with("LocalShellTool");
                // A `ShellTool` without `executor=` runs in a hosted container, not on the host.
                if class == Capability::Shell && !local && keyword_value(call, "executor").is_none()
                {
                    return;
                }
                let approval = if local {
                    None
                } else {
                    explicit_approval(file, call)
                };
                let name = effective.rsplit('.').next().unwrap_or(effective);
                let tool = Tool {
                    span,
                    source: file.source,
                    framework: FRAMEWORK.to_owned(),
                    name: Some(name.to_owned()),
                    function: None,
                    params: Vec::new(),
                    approval,
                    destructive: false,
                };
                let capability = if class == Capability::Shell {
                    "runs commands"
                } else {
                    "writes or deletes files"
                };
                crate::tool_capability::push_builtin(model, tool, capability);
            }
            Capability::Computer => {
                if keyword_value(call, "on_safety_check").is_none() {
                    model.facts.push(Fact::PermissionChecksBypassed {
                        span,
                        source: file.source,
                        mechanism: "ComputerTool without on_safety_check".to_owned(),
                    });
                }
            }
            Capability::HostedMcp => {
                if let Some(config) = hosted_mcp_never(call) {
                    model.facts.push(Fact::PermissionChecksBypassed {
                        span: config,
                        source: file.source,
                        mechanism: "HostedMCPTool require_approval=never".to_owned(),
                    });
                }
            }
        }
    }

    /// `Runner.run` / `run_sync` / `run_streamed`: model invocation with the
    /// `max_turns` bound; `max_turns=None` disables the limit (Verified) and
    /// becomes `Fact::LimitDisabled`.
    fn agent_run(file: &FileContext, call: &SeenCall, input: &AdapterInput, model: &mut Model) {
        let limit = match call.kwarg_span("max_turns") {
            Some(span) => {
                let text = file.text_of(span).map(str::trim);
                let value = if text == Some("None") {
                    model.facts.push(Fact::LimitDisabled {
                        span: call.span,
                        source: file.source,
                        limit: "max_turns".to_owned(),
                    });
                    LimitValue::Disabled
                } else if let Some(parsed) = text.and_then(|value| value.parse::<f64>().ok()) {
                    LimitValue::Number(parsed)
                } else {
                    LimitValue::Other
                };
                Some(LimitFact {
                    name: "max-turns".to_owned(),
                    value,
                    span,
                })
            }
            None => None,
        };
        model.model_invocations.push(ModelInvocation {
            span: call.span,
            source: file.source,
            framework: FRAMEWORK.to_owned(),
            provider: None,
            in_loop: input
                .calls
                .get(&(file.source, call.span))
                .map_or(LoopBound::NotInLoop, |facts| facts.in_loop),
            limit,
        });
    }

    /// `agents.Agent(...)`: the agent entity, its tools, and its
    /// guardrails.
    fn agent_construction(
        file: &FileContext,
        call: &SeenCall,
        input: &AdapterInput,
        decorated: &[String],
        model: &mut Model,
    ) {
        let name = call
            .kwarg_span("name")
            .and_then(|span| file.literal_text(span).map(str::to_owned))
            .or_else(|| {
                input
                    .calls
                    .get(&(file.source, call.span))
                    .and_then(|facts| {
                        facts
                            .arguments
                            .iter()
                            .find(|argument| argument.name.is_none())
                            .and_then(|argument| argument.value_text.clone())
                    })
            });
        let agent_index = model.agents.len();
        model.agents.push(Agent {
            span: call.span,
            source: file.source,
            framework: FRAMEWORK.to_owned(),
            name,
            links: Vec::new(),
        });
        let mut links = Self::agent_tools(file, input, call, decorated, model);
        links.extend(Self::variable_links(file, call));
        model.agents[agent_index].links = links;
        for field in ["input_guardrails", "output_guardrails"] {
            guardrail_entities(file, call, field, model);
        }
    }

    /// The `tools=[...]` argument of an agent constructor.
    fn agent_tools(
        file: &FileContext,
        input: &AdapterInput,
        call: &SeenCall,
        decorated: &[String],
        model: &mut Model,
    ) -> Vec<AgentLink> {
        let Some(span) = call.kwarg_span("tools") else {
            return Vec::new();
        };
        let Some(node) = locate_expr(file.module.ast(), span) else {
            return Vec::new();
        };
        let elements: Vec<&ast::Expr> = match node {
            ast::Expr::List(list) => list.elts.iter().collect(),
            ast::Expr::Tuple(tuple) => tuple.elts.iter().collect(),
            _ => return Vec::new(),
        };
        let mut links = Vec::new();
        for element in elements {
            let before = model.tools.len();
            Self::agent_tool_element(file, input, decorated, element, model);
            links.extend(model.tools[before..].iter().map(|tool| AgentLink::Tool {
                source: tool.source,
                span: tool.span,
            }));
            links.extend(Self::decorated_or_hosted_link(
                file, decorated, element, model, before,
            ));
        }
        links
    }

    /// The link of a `tools=` element that adds no tool entity itself: a
    /// name bound by a `@function_tool` decorator, or a hosted tool class.
    fn decorated_or_hosted_link(
        file: &FileContext,
        decorated: &[String],
        element: &ast::Expr,
        model: &Model,
        before: usize,
    ) -> Option<AgentLink> {
        if model.tools.len() != before {
            return None;
        }
        let span = ranged_span(element);
        match element {
            ast::Expr::Name(_) | ast::Expr::Attribute(_) => {
                let path = dotted_path_of(element)?;
                let last = path.rsplit('.').next().unwrap_or(path.as_str());
                decorated.iter().any(|name| name == last).then_some(())?;
                model
                    .tools
                    .iter()
                    .find(|tool| {
                        tool.source == file.source
                            && tool.function.as_ref().is_some_and(|f| f.name == last)
                    })
                    .map(|tool| AgentLink::Tool {
                        source: tool.source,
                        span: tool.span,
                    })
            }
            ast::Expr::Call(call) => {
                let path = dotted_path_of(&call.func)?;
                let at = usize::from(call.func.range().start());
                let effective = element_effective(file, &path, at)?;
                is_hosted_tool(&effective).then_some(AgentLink::Hosted {
                    source: file.source,
                    span,
                    kind: effective,
                })
            }
            _ => None,
        }
    }

    /// `handoffs=[a, b]` and `mcp_servers=[s]` elements that are variables
    /// bound at module level by `name = Agent(...)` / `name = Server(...)`.
    ///
    /// shortcut: only same-file module-level bindings are followed, and
    /// `handoff(agent=x)` wrappers are not unwrapped; extend when a project
    /// builds its agents inside functions or across files.
    fn variable_links(file: &FileContext, call: &SeenCall) -> Vec<AgentLink> {
        let bound = module_bindings(file);
        let mut links = Vec::new();
        for (field, handoff) in [("handoffs", true), ("mcp_servers", false)] {
            let Some(span) = call.kwarg_span(field) else {
                continue;
            };
            let Some(ast::Expr::List(list)) = locate_expr(file.module.ast(), span) else {
                continue;
            };
            for element in &list.elts {
                let ast::Expr::Name(name) = element else {
                    continue;
                };
                let Some((_, target)) = bound.iter().find(|(var, _)| var == name.id.as_str())
                else {
                    continue;
                };
                links.push(if handoff {
                    AgentLink::Handoff {
                        source: file.source,
                        span: *target,
                    }
                } else {
                    AgentLink::McpServer {
                        source: file.source,
                        span: *target,
                    }
                });
            }
        }
        links
    }

    /// One tools element: a `FunctionTool` construction, a hosted tool
    /// call, a statically written function reference, or anything else
    /// recognized but not modeled.
    fn agent_tool_element(
        file: &FileContext,
        input: &AdapterInput,
        decorated: &[String],
        element: &ast::Expr,
        model: &mut Model,
    ) {
        let element_span = ranged_span(element);
        match element {
            ast::Expr::Call(element_call) => {
                let Some(path) = dotted_path_of(&element_call.func) else {
                    Self::unmodeled_element(
                        file,
                        element_span,
                        "a call whose callee is dynamic",
                        model,
                    );
                    return;
                };
                let at = usize::from(element_call.func.range().start());
                let Some(effective) = element_effective(file, &path, at) else {
                    Self::unmodeled_element(
                        file,
                        element_span,
                        "a callee whose name is shadowed",
                        model,
                    );
                    return;
                };
                if capability_class(&effective).is_some() {
                    Self::capability_tool(file, element_call, &effective, model);
                } else if is_function_tool_ctor(&effective) {
                    Self::function_tool_construct(file, input, element_call, element_span, model);
                } else if hosted_or_unmodeled(&effective) {
                    Self::unmodeled_element(file, element_span, &effective, model);
                } else {
                    Self::unmodeled_element(
                        file,
                        element_span,
                        "a call that resolves to no modeled tool factory",
                        model,
                    );
                }
            }
            ast::Expr::Name(_) | ast::Expr::Attribute(_) => {
                let Some(path) = dotted_path_of(element) else {
                    return;
                };
                let last = path.rsplit('.').next().unwrap_or(path.as_str());
                if decorated.iter().any(|name| name == last) {
                    // The decorator pass owns this entity.
                    return;
                }
                let Some(function) = file.resolve_function(input.engine, &path, element_span.start)
                else {
                    Self::unmodeled_element(
                        file,
                        element_span,
                        "a statically unresolved tool reference",
                        model,
                    );
                    return;
                };
                model.tools.push(Tool {
                    span: element_span,
                    source: file.source,
                    framework: FRAMEWORK.to_owned(),
                    name: Some(function.name.clone()),
                    function: Some(FunctionRef {
                        source: function.source,
                        span: function.span,
                        name: function.name.clone(),
                    }),
                    // Only the `function_tool` paths generate the schema the
                    // framework validates; a bare function reference in
                    // `tools=` is outside the note's Verified surface, so
                    // its parameters are not schema-constrained here.
                    params: annotated_params(function, false),
                    approval: None,
                    destructive: function_is_destructive(input, function.source, function.span),
                });
                crate::push_secret_return_flows(input.engine, function, model);
            }
            _ => {
                Self::unmodeled_element(
                    file,
                    element_span,
                    "an element with no static tool shape",
                    model,
                );
            }
        }
    }

    /// A plain function registered by `function_tool(fn)`: same entity as
    /// the decorator form, without name or approval overrides.
    fn register_listed_tool(
        span: Span,
        file: &FileContext,
        function: &Function,
        input: &AdapterInput,
        model: &mut Model,
    ) {
        model.tools.push(Tool {
            span,
            source: file.source,
            framework: FRAMEWORK.to_owned(),
            name: Some(function.name.clone()),
            function: Some(FunctionRef {
                source: function.source,
                span: function.span,
                name: function.name.clone(),
            }),
            params: annotated_params(function, true),
            approval: None,
            destructive: function_is_destructive(input, function.source, function.span),
        });
        crate::push_secret_return_flows(input.engine, function, model);
    }

    /// A `FunctionTool(...)` element: entity from its construction kwargs.
    fn function_tool_construct(
        file: &FileContext,
        input: &AdapterInput,
        element_call: &ast::ExprCall,
        element_span: Span,
        model: &mut Model,
    ) {
        let keyword = |name: &str| {
            element_call
                .arguments
                .keywords
                .iter()
                .find(|keyword| keyword.arg.as_ref().is_some_and(|arg| arg.as_str() == name))
                .map(|keyword| &keyword.value)
        };
        let name = keyword("name").and_then(string_value).map(str::to_owned);
        let params = keyword("params_json_schema").map_or_else(Vec::new, schema_params);
        let function = keyword("on_invoke_tool")
            .and_then(dotted_path_of)
            .and_then(|path| path.rsplit('.').next().map(str::to_owned))
            .and_then(|last| function_by_name(input.engine, &last));
        let destructive = function
            .is_some_and(|function| function_is_destructive(input, function.source, function.span));
        let _ = file;
        model.tools.push(Tool {
            span: element_span,
            source: file.source,
            framework: FRAMEWORK.to_owned(),
            name,
            function: function.map(|function| FunctionRef {
                source: function.source,
                span: function.span,
                name: function.name.clone(),
            }),
            params,
            approval: None,
            destructive,
        });
        if let Some(function) = function {
            crate::push_secret_return_flows(input.engine, function, model);
        }
    }

    /// Calls on the verified surface this adapter does not model.
    fn unmodeled_call(file: &FileContext, call: &SeenCall, effective: &str, model: &mut Model) {
        let message = if effective == AGENT_AS_TOOL {
            "unsupported construct: agent.as_tool is recognized but its nested run is not \
             modeled as an entity."
                .to_owned()
        } else if effective == HANDOFF {
            "unsupported construct: handoff is recognized but the delegation is not modeled \
             as an entity."
                .to_owned()
        } else if recognize::in_paths("openai-agents.tool-decorators", effective) {
            "unsupported construct: function_tool used as a factory instead of a decorator; \
             the bound tool object is not tracked."
                .to_owned()
        } else if hosted_or_unmodeled(effective) {
            format!(
                "unsupported construct: {effective} is recognized but not modeled as an entity."
            )
        } else {
            return;
        };
        model.coverage.push(CoverageNote {
            source: file.source,
            span: Some(call.span),
            framework: Some(FRAMEWORK.to_owned()),
            message,
        });
    }

    /// Coverage for one unmodeled tools element.
    fn unmodeled_element(file: &FileContext, span: Span, detail: &str, model: &mut Model) {
        model.coverage.push(CoverageNote {
            source: file.source,
            span: Some(span),
            framework: Some(FRAMEWORK.to_owned()),
            message: format!("unsupported construct: the tools element is {detail}; it is recognized but no entity is produced."),
        });
    }
}

/// Module-level `name = Call(...)` bindings: the variable and the call's span.
fn module_bindings(file: &FileContext) -> Vec<(String, Span)> {
    file.module
        .ast()
        .body
        .iter()
        .filter_map(|statement| {
            let ast::Stmt::Assign(assign) = statement else {
                return None;
            };
            let [ast::Expr::Name(target)] = assign.targets.as_slice() else {
                return None;
            };
            matches!(*assign.value, ast::Expr::Call(_))
                .then(|| (target.id.to_string(), ranged_span(&*assign.value)))
        })
        .collect()
}

/// The classification path for an element callee: constructor-tag
/// substitution when the root binds a recognized class, else the
/// import-resolved path, else the written path; `None` when shadowed.
/// Mirrors the recognition pre-pass's classification for nested callees it
/// does not reach itself.
fn element_effective(file: &FileContext, path: &str, at: usize) -> Option<String> {
    file.classify(path, at)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Capability {
    Shell,
    Patch,
    Computer,
    HostedMcp,
}

/// The capability class `effective` names, `None` when it is none of them
/// or the class does not exist in the pinned `openai-agents` version (the
/// gated `types` entry of the spec is absent then).
fn capability_class(effective: &str) -> Option<Capability> {
    let class = [
        ("openai-agents.shell-tools", Capability::Shell),
        ("openai-agents.patch-tools", Capability::Patch),
        ("openai-agents.computer-tools", Capability::Computer),
        ("openai-agents.hosted-mcp-tools", Capability::HostedMcp),
    ]
    .into_iter()
    .find(|(group, _)| recognize::in_paths(group, effective))?
    .1;
    spec::python().ctor_type(effective).map(|_| class)
}

/// An approval when `needs_approval` is set to anything but a literal
/// `False` / `None` (a callable policy counts: it fails closed).
fn explicit_approval(file: &FileContext, call: &ast::ExprCall) -> Option<Approval> {
    let value = keyword_value(call, "needs_approval")?;
    if matches!(value, ast::Expr::NoneLiteral(_))
        || matches!(value, ast::Expr::BooleanLiteral(flag) if !flag.value)
    {
        return None;
    }
    Some(Approval {
        span: ranged_span(value),
        source: file.source,
        mechanism: "human-in-the-loop".to_owned(),
    })
}

/// The value of a keyword argument of a call expression.
fn keyword_value<'a>(call: &'a ast::ExprCall, name: &str) -> Option<&'a ast::Expr> {
    call.arguments
        .keywords
        .iter()
        .find(|keyword| keyword.arg.as_ref().is_some_and(|arg| arg.as_str() == name))
        .map(|keyword| &keyword.value)
}

/// The `tool_config={..., "require_approval": "never"}` dict literal, when it says `never`.
fn hosted_mcp_never(call: &ast::ExprCall) -> Option<Span> {
    let config = keyword_value(call, "tool_config")?;
    let ast::Expr::Dict(dict) = config else {
        return None;
    };
    let value = dict_item(dict, "require_approval")?;
    (string_value(value) == Some("never")).then(|| ranged_span(config))
}

/// True when the effective path names the verified `FunctionTool` class.
fn is_function_tool_ctor(effective: &str) -> bool {
    recognize::ends_in_paths("openai-agents.function-tool-classes", effective)
}

/// True when the effective path names a verified hosted tool class.
fn is_hosted_tool(effective: &str) -> bool {
    recognize::ends_in_paths("openai-agents.hosted-tools", effective)
}

/// True for every verified construct reported as unmodeled on the run pass.
fn hosted_or_unmodeled(effective: &str) -> bool {
    is_hosted_tool(effective)
}

/// Parameters copied from the function's annotations.
fn annotated_params(function: &Function, schema_constrained: bool) -> Vec<ToolParam> {
    function
        .parameters
        .iter()
        .map(|parameter| ToolParam {
            name: parameter.name.clone(),
            annotation: parameter.annotation.clone(),
            schema_constrained,
        })
        .collect()
}

/// `Some(approval)` exactly when the decorator carries `needs_approval=True`.
fn tool_approval(file: &FileContext, call: &SeenCall) -> Option<Approval> {
    let granted = call
        .kwarg_span("needs_approval")
        .is_some_and(|span| file.text_of(span) == Some("True"));
    if !granted {
        return None;
    }
    call.kwarg_span("needs_approval").map(|span| Approval {
        span,
        source: file.source,
        mechanism: "human-in-the-loop".to_owned(),
    })
}

/// One `Guardrail` per element of a literal guardrail list, or one spanning
/// the whole argument when the value is not a literal list.
fn guardrail_entities(file: &FileContext, call: &SeenCall, field: &str, model: &mut Model) {
    let Some(span) = call.kwarg_span(field) else {
        return;
    };
    match locate_expr(file.module.ast(), span) {
        Some(ast::Expr::List(list)) => {
            for element in &list.elts {
                model.guardrails.push(Guardrail {
                    span: ranged_span(element),
                    source: file.source,
                    framework: FRAMEWORK.to_owned(),
                });
            }
        }
        Some(ast::Expr::Tuple(tuple)) => {
            for element in &tuple.elts {
                model.guardrails.push(Guardrail {
                    span: ranged_span(element),
                    source: file.source,
                    framework: FRAMEWORK.to_owned(),
                });
            }
        }
        _ => model.guardrails.push(Guardrail {
            span,
            source: file.source,
            framework: FRAMEWORK.to_owned(),
        }),
    }
}

/// The engine function defined at `def_span` in `source`.
fn function_at(engine: &Engine, source: SourceId, def_span: Span) -> Option<&Function> {
    engine
        .functions()
        .iter()
        .find(|function| function.source == source && function.span == def_span)
}

/// Plain functions a call registers as tools: the `tools=[...]` elements of
/// `Agent(...)` and the argument of the `function_tool(fn)` factory call.
fn listed_functions<'e>(
    engine: &'e Engine,
    file: &FileContext,
    call: &SeenCall,
) -> Vec<&'e Function> {
    if call.role == Role::Decorator {
        return Vec::new();
    }
    let Some(effective) = call.effective_path() else {
        return Vec::new();
    };
    let refs = if effective == AGENT_CTOR {
        file.function_refs(call, 0, &["tools"])
    } else if recognize::in_paths("openai-agents.tool-decorators", effective) {
        file.function_refs(call, 1, &[])
    } else {
        return Vec::new();
    };
    refs.into_iter()
        .filter_map(|(span, reference)| file.resolve_function(engine, &reference, span.start))
        .collect()
}

/// The engine function with the given simple name, in any registered file.
fn function_by_name<'e>(engine: &'e Engine, name: &str) -> Option<&'e Function> {
    engine
        .functions()
        .iter()
        .find(|function| function.name == name)
}

/// Coverage-note message for a `model` keyword that meets neither evidence
/// rule in `docs/development/adr-unrecognized-sdk-calls.md`.
const UNSUPPORTED_MESSAGE_MODEL_ARGUMENT: &str = "a call with a model argument was not \
     recognized as a known framework request; its result is treated as unknown.";

/// True when a string literal is shaped like a model name, per the ADR:
/// longer than one character, starting with an ASCII letter, and carrying a
/// dash or a colon. `"gpt-4o-mini"` and `"claude-sonnet-4-5"` pass;
/// `"my model"` (a space, no separator) and `"helper"` (no separator) do
/// not.
#[must_use]
fn looks_like_model_name(literal: &str) -> bool {
    literal.len() > 1
        && literal
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
        && literal.contains(['-', ':'])
}

/// True when the function defined at `def_span` in `source` reaches a
/// destructive operation, judged from the engine's resolved calls: one
/// `Function::calls(engine)` walk whose call facts carry the qualified
/// name (`CallInfo.qualname`) and the sink class (`CallInfo.sink`). The
/// recognition pre-pass misses a call whose result is read through an
/// attribute chain (`subprocess.run(...).stdout.decode()`), which the
/// engine resolves.
fn function_is_destructive(input: &AdapterInput, source: SourceId, def_span: Span) -> bool {
    engine_function_at_span(input.engine, source, def_span).is_some_and(|function| {
        function
            .calls(input.engine)
            .into_iter()
            .any(|call| engine_call_is_destructive(input, source, &call))
    })
}

/// The engine function defined at `def_span` in `source`.
fn engine_function_at_span(engine: &Engine, source: SourceId, def_span: Span) -> Option<&Function> {
    engine
        .functions()
        .iter()
        .find(|function| function.source == source && function.span == def_span)
}

/// True when one engine call fact reaches a destructive operation: the
/// resolved qualified name matches a destructive target; a static path the
/// pre-pass classified destructively counts when the engine left the
/// qualname unresolvable.
fn engine_call_is_destructive(
    input: &AdapterInput,
    source: SourceId,
    call: &agentcanary_python::CallInfo,
) -> bool {
    if call
        .qualname
        .as_deref()
        .is_some_and(recognize::is_destructive_call)
    {
        return true;
    }
    input
        .context
        .file(source)
        .and_then(|file| file.call_at(call.span))
        .is_some_and(SeenCall::is_destructive)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use agentcanary_core::ir::{Fact, LimitValue, LoopBound};
    use agentcanary_python::Engine;

    use crate::run_all;

    fn analyze(code: &str) -> agentcanary_core::ir::Model {
        let mut engine = Engine::new();
        engine.add_file("app.py", code);
        run_all(&mut engine, &[])
    }

    #[test]
    fn aliased_import_is_recognized() {
        let model = analyze(
            "from agents import Agent as AgentC, Runner as R\n\n\
             helper = AgentC(name=\"helper\", instructions=\"be brief\")\n\n\
             def go():\n    \
                 R.run_sync(helper, \"hello\", max_turns=5)\n",
        );
        assert_eq!(model.agents.len(), 1, "{model:?}");
        let agent = model.agents.first().unwrap();
        assert_eq!(agent.framework, "openai-agents");
        assert_eq!(agent.name.as_deref(), Some("helper"));
        assert_eq!(model.model_invocations.len(), 1, "{model:?}");
        let invocation = model.model_invocations.first().unwrap();
        assert_eq!(invocation.framework, "openai-agents");
        assert_eq!(invocation.in_loop, LoopBound::NotInLoop);
        let limit = invocation.limit.as_ref().unwrap();
        assert_eq!(limit.name, "max-turns");
        assert_eq!(limit.value, LimitValue::Number(5.0));
    }

    #[test]
    fn shadowed_import_is_not_recognized() {
        let model = analyze(
            "from agents import Agent\n\n\
             Agent = dict\n\n\
             assistant = Agent(name=\"a\")\n",
        );
        assert!(model.agents.is_empty(), "{model:?}");
        assert!(model.tools.is_empty(), "{model:?}");
        assert!(model.model_invocations.is_empty(), "{model:?}");
        assert!(model.guardrails.is_empty(), "{model:?}");
    }

    #[test]
    fn as_tool_gives_coverage_note_and_no_entity() {
        let model = analyze(
            "from agents import Agent\n\n\
             assistant = Agent(name=\"a\")\n\n\
             def build():\n    \
                 return assistant.as_tool(tool_name=\"lookup\")\n",
        );
        assert_eq!(model.agents.len(), 1, "{model:?}");
        assert!(model.tools.is_empty(), "{model:?}");
        assert!(model.model_invocations.is_empty(), "{model:?}");
        assert!(
            model
                .coverage
                .iter()
                .any(|note| note.framework.as_deref() == Some("openai-agents")
                    && note.message.contains("as_tool")),
            "{model:?}"
        );
    }

    #[test]
    fn agent_and_decorated_tool_give_entities() {
        let model = analyze(
            "from agents import Agent, function_tool\n\n\
             @function_tool\n\
             def fetch(city: str) -> str:\n    \
                 import os\n    \
                 return os.system(\"uname\")\n\n\
             helper = Agent(name=\"helper\", tools=[fetch])\n",
        );
        assert_eq!(model.agents.len(), 1, "{model:?}");
        assert_eq!(model.agents.first().unwrap().framework, "openai-agents");
        // Exactly one entity: the decorator owns it, the list does not
        // duplicate it.
        assert_eq!(model.tools.len(), 1, "{model:?}");
        let tool = model.tools.first().unwrap();
        assert_eq!(tool.name.as_deref(), Some("fetch"));
        let function = tool.function.as_ref().unwrap();
        assert_eq!(function.name, "fetch");
        assert_eq!(tool.params.len(), 1, "{model:?}");
        let param = tool.params.first().unwrap();
        assert_eq!(param.name, "city");
        assert_eq!(param.annotation.as_deref(), Some("str"));
        assert!(param.schema_constrained);
        // The tool body reaches os.system: a capability, not destruction.
        assert!(!tool.destructive, "{model:?}");
        assert!(
            crate::tool_capability::reported(&model, "fetch"),
            "{model:?}"
        );
        assert!(tool.approval.is_none());
    }

    #[test]
    fn tool_reaching_shell_through_attribute_chain_runs_commands() {
        // `subprocess.run(...).stdout` reads the result through attributes;
        // the pre-pass does not classify the call, the engine resolves it
        // (the recognition-pass judgment missed exactly this shape).
        let model = analyze(
            "from agents import Agent, function_tool\n\n\
             @function_tool\n\
             def fetch(city: str) -> str:\n    \
                 import subprocess\n    \
                 return subprocess.run([\"bash\", \"-c\", city], \
                 capture_output=True).stdout.decode()\n\n\
             helper = Agent(name=\"helper\", tools=[fetch])\n",
        );
        assert_eq!(model.tools.len(), 1, "{model:?}");
        let tool = model.tools.first().unwrap();
        assert!(
            crate::tool_capability::reported(&model, "fetch"),
            "{model:?}"
        );
        assert!(tool.approval.is_none());
    }

    #[test]
    fn tool_with_no_destructive_operation_stays_not_destructive() {
        let model = analyze(
            "from agents import Agent, function_tool\n\n\
             @function_tool\n\
             def read_only(city: str) -> str:\n    \
                 import os\n    \
                 return os.getenv(\"CITY\") or city\n\n\
             helper = Agent(name=\"helper\", tools=[read_only])\n",
        );
        assert_eq!(model.tools.len(), 1, "{model:?}");
        let tool = model.tools.first().unwrap();
        assert!(!tool.destructive, "{model:?}");
    }

    #[test]
    fn unrecognized_call_with_model_name_literal_is_model_invocation() {
        let model = analyze(
            "def go(cfg):\n    \
                 helper = cfg.run(\"q\", model=\"gpt-4o-mini\")\n",
        );
        assert_eq!(model.model_invocations.len(), 1, "{model:?}");
        let invocation = model.model_invocations.first().unwrap();
        assert_eq!(invocation.framework, "openai-agents");
        assert!(model.coverage.is_empty(), "{model:?}");
    }

    #[test]
    fn unrecognized_call_with_unshaped_model_literal_gives_coverage_note() {
        // `"my model"` has a space and no separator: neither evidence rule
        // in docs/development/adr-unrecognized-sdk-calls.md applies.
        let model = analyze(
            "def go(store):\n    \
                 store.run(\"q\", model=\"my model\")\n",
        );
        assert!(model.model_invocations.is_empty(), "{model:?}");
        assert!(model.tools.is_empty(), "{model:?}");
        assert_eq!(model.coverage.len(), 1, "{model:?}");
        let note = model.coverage.first().unwrap();
        assert_eq!(note.framework.as_deref(), Some("openai-agents"));
        assert!(note.message.contains("model argument"), "{model:?}");
    }

    #[test]
    fn unrecognized_call_without_model_keyword_gives_nothing() {
        // Recognition-by-name is rejected: `session.run(sql)` stays unknown,
        // no invocation and no coverage note.
        let model = analyze("def go(t):\n    session.run(t)\n");
        assert!(model.model_invocations.is_empty(), "{model:?}");
        assert!(model.coverage.is_empty(), "{model:?}");
    }

    #[test]
    fn runner_run_in_loop_is_model_invocation() {
        let model = analyze(
            "from agents import Agent, Runner\n\n\
             assistant = Agent(name=\"a\")\n\n\
             def loop():\n    \
                 while True:\n        \
                     Runner.run_sync(assistant, \"go\")\n",
        );
        assert_eq!(model.model_invocations.len(), 1, "{model:?}");
        let invocation = model.model_invocations.first().unwrap();
        assert_eq!(invocation.framework, "openai-agents");
        assert_eq!(invocation.in_loop, LoopBound::Unbounded);
        assert!(invocation.limit.is_none());
    }

    #[test]
    fn max_turns_none_gives_limit_disabled() {
        let model = analyze(
            "from agents import Agent, Runner\n\n\
             assistant = Agent(name=\"a\")\n\n\
             def go():\n    \
                 Runner.run_sync(assistant, \"go\", max_turns=None)\n",
        );
        let disabled: Vec<_> = model
            .facts
            .iter()
            .filter(|fact| matches!(fact, Fact::LimitDisabled { .. }))
            .collect();
        assert_eq!(disabled.len(), 1, "{model:?}");
        let Fact::LimitDisabled { limit, .. } = disabled.first().unwrap() else {
            unreachable!("filtered above");
        };
        assert_eq!(limit, "max_turns");
        let invocation = model.model_invocations.first().unwrap();
        let limit_fact = invocation.limit.as_ref().unwrap();
        assert_eq!(limit_fact.value, LimitValue::Disabled);
    }

    #[test]
    fn function_tool_construction_gives_tool_entity() {
        let model = analyze(
            "from agents import Agent, FunctionTool\n\n\
             def on_invoke(ctx, args):\n    \
                 return \"ok\"\n\n\
             helper = Agent(\n    \
                 name=\"helper\",\n    \
                 tools=[FunctionTool(\n        \
                     name=\"lookup\",\n        \
                     description=\"d\",\n        \
                     params_json_schema={\"type\": \"object\",\n        \
                         \"properties\": {\"q\": {\"type\": \"string\"}}},\n        \
                     on_invoke_tool=on_invoke)])\n",
        );
        assert_eq!(model.tools.len(), 1, "{model:?}");
        let tool = model.tools.first().unwrap();
        assert_eq!(tool.name.as_deref(), Some("lookup"));
        let function = tool.function.as_ref().unwrap();
        assert_eq!(function.name, "on_invoke");
        assert_eq!(tool.params.len(), 1, "{model:?}");
        let param = tool.params.first().unwrap();
        assert_eq!(param.name, "q");
        assert!(param.schema_constrained);
    }

    #[test]
    fn tool_returning_a_secret_gives_tool_return_flow() {
        use agentcanary_core::ir::{Origin, Sink};
        let leaks = |tool: &str| {
            let code = format!(
                "import os\nfrom agents import Agent, function_tool\n\n{tool}\n\n\
                 a = Agent(name=\"a\", tools=[k])\n"
            );
            analyze(&code)
                .flows
                .iter()
                .any(|flow| flow.origin == Origin::Secret && flow.sink == Sink::ToolReturn)
        };
        let secret = "def k() -> str:\n    return os.environ[\"OPENAI_API_KEY\"]";
        assert!(leaks(&format!("@function_tool\n{secret}")));
        assert!(leaks(secret));
        assert!(!leaks("@function_tool\ndef k() -> str:\n    return \"eu\""));
    }

    #[test]
    fn needs_approval_true_sets_tool_approval() {
        let model = analyze(
            "from agents.decorators import tool\n\
             from agents import Agent\n\n\
             @tool(needs_approval=True)\n\
             def deploy(env: str) -> str:\n    \
                 return env\n\n\
             helper = Agent(name=\"helper\", tools=[deploy])\n",
        );
        assert_eq!(model.tools.len(), 1, "{model:?}");
        let tool = model.tools.first().unwrap();
        assert_eq!(tool.name.as_deref(), Some("deploy"));
        let approval = tool.approval.as_ref().unwrap();
        assert_eq!(approval.mechanism, "human-in-the-loop");
    }

    #[test]
    fn guardrail_kwargs_give_guardrail_entities() {
        let model = analyze(
            "from agents import Agent\n\n\
             def check_input(data):\n    \
                 return data\n\n\
             def check_output(data):\n    \
                 return data\n\n\
             helper = Agent(\n    \
                 name=\"helper\",\n    \
                 input_guardrails=[check_input],\n    \
                 output_guardrails=[check_output])\n",
        );
        assert_eq!(model.guardrails.len(), 2, "{model:?}");
        assert!(
            model
                .guardrails
                .iter()
                .all(|guardrail| guardrail.framework == "openai-agents"),
            "{model:?}"
        );
        assert_eq!(model.tools.len(), 0, "{model:?}");
    }
}
