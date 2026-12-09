//! AGL406 — Framework code-execution tool runs model code on the host.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::framework_risk;

pub(crate) struct Ag406CodeExecHost;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL406"),
    name: Cow::Borrowed("Framework code-execution tool runs model code on the host"),
    category: Category::Capability,
    severity: Severity::High,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["crewai"]),
    description: Cow::Borrowed(
        "A CrewAI code-execution tool is switched to run model-written code directly in the host process: `CodeInterpreterTool(unsafe_mode=True)`, or `Agent(allow_code_execution=True, code_execution_mode=\"unsafe\")`, on a crewai or crewai-tools version that ships the tool.",
    ),
    rationale: Cow::Borrowed(
        "In unsafe mode the tool calls `exec` on the model-chosen `code` in the application process (and installs model-chosen `libraries_used` with pip in older versions), so a manipulated agent runs arbitrary code with the application privileges.",
    ),
    remediation: Cow::Borrowed(
        "Remove `unsafe_mode=True` / `code_execution_mode=\"unsafe\"` and keep the Docker-backed default, or run the whole crew in an isolated container.",
    ),
    limitations: Cow::Borrowed(
        "Only a literal keyword value is recognized. The tool was removed from crewai-tools in 1.14, so the rule applies to crewai-tools below 1.14 and to crewai below 1.14 for the agent switch; with no version pin it is assumed to apply.",
    ),
};

impl Rule for Ag406CodeExecHost {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        framework_risk::report(
            cx,
            "crewai.code-exec-host",
            Severity::High,
            Confidence::High,
            out,
        );
    }
}
