//! Shared body of the rules that report one `Fact::FrameworkRisk` check key.

use agentcanary_core::diagnostic::{Confidence, Evidence, EvidenceKind, Severity};
use agentcanary_core::ir::Fact;
use agentcanary_core::rule::{RuleContext, Violation};

/// One violation per `FrameworkRisk` fact whose `check` is `key`.
pub(crate) fn report(
    cx: &RuleContext<'_>,
    key: &str,
    severity: Severity,
    confidence: Confidence,
    out: &mut Vec<Violation>,
) {
    for fact in &cx.model.facts {
        let Fact::FrameworkRisk {
            span,
            source,
            check,
            detail,
            ..
        } = fact
        else {
            continue;
        };
        if check != key {
            continue;
        }
        out.push(Violation {
            source: *source,
            span: *span,
            message: detail.clone(),
            evidence: vec![Evidence {
                kind: EvidenceKind::Primary,
                source: *source,
                span: *span,
                message: detail.clone(),
            }],
            severity: Some(severity),
            confidence: Some(confidence),
        });
    }
}
