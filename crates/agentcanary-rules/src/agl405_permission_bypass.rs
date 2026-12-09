//! AGL405 — Agent runs with permission checks bypassed.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{
    Category, Confidence, Evidence, EvidenceKind, Lifecycle, Severity,
};
use agentcanary_core::ir::Fact;
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

pub(crate) struct Ag405PermissionBypass;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL405"),
    name: Cow::Borrowed("Agent runs with permission checks bypassed"),
    category: Category::Capability,
    severity: Severity::High,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["claude-agent-sdk", "langchain", "openai-agents", "autogen"]),
    description: Cow::Borrowed(
        "An agent runtime is configured to approve every tool call without asking \
                  (`permission_mode=\"bypassPermissions\"` or the raw skip-permissions CLI \
                  flag; for OpenAI Agents a `HostedMCPTool` with `require_approval` `never` or a \
                  `ComputerTool` without `on_safety_check`; AutoGen's `human_input_mode=\"NEVER\"` \
                  on an agent that executes code) and no `PreToolUse` hook or \
                  `disallowed_tools` deny rule is set beside it, or a LangChain call opts in to \
                  a capability the library gates by default (`allow_dangerous_code=True`, \
                  `allow_dangerous_requests=True`, `allow_dangerous_tools=True`).",
    ),
    rationale: Cow::Borrowed(
        "With the permission engine bypassed, `allowed_tools` stops being a restriction \
                and `can_use_tool` never runs, so every built-in tool the model asks for \
                (shell, file writes, network fetches) executes unattended. A LangChain \
                `allow_dangerous_*` flag removes the only guard in front of model-driven \
                code execution or outbound requests.",
    ),
    remediation: Cow::Borrowed(
        "Use `permission_mode=\"default\"` or `\"dontAsk\"` with an explicit `allowed_tools` \
                  list, or keep the mode and add `disallowed_tools` deny rules or a `PreToolUse` \
                  hook that blocks dangerous calls. For a LangChain `allow_dangerous_*` flag, \
                  drop the capability or run it in a sandbox with a human approval step. For \
                  OpenAI Agents, remove `never` from the hosted MCP `require_approval` and pass \
                  `on_safety_check` to `ComputerTool`.",
    ),
    limitations: Cow::Borrowed(
        "Only a literal option value is recognized. A mode read from a variable or from \
                  project settings files is not seen, and the deny rules or hook may live in \
                  settings files the scan does not read. A sandbox is not modeled.",
    ),
};

impl Rule for Ag405PermissionBypass {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        for fact in &cx.model.facts {
            let Fact::PermissionChecksBypassed {
                span,
                source,
                mechanism,
            } = fact
            else {
                continue;
            };
            out.push(Violation {
                source: *source,
                span: *span,
                message: format!(
                    "the agent is configured with `{mechanism}`, which turns off a \
                     permission check, and no hook or deny rule is observed"
                ),
                evidence: vec![Evidence {
                    kind: EvidenceKind::Control,
                    source: *source,
                    span: *span,
                    message: format!("permission checks bypassed here ({mechanism})"),
                }],
                severity: Some(Severity::High),
                confidence: Some(Confidence::High),
            });
        }
    }
}
