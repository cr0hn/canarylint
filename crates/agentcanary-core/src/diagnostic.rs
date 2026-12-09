use std::fmt;

use serde::{Deserialize, Serialize};

use crate::labels::labelled_enum;
use crate::model::{SourceId, Span};

/// Impact of a finding if the described weakness is real and exploitable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Low,
    Medium,
    High,
    Critical,
}

labelled_enum!(Severity {
    Low => "low",
    Medium => "medium",
    High => "high",
    Critical => "critical",
});

/// Strength of the evidence behind a finding. Independent of severity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    Low,
    Medium,
    High,
}

labelled_enum!(Confidence {
    Low => "low",
    Medium => "medium",
    High => "high",
});

/// Rule lifecycle. Only `Stable` rules run in a default scan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lifecycle {
    Stable,
    Preview,
    /// A user rule that stays loaded and listed but never matches.
    Disabled,
}

labelled_enum!(Lifecycle {
    Stable => "stable",
    Preview => "preview",
    Disabled => "disabled",
});

/// Coarse rule grouping, mirrored by the numeric rule ID prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Category {
    /// AI-influenced dangerous operations (1xx).
    DangerousOperation,
    /// Sensitive data handling (2xx).
    SensitiveData,
    /// Trust boundaries and validation (3xx).
    TrustBoundary,
    /// Capabilities, approvals and MCP configuration (4xx).
    Capability,
    /// Operational budgets and limits (5xx).
    Operational,
    /// Secret persistence in agent memory or traces (6xx).
    Persistence,
    /// Agent configuration files: settings, MCP configs, hooks, instruction files (7xx).
    AgentConfig,
    /// Rules loaded from user or extension rule files.
    Custom,
}

impl Category {
    /// Category matching the rule ID's digit at index 3; IDs must start with `AGL`.
    #[must_use]
    pub fn from_rule_id(id: &str) -> Option<Self> {
        if !id.as_bytes().starts_with(b"AGL") {
            return None;
        }
        match *id.as_bytes().get(3)? {
            b'1' => Some(Self::DangerousOperation),
            b'2' => Some(Self::SensitiveData),
            b'3' => Some(Self::TrustBoundary),
            b'4' => Some(Self::Capability),
            b'5' => Some(Self::Operational),
            b'6' => Some(Self::Persistence),
            b'7' => Some(Self::AgentConfig),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EvidenceKind {
    /// The statement or expression the finding points at.
    Primary,
    /// Where a tracked value originates.
    Source,
    /// Where the value is used.
    Sink,
    /// A control (guard, approval, limit) that was expected and found, or not.
    Control,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One located piece of evidence in the chain of a diagnostic.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub kind: EvidenceKind,
    /// Source the span refers to.
    pub source: SourceId,
    pub span: Span,
    /// Short redacted description, safe to print.
    pub message: String,
}

/// A single finding produced by a rule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub rule_id: String,
    pub title: String,
    pub severity: Severity,
    pub confidence: Confidence,
    pub source: SourceId,
    pub span: Span,
    pub message: String,
    pub evidence: Vec<Evidence>,
    pub remediation: String,
}
