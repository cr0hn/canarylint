//! AGL505 — Agent run with no limit where the runtime has none by default.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{
    Category, Confidence, Evidence, EvidenceKind, Lifecycle, Severity,
};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

pub(crate) struct Ag505UnboundedByDefault;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL505"),
    name: Cow::Borrowed("Agent run with no limit where the runtime has none by default"),
    category: Category::Operational,
    severity: Severity::Medium,
    confidence: Confidence::Medium,
    lifecycle: Lifecycle::Stable,
    frameworks: Cow::Borrowed(&[
        "anthropic-tool-runner",
        "claude-agent-sdk",
        "anthropic-managed-agents",
        "langgraph",
        "llamaindex",
        "autogen-team",
    ]),
    description: Cow::Borrowed(
        "An agent run on a runtime whose documented default is no limit (the Anthropic \
                  SDK tool runner without `max_iterations`, the Claude Agent SDK without \
                  `max_turns` or `max_budget_usd`, a Managed Agents session without `budget`, a LangGraph run on a project that pins \
                  langgraph 1.2 or later, whose `recursion_limit` defaults to 10007, an AutoGen 0.4+ team without \
                  `termination_condition` or `max_turns`) sets none.",
    ),
    rationale: Cow::Borrowed(
        "These runtimes keep calling the model and running tools until the model stops \
                on its own. A prompt injection or a non-converging task then costs money and \
                causes side effects without a ceiling.",
    ),
    remediation: Cow::Borrowed(
        "Pass a bound: `max_iterations` to `tool_runner`, `max_turns` or `max_budget_usd` \
                  in `ClaudeAgentOptions`, `budget` to `sessions.create`, `recursion_limit` in the config of a LangGraph run, `max_turns` or `termination_condition` to an AutoGen 0.4+ team.",
    ),
    limitations: Cow::Borrowed(
        "Options are matched to a run by file, not by data flow; options built in another \
                  module count as a bound. A `None` value is reported by AGL501 instead. The \
                  absence of a bound is a documented default, not a defect in every project, \
                  so a finding asks for a review, not a fix everywhere. A LangGraph run is reported only when the project pins \
                  langgraph 1.2 or later; an unpinned version is never assumed.",
    ),
};

impl Rule for Ag505UnboundedByDefault {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        for invocation in &cx.model.model_invocations {
            if invocation.limit.is_some()
                || !METADATA
                    .frameworks
                    .iter()
                    .any(|f| *f == invocation.framework)
            {
                continue;
            }
            let framework = &invocation.framework;
            out.push(Violation {
                source: invocation.source,
                span: invocation.span,
                message: format!(
                    "this `{framework}` run sets no iteration, turn or budget limit and \
                     the runtime has none by default"
                ),
                evidence: vec![Evidence {
                    kind: EvidenceKind::Control,
                    source: invocation.source,
                    span: invocation.span,
                    message: "no run bound observed on this run".to_owned(),
                }],
                severity: Some(Severity::Medium),
                confidence: Some(Confidence::Medium),
            });
        }
    }
}
