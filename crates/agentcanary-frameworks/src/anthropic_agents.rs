//! Adapter for the Anthropic agent surfaces beyond plain `messages.create`:
//! the SDK tool runner, the Claude Agent SDK and Managed Agents.
//!
//! Verified against `docs/frameworks/research-anthropic.md` (`anthropic`
//! 2.17.0, `claude-agent-sdk` 0.2.190, read from the package sources):
//!
//! - `client.beta.messages.tool_runner(...)` is a model invocation bounded
//!   only by `max_iterations` (absent or `None` = no limit by default).
//!   `@beta_tool` / `@beta_async_tool` functions are tools whose parameters
//!   are model-controlled and which run with no approval step.
//! - `claude_agent_sdk.query(...)` and `ClaudeSDKClient(...)` are model
//!   invocations configured by `ClaudeAgentOptions(...)`: `max_turns` /
//!   `max_budget_usd` bound the run, `permission_mode`, `allowed_tools`,
//!   `tools`, `disallowed_tools`, `hooks` and `can_use_tool` decide whether
//!   the built-in `Bash` / `Write` / `Edit` tools run without a human gate.
//!   `@tool` handlers are tools with model-controlled arguments.
//! - Managed Agents: `client.beta.sessions.create(budget=...)` is the only
//!   run bound; `agents.create(tools=[agent_toolset_20260401 ...])` with an
//!   explicit `always_allow` permission policy runs built-in tools with no
//!   confirmation.
//!
//! Shortcut: `ClaudeAgentOptions` is matched to its run by file, not by data
//! flow. A run that passes options defined in another module is treated as
//! bounded (unknown), never reported.

use ruff_python_ast as ast;

use agentcanary_core::ir::{
    Agent, Approval, CoverageNote, Fact, FunctionRef, Guardrail, LimitFact, LimitValue, LoopBound,
    McpServer, Model, ModelInvocation, Origin, Tool, ToolParam,
};
use agentcanary_core::model::Span;
use agentcanary_python::Engine;

use crate::openai_direct::{dict_item, locate_expr, ranged_span, string_value};
use crate::pydantic_ai::{function_at, function_is_destructive};
use crate::recognize::{self, FileContext, Role, SeenCall};
use crate::{Adapter, AdapterInput, MarkMaps};

/// Adapter id.
#[derive(Debug)]
pub struct AnthropicAgentsAdapter;

const TOOL_RUNNER: &str = "anthropic-tool-runner";
const AGENT_SDK: &str = "claude-agent-sdk";
const MANAGED: &str = "anthropic-managed-agents";

/// Claude Code built-ins that write, execute or reach the network.
const DANGEROUS_BUILTINS: [&str; 5] = ["Bash", "Write", "Edit", "MultiEdit", "NotebookEdit"];

impl Adapter for AnthropicAgentsAdapter {
    fn id(&self) -> &'static str {
        "anthropic_agents"
    }

    fn mark(&self, engine: &mut Engine, context: &recognize::Context, marks: &MarkMaps) {
        for file in &context.files {
            for call in &file.calls {
                let Some(effective) = call.effective_path() else {
                    continue;
                };
                match call.role {
                    Role::Plain | Role::BareExpr => {
                        if recognize::in_paths("anthropic.tool-runner", effective)
                            || recognize::in_paths("claude-agent-sdk.query", effective)
                            || effective == "claude_agent_sdk.ClaudeSDKClient.receive_response"
                            || effective == "claude_agent_sdk.ClaudeSDKClient.receive_messages"
                        {
                            marks.mark_call_origin(
                                engine,
                                file.source,
                                call.span,
                                Origin::ModelOutput,
                            );
                        }
                    }
                    Role::Decorator => {
                        if (recognize::in_paths("anthropic.tool-decorators", effective)
                            || recognize::in_paths("claude-agent-sdk.tool-decorators", effective))
                            && let Some(def_span) = call.function_span
                        {
                            marks.mark_tool_function(engine, file.source, def_span);
                        }
                    }
                }
            }
        }
    }

    fn run(&self, input: &AdapterInput, model: &mut Model) {
        for file in &input.context.files {
            let options = options_summary(file);
            for call in &file.calls {
                let Some(effective) = call.effective_path() else {
                    continue;
                };
                if call.role == Role::Decorator {
                    if recognize::in_paths("anthropic.tool-decorators", effective) {
                        beta_tool(file, call, input, model);
                    } else if recognize::in_paths("claude-agent-sdk.tool-decorators", effective) {
                        sdk_tool(file, call, input, model);
                    }
                    continue;
                }
                if recognize::in_paths("anthropic.tool-runner", effective) {
                    tool_runner(file, call, effective, input, model);
                } else if recognize::in_paths("claude-agent-sdk.query", effective)
                    || effective == "claude_agent_sdk.ClaudeSDKClient"
                {
                    sdk_run(file, call, &options, input, model);
                } else if recognize::in_paths("claude-agent-sdk.options", effective) {
                    sdk_options(file, call, model);
                } else if recognize::in_paths("managed-agents.agents-create", effective) {
                    managed_agent(file, call, model);
                } else if recognize::in_paths("managed-agents.sessions-create", effective) {
                    managed_session(file, call, effective, input, model);
                }
            }
        }
    }
}

