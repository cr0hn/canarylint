//! AGL404 — Unrestricted MCP process configuration.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{
    Category, Confidence, Evidence, EvidenceKind, Lifecycle, Severity,
};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

pub(crate) struct Ag404McpExecutable;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL404"),
    name: Cow::Borrowed("Unrestricted MCP process configuration"),
    category: Category::Capability,
    severity: Severity::High,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Stable,
    frameworks: Cow::Borrowed(&["mcp", "fastmcp", "openai-agents", "pydantic-ai"]),
    description: Cow::Borrowed(
        "A recognized MCP server configuration starts a local process whose \
                  executable or arguments violate the declared executable or argument policy.",
    ),
    rationale: Cow::Borrowed(
        "A stdio MCP server is a process the application starts with inherited \
                privileges; letting its command line range outside the declared policy turns \
                the MCP tool surface into arbitrary code launch.",
    ),
    remediation: Cow::Borrowed(
        "Pin the server to the exact executable (and, where supported, arguments) the \
                  policy allows, or add the executable to the policy deliberately.",
    ),
    limitations: Cow::Borrowed(
        "Not every stdio server is a finding: without a declared policy (no \
                  `mcp.allowed-commands` in the configuration; there is no built-in list) or with a server whose executable is unknown, the rule reports \
                  nothing. Only a recognized configuration that contradicts the declared \
                  policy is reported.",
    ),
};

impl Rule for Ag404McpExecutable {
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
            // The MCP policy and the rule overlap deliberately: AGL402 reports
            // the capability conflict; AGL404 reports the process-start shape
            // of the same violation, so only stdio transport qualifies here.
            if allowlist.iter().any(|allowed| allowed == executable) {
                continue;
            }
            let is_stdio = server.transport.as_deref().is_some_and(|t| t == "stdio");
            if !is_stdio {
                continue;
            }
            out.push(Violation {
                source: server.source,
                span: server.span,
                message: format!(
                    "MCP server configuration starts a local process with executable \
                     `{executable}`, which the declared executable policy does not allow"
                ),
                evidence: vec![Evidence {
                    kind: EvidenceKind::Control,
                    source: server.source,
                    span: server.span,
                    message: "executable outside the declared policy on a stdio server".to_owned(),
                }],
                severity: Some(Severity::High),
                confidence: Some(Confidence::High),
            });
        }
    }
}
