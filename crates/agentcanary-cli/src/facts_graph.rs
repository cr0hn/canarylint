//! The facts graph: the analysis graph projected from the `Model` and the
//! engine's resolved calls, built once per scan and handed to every rule
//! through `RuleContext`.
//!
//! Labels and properties come from `agentcanary_core::graph::schema`. This is
//! the step-8 graph of `docs/development/engine-architecture.md` (File,
//! Function, Call, Flow, Agent, Tool, ModelInvocation, McpServer, Guardrail,
//! Fact); it holds facts only, no dataflow edges. Call arguments are the
//! `arg_origins` list of their `Call` node, not separate `Arg` nodes yet.

use agentcanary_core::graph::schema::{label, prop, rel};
use agentcanary_core::graph::{AnalysisGraph, GraphBuilder, Location, NodeSpec, PropValue};
use agentcanary_core::ir::{Fact, LoopBound, Model, Origin, Sink};
use agentcanary_core::model::{SourceId, Span};
use agentcanary_python::Engine;
use ruff_source_file::LineIndex;

/// Line/column lookup over one file, built once instead of per node.
struct Lines<'a> {
    text: &'a str,
    index: LineIndex,
    path: String,
}

impl Lines<'_> {
    /// 1-based line and column of a byte offset, clamped like `Position::at_byte`.
    fn at(&self, offset: usize) -> (i64, i64) {
        let mut limit = offset.min(self.text.len());
        while limit > 0 && !self.text.is_char_boundary(limit) {
            limit -= 1;
        }
        let size = u32::try_from(limit).unwrap_or(u32::MAX);
        let at = self
            .index
            .line_column(ruff_text_size::TextSize::new(size), self.text);
        (
            i64::try_from(at.line.get()).unwrap_or(i64::MAX),
            i64::try_from(at.column.get()).unwrap_or(i64::MAX),
        )
    }
}

struct Projector<'a> {
    builder: GraphBuilder,
    lines: Vec<Lines<'a>>,
    ordinal: i64,
}

impl Projector<'_> {
    /// A located node with the internal `_src`, `_start`, `_end` span props.
    fn node(&mut self, labels: &[&'static str], source: SourceId, span: Span) -> NodeSpec {
        let ordinal = self.ordinal;
        self.ordinal += 1;
        let spec = NodeSpec::new(labels)
            .prop(prop::SRC, i64::from(source.0))
            .prop(prop::START, to_i64(span.start))
            .prop(prop::END, to_i64(span.end))
            .prop(prop::ORD, ordinal);
        match self.lines.get(source.0 as usize) {
            Some(lines) => {
                let (line, col) = lines.at(span.start);
                let (end_line, end_col) = lines.at(span.end);
                spec.located(&Location {
                    file: lines.path.clone(),
                    line,
                    col,
                    end_line,
                    end_col,
                })
            }
            None => spec,
        }
    }
}

