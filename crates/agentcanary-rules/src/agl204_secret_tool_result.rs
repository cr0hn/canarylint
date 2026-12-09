//! AGL204 — Sensitive data exposed in tool results.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::ir::{Origin, Sink};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::flow_rule;

pub(crate) struct Ag204SecretToolResult;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL204"),
    name: Cow::Borrowed("Sensitive data exposed in tool results"),
    category: Category::SensitiveData,
    severity: Severity::High,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Stable,
    frameworks: Cow::Borrowed(&[
        "openai",
        "anthropic",
        "openai-agents",
        "pydantic-ai",
        "langchain",
        "crewai",
        "nvidia-nim",
        "nemo-guardrails",
        "nat",
    ]),
    description: Cow::Borrowed(
        "A value with a secret origin is returned through a tool boundary, so the \
                  secret becomes part of a tool result the model will read.",
    ),
    rationale: Cow::Borrowed(
        "A tool result is delivered to the model as content; from there the secret is \
                one summarization or echo away from leaving the trust boundary, and it is \
                already exposed to every middleware and hook the tool result passes through.",
    ),
    remediation: Cow::Borrowed(
        "Return only the non-secret identifier or handle the model needs, and keep \
                  the secret itself in server-side state.",
    ),
    limitations: Cow::Borrowed(
        "Only recognized secret sources produce the `Secret` origin; a tool that \
                  returns no tracked secret produces no flow.",
    ),
};

impl Rule for Ag204SecretToolResult {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        let model = cx.model;
        flow_rule::report_flow(
            model,
            out,
            &flow_rule::FlowTarget {
                sink: Sink::ToolReturn,
                label: "a tool return value",
            },
            &flow_rule::FlowPolicy {
                strong_origins: &[Origin::Secret],
                weak_origins: &[],
                kinds: flow_rule::OPERAND_KINDS,
            },
            METADATA.severity,
        );
    }
}