fn in_loop(input: &AdapterInput, file: &FileContext, call: &SeenCall) -> LoopBound {
    // shortcut: a call that is the iterable of its own `for` header runs once,
    // but the engine reads it as in-loop; detected from the line prefix.
    let line_start = file.text[..call.span.start]
        .rfind('\n')
        .map_or(0, |i| i + 1);
    let prefix = file.text[line_start..call.span.start].trim_start();
    if (prefix.starts_with("for ") || prefix.starts_with("async for ")) && prefix.ends_with(" in ")
    {
        return LoopBound::NotInLoop;
    }
    input
        .calls
        .get(&(file.source, call.span))
        .map_or(LoopBound::NotInLoop, |facts| facts.in_loop)
}

/// A bound read from one keyword: `None` literal disables it, any other
/// written value is a present bound, an absent keyword reads as `None`.
fn kw_limit(file: &FileContext, call: &SeenCall, keyword: &str) -> Option<LimitValue> {
    let text = call.kwarg_text(file, keyword)?.trim();
    Some(if text == "None" {
        LimitValue::Disabled
    } else {
        LimitValue::Other
    })
}

/// Pushes the `LimitDisabled` fact for an explicit `None` bound.
fn disabled_fact(file: &FileContext, call: &SeenCall, keyword: &str, model: &mut Model) {
    model.facts.push(Fact::LimitDisabled {
        span: call.kwarg_span(keyword).unwrap_or(call.span),
        source: file.source,
        limit: keyword.to_owned(),
    });
}

fn timeout_fact(file: &FileContext, call: &SeenCall, effective: &str, model: &mut Model) {
    if let Some(span) = call
        .kwarg_span("timeout")
        .filter(|span| file.text_of(*span) == Some("None"))
    {
        model.facts.push(Fact::TimeoutDisabled {
            span,
            source: file.source,
            call: effective.to_owned(),
        });
    }
}

// ---- tool runner ----

fn tool_runner(
    file: &FileContext,
    call: &SeenCall,
    effective: &str,
    input: &AdapterInput,
    model: &mut Model,
) {
    let value = kw_limit(file, call, "max_iterations");
    if value == Some(LimitValue::Disabled) {
        disabled_fact(file, call, "max_iterations", model);
    }
    model.model_invocations.push(ModelInvocation {
        span: call.span,
        source: file.source,
        framework: TOOL_RUNNER.to_owned(),
        provider: Some("anthropic".to_owned()),
        in_loop: in_loop(input, file, call),
        limit: value.map(|value| LimitFact {
            name: "max-iterations".to_owned(),
            value,
            span: call.kwarg_span("max_iterations").unwrap_or(call.span),
        }),
    });
    timeout_fact(file, call, effective, model);
}

/// `@beta_tool` / `@beta_async_tool`: the schema comes from the signature,
/// every parameter is model-controlled, nothing asks for approval.
fn beta_tool(file: &FileContext, call: &SeenCall, input: &AdapterInput, model: &mut Model) {
    let Some(def_span) = call.function_span else {
        return;
    };
    let Some(function) = function_at(input.engine, file.source, def_span) else {
        return;
    };
    model.tools.push(Tool {
        span: call.span,
        source: file.source,
        framework: TOOL_RUNNER.to_owned(),
        name: Some(function.name.clone()),
        function: Some(FunctionRef {
            source: file.source,
            span: def_span,
            name: function.name.clone(),
        }),
        params: function
            .parameters
            .iter()
            .map(|parameter| ToolParam {
                name: parameter.name.clone(),
                annotation: parameter.annotation.clone(),
                schema_constrained: parameter.annotation.is_some(),
            })
            .collect(),
        approval: None,
        destructive: function_is_destructive(input, file, def_span),
    });
}

