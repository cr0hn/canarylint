//! AGL503 — Missing explicit run budget required by policy.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{
    Category, Confidence, Evidence, EvidenceKind, Lifecycle, Severity,
};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

pub(crate) struct Ag503MissingRunLimit;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL503"),
    name: Cow::Borrowed("Missing explicit run budget required by policy"),
    category: Category::Operational,
    severity: Severity::Medium,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Stable,
    frameworks: Cow::Borrowed(&["openai-agents", "pydantic-ai", "langchain", "crewai"]),
    description: Cow::Borrowed(
        "The project policy requires an explicit run limit on agents and an agent \
                  run carries no observed limit fact, so the run violates the configured \
                  requirement.",
    ),
    rationale: Cow::Borrowed(
        "The policy asks for an explicit budget precisely so that every run has a \
                declared ceiling; a run without one cannot be audited against the policy.",
    ),
    remediation: Cow::Borrowed(
        "Pass an explicit limit to the run (for example `max_turns` on OpenAI \
                  Agents' `Runner.run`, `usage_limits` on Pydantic AI's `agent.run`, or \
                  `recursion_limit` in LangGraph config).",
    ),
    limitations: Cow::Borrowed(
        "This is a policy claim, not a claim that framework defaults are unbounded. \
                  The rule fires only when `policy.require_explicit_run_limit` is set. A \
                  direct-SDK model call exposes no run-limit option, so the rule reports only \
                  framework agent runs that carry an explicit invocation record.",
    ),
};

impl Rule for Ag503MissingRunLimit {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        let model = cx.model;
        if !model.policy.require_explicit_run_limit {
            return;
        }
        for invocation in &model.model_invocations {
            // Only framework agents have a run-limit option to violate the
            // policy with; a direct SDK call has no such knob.
            if invocation.limit.is_some() {
                continue;
            }
            let framework = &invocation.framework;
            if !has_run_limit_option(framework) {
                continue;
            }
            out.push(Violation {
                source: invocation.source,
                span: invocation.span,
                message: format!(
                    "policy requires an explicit run limit and this `{framework}` \
                     model invocation carries none"
                ),
                evidence: vec![Evidence {
                    kind: EvidenceKind::Control,
                    source: invocation.source,
                    span: invocation.span,
                    message: "policy requires an explicit limit; no limit fact observed on \
                              this run"
                        .to_owned(),
                }],
                severity: Some(Severity::Medium),
                confidence: Some(Confidence::High),
            });
        }
    }
}

/// Frameworks whose run entry point exposes a configurable limit. The direct
/// `OpenAI` SDK and plain `messages.create` expose none and are deliberately absent.
fn has_run_limit_option(framework: &str) -> bool {
    matches!(
        framework,
        "openai-agents"
            | "pydantic-ai"
            | "langchain"
            | "langgraph"
            | "crewai"
            | "anthropic-tool-runner"
            | "claude-agent-sdk"
            | "anthropic-managed-agents"
    )
}
