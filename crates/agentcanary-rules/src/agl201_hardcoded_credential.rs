//! AGL201 — Hardcoded provider credential.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{
    Category, Confidence, Evidence, EvidenceKind, Lifecycle, Severity,
};
use agentcanary_core::ir::Fact;
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

pub(crate) struct Ag201HardcodedCredential;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL201"),
    name: Cow::Borrowed("Hardcoded provider credential"),
    category: Category::SensitiveData,
    severity: Severity::High,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Stable,
    frameworks: Cow::Borrowed(&["openai", "anthropic"]),
    description: Cow::Borrowed(
        "A model-provider API key (OpenAI, Anthropic, Google AI, Groq, Mistral, Cohere, \
                  HuggingFace, Together and similar) is written as a literal in the analyzed \
                  source, in a credential parameter or a credential-named variable.",
    ),
    rationale: Cow::Borrowed(
        "A credential committed to source leaks through repository history, build \
                artifacts and anyone with read access, and it cannot be rotated without a \
                code change.",
    ),
    remediation: Cow::Borrowed(
        "Load the credential from the environment or a secret manager instead of \
                  embedding it in source.",
    ),
    limitations: Cow::Borrowed(
        "Only model-provider key formats are reported: a documented provider prefix \
                  (`sk-`, `sk-ant-`, `AIza`, `gsk_`, `hf_`...) or, for prefixless Mistral, Cohere \
                  and Together keys, the documented format under a name that carries the \
                  provider. Other secrets (cloud, payment, database) and publishable client \
                  keys are not reported; placeholders are excluded. The literal value itself is never \
                  included in the finding or its fingerprint.",
    ),
};

impl Rule for Ag201HardcodedCredential {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        let model = cx.model;
        for fact in &model.facts {
            let Fact::HardcodedCredential {
                span,
                source,
                parameter,
            } = fact
            else {
                continue;
            };
            out.push(Violation {
                source: *source,
                span: *span,
                message: format!(
                    "a credible credential literal is written in source for the \
                     parameter `{parameter}`; the value is not shown",
                ),
                evidence: vec![Evidence {
                    kind: EvidenceKind::Primary,
                    source: *source,
                    span: *span,
                    message: format!("credential literal assigned to `{parameter}`"),
                }],
                severity: Some(Severity::High),
                confidence: Some(Confidence::High),
            });
        }
    }
}
