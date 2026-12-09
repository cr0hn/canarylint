//! AGL304 — Validation result ignored.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{
    Category, Confidence, Evidence, EvidenceKind, Lifecycle, Severity,
};
use agentcanary_core::ir::Fact;
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

pub(crate) struct Ag304ValidationDiscarded;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL304"),
    name: Cow::Borrowed("Validation result ignored"),
    category: Category::TrustBoundary,
    severity: Severity::High,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&[
        "openai-agents",
        "pydantic-ai",
        "langchain",
        "crewai",
        "nemo-guardrails",
    ]),
    description: Cow::Borrowed(
        "The result of a recognized boolean check is computed and discarded; \
                  review whether its result was needed to enforce a security control.",
    ),
    rationale: Cow::Borrowed(
        "Discarding a check's result can leave a security decision unenforced.",
    ),
    remediation: Cow::Borrowed(
        "If this is a security check, act on the result: branch on it, propagate \
                  failure, or use an API that enforces by raising.",
    ),
    limitations: Cow::Borrowed(
        "The analysis does not prove that the check is security-related, that the \
                  input is unsafe, or that a later operation depends on it. It deliberately \
                  recognizes only a limited set of boolean-returning function bodies.",
    ),
};

impl Rule for Ag304ValidationDiscarded {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        let model = cx.model;
        for fact in &model.facts {
            let Fact::ValidationDiscarded {
                span,
                source,
                function,
            } = fact
            else {
                continue;
            };
            let where_message = match function {
                Some(function) => format!("in function `{}`", function.name),
                None => "at module level".to_owned(),
            };
            out.push(Violation {
                source: *source,
                span: *span,
                message: format!(
                    "a boolean check result is discarded {where_message}; review \
                     whether it is needed to enforce a security control"
                ),
                evidence: vec![Evidence {
                    kind: EvidenceKind::Control,
                    source: *source,
                    span: *span,
                    message: "boolean check result discarded here".to_owned(),
                }],
                severity: Some(Severity::High),
                confidence: Some(Confidence::High),
            });
        }
    }
}
