//! AGL301 — External content promoted to privileged instructions.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::ir::Sink;
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::flow_rule;

pub(crate) struct Ag301PrivilegedInstruction;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL301"),
    name: Cow::Borrowed("External content promoted to privileged instructions"),
    category: Category::TrustBoundary,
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
        "External content or tool output is assigned to a privileged instruction \
                  field (system prompt, developer message), so the model's standing \
                  instructions can be rewritten by untrusted content.",
    ),
    rationale: Cow::Borrowed(
        "Instruction fields outrank conversation content in every supported provider; \
                untrusted text placed there redirects or disables every safety convention the \
                application relies on.",
    ),
    remediation: Cow::Borrowed(
        "Keep instruction fields static; pass untrusted content only as user-turn or \
                  tool-result data the instructions can then interpret.",
    ),
    limitations: Cow::Borrowed(
        "Interpolation into ordinary conversation content is not a finding: the rule \
                  reports only flows into the dedicated `Instruction` sink the adapters emit \
                  for privileged fields.",
    ),
};

impl Rule for Ag301PrivilegedInstruction {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        let model = cx.model;
        flow_rule::report_flow(
            model,
            out,
            &flow_rule::FlowTarget {
                sink: Sink::Instruction,
                label: "a privileged instruction field",
            },
            &flow_rule::FlowPolicy {
                strong_origins: flow_rule::MODEL_OR_TOOL_OR_EXTERNAL,
                weak_origins: &[],
                kinds: flow_rule::OPERAND_KINDS,
            },
            METADATA.severity,
        );
    }
}
