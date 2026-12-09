//! AGL403 — Insecure TLS verification at AI/MCP client.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{
    Category, Confidence, Evidence, EvidenceKind, Lifecycle, Severity,
};
use agentcanary_core::ir::Fact;
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

pub(crate) struct Ag403TlsVerification;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL403"),
    name: Cow::Borrowed("Insecure TLS verification at AI/MCP client"),
    category: Category::Capability,
    severity: Severity::High,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Stable,
    frameworks: Cow::Borrowed(&["openai", "anthropic", "mcp", "fastmcp"]),
    description: Cow::Borrowed(
        "A client that makes network requests is explicitly configured to skip \
                  certificate verification, so its traffic is open to interception.",
    ),
    rationale: Cow::Borrowed(
        "AI and MCP clients carry prompts, tool results and often credentials; without \
                certificate verification a network attacker reads and rewrites all of it.",
    ),
    remediation: Cow::Borrowed(
        "Remove the option that disables verification, or point it at a controlled \
                  CA bundle instead of turning it off.",
    ),
    limitations: Cow::Borrowed(
        "Only an explicit verification-disabling option is a finding: the absence of \
                  a `verify`-style parameter alone is not reported.",
    ),
};

impl Rule for Ag403TlsVerification {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        let model = cx.model;
        for fact in &model.facts {
            let Fact::TlsVerificationDisabled {
                span,
                source,
                client,
            } = fact
            else {
                continue;
            };
            out.push(Violation {
                source: *source,
                span: *span,
                message: format!(
                    "client `{client}` is configured to skip TLS certificate \
                     verification"
                ),
                evidence: vec![Evidence {
                    kind: EvidenceKind::Control,
                    source: *source,
                    span: *span,
                    message: "certificate verification explicitly disabled here".to_owned(),
                }],
                severity: Some(Severity::High),
                confidence: Some(Confidence::High),
            });
        }
    }
}
