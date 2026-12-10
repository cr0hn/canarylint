use std::borrow::Cow;

use crate::diagnostic::{Category, Confidence, Diagnostic, Lifecycle, Severity};
use crate::graph::AnalysisGraph;
use crate::ir::Model;

/// Static description of a rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleMetadata {
    /// Stable identifier, e.g. `AGL101`.
    pub id: Cow<'static, str>,
    pub name: Cow<'static, str>,
    pub category: Category,
    pub severity: Severity,
    /// Strength of the evidence required by the rule's primary case.
    pub confidence: Confidence,
    pub lifecycle: Lifecycle,
    pub frameworks: Cow<'static, [&'static str]>,
    /// One-paragraph description of what the rule detects.
    pub description: Cow<'static, str>,
    pub rationale: Cow<'static, str>,
    pub remediation: Cow<'static, str>,
    /// What the rule deliberately does not detect.
    pub limitations: Cow<'static, str>,
}

/// A problem found by a rule, before the rule's static metadata is attached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub source: crate::model::SourceId,
    pub span: crate::model::Span,
    pub message: String,
    pub evidence: Vec<crate::diagnostic::Evidence>,
    /// Overrides the rule's default severity when set.
    pub severity: Option<Severity>,
    /// Overrides the rule's default confidence when set.
    pub confidence: Option<Confidence>,
}

/// What a rule sees: the normalized facts and the analysis graph of one scan.
#[derive(Clone, Copy, Debug)]
pub struct RuleContext<'a> {
    pub model: &'a Model,
    pub graph: &'a AnalysisGraph,
}

/// A deterministic check over the facts of a whole project.
pub trait Rule: Send + Sync {
    fn metadata(&self) -> &RuleMetadata;
    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>);

    /// A configuration problem the last `check` found (a user rule that
    /// cannot run as written). The scan stops with a configuration error.
    fn config_error(&self) -> Option<String> {
        None
    }

    /// A coverage note the last `check` left (for example a row cap hit).
    fn coverage_note(&self) -> Option<String> {
        None
    }

    /// Whether `check` reads `RuleContext::graph`. The scan builds the facts
    /// graph only when some selected rule does; otherwise rules get an empty one.
    fn reads_graph(&self) -> bool {
        false
    }
}

/// Attaches rule metadata to a violation. Shared by all rules through the engine.
#[must_use]
pub fn into_diagnostic(metadata: &RuleMetadata, violation: Violation) -> Diagnostic {
    Diagnostic {
        rule_id: metadata.id.to_string(),
        title: metadata.name.to_string(),
        severity: violation.severity.unwrap_or(metadata.severity),
        confidence: violation.confidence.unwrap_or(metadata.confidence),
        source: violation.source,
        span: violation.span,
        message: violation.message,
        evidence: violation.evidence,
        remediation: metadata.remediation.to_string(),
    }
}