// ---- Claude Agent SDK ----

/// What the `ClaudeAgentOptions(...)` calls of one file say about bounds.
struct OptionsSummary {
    any: bool,
    bounded: bool,
    disabled_at: Option<Span>,
}

fn options_summary(file: &FileContext) -> OptionsSummary {
    let mut summary = OptionsSummary {
        any: false,
        bounded: false,
        disabled_at: None,
    };
    for call in &file.calls {
        if call.role == Role::Decorator
            || !call
                .effective_path()
                .is_some_and(|path| recognize::in_paths("claude-agent-sdk.options", path))
        {
            continue;
        }
        summary.any = true;
        for keyword in ["max_turns", "max_budget_usd"] {
            match kw_limit(file, call, keyword) {
                Some(LimitValue::Other) => summary.bounded = true,
                Some(_) => summary.disabled_at = call.kwarg_span(keyword),
                None => {}
            }
        }
    }
    summary
}

/// `query(...)` or `ClaudeSDKClient(...)`: one model invocation. Without a
/// `max_turns` or `max_budget_usd` anywhere the run has no bound.
fn sdk_run(
    file: &FileContext,
    call: &SeenCall,
    options: &OptionsSummary,
    input: &AdapterInput,
    model: &mut Model,
) {
    let limit = if options.bounded || (!options.any && call.kwarg_span("options").is_some()) {
        Some(LimitValue::Other)
    } else {
        options.disabled_at.map(|_| LimitValue::Disabled)
    };
    model.model_invocations.push(ModelInvocation {
        span: call.span,
        source: file.source,
        framework: AGENT_SDK.to_owned(),
        provider: Some("anthropic".to_owned()),
        in_loop: in_loop(input, file, call),
        limit: limit.map(|value| LimitFact {
            name: "max-turns".to_owned(),
            value,
            span: options.disabled_at.unwrap_or(call.span),
        }),
    });
}

/// Keys of a dict literal kwarg, as written.
fn dict_keys(file: &FileContext, call: &SeenCall, keyword: &str) -> Option<Vec<String>> {
    let span = call.kwarg_span(keyword)?;
    let entries = file.dict_of(span)?;
    Some(entries.iter().map(|(key, _)| key.clone()).collect())
}

/// String elements of a list literal kwarg; `None` when it is not a literal list.
fn list_strings(file: &FileContext, call: &SeenCall, keyword: &str) -> Option<Vec<String>> {
    let span = call.kwarg_span(keyword)?;
    let items = file.list_of(span)?;
    Some(
        items
            .iter()
            .filter_map(|item| file.literal_text(*item).map(str::to_owned))
            .collect(),
    )
}

