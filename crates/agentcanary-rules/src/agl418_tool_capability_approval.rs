//! AGL418 — Tool with a powerful capability and no human approval.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::framework_risk;

pub(crate) struct Ag418ToolCapabilityApproval;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL418"),
    name: Cow::Borrowed("Tool with a powerful capability and no human approval"),
    category: Category::Capability,
    severity: Severity::Medium,
    confidence: Confidence::Medium,
    lifecycle: Lifecycle::Stable,
    frameworks: Cow::Borrowed(&[
        "openai-agents",
        "pydantic-ai",
        "langchain",
        "crewai",
        "llamaindex",
        "agno",
        "smolagents",
        "deepagents",
        "anthropic-tool-runner",
        "claude-agent-sdk",
        "anthropic-managed-agents",
        "autogen",
        "nat",
    ]),
    description: Cow::Borrowed(
        "A framework-recognised tool whose body (or a same-file helper it calls) runs \
                  processes, executes code (`eval`, `exec`, `compile`, `runpy`), writes or \
                  deletes or moves files, installs packages, sends a writing SQL statement, sends email (`smtplib`, `yagmail`), runs \
                  commands on a remote host (`paramiko`, `fabric`, `asyncssh`) or runs JavaScript from a \
                  value the caller supplies in a browser page (`playwright`, `selenium`, `pyppeteer`), or a \
                  built-in shell, code, file-writing, SQL or messaging tool (agno toolkits, LangChain \
                  file-management and SQL tools, a smolagents `CodeAgent` allowed to import \
                  `os`/`subprocess`/`shutil`/`*`, a deepagents host shell or filesystem backend), has no human approval configured \
                  in the framework's mechanism.",
    ),
    rationale: Cow::Borrowed(
        "The model chooses when and with which arguments a tool runs; a tool that can run \
                commands, write to disk or to a database acts on the world with the \
                privileges of the application, so a manipulated agent uses that capability \
                with no person in the loop.",
    ),
    remediation: Cow::Borrowed(
        "Configure the framework's approval for the tool: `needs_approval=True` on an OpenAI \
                  Agents tool, `requires_approval=True` with `DeferredToolRequests` on Pydantic AI, \
                  `HumanInTheLoopMiddleware(interrupt_on=...)` or `interrupt_before` in LangGraph, \
                  `can_use_tool` or a non-bypass `permission_mode` in the Claude Agent SDK, \
                  `requires_confirmation_tools=[...]` on an agno toolkit, `interrupt_on={tool: True}` \
                  in deepagents, a sandboxed `executor_type` in smolagents; or \
                  narrow the tool so it no longer needs the capability.",
    ),
    limitations: Cow::Borrowed(
        "Capabilities come from the sink spec through the engine's resolved calls in the \
                  tool body and in same-file free functions it calls (two levels); helpers in \
                  other modules are not followed. File writes are content writes, deletions and \
                  moves (`open` in a write mode, `write_text`, `unlink`, `rename`); creating a \
                  directory, chmod and reads are not. Network requests are not reported: \
                  searching and fetching is normal for agents; a database write is judged only from a literal SQL \
                  statement. A browser script counts only when its text comes from a value the \
                  caller supplies (a constant script is not a capability), and a browser object \
                  whose library is not visible in the file is not recognised. Approval is the one the framework adapter observes for the tool; an \
                  approval enforced outside the code (a gateway, a runtime policy) is not seen. \
                  Destruction (deletion, wipes, money) is AGL401. Tools defined by an MCP server \
                  (`@mcp.tool`, low-level `call_tool`) are not reported: MCP server code is out \
                  of scope. Built-in constructors and their switches were read in agno 3.3.2, \
                  langchain-community 0.4.2, langchain-experimental 0.4.2, smolagents 1.26.0 \
                  and deepagents 0.7.46 (see `builtin_tools.rs`).",
    ),
};

impl Rule for Ag418ToolCapabilityApproval {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        framework_risk::report(
            cx,
            "tool.capability-without-approval",
            Severity::Medium,
            Confidence::Medium,
            out,
        );
    }
}
