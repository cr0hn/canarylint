//! Shared detection logic for the flow-based rules.

use agentcanary_core::diagnostic::{Confidence, Evidence, EvidenceKind, Severity};
use agentcanary_core::ir::{Flow, FlowKind, Model, Origin, Sink};
use agentcanary_core::model::{SourceId, Span};
use agentcanary_core::rule::Violation;
use std::collections::HashSet;

/// A dangerous sink used by the shared flow report.
pub(crate) struct FlowTarget {
    pub(crate) sink: Sink,
    pub(crate) label: &'static str,
}

/// The origins and flow kinds one rule considers decisive.
pub(crate) struct FlowPolicy {
    /// Origins that make the flow a definite finding at the rule's default
    /// confidence.
    pub(crate) strong_origins: &'static [Origin],
    /// Origins that still count, but only as medium-confidence evidence.
    pub(crate) weak_origins: &'static [Origin],
    /// Flow kinds that carry the value as an operand of the sink operation.
    ///
    /// Kinds outside this set (for example `FunctionReturn` with no observed
    /// call) do not prove the value reaches the operation itself.
    pub(crate) kinds: &'static [FlowKind],
}

/// Standard operand kinds: the value is used directly or composed into the
/// sink's input.
pub(crate) const OPERAND_KINDS: &[FlowKind] = &[
    FlowKind::Direct,
    FlowKind::Composed,
    FlowKind::ThroughCall,
    FlowKind::FunctionArgument,
];

pub(crate) const MODEL_OR_TOOL_OR_EXTERNAL: &[Origin] = &[
    Origin::ModelOutput,
    Origin::ToolResult,
    Origin::ExternalContent,
];

/// Identifies one value reaching one sink regardless of its origin: a value
/// carrying several origins yields one flow per origin, and a rule reports
/// the position once (the first matching origin).
pub(crate) type SiteKey = (SourceId, Span, Span, FlowKind);

pub(crate) fn site_key(flow: &Flow) -> SiteKey {
    (flow.source, flow.sink_span, flow.origin_span, flow.kind)
}

/// Reports one violation for every flow matching `target` and `policy`, in
/// the order the flows appear in the model.
pub(crate) fn report_flow(
    model: &Model,
    out: &mut Vec<Violation>,
    target: &FlowTarget,
    policy: &FlowPolicy,
    default_severity: Severity,
) {
    report_flow_where(model, out, target, policy, default_severity, &|_| true);
}

/// Like [`report_flow`], keeping only the flows `keep` accepts.
pub(crate) fn report_flow_where(
    model: &Model,
    out: &mut Vec<Violation>,
    target: &FlowTarget,
    policy: &FlowPolicy,
    default_severity: Severity,
    keep: &dyn Fn(&Flow) -> bool,
) {
    let mut seen = HashSet::new();
    for flow in model
        .flows
        .iter()
        // Only proven flows: a source or sink inferred from a name (or an argv whose program
        // is not a literal) is not proof, so these default rules never report it.
        .filter(|flow| flow.inferred.is_none())
        .filter(|flow| flow_matches(flow, target.sink, policy) && keep(flow))
        .filter(|flow| seen.insert(site_key(flow)))
    {
        let (confidence, severity) = classify(flow, policy, default_severity);
        // The message is composed from the model facts: what the value is,
        // where it comes from, how the code moves it, and, when the route
        // goes through one, the call that carries it.
        let note = flow
            .inferred
            .as_ref()
            .map_or_else(String::new, |note| format!(" ({note})"));
        let (verb, path) = flow_phrase(flow.kind, flow.function.as_ref().map(|f| f.name.as_ref()));
        out.push(Violation {
            source: flow.source,
            span: flow.sink_span,
            message: format!(
                "{} {verb} {}{path}.",
                origin_subject(flow.origin),
                target.label,
            ),
            evidence: vec![
                Evidence {
                    kind: EvidenceKind::Source,
                    source: flow.source,
                    span: flow.origin_span,
                    message: format!(
                        "value originates from {}{note}",
                        origin_description(flow.origin)
                    ),
                },
                Evidence {
                    kind: EvidenceKind::Sink,
                    source: flow.source,
                    span: flow.sink_span,
                    message: format!("value reaches {} here{note}", target.label),
                },
            ],
            severity: Some(severity),
            confidence: Some(confidence),
        });
    }
}

fn flow_matches(flow: &Flow, sink: Sink, policy: &FlowPolicy) -> bool {
    flow.sink == sink
        && (policy.strong_origins.contains(&flow.origin)
            || policy.weak_origins.contains(&flow.origin))
        && policy.kinds.contains(&flow.kind)
}

/// Strong origins keep the rule default; weak origins downgrade to medium
/// confidence and one severity step down.
fn classify(
    flow: &Flow,
    policy: &FlowPolicy,
    default_severity: Severity,
) -> (Confidence, Severity) {
    if policy.strong_origins.contains(&flow.origin) {
        (flow.confidence, default_severity)
    } else {
        (Confidence::Medium, severity_step_down(default_severity))
    }
}

