//! AGL412 — MCP stdio server inherits the whole environment.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{
    Category, Confidence, Evidence, EvidenceKind, Lifecycle, Severity,
};
use agentcanary_core::ir::Fact;
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

pub(crate) struct Ag412McpEnvLeak;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL412"),
    name: Cow::Borrowed("MCP stdio server inherits the whole environment"),
    category: Category::Capability,
    severity: Severity::Medium,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["mcp", "fastmcp"]),
    description: Cow::Borrowed(
        "`StdioServerParameters(env=...)` copies all of `os.environ` into the spawned MCP server process.",
    ),
    rationale: Cow::Borrowed(
        "By default the SDK passes only a short allowlist of variables (PATH, HOME, ...). Copying the whole environment hands API keys and tokens to a third-party server process.",
    ),
    remediation: Cow::Borrowed(
        "Pass only the variables the server needs, one entry per variable, instead of the whole environment.",
    ),
    limitations: Cow::Borrowed(
        "Only `os.environ`, `dict(os.environ)`, `os.environ.copy()` and `**os.environ` spreads are recognized; other ways of building the dictionary are not.",
    ),
};

impl Rule for Ag412McpEnvLeak {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        for fact in &cx.model.facts {
            let Fact::McpUnsafeConfig {
                span,
                source,
                kind,
                detail,
            } = fact
            else {
                continue;
            };
            if kind != "env-leak" {
                continue;
            }
            out.push(Violation {
                source: *source,
                span: *span,
                message: detail.clone(),
                evidence: vec![Evidence {
                    kind: EvidenceKind::Control,
                    source: *source,
                    span: *span,
                    message: detail.clone(),
                }],
                severity: Some(Severity::Medium),
                confidence: Some(Confidence::High),
            });
        }
    }
}