/// One `ClaudeAgentOptions(...)`: guardrails, the permission posture of the
/// dangerous built-ins, disabled bounds and stdio MCP servers.
fn sdk_options(file: &FileContext, call: &SeenCall, model: &mut Model) {
    for keyword in ["max_turns", "max_budget_usd"] {
        if kw_limit(file, call, keyword) == Some(LimitValue::Disabled) {
            disabled_fact(file, call, keyword, model);
        }
    }
    let mode = call
        .kwarg_span("permission_mode")
        .and_then(|span| file.literal_text(span));
    let bypass = mode == Some("bypassPermissions");
    let hooks = dict_keys(file, call, "hooks").unwrap_or_default();
    let pre_hook = hooks.iter().any(|key| key == "PreToolUse");
    let disallowed = list_strings(file, call, "disallowed_tools").unwrap_or_default();
    if pre_hook || !disallowed.is_empty() {
        model.guardrails.push(Guardrail {
            span: call.kwarg_span("hooks").unwrap_or(call.span),
            source: file.source,
            framework: AGENT_SDK.to_owned(),
        });
    }
    let skip_flag = call
        .kwarg_text(file, "extra_args")
        .is_some_and(|text| text.contains("dangerously-skip-permissions"));
    if (bypass || skip_flag) && !pre_hook && disallowed.is_empty() {
        model.facts.push(Fact::PermissionChecksBypassed {
            span: call.kwarg_span("permission_mode").unwrap_or(call.span),
            source: file.source,
            mechanism: if bypass {
                "permission_mode=bypassPermissions"
            } else {
                "extra_args dangerously-skip-permissions"
            }
            .to_owned(),
        });
    }
    // Names that exist as built-ins: the literal `tools` list, else every
    // built-in (the default preset), minus the bare deny rules.
    let allowed = list_strings(file, call, "allowed_tools").unwrap_or_default();
    let whole = |entry: &str| {
        entry
            .split_once('(')
            .is_none_or(|(_, rest)| rest == ")" || rest == "*)")
    };
    let base_name = |entry: &str| entry.split('(').next().unwrap_or(entry).to_owned();
    let mut names: Vec<String> = match list_strings(file, call, "tools") {
        Some(listed) => listed.iter().map(|entry| base_name(entry)).collect(),
        None => Vec::new(),
    };
    for entry in allowed.iter().filter(|entry| whole(entry)) {
        names.push(base_name(entry));
    }
    names.retain(|name| DANGEROUS_BUILTINS.contains(&name.as_str()) && !disallowed.contains(name));
    names.sort();
    names.dedup();
    let mut built_in = |name: String, auto: bool| {
        let approved = if auto { pre_hook } else { true };
        let capability = if name.starts_with("Bash") || name.starts_with("built-in") {
            "runs commands"
        } else {
            "writes or deletes files"
        };
        let tool = Tool {
            span: call.span,
            source: file.source,
            framework: AGENT_SDK.to_owned(),
            name: Some(name),
            function: None,
            params: Vec::new(),
            approval: approved.then(|| Approval {
                span: call.span,
                source: file.source,
                mechanism: if auto {
                    "pre-tool-use hook"
                } else {
                    "permission prompt"
                }
                .to_owned(),
            }),
            destructive: false,
        };
        crate::tool_capability::push_builtin(model, tool, capability);
    };
    if names.is_empty() && bypass && !call.kwargs.iter().any(|kwarg| kwarg.name == "tools") {
        built_in("built-in tools (Bash, Write, Edit)".to_owned(), true);
    }
    // One entity per approval posture, so a list of tools is one finding.
    let (auto, prompted): (Vec<String>, Vec<String>) = names.into_iter().partition(|name| {
        // A tool that is not auto-approved reaches the permission prompt (or
        // the default deny), whether or not `can_use_tool` is set.
        bypass
            || allowed
                .iter()
                .any(|entry| whole(entry) && base_name(entry) == *name)
            || (mode == Some("acceptEdits") && name != "Bash")
    });
    for (names, is_auto) in [(auto, true), (prompted, false)] {
        if !names.is_empty() {
            built_in(names.join(", "), is_auto);
        }
    }
    mcp_servers(file, call, model);
}

/// Stdio entries of a literal `mcp_servers={...}` dict.
fn mcp_servers(file: &FileContext, call: &SeenCall, model: &mut Model) {
    let Some(span) = call.kwarg_span("mcp_servers") else {
        return;
    };
    let Some(ast::Expr::Dict(dict)) = locate_expr(file.module.ast(), span) else {
        return;
    };
    for item in &dict.items {
        let ast::Expr::Dict(server) = &item.value else {
            continue;
        };
        let kind = dict_item(server, "type").and_then(string_value);
        let command = dict_item(server, "command").and_then(string_value);
        if kind.is_some_and(|kind| kind != "stdio") || (kind.is_none() && command.is_none()) {
            continue;
        }
        model.mcp_servers.push(McpServer {
            span: ranged_span(&item.value),
            source: file.source,
            framework: AGENT_SDK.to_owned(),
            transport: Some("stdio".to_owned()),
            executable: command.map(str::to_owned),
            tls_verify_disabled: false,
        });
    }
}

