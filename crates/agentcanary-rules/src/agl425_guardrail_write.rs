//! AGL425 - An agent tool writes to its own guardrail or instruction files.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::framework_risk;

pub(crate) struct Ag425GuardrailWrite;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL425"),
    name: Cow::Borrowed("An agent tool writes to its own guardrail or instruction files"),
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
        "smolagents",
        "anthropic",
    ]),
    description: Cow::Borrowed(
        "A function an agent can call as a tool opens a guardrail, policy, approval, system-prompt or agent instruction file for writing (`.claude/` settings, `CLAUDE.md`, `AGENTS.md`, `.cursorrules`, `.github/workflows`, a path naming `guardrail`, `policy` or `approval`).",
    ),
    rationale: Cow::Borrowed(
        "An agent that can edit its own controls can switch off every other safeguard, and a prompt injection that reaches such a tool makes the change persist across runs.",
    ),
    remediation: Cow::Borrowed(
        "Make guardrail, policy and instruction files read-only to the agent process, keep them outside paths a tool can write, and require a human to change them.",
    ),
    limitations: Cow::Borrowed(
        "Only a direct `open(path, \"w\")` or `Path(path).write_text(...)` inside the tool function is seen, with a literal path or a one-line module constant; a write in a helper the tool calls is not. The path words are a name heuristic, so a file that only happens to contain `policy` in its name is reported.",
    ),
};

impl Rule for Ag425GuardrailWrite {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        framework_risk::report(
            cx,
            "app.guardrail-file-write",
            Severity::High,
            Confidence::Medium,
            out,
        );
    }
}
