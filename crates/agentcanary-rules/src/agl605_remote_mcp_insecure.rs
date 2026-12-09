//! AGL605: Remote MCP server reached over plain HTTP or without credentials.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::framework_risk;

pub(crate) struct Ag605RemoteMcpInsecure;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL605"),
    name: Cow::Borrowed("Remote MCP server reached over plain HTTP or without credentials"),
    category: Category::Persistence,
    severity: Severity::High,
    confidence: Confidence::Medium,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["mcp-sdk", "langchain-mcp-adapters", "openai-agents"]),
    description: Cow::Borrowed(
        "An MCP client connects to a remote server (MCP SDK `sse_client`, `streamablehttp_client`/`streamable_http_client`; langchain-mcp-adapters `MultiServerMCPClient` connections; OpenAI Agents SDK `MCPServerSse`/`MCPServerStreamableHttp` params) at a literal `http://` URL that is not loopback, or at an `https://` URL with no `headers`, `auth`, `http_client` or `httpx_client_factory`. Sources: mcp 2.3 `client/sse.py`, `client/streamable_http.py`; langchain-mcp-adapters 0.3 `sessions.py`; openai-agents 0.26 `mcp/server.py`.",
    ),
    rationale: Cow::Borrowed(
        "Tool lists, tool arguments and results travel between the agent and the server. Over plain HTTP anyone on the path can read them and rewrite tool descriptions or results (tool poisoning); with no credentials the server cannot tell the client apart from anyone else or scope what it may do.",
    ),
    remediation: Cow::Borrowed(
        "Use `https://` for every remote MCP server and pass credentials: `headers={\"Authorization\": ...}`, an `httpx.Auth` in `auth`, or a configured `http_client`.",
    ),
    limitations: Cow::Borrowed(
        "Only literal URLs are read; a URL from configuration or the environment is not checked. A public server meant to need no credentials is still reported when reached over HTTPS without them. JSON MCP configuration files are not checked by this rule.",
    ),
};

impl Rule for Ag605RemoteMcpInsecure {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        framework_risk::report(
            cx,
            "remote.mcp-insecure",
            Severity::High,
            Confidence::Medium,
            out,
        );
    }
}
