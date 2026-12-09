//! Shared fixtures and helpers for rule tests.
//!
//! Test models in this crate are assembled by hand from IR values, so every
//! rule test exercises exactly the facts its rule reads — no adapter and no
//! parsing is involved.

use agentcanary_core::diagnostic::Confidence;
use agentcanary_core::graph::GraphBuilder;
use agentcanary_core::ir::{
    Approval, Flow, FlowKind, FunctionRef, LimitFact, LimitValue, LoopBound, Model,
    ModelInvocation, ModelSource, Origin, Policy, Sink, Tool, ToolParam,
};
use agentcanary_core::model::{SourceId, Span};
use agentcanary_core::rule::{Rule, RuleContext, Violation};

/// Source id used by every fixture file.
pub const SOURCE: SourceId = SourceId(0);
/// A single-file model source with the given text.
#[must_use]
pub fn source(text: &str) -> ModelSource {
    ModelSource {
        path: "app.py".to_owned(),
        text: text.to_owned(),
    }
}

/// An empty single-file model.
#[must_use]
pub fn empty_model() -> Model {
    Model {
        sources: vec![source("")],
        flows: Vec::new(),
        agents: Vec::new(),
        model_invocations: Vec::new(),
        mcp_servers: Vec::new(),
        guardrails: Vec::new(),
        coverage: Vec::new(),
        facts: Vec::new(),
        policy: Policy::default(),
        tools: Vec::new(),
    }
}

/// A flow with uniform fixtures: one span for the sink and one for the origin.
#[must_use]
pub fn flow(origin: Origin, sink: Sink, kind: FlowKind) -> Flow {
    flow_with_spans(origin, sink, kind, Span::new(50, 80), Span::new(10, 20))
}

/// A flow with explicit sink and origin spans.
#[must_use]
pub fn flow_with_spans(
    origin: Origin,
    sink: Sink,
    kind: FlowKind,
    sink_span: Span,
    origin_span: Span,
) -> Flow {
    Flow::new(
        origin,
        kind,
        sink,
        sink_span,
        origin_span,
        SOURCE,
        Confidence::High,
        None,
    )
}

/// A model invocation fixed to one source, with configurable loop state.
#[must_use]
pub fn invocation(in_loop: LoopBound, limit: Option<LimitFact>) -> ModelInvocation {
    ModelInvocation {
        span: Span::new(100, 140),
        source: SOURCE,
        framework: "openai-agents".to_owned(),
        provider: Some("openai".to_owned()),
        in_loop,
        limit,
    }
}

/// A bounded loop carrying an explicit numeric bound.
#[must_use]
pub fn numeric_bound() -> LimitFact {
    LimitFact {
        name: "max-iterations".to_owned(),
        value: LimitValue::Number(5.0),
        span: Span::new(90, 99),
    }
}

/// A tool fixed to one source with configurable parameters and approval.
#[must_use]
pub fn tool(
    params: Vec<ToolParam>,
    function: Option<FunctionRef>,
    approval: Option<Approval>,
) -> Tool {
    Tool {
        span: Span::new(200, 240),
        source: SOURCE,
        framework: "openai-agents".to_owned(),
        name: Some("run_query".to_owned()),
        function,
        params,
        approval,
        destructive: false,
    }
}

/// Runs one rule against a model and returns its violations.
#[must_use]
pub fn run(rule: &dyn Rule, model: &Model) -> Vec<Violation> {
    let mut out = Vec::new();
    check_into(rule, model, &mut out);
    out
}

/// Appends one rule's violations to `out`. Rules in this crate read only the
/// model, so the graph is empty.
#[allow(clippy::expect_used)]
pub fn check_into(rule: &dyn Rule, model: &Model, out: &mut Vec<Violation>) {
    let graph = GraphBuilder::new().build().expect("empty graph builds");
    rule.check(
        &RuleContext {
            model,
            graph: &graph,
        },
        out,
    );
}
