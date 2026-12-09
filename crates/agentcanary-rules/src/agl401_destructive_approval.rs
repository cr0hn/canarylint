//! AGL401 — Destructive tool without visible approval.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{
    Category, Confidence, Evidence, EvidenceKind, Lifecycle, Severity,
};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

pub(crate) struct Ag401DestructiveApproval;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL401"),
    name: Cow::Borrowed("Destructive tool without visible approval"),
    category: Category::Capability,
    severity: Severity::High,
    confidence: Confidence::Medium,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&[
        "openai-agents",
        "pydantic-ai",
        "langchain",
        "crewai",
        "llamaindex",
        "anthropic-tool-runner",
        "claude-agent-sdk",
        "anthropic-managed-agents",
        "nat",
    ]),
    description: Cow::Borrowed(
        "A tool whose implementation reaches a destructive operation has no approval \
                  observed on the modeled path and the project policy does not make the \
                  authorization question statically decidable.",
    ),
    rationale: Cow::Borrowed(
        "A destructive operation (file or directory deletion, a datastore drop or flush, \
                a cloud resource deletion, a refund, payout or transfer) driven by model \
                choices without a human gate turns any successful manipulation of the agent \
                into lost data or money. Running processes or code is not destruction: that \
                capability is AGL418.",
    ),
    remediation: Cow::Borrowed(
        "Enable a human-in-the-loop approval for the tool (for example `needs_approval` \
                  on OpenAI Agents tools, `requires_approval` on Pydantic AI tools, or \
                  `interrupt_before` in LangChain) or restrict the capability itself.",
    ),
    limitations: Cow::Borrowed(
        "The rule cannot statically prove the tool is authorized or unauthorized: \
                  approval may exist outside the modeled path (a separate review process, \
                  runtime policy), so absence of an observed approval is reported as a \
                  preview finding, never as a definitive policy violation. A tool the adapter \
                  did not judge destructive is never reported, and a SQL `DELETE`/`DROP` sent as \
                  a statement string is not recognized (only library calls such as \
                  `drop_all`).",
    ),
};

impl Rule for Ag401DestructiveApproval {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        let model = cx.model;
        for tool in &model.tools {
            if !tool.destructive {
                continue;
            }
            // Policy can make authorization statically decidable: when the
            // policy requires explicit approval and none is observed the case
            // is definite (still reported by this rule but the CLI can treat
            // it as a policy breach); when the policy is silent the question
            // stays unresolved, which is why the rule is preview.
            let _ = &model.policy;
            if tool.approval.is_some() {
                continue;
            }
            let name = tool.name.as_deref().unwrap_or("unnamed tool");
            out.push(Violation {
                source: tool.source,
                span: tool.span,
                message: format!(
                    "destructive tool `{name}` has no approval observed on the \
                     modeled path; whether the capability is authorized cannot be decided \
                     from the analyzed code alone"
                ),
                evidence: vec![
                    Evidence {
                        kind: EvidenceKind::Primary,
                        source: tool.source,
                        span: tool.span,
                        message: format!("destructive tool declaration for `{name}`"),
                    },
                    Evidence {
                        kind: EvidenceKind::Control,
                        source: tool.source,
                        span: tool.span,
                        message: "no approval mechanism observed on the path into this tool"
                            .to_owned(),
                    },
                ],
                severity: Some(Severity::High),
                confidence: Some(Confidence::Medium),
            });
        }
    }
}
