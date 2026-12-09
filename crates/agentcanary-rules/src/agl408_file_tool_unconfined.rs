//! AGL408 — Framework file tool with model-chosen paths and no confinement.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::framework_risk;

pub(crate) struct Ag408FileToolUnconfined;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL408"),
    name: Cow::Borrowed("Framework file tool with model-chosen paths and no confinement"),
    category: Category::Capability,
    severity: Severity::Medium,
    confidence: Confidence::Medium,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["crewai"]),
    description: Cow::Borrowed(
        "A CrewAI `FileWriterTool`, `FileReadTool` or `DirectoryReadTool` is constructed on crewai-tools below 1.14, where the model chooses the path and nothing confines it, or with `base_dir` widened to the filesystem root on any version.",
    ),
    rationale: Cow::Borrowed(
        "Before the `safe_path` confinement of crewai-tools 1.14, a prompt-injected agent can read or overwrite any file the process can reach (path traversal, arbitrary overwrite with `overwrite=True`).",
    ),
    remediation: Cow::Borrowed(
        "Upgrade crewai-tools to 1.14 or later and keep `base_dir` at the working directory or a dedicated folder; otherwise wrap the tool and validate the path.",
    ),
    limitations: Cow::Borrowed(
        "The tool is reported where it is constructed, not where it reaches an agent, and whether the agent reads untrusted content is not checked. Without a version pin the pre-1.14 behaviour is assumed.",
    ),
};

impl Rule for Ag408FileToolUnconfined {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        framework_risk::report(
            cx,
            "crewai.file-tool-unconfined",
            Severity::Medium,
            Confidence::Medium,
            out,
        );
    }
}
