//! AGL501 — Agent execution limit explicitly disabled.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{
    Category, Confidence, Evidence, EvidenceKind, Lifecycle, Severity,
};
use agentcanary_core::ir::Fact;
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

pub(crate) struct Ag501LimitDisabled;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL501"),
    name: Cow::Borrowed("Agent execution limit explicitly disabled"),
    category: Category::Operational,
    severity: Severity::Medium,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Stable,
    frameworks: Cow::Borrowed(&[
        "openai-agents",
        "pydantic-ai",
        "langchain",
        "crewai",
        "llamaindex",
        "anthropic-tool-runner",
        "claude-agent-sdk",
        "anthropic-managed-agents",
    ]),
    description: Cow::Borrowed(
        "An explicit framework option removes or disables a supported run limit (for \
                  example `max_turns=None` on OpenAI Agents' `Runner.run` or a `None` entry \
                  in Pydantic AI's `UsageLimits`).",
    ),
    rationale: Cow::Borrowed(
        "Without a turn or usage bound a misbehaving loop keeps calling the model and \
                tools until an external failure stops it, which is unbounded cost and \
                unbounded side effects.",
    ),
    remediation: Cow::Borrowed("Set the option to a concrete bound instead of disabling it."),
    limitations: Cow::Borrowed(
        "Only an explicit disabling option is reported; the framework default is not \
                  a finding, and neither is an absent option. The OpenAI and Anthropic direct \
                  SDKs expose no such option, so the rule produces nothing for them.",
    ),
};

impl Rule for Ag501LimitDisabled {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        let model = cx.model;
        for fact in &model.facts {
            let Fact::LimitDisabled {
                span,
                source,
                limit,
            } = fact
            else {
                continue;
            };
            out.push(Violation {
                source: *source,
                span: *span,
                message: format!(
                    "the run limit `{limit}` is explicitly disabled; the affected \
                     execution has no turn or usage bound"
                ),
                evidence: vec![Evidence {
                    kind: EvidenceKind::Control,
                    source: *source,
                    span: *span,
                    message: format!("limit `{limit}` explicitly disabled here"),
                }],
                severity: Some(Severity::Medium),
                confidence: Some(Confidence::High),
            });
        }
    }
}
