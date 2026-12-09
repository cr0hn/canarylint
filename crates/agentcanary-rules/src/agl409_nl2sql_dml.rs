//! AGL409 — Framework SQL tool allowed to modify the database.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::framework_risk;

pub(crate) struct Ag409Nl2sqlDml;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL409"),
    name: Cow::Borrowed("Framework SQL tool allowed to modify the database"),
    category: Category::Capability,
    severity: Severity::High,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["crewai"]),
    description: Cow::Borrowed(
        "A CrewAI `NL2SQLTool` is built with `allow_dml=True`, which lifts the read-only default and lets the model run INSERT, UPDATE, DELETE and DDL statements.",
    ),
    rationale: Cow::Borrowed(
        "The model writes the SQL. With DML allowed, a prompt injection can change or destroy data instead of only reading it.",
    ),
    remediation: Cow::Borrowed(
        "Drop `allow_dml=True` and connect with a read-only database user; if writes are needed, expose narrow tools that run fixed statements.",
    ),
    limitations: Cow::Borrowed(
        "Only the literal keyword is recognized, not the `CREWAI_NL2SQL_ALLOW_DML` environment variable. Older versions executed any statement without this switch and are not flagged here.",
    ),
};

impl Rule for Ag409Nl2sqlDml {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        framework_risk::report(
            cx,
            "crewai.nl2sql-dml",
            Severity::High,
            Confidence::High,
            out,
        );
    }
}
