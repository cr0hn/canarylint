//! AGL413 — Tool approval that never reaches a human.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{
    Category, Confidence, Evidence, EvidenceKind, Lifecycle, Severity,
};
use agentcanary_core::ir::Fact;
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

pub(crate) struct Ag413ApprovalUnroutable;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL413"),
    name: Cow::Borrowed("Tool approval that never reaches a human"),
    category: Category::Capability,
    severity: Severity::Medium,
    confidence: Confidence::Medium,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["pydantic-ai"]),
    description: Cow::Borrowed(
        "A tool is registered with `requires_approval=True`, but the file never names \
                  `DeferredToolRequests`, so the agent has no output type that carries the \
                  approval request back to the caller.",
    ),
    rationale: Cow::Borrowed(
        "In Pydantic AI a run that needs approval ends with `DeferredToolRequests`. Without \
                it among the output types the run fails instead of asking anyone, and the usual \
                fix under pressure is to drop the approval flag, leaving the tool ungated.",
    ),
    remediation: Cow::Borrowed(
        "Add `DeferredToolRequests` to the agent's `output_type` (or to the run's), then \
                  resume with `deferred_tool_results=` built from a real human decision.",
    ),
    limitations: Cow::Borrowed(
        "Only a file-level check: an `output_type` defined in another module, or a run-level \
                  `output_type` set elsewhere, hides the mention and silences the rule. Only the \
                  decorator form (`@agent.tool(requires_approval=True)`) is read. The flag exists \
                  from Pydantic AI 1.0.0.",
    ),
};

impl Rule for Ag413ApprovalUnroutable {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        for fact in &cx.model.facts {
            let Fact::ApprovalUnroutable { span, source, .. } = fact else {
                continue;
            };
            out.push(Violation {
                source: *source,
                span: *span,
                message: "this tool requires approval, but `DeferredToolRequests` is not \
                          an output type in this file, so the request cannot reach a human"
                    .to_owned(),
                evidence: vec![Evidence {
                    kind: EvidenceKind::Control,
                    source: *source,
                    span: *span,
                    message: "approval requested here; no route back to the caller observed"
                        .to_owned(),
                }],
                severity: Some(Severity::Medium),
                confidence: Some(Confidence::Medium),
            });
        }
    }
}
