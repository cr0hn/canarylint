//! AGL502 — Unbounded model retry loop.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{
    Category, Confidence, Evidence, EvidenceKind, Lifecycle, Severity,
};
use agentcanary_core::ir::LoopBound;
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

pub(crate) struct Ag502UnboundedRetry;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL502"),
    name: Cow::Borrowed("Unbounded model retry loop"),
    category: Category::Operational,
    severity: Severity::Medium,
    confidence: Confidence::Low,
    lifecycle: Lifecycle::Preview,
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
        "A model call sits in a loop the analysis modeled as unbounded and no bound \
                  or exit is observable near the call, so the code may keep invoking the \
                  model without end.",
    ),
    rationale: Cow::Borrowed(
        "Model calls are the expensive and side-effectful step of an agent loop; a \
                loop without a bound turns any non-converging condition into runaway cost.",
    ),
    remediation: Cow::Borrowed(
        "Bound the loop with a maximum iteration count, or add an observable exit \
                  condition the adapter can see.",
    ),
    limitations: Cow::Borrowed(
        "Loop boundedness is only as good as the flow analysis: a loop whose bound \
                  is provable (`LoopBound::Bounded`) or carries an explicit limit fact is \
                  excluded, but the analysis can miss bounds it cannot model, which is why \
                  the rule is preview. Loops the adapter could not decide mark `Unbounded` \
                  only when the loop has no bound at all; an unknown-bound loop is not \
                  reported. A call outside any loop (`NotInLoop`) is never reported.",
    ),
};

impl Rule for Ag502UnboundedRetry {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        let model = cx.model;
        for invocation in &model.model_invocations {
            if invocation.in_loop != LoopBound::Unbounded {
                continue;
            }
            // A limit fact next to the call is an observable bound even when
            // the loop shape itself is not provable.
            if invocation.limit.is_some() {
                continue;
            }
            let provider = invocation.provider.as_deref().unwrap_or("the model");
            out.push(Violation {
                source: invocation.source,
                span: invocation.span,
                message: format!(
                    "a {provider} model call runs inside a loop with no observable \
                     bound or exit condition"
                ),
                evidence: vec![
                    Evidence {
                        kind: EvidenceKind::Primary,
                        source: invocation.source,
                        span: invocation.span,
                        message: "model call inside an unbounded loop".to_owned(),
                    },
                    Evidence {
                        kind: EvidenceKind::Control,
                        source: invocation.source,
                        span: invocation.span,
                        message: "no bound or explicit limit observed near the call".to_owned(),
                    },
                ],
                severity: Some(Severity::Medium),
                confidence: Some(Confidence::Low),
            });
        }
    }
}
