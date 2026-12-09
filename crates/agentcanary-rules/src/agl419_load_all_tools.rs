//! AGL419: Agent loads every tool of a library or MCP server at once.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::framework_risk;

pub(crate) struct Ag419LoadAllTools;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL419"),
    name: Cow::Borrowed("Agent loads every tool of a library or MCP server at once"),
    category: Category::Capability,
    severity: Severity::Medium,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["langchain", "openai-agents", "claude-agent-sdk"]),
    description: Cow::Borrowed(
        "The agent is given every tool a source offers instead of the ones its task needs: LangChain `load_tools(get_all_tool_names())`, a `FileManagementToolkit` with no `selected_tools`, an OpenAI Agents `MCPServerStdio` / `MCPServerSse` / `MCPServerStreamableHttp` with no `tool_filter`, or a Claude Agent SDK `allowed_tools` entry `mcp__<server>__*`. Sources: langchain-community 0.4 `agent_toolkits/load_tools.py` (`get_all_tool_names`) and `agent_toolkits/file_management/toolkit.py` (`selected_tools`); openai-agents 0.26 `mcp/server.py` (`tool_filter`); Claude Agent SDK docs https://code.claude.com/docs/en/agent-sdk/mcp (`mcp__<server>__*` allows every tool of the server).",
    ),
    rationale: Cow::Borrowed(
        "Each extra tool is one more action an injected instruction can trigger. A whole MCP server also grows with the server: a tool added upstream reaches the agent with no change in its code.",
    ),
    remediation: Cow::Borrowed(
        "Name the tools the agent needs: a list for `load_tools`, `selected_tools=[...]` for the toolkit, `tool_filter=create_static_tool_filter(allowed_tool_names=[...])` for an OpenAI Agents MCP server, or `mcp__<server>__<tool>` entries in `allowed_tools`.",
    ),
    limitations: Cow::Borrowed(
        "Never a count of tools. langchain-mcp-adapters has no filter parameter (`get_tools()` returns all tools and filtering is done in Python), so it is not judged. A filter passed through `**kwargs` is unknown and not reported. Other LangChain toolkits' `get_tools()` are not judged.",
    ),
};

impl Rule for Ag419LoadAllTools {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        framework_risk::report(cx, "tool.load-all", Severity::Medium, Confidence::High, out);
    }
}