fn to_i64(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn opt(value: Option<&str>) -> PropValue {
    value.map_or(PropValue::Null, PropValue::from)
}

/// Projects the model and the engine's calls into the facts graph.
///
/// # Errors
///
/// Returns the backend error text when the graph cannot be written.
pub fn build(
    model: &Model,
    engine: &Engine,
    source_paths: &[(SourceId, String)],
) -> Result<AnalysisGraph, String> {
    let path_of = |source: SourceId| {
        source_paths
            .iter()
            .find(|(id, _)| *id == source)
            .map(|(_, path)| path.clone())
            .unwrap_or_default()
    };
    let lines = (0..model.sources.len())
        .map(|i| {
            let source = SourceId(u32::try_from(i).unwrap_or(u32::MAX));
            let text = engine.source_text(source);
            Lines {
                text,
                index: LineIndex::from_source_text(text),
                path: path_of(source),
            }
        })
        .collect();
    let mut p = Projector {
        builder: GraphBuilder::new(),
        lines,
        ordinal: 0,
    };

    let mut files = Vec::new();
    for (i, source) in model.sources.iter().enumerate() {
        let id = SourceId(u32::try_from(i).unwrap_or(u32::MAX));
        let spec = p
            .node(&[label::FILE], id, Span::new(0, source.text.len()))
            .prop(prop::PATH, path_of(id))
            .prop(prop::PARSE_OK, true);
        files.push(p.builder.add_node(spec));
    }
    for function in engine.functions() {
        let spec = p
            .node(&[label::FUNCTION], function.source, function.span)
            .prop(prop::NAME, function.name.as_str())
            .prop(prop::QUALNAME, qualname(function))
            .prop(prop::IS_MODULE, function.is_module())
            .prop(prop::IS_TOOL, false)
            .prop(prop::COMPLETE, true);
        let node = p.builder.add_node(spec);
        if let Some(file) = files.get(function.source.0 as usize) {
            p.builder.add_edge(*file, node, rel::CONTAINS);
        }
        for call in function.calls(engine) {
            let sink = engine.sink_of_call(&call);
            let args: Vec<String> = call
                .arguments
                .iter()
                .map(|argument| argument.origins.first().as_str().to_owned())
                .collect();
            let spec = p
                .node(&[label::CALL], function.source, call.span)
                .prop(prop::CALLEE, opt(call.qualname.as_deref()))
                .prop(prop::RESOLVED, call.qualname.is_some())
                .prop(prop::IN_LOOP, call.in_loop.as_str())
                .prop(prop::SINK, opt(sink.map(Sink::as_str)))
                .prop(prop::ARG_ORIGINS, args);
            let call_node = p.builder.add_node(spec);
            p.builder.add_edge(node, call_node, rel::CONTAINS);
        }
    }
    for flow in &model.flows {
        let spec = p
            .node(&[label::FLOW], flow.source, flow.sink_span)
            .prop(prop::ORIGIN, flow.origin.as_str())
            .prop(prop::SINK, flow.sink.as_str())
            .prop(prop::KIND, flow.kind.as_str())
            .prop(prop::CONFIDENCE, flow.confidence.as_str());
        p.builder.add_node(spec);
    }
    for agent in &model.agents {
        let spec = p
            .node(&[label::AGENT], agent.source, agent.span)
            .prop(prop::NAME, opt(agent.name.as_deref()))
            .prop(prop::FRAMEWORK, agent.framework.as_str());
        p.builder.add_node(spec);
    }
    for tool in &model.tools {
        let spec = p
            .node(&[label::TOOL], tool.source, tool.span)
            .prop(prop::NAME, opt(tool.name.as_deref()))
            .prop(prop::FRAMEWORK, tool.framework.as_str())
            .prop(prop::DESTRUCTIVE, tool.destructive);
        p.builder.add_node(spec);
    }
    for invocation in &model.model_invocations {
        let spec = p
            .node(
                &[label::MODEL_INVOCATION],
                invocation.source,
                invocation.span,
            )
            .prop(prop::FRAMEWORK, invocation.framework.as_str())
            .prop(prop::IN_LOOP, invocation.in_loop.as_str());
        p.builder.add_node(spec);
    }
    for server in &model.mcp_servers {
        let spec = p
            .node(&[label::MCP_SERVER], server.source, server.span)
            .prop(prop::FRAMEWORK, server.framework.as_str())
            .prop(prop::TRANSPORT, opt(server.transport.as_deref()));
        p.builder.add_node(spec);
    }
    for guardrail in &model.guardrails {
        let spec = p
            .node(&[label::GUARDRAIL], guardrail.source, guardrail.span)
            .prop(prop::FRAMEWORK, guardrail.framework.as_str());
        p.builder.add_node(spec);
    }
    for fact in &model.facts {
        let (kind, source, span) = fact_parts(fact);
        let spec = p.node(&[label::FACT], source, span).prop(prop::KIND, kind);
        p.builder.add_node(spec);
    }
    p.builder.build().map_err(|error| error.to_string())
}

fn qualname(function: &agentcanary_python::Function) -> String {
    let mut parts = function.class_path.clone();
    parts.push(function.name.clone());
    parts.join(".")
}

fn fact_parts(fact: &Fact) -> (&'static str, SourceId, Span) {
    match fact {
        Fact::ValidationDiscarded { span, source, .. } => ("validation-discarded", *source, *span),
        Fact::FailOpen { span, source, .. } => ("fail-open", *source, *span),
        Fact::SecretSource { span, source, .. } => ("secret-source", *source, *span),
        Fact::HardcodedCredential { span, source, .. } => ("hardcoded-credential", *source, *span),
        Fact::TlsVerificationDisabled { span, source, .. } => {
            ("tls-verification-disabled", *source, *span)
        }
        Fact::TimeoutDisabled { span, source, .. } => ("timeout-disabled", *source, *span),
        Fact::LimitDisabled { span, source, .. } => ("limit-disabled", *source, *span),
        Fact::PermissionChecksBypassed { span, source, .. } => {
            ("permission-checks-bypassed", *source, *span)
        }
        Fact::FrameworkRisk { span, source, .. } => ("framework-risk", *source, *span),
        Fact::CodeExecutingComponent { span, source, .. } => {
            ("code-executing-component", *source, *span)
        }
        Fact::McpUnsafeConfig { span, source, .. } => ("mcp-unsafe-config", *source, *span),
        Fact::ApprovalUnroutable { span, source, .. } => ("approval-unroutable", *source, *span),
        Fact::UnsafeToolOption { span, source, .. } => ("unsafe-tool-option", *source, *span),
        Fact::HostCodeExecution { span, source, .. } => ("host-code-execution", *source, *span),
    }
}

/// One call as read back from the graph.
#[derive(Clone, Debug)]
pub struct CallFact {
    pub source: SourceId,
    pub span: Span,
    pub callee: Option<String>,
    pub in_loop: LoopBound,
    pub sink: Option<Sink>,
    /// First origin of each argument, in argument order.
    pub arg_origins: Vec<Origin>,
}

/// Every `Call` of the graph, in registration order.
///
/// A failed query is reported on stderr and reads as no calls: a rule cannot
/// return an error, and a half-built graph must not hide model findings.
#[must_use]
pub fn calls(graph: &AnalysisGraph) -> Vec<CallFact> {
    let cypher = "MATCH (c:Call) RETURN c._src, c._start, c._end, c.callee, c.in_loop, \
                  c.sink, c.arg_origins ORDER BY c._ord";
    let rows = match graph.query(cypher, usize::MAX) {
        Ok(rows) => rows,
        Err(error) => {
            eprintln!("agentcanary: facts graph query failed: {error}");
            return Vec::new();
        }
    };
    let int = |value: &PropValue| match value {
        PropValue::Int(i) => usize::try_from(*i).unwrap_or(0),
        _ => 0,
    };
    let text = |value: &PropValue| match value {
        PropValue::Str(s) => Some(s.clone()),
        _ => None,
    };
    rows.rows
        .iter()
        .filter_map(|row| {
            let [src, start, end, callee, in_loop, sink, args] = row.as_slice() else {
                return None;
            };
            Some(CallFact {
                source: SourceId(u32::try_from(int(src)).unwrap_or(u32::MAX)),
                span: Span::new(int(start), int(end)),
                callee: text(callee),
                in_loop: text(in_loop)
                    .and_then(|label| LoopBound::parse(&label))
                    .unwrap_or(LoopBound::NotInLoop),
                sink: text(sink).and_then(|label| Sink::parse(&label)),
                arg_origins: match args {
                    PropValue::List(items) => items
                        .iter()
                        .map(|label| Origin::parse(label).unwrap_or(Origin::Unknown))
                        .collect(),
                    _ => Vec::new(),
                },
            })
        })
        .collect()
}
