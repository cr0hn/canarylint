//! AGL303 — Missing schema enforcement at sensitive tool boundary.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{
    Category, Confidence, Evidence, EvidenceKind, Lifecycle, Severity,
};
use agentcanary_core::ir::{Model, Sink, Tool};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

pub(crate) struct Ag303ToolSchema;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL303"),
    name: Cow::Borrowed("Missing schema enforcement at sensitive tool boundary"),
    category: Category::TrustBoundary,
    severity: Severity::High,
    confidence: Confidence::Medium,
    lifecycle: Lifecycle::Stable,
    frameworks: Cow::Borrowed(&["openai-agents", "pydantic-ai", "langchain", "crewai", "nat"]),
    description: Cow::Borrowed(
        "A tool accepts at least one parameter the framework does not validate \
                  through a recognized schema and the tool's implementation reaches a \
                  sensitive operation, so model-chosen arguments can drive it unchecked.",
    ),
    rationale: Cow::Borrowed(
        "The tool boundary is the contract between the model and a privileged \
                operation; a parameter without schema enforcement lets the model choose \
                shapes the implementation never anticipated.",
    ),
    remediation: Cow::Borrowed(
        "Give the tool parameters strict types so the framework schema validates \
                  them, or validate the argument inside the implementation before the \
                  sensitive operation.",
    ),
    limitations: Cow::Borrowed(
        "Recognized equivalent constraints (the adapter marks a parameter \
                  `schema_constrained` only for a framework schema) are excluded. A tool with \
                  no sensitive operation is not a finding, and neither is a tool whose \
                  parameters are all schema-constrained.",
    ),
};

impl Rule for Ag303ToolSchema {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        let model = cx.model;
        for tool in &model.tools {
            if !reaches_sensitive_operation(model, tool) {
                continue;
            }
            let Some(unconstrained) = tool
                .params
                .iter()
                .find(|param| !param.schema_constrained)
                .map(|param| param.name.as_str())
            else {
                continue;
            };
            let name = tool.name.as_deref().unwrap_or("unnamed tool");
            out.push(Violation {
                source: tool.source,
                span: tool.span,
                message: format!(
                    "tool `{name}` accepts the parameter `{unconstrained}` without \
                     recognized schema enforcement and its implementation reaches a sensitive \
                     operation"
                ),
                evidence: vec![
                    Evidence {
                        kind: EvidenceKind::Primary,
                        source: tool.source,
                        span: tool.span,
                        message: format!("tool declaration for `{name}`"),
                    },
                    Evidence {
                        kind: EvidenceKind::Control,
                        source: tool.source,
                        span: tool.span,
                        message: format!(
                            "parameter `{unconstrained}` is not validated by a recognized schema"
                        ),
                    },
                ],
                severity: Some(Severity::High),
                confidence: Some(Confidence::Medium),
            });
        }
    }
}

/// The tool counts as sensitive when its implementation is known and some
/// flow originating from that function body reaches a sensitive sink, or when
/// the adapter already judged the tool destructive.
fn reaches_sensitive_operation(model: &Model, tool: &Tool) -> bool {
    if tool.destructive {
        return true;
    }
    let Some(function) = &tool.function else {
        return false;
    };
    model.flows.iter().any(|flow| {
        flow.source == function.source
            && is_sensitive(flow.sink)
            && flow.function.as_ref().is_some_and(|origin| {
                origin.source == function.source && origin.name == function.name
            })
    })
}

fn is_sensitive(sink: Sink) -> bool {
    matches!(
        sink,
        Sink::Shell
            | Sink::DynamicCode
            | Sink::Sql
            | Sink::Filesystem
            | Sink::Network
            | Sink::Deserialization
            | Sink::Template
            | Sink::Persistence
            | Sink::Other
    )
}
