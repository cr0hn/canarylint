//! AGL420: Sub-agent inherits every tool of the main agent.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::framework_risk;

pub(crate) struct Ag420SubagentInheritsTools;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL420"),
    name: Cow::Borrowed("Sub-agent inherits every tool of the main agent"),
    category: Category::Capability,
    severity: Severity::Medium,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["claude-agent-sdk"]),
    description: Cow::Borrowed(
        "A Claude Agent SDK `AgentDefinition` is written with no `tools`, so the sub-agent gets every tool of the main agent. Sources: claude-agent-sdk 0.2 `types.py` (`tools: list[str] | None = None`) and https://code.claude.com/docs/en/agent-sdk/subagents (\"If omitted, inherits every tool available to subagents\").",
    ),
    rationale: Cow::Borrowed(
        "Sub-agents are given narrow jobs (research, review) and often read untrusted content; inheriting the shell, file-editing and MCP tools of the parent gives each of them the parent's whole reach.",
    ),
    remediation: Cow::Borrowed(
        "Pass `tools=[...]` with the tools the sub-agent's job needs, for example `tools=[\"Read\", \"Grep\"]` for a reviewer.",
    ),
    limitations: Cow::Borrowed(
        "Claude Agent SDK only. OpenAI Agents handoffs and CrewAI delegation do not copy tools between agents, so they are not judged here. Handoff cycles are not reported: the run is bounded by the runner's turn limit, and AGL501 reports that limit disabled.",
    ),
};

impl Rule for Ag420SubagentInheritsTools {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        framework_risk::report(
            cx,
            "agent.inherits-all-tools",
            Severity::Medium,
            Confidence::High,
            out,
        );
    }
}
