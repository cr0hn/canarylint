//! AGL402 — Privileged capability exceeds declared policy.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{
    Category, Confidence, Evidence, EvidenceKind, Lifecycle, Severity,
};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

pub(crate) struct Ag402PolicyConflict;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL402"),
    name: Cow::Borrowed("Privileged capability exceeds declared policy"),
    category: Category::Capability,
    severity: Severity::High,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Stable,
    frameworks: Cow::Borrowed(&[
        "openai-agents",
        "pydantic-ai",
        "langchain",
        "crewai",
        "mcp",
        "nat",
    ]),
    description: Cow::Borrowed(
        "An MCP executable observed in the code is not in the declared executable \
                  allowlist, so the configured capability exceeds what the project policy \
                  authorizes.",
    ),
    rationale: Cow::Borrowed(
        "The declared allowlist is the operator's statement of what MCP servers are \
                authorized; a server outside it is unauthorized by definition, not by \
                inference.",
    ),
    remediation: Cow::Borrowed(
        "Bring the capability back inside the policy: remove the server, or update \
                  the allowlist deliberately through its owner.",
    ),
    limitations: Cow::Borrowed(
        "Only the allowlist set with `mcp.allowed-commands` in the configuration is \
                  enforced. With no allowlist configured (the default; there is no built-in \
                  list) the rule stays silent; a server with \
                  no statically known executable cannot be compared and produces no finding.",
    ),
};

impl Rule for Ag402PolicyConflict {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        let model = cx.model;
        let allowlist = &model.policy.allowed_mcp_executables;
        if allowlist.is_empty() {
            return;
        }
        for server in &model.mcp_servers {
            let Some(executable) = &server.executable else {
                continue;
            };
            if allowlist.iter().any(|allowed| allowed == executable) {
                continue;
            }
            out.push(Violation {
                source: server.source,
                span: server.span,
                message: format!(
                    "MCP server executable `{executable}` is not in the declared \
                     executable allowlist"
                ),
                evidence: vec![Evidence {
                    kind: EvidenceKind::Control,
                    source: server.source,
                    span: server.span,
                    message: "project policy allowlists MCP executables; this one is absent"
                        .to_owned(),
                }],
                severity: Some(Severity::High),
                confidence: Some(Confidence::High),
            });
        }
    }
}
