//! AGL414 — Tool capability configured with its safeguard removed.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{
    Category, Confidence, Evidence, EvidenceKind, Lifecycle, Severity,
};
use agentcanary_core::ir::Fact;
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

pub(crate) struct Ag414UnsafeToolOption;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL414"),
    name: Cow::Borrowed("Tool capability configured with its safeguard removed"),
    category: Category::Capability,
    severity: Severity::High,
    confidence: Confidence::Medium,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["pydantic-ai"]),
    description: Cow::Borrowed(
        "A tool capability is built with an option that removes the framework's safeguard: \
                  a local MCP server given the whole parent environment (`env=os.environ`), a \
                  provider-hosted MCP server with no `allowed_tools`, or a web fetch tool with \
                  `allow_local_urls=True`.",
    ),
    rationale: Cow::Borrowed(
        "Each option widens what a manipulated model or a remote server can reach: every \
                secret in the environment, every tool of a server that runs without a local \
                approval step, loopback and cloud-metadata addresses.",
    ),
    remediation: Cow::Borrowed(
        "Pass only the variables the server needs in `env`, list `allowed_tools` for a hosted \
                  MCP server, and keep `allow_local_urls` off (use `allowed_domains`).",
    ),
    limitations: Cow::Borrowed(
        "Only literal option values are read; an `env` built in another statement, or an \
                  allow-list passed through a variable, is not seen. The hosted MCP check reports \
                  a missing `allowed_tools` as unrestricted.",
    ),
};

impl Rule for Ag414UnsafeToolOption {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        for fact in &cx.model.facts {
            let Fact::UnsafeToolOption {
                span,
                source,
                option,
                effect,
                ..
            } = fact
            else {
                continue;
            };
            out.push(Violation {
                source: *source,
                span: *span,
                message: format!("`{option}` removes a safeguard: {effect}"),
                evidence: vec![Evidence {
                    kind: EvidenceKind::Control,
                    source: *source,
                    span: *span,
                    message: format!("tool configured with `{option}`"),
                }],
                severity: Some(Severity::High),
                confidence: Some(Confidence::Medium),
            });
        }
    }
}