/// `@tool(name, description, input_schema)`: the handler's `args` are
/// model-controlled; declared schema keys are the parameters.
fn sdk_tool(file: &FileContext, call: &SeenCall, input: &AdapterInput, model: &mut Model) {
    let Some(def_span) = call.function_span else {
        return;
    };
    let Some(function) = function_at(input.engine, file.source, def_span) else {
        return;
    };
    let arguments = match locate_expr(file.module.ast(), call.span) {
        Some(ast::Expr::Call(decorator)) => Some(&decorator.arguments),
        _ => None,
    };
    let name = arguments
        .and_then(|args| args.args.first())
        .and_then(string_value)
        .map_or_else(|| function.name.clone(), str::to_owned);
    let schema = arguments.and_then(|args| {
        args.args.get(2).or_else(|| {
            args.keywords
                .iter()
                .find(|keyword| {
                    keyword
                        .arg
                        .as_ref()
                        .is_some_and(|arg| arg == "input_schema")
                })
                .map(|keyword| &keyword.value)
        })
    });
    let params = match schema {
        Some(ast::Expr::Dict(dict)) => dict
            .items
            .iter()
            .filter_map(|item| {
                Some(ToolParam {
                    name: string_value(item.key.as_ref()?)?.to_owned(),
                    annotation: None,
                    schema_constrained: true,
                })
            })
            .collect(),
        _ => Vec::new(),
    };
    model.tools.push(Tool {
        span: call.span,
        source: file.source,
        framework: AGENT_SDK.to_owned(),
        name: Some(name),
        function: Some(FunctionRef {
            source: file.source,
            span: def_span,
            name: function.name.clone(),
        }),
        params,
        approval: None,
        destructive: function_is_destructive(input, file, def_span),
    });
}

// ---- Managed Agents ----

/// `agents.create(...)`: the agent, plus one destructive built-in tool per
/// toolset that explicitly allows every call.
fn managed_agent(file: &FileContext, call: &SeenCall, model: &mut Model) {
    model.agents.push(Agent {
        span: call.span,
        source: file.source,
        framework: MANAGED.to_owned(),
        name: call
            .kwarg_span("name")
            .and_then(|span| file.literal_text(span).map(str::to_owned)),
        links: Vec::new(),
    });
    let Some(text) = call.kwarg_text(file, "tools") else {
        return;
    };
    if text.contains("\"custom\"") || text.contains("'custom'") {
        model.coverage.push(CoverageNote {
            source: file.source,
            span: call.kwarg_span("tools"),
            framework: Some(MANAGED.to_owned()),
            message: "unsupported construct: a custom tool is executed by the client when the \
                      agent emits agent.custom_tool_use; its handler is not linked statically."
                .to_owned(),
        });
    }
    if !text.contains("agent_toolset") || !text.contains("always_allow") {
        return;
    }
    // Per-tool `configs` overrides are not resolved: any `always_ask` in the
    // toolset counts as a confirmation gate.
    let asks = text.contains("always_ask");
    let tool = Tool {
        span: call.kwarg_span("tools").unwrap_or(call.span),
        source: file.source,
        framework: MANAGED.to_owned(),
        name: Some("agent_toolset_20260401".to_owned()),
        function: None,
        params: Vec::new(),
        approval: asks.then(|| Approval {
            span: call.span,
            source: file.source,
            mechanism: "always_ask permission policy".to_owned(),
        }),
        destructive: false,
    };
    crate::tool_capability::push_builtin(model, tool, "runs commands");
}

