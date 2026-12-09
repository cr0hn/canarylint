//! AGL305 — Explicit fail-open guardrail.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{
    Category, Confidence, Evidence, EvidenceKind, Lifecycle, Severity,
};
use agentcanary_core::ir::Fact;
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

pub(crate) struct Ag305FailOpen;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL305"),
    name: Cow::Borrowed("Explicit fail-open guardrail"),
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
        "A recognized control failure is caught and execution continues to the \
                  operation the control was meant to block, so the guardrail degrades to \
                  allowing instead of blocking.",
    ),
    rationale: Cow::Borrowed(
        "A control that opens on failure protects nothing exactly when it is needed \
                most; an attacker only has to provoke the failure path.",
    ),
    remediation: Cow::Borrowed(
        "Make the guarded operation fail closed: on control failure, abort or deny \
                  instead of proceeding.",
    ),
    limitations: Cow::Borrowed(
        "A control is recognized by an adapter-modeled guardrail around the try, by a \
                  control word in the protected call (schema parsing, rate limiting and \
                  circuit breakers excluded) or by a control class; a destructive or shell call \
                  in the try is the guarded operation, never the control. The failure path must \
                  let the operation proceed: falling through to a model call, tool or returned \
                  result, setting the verdict to None, or returning an explicit allow value. \
                  A handler that raises, returns an error payload, a denial or a bare return, \
                  or records the exception, is not a finding. Controls with no control word in \
                  their names, and failures routed through helper functions, are not seen. \
                  The rule is preview because without interprocedural analysis it cannot \
                  tell a security control from an ordinary fallback: on real projects \
                  most findings were ordinary fallbacks, not guardrails.",
    ),
};

impl Rule for Ag305FailOpen {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        let model = cx.model;
        for fact in &model.facts {
            let Fact::FailOpen {
                span,
                source,
                guarded_span,
                structural,
            } = fact
            else {
                continue;
            };
            out.push(Violation {
                source: *source,
                span: *span,
                message: "a control failure is caught and execution continues to the \
                          operation it guards, so that operation stays reachable on failure"
                    .to_owned(),
                evidence: vec![
                    Evidence {
                        kind: EvidenceKind::Control,
                        source: *source,
                        span: *span,
                        message: "control failure is swallowed here".to_owned(),
                    },
                    Evidence {
                        kind: EvidenceKind::Sink,
                        source: *source,
                        span: *guarded_span,
                        message: "guarded operation remains reachable here".to_owned(),
                    },
                ],
                severity: Some(Severity::High),
                confidence: Some(if *structural {
                    Confidence::High
                } else {
                    Confidence::Low
                }),
            });
        }
    }
}
