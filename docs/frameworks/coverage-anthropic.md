# Anthropic: what agentcanary models and what it does not

Companion of `research-anthropic.md` (every constant here is verified there). Adapter:
`crates/agentcanary-frameworks/src/anthropic_agents.rs`; plain `messages.*` calls live in
`openai_direct.rs`. E2E fixtures: `tests/frameworks/anthropic/`, tests in `tests/cli_anthropic.rs`.

## Modeled

| Surface | Recognized | Rules |
| --- | --- | --- |
| Clients | `Anthropic`, `AsyncAnthropic`, `AnthropicBedrock`, `AsyncAnthropicBedrock`, `AnthropicVertex`, `AsyncAnthropicVertex` (all bind the same type) | none |
| Calls | `messages.create/stream`, `beta.messages.create/stream`; `timeout=None`; response text and `tool_use` `.input` as model output | AGL308, AGL416 |
| Tool runner | `beta.messages.tool_runner` as a model invocation; `max_iterations` (absent = no limit, `None` = disabled); `@beta_tool` / `@beta_async_tool` parameters as model-controlled | AGL505, AGL501, AGL401 |
| Claude Agent SDK | `query(...)`, `ClaudeSDKClient(...)`; `ClaudeAgentOptions`: `permission_mode`, `allowed_tools`, `tools`, `disallowed_tools`, `hooks` (`PreToolUse`), `max_turns`, `max_budget_usd`, `extra_args`, stdio `mcp_servers`; `@tool` handler `args` as model-controlled | AGL405, AGL401, AGL505, AGL501, AGL404 |
| Managed Agents | `beta.agents.create` (agent, `agent_toolset_20260401` with `always_allow`), `beta.sessions.create` (`budget`) | AGL401, AGL505, AGL501 |

Judgment calls: a built-in (`Bash`, `Write`, `Edit`, `MultiEdit`, `NotebookEdit`) counts as
approved when it is not auto-approved (not in `allowed_tools` as a whole tool, mode not
`bypassPermissions`, and not an edit under `acceptEdits`) or when a `PreToolUse` hook exists.
`Bash(ls:*)` style scoped allow rules are not whole-tool approvals.

## Not modeled

- `ClaudeAgentOptions` is matched to a run by file, not by data flow. Options built in another
  module count as a bound. Two option objects in one file share their bounds.
- Hook failure semantics: `HookMatcher.on_failure` defaults to continue (fail open). Not reported.
- `setting_sources`, project `.claude/settings.json`, `sandbox`, `cwd` / `add_dirs`, `env`,
  `permission_mode="auto"` and `"dontAsk"` strength, `agents=` subagent definitions, remote
  (`sse`/`http`) MCP server URLs and headers, `can_use_tool` callback bodies.
- Managed Agents: per-tool `configs` overrides, custom tools (the client-side handler is not
  linked; a coverage note is emitted), environment `networking`, the `user.tool_confirmation`
  loop, `agent.message` content shapes, vaults and memory stores. Only an explicit `always_allow`
  is a finding; the default policy when none is written is unverified.
- Tool runner: `BetaRunnableToolset`, tools passed as raw dicts, streaming runner helpers.
- `AnthropicFoundry`, `AnthropicAWS`, `AnthropicBedrockMantle` clients.
- Non-streaming `max_tokens` guard (a runtime `ValueError`), `max_retries`.
