//! AGL604 - Model provider safety filter explicitly disabled.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::framework_risk;

pub(crate) struct Ag604SafetyFilter;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL604"),
    name: Cow::Borrowed("Model provider safety filter explicitly disabled"),
    category: Category::Persistence,
    severity: Severity::Medium,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["gemini"]),
    description: Cow::Borrowed(
        "A Gemini safety threshold is set to `BLOCK_NONE` (or `HarmBlockThreshold.OFF`) in a file that configures `safety_settings`, which turns the provider's content filter off for that category.",
    ),
    rationale: Cow::Borrowed(
        "The filter is the provider's last line of defence against harmful output; with it off, a manipulated or misbehaving agent can return content the provider would have blocked, and the application owns every consequence.",
    ),
    remediation: Cow::Borrowed(
        "Keep the default thresholds, or raise them per category, and add the application's own output checks where blocking is not acceptable.",
    ),
    limitations: Cow::Borrowed(
        "Reported once per file, at the first threshold. Other providers' safety options are not covered. A file that sets the thresholds in a configuration file is not seen.",
    ),
};

impl Rule for Ag604SafetyFilter {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        framework_risk::report(
            cx,
            "app.safety-filter-disabled",
            Severity::Medium,
            Confidence::High,
            out,
        );
    }
}
