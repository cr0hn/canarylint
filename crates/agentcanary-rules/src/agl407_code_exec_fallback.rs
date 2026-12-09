//! AGL407 — Framework code-execution tool falls back to an escapable sandbox.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::framework_risk;

pub(crate) struct Ag407CodeExecFallback;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL407"),
    name: Cow::Borrowed("Framework code-execution tool falls back to an escapable sandbox"),
    category: Category::Capability,
    severity: Severity::Medium,
    confidence: Confidence::Medium,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["crewai"]),
    description: Cow::Borrowed(
        "A CrewAI `CodeInterpreterTool` is used on crewai-tools 0.76 to 1.5, whose default mode silently falls back to an in-process restricted `exec` when Docker is not available.",
    ),
    rationale: Cow::Borrowed(
        "The fallback sandbox is documented as escapable by the class itself: with Docker down, model-written code runs inside the application process with only a restricted namespace.",
    ),
    remediation: Cow::Borrowed(
        "Upgrade crewai-tools to 1.13 or later (the fallback was removed and the tool fails closed), or make sure Docker is always present and fail the deployment when it is not.",
    ),
    limitations: Cow::Borrowed(
        "The exact release that removed the fallback lies between 1.5.0 and 1.13.0 and was not narrowed, so the rule applies up to 1.5.x. It cannot know whether Docker is running where the code is deployed. A constructor with `unsafe_mode=True` is reported by AGL406 instead.",
    ),
};

impl Rule for Ag407CodeExecFallback {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        framework_risk::report(
            cx,
            "crewai.code-exec-fallback",
            Severity::Medium,
            Confidence::Medium,
            out,
        );
    }
}