/// One severity step down, bounded at [`Severity::Low`].
#[must_use]
pub(crate) fn severity_step_down(severity: Severity) -> Severity {
    match severity {
        Severity::Critical => Severity::High,
        Severity::High => Severity::Medium,
        Severity::Medium | Severity::Low => Severity::Low,
    }
}

/// The verb joining value and sink, and the optional ` through ...` path.
pub(crate) fn flow_phrase(kind: FlowKind, function: Option<&str>) -> (&'static str, String) {
    let through = function.map(|name| format!(" through `{name}`"));
    match kind {
        FlowKind::Direct => ("reaches", String::new()),
        FlowKind::Composed => ("is composed into", String::new()),
        FlowKind::ThroughCall | FlowKind::FunctionArgument => (
            "reaches",
            through.unwrap_or_else(|| " through a call argument".to_owned()),
        ),
        FlowKind::FunctionReturn => (
            "reaches",
            through.unwrap_or_else(|| " through a function's return value".to_owned()),
        ),
    }
}

/// The origin as the subject of a finding sentence.
pub(crate) fn origin_subject(origin: Origin) -> &'static str {
    match origin {
        Origin::ModelOutput => "Model output",
        Origin::ToolResult => "A tool result",
        Origin::ExternalContent => "External content",
        Origin::UserInput => "User input",
        Origin::HttpInput => "HTTP request input",
        Origin::Secret => "A secret",
        Origin::Unknown => "A value from an unresolved source",
    }
}

pub(crate) fn origin_description(origin: Origin) -> &'static str {
    match origin {
        Origin::ModelOutput => "model output",
        Origin::ToolResult => "a tool result",
        Origin::ExternalContent => "external content",
        Origin::UserInput => "user input",
        Origin::HttpInput => "HTTP request input",
        Origin::Secret => "a secret value",
        Origin::Unknown => "an unresolved source",
    }
}

#[cfg(test)]
mod flow_rule_tests {
    use super::*;
    use crate::testutil;

    const SHELL: FlowTarget = FlowTarget {
        sink: Sink::Shell,
        label: "a shell command sink",
    };

    /// The one flow-rule policy every flow fixture uses.
    fn policy() -> FlowPolicy {
        FlowPolicy {
            strong_origins: MODEL_OR_TOOL_OR_EXTERNAL,
            weak_origins: &[],
            kinds: OPERAND_KINDS,
        }
    }

    #[test]
    fn positive_flow_is_reported() {
        let mut model = testutil::empty_model();
        model.flows = vec![testutil::flow(
            Origin::ModelOutput,
            Sink::Shell,
            FlowKind::Composed,
        )];
        let mut out = Vec::new();
        report_flow(&model, &mut out, &SHELL, &policy(), Severity::High);
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0].message,
            "Model output is composed into a shell command sink."
        );
    }

    #[test]
    fn inferred_flow_is_not_reported() {
        let mut model = testutil::empty_model();
        model.flows = vec![
            testutil::flow(Origin::ModelOutput, Sink::Shell, FlowKind::Composed)
                .with_inferred("inferred from name `x`".to_owned()),
        ];
        let mut out = Vec::new();
        report_flow(&model, &mut out, &SHELL, &policy(), Severity::High);
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn negative_flows_are_not_reported() {
        let mut model = testutil::empty_model();
        // Wrong sink.
        model.flows = vec![testutil::flow(
            Origin::ModelOutput,
            Sink::Sql,
            FlowKind::Direct,
        )];
        let mut out = Vec::new();
        report_flow(&model, &mut out, &SHELL, &policy(), Severity::High);
        assert_eq!(out, [] as [agentcanary_core::Violation; 0]);
        // Right sink, kind that does not place the value at the operation.
        model.flows = vec![testutil::flow(
            Origin::ModelOutput,
            Sink::Shell,
            FlowKind::FunctionReturn,
        )];
        let mut out = Vec::new();
        report_flow(&model, &mut out, &SHELL, &policy(), Severity::High);
        assert_eq!(out, [] as [agentcanary_core::Violation; 0]);
    }

    #[test]
    fn weak_origin_downgrades_confidence_and_severity() {
        let mut model = testutil::empty_model();
        model.flows = vec![testutil::flow(
            Origin::Secret,
            Sink::Shell,
            FlowKind::Direct,
        )];
        let mut out = Vec::new();
        report_flow(
            &model,
            &mut out,
            &SHELL,
            &FlowPolicy {
                strong_origins: MODEL_OR_TOOL_OR_EXTERNAL,
                weak_origins: &[Origin::Secret],
                kinds: OPERAND_KINDS,
            },
            Severity::High,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].confidence, Some(Confidence::Medium));
        assert_eq!(out[0].severity, Some(Severity::Medium));
    }

    #[test]
    fn severity_step_down_bounds_at_low() {
        assert_eq!(severity_step_down(Severity::Low), Severity::Low);
        assert_eq!(severity_step_down(Severity::Medium), Severity::Low);
    }
}