/// `sessions.create(...)`: `budget=` is the only run bound.
fn managed_session(
    file: &FileContext,
    call: &SeenCall,
    effective: &str,
    input: &AdapterInput,
    model: &mut Model,
) {
    let value = kw_limit(file, call, "budget");
    if value == Some(LimitValue::Disabled) {
        disabled_fact(file, call, "budget", model);
    }
    model.model_invocations.push(ModelInvocation {
        span: call.span,
        source: file.source,
        framework: MANAGED.to_owned(),
        provider: Some("anthropic".to_owned()),
        in_loop: in_loop(input, file, call),
        limit: value.map(|value| LimitFact {
            name: "budget".to_owned(),
            value,
            span: call.kwarg_span("budget").unwrap_or(call.span),
        }),
    });
    timeout_fact(file, call, effective, model);
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use agentcanary_core::ir::{Fact, LimitValue, Model};
    use agentcanary_python::Engine;

    use crate::run_all;

    fn analyze(code: &str) -> Model {
        let mut engine = Engine::new();
        engine.add_file("test.py", code);
        run_all(&mut engine, &[])
    }

    #[test]
    fn tool_runner_limit_states() {
        let head = "from anthropic import Anthropic\nc = Anthropic()\n\ndef go():\n    ";
        let none = analyze(&format!(
            "{head}c.beta.messages.tool_runner(max_iterations=None)\n"
        ));
        assert_eq!(none.model_invocations[0].framework, "anthropic-tool-runner");
        assert_eq!(
            none.model_invocations[0].limit.as_ref().unwrap().value,
            LimitValue::Disabled
        );
        assert!(matches!(none.facts[0], Fact::LimitDisabled { .. }));
        let absent = analyze(&format!("{head}c.beta.messages.tool_runner(model='m')\n"));
        assert!(absent.model_invocations[0].limit.is_none());
        let bounded = analyze(&format!(
            "{head}c.beta.messages.tool_runner(max_iterations=5)\n"
        ));
        assert_eq!(
            bounded.model_invocations[0].limit.as_ref().unwrap().value,
            LimitValue::Other
        );
    }

    #[test]
    fn beta_tool_is_a_tool_with_params_and_no_approval() {
        let model = analyze(
            "import subprocess\nfrom anthropic import beta_tool\n\n@beta_tool\ndef sh(cmd: str, x) -> str:\n    return subprocess.run(cmd, shell=True).stdout\n",
        );
        let tool = &model.tools[0];
        assert_eq!(tool.name.as_deref(), Some("sh"));
        assert!(tool.approval.is_none() && !tool.destructive);
        assert!(crate::tool_capability::reported(&model, "sh"));
        assert_eq!(tool.params.len(), 2);
        assert!(tool.params[0].schema_constrained && !tool.params[1].schema_constrained);
    }

    const OPTS: &str = "from claude_agent_sdk import ClaudeAgentOptions, query\n\nasync def go():\n    o = ClaudeAgentOptions(";

    #[test]
    fn bypass_permissions_makes_bash_unapproved_and_emits_the_fact() {
        let model = analyze(&format!(
            "{OPTS}permission_mode='bypassPermissions', allowed_tools=['Bash'])\n    query(prompt='x', options=o)\n"
        ));
        assert!(
            model
                .tools
                .iter()
                .any(|t| t.name.as_deref() == Some("Bash") && t.approval.is_none())
        );
        assert!(
            model
                .facts
                .iter()
                .any(|f| matches!(f, Fact::PermissionChecksBypassed { .. }))
        );
        let invocation = &model.model_invocations[0];
        assert_eq!(invocation.framework, "claude-agent-sdk");
        assert!(invocation.limit.is_none());
    }

    #[test]
    fn hook_and_gate_make_the_tool_approved_and_bound_limits_the_run() {
        let gated = analyze(&format!(
            "{OPTS}tools=['Bash'], can_use_tool=cb, max_turns=3)\n    query(prompt='x', options=o)\n"
        ));
        assert!(gated.tools[0].approval.is_some());
        assert!(gated.model_invocations[0].limit.is_some());
        let hooked = analyze(&format!(
            "{OPTS}permission_mode='bypassPermissions', allowed_tools=['Write'], hooks={{'PreToolUse': []}})\n"
        ));
        assert!(hooked.tools[0].approval.is_some());
        assert_eq!(hooked.facts.len(), 0);
        assert_eq!(hooked.guardrails.len(), 1);
    }

    #[test]
    fn scoped_allow_rule_is_not_a_whole_tool() {
        let model = analyze(&format!("{OPTS}allowed_tools=['Bash(ls:*)'])\n"));
        assert_eq!(model.tools.len(), 0);
    }

    #[test]
    fn managed_agents_budget_and_always_allow() {
        let model = analyze(
            "from anthropic import Anthropic\nc = Anthropic()\n\ndef go():\n    c.beta.agents.create(name='a', tools=[{'type': 'agent_toolset_20260401', 'default_config': {'permission_policy': {'type': 'always_allow'}}}])\n    c.beta.sessions.create(agent='a', environment_id='e')\n    c.beta.sessions.create(agent='a', environment_id='e', budget={'type': 'limit', 'max_list_cost': 5})\n",
        );
        assert_eq!(model.agents.len(), 1);
        assert!(!model.tools[0].destructive && model.tools[0].approval.is_none());
        assert!(crate::tool_capability::reported(
            &model,
            "agent_toolset_20260401"
        ));
        assert!(model.model_invocations[0].limit.is_none());
        assert!(model.model_invocations[1].limit.is_some());
    }
}
