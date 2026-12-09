//! AGL416 — Lethal trifecta: private data, untrusted content and an exfiltration channel in one agent.
//!
//! The capability classification is data, not code: `data/trifecta.json`
//! maps hosted tool classes, MCP servers, sinks, origins and (last resort)
//! tool-name hints to the three capabilities.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use agentcanary_core::diagnostic::{
    Category, Confidence, Evidence, EvidenceKind, Lifecycle, Severity,
};
use agentcanary_core::ir::{Agent, AgentLink, Fact, Model, Tool};
use agentcanary_core::model::{SourceId, Span};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};
use serde::Deserialize;

pub(crate) struct Ag416LethalTrifecta;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL416"),
    name: Cow::Borrowed("Lethal trifecta: private data, untrusted content and exfiltration"),
    category: Category::Capability,
    severity: Severity::High,
    confidence: Confidence::Medium,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["openai-agents"]),
    description: Cow::Borrowed(
        "One agent, counting the tools reachable through its handoffs and MCP servers, can \
                  read private data, ingests untrusted content and has a channel to send data \
                  out (a network write with a model-controlled body or URL, email or message \
                  send).",
    ),
    rationale: Cow::Borrowed(
        "Simon Willison's lethal trifecta (2025-06-16): an agent with access to private \
                data, exposure to untrusted content and a way to communicate externally can be \
                tricked by instructions hidden in the content into sending the private data to \
                an attacker. Removing any one of the three breaks the attack, so the fix is \
                architectural, not a better prompt.",
    ),
    remediation: Cow::Borrowed(
        "Split the agent so no single one holds all three capabilities, drop the exfiltration \
                  tool or restrict its destination to an allowlist, or put a human approval in \
                  front of it.",
    ),
    limitations: Cow::Borrowed(
        "Preview. Agent membership is resolved for the OpenAI Agents SDK only (`tools=`, \
                  module-level `handoffs=` / `mcp_servers=` variables); other frameworks and \
                  `handoff(...)` wrappers report nothing. Capabilities come from tool-body sinks \
                  and origins, hosted tool classes and MCP servers; a capability read only from a \
                  tool name lowers the confidence to low. A tool with human approval is not an \
                  exfiltration channel. Whether the model really can be steered, or the \
                  destination is an allowlisted one, is not decided. Classification: \
                  `crates/agentcanary-rules/data/trifecta.json`.",
    ),
};

#[derive(Deserialize)]
struct Classes {
    hosted_tools: BTreeMap<String, Vec<String>>,
    mcp_server: Vec<String>,
    sinks: BTreeMap<String, Vec<String>>,
    origins: BTreeMap<String, Vec<String>>,
    exfiltration_sink: String,
    exfiltration_origins: Vec<String>,
    name_hints: BTreeMap<String, Vec<String>>,
}

const CLASSES: [&str; 3] = ["private-data", "untrusted-content", "exfiltration"];

#[allow(clippy::expect_used)]
fn classes() -> &'static Classes {
    static CLASSES_DATA: OnceLock<Classes> = OnceLock::new();
    CLASSES_DATA.get_or_init(|| {
        serde_json::from_str(include_str!("../data/trifecta.json"))
            .expect("data/trifecta.json is valid (checked by a unit test)")
    })
}

/// One capability an agent holds, with who provides it and how sure that is.
#[derive(Clone)]
struct Capability {
    class: &'static str,
    provider: String,
    /// True when only a tool-name hint supports it.
    from_name: bool,
    source: SourceId,
    span: Span,
}

fn class_of(label: &str) -> Option<&'static str> {
    CLASSES.iter().copied().find(|class| *class == label)
}

fn inside(outer: Span, inner: Span) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

/// Capabilities of one tool, from facts first and the name last.
fn tool_capabilities(model: &Model, tool: &Tool) -> Vec<Capability> {
    let data = classes();
    let name = tool
        .name
        .clone()
        .unwrap_or_else(|| "<unnamed tool>".to_owned());
    let make = |class: &'static str, from_name: bool| Capability {
        class,
        provider: name.clone(),
        from_name,
        source: tool.source,
        span: tool.span,
    };
    let mut found: Vec<Capability> = Vec::new();
    let mut add = |class: Option<&'static str>, from_name: bool| {
        if let Some(class) = class
            && !found.iter().any(|c| c.class == class && !c.from_name)
        {
            found.retain(|c| c.class != class);
            found.push(make(class, from_name));
        }
    };
    if let Some(function) = &tool.function {
        for flow in &model.flows {
            if flow.source != function.source || !inside(function.span, flow.sink_span) {
                continue;
            }
            for label in data.sinks.get(flow.sink.as_str()).into_iter().flatten() {
                add(class_of(label), false);
            }
            for label in data.origins.get(flow.origin.as_str()).into_iter().flatten() {
                add(class_of(label), false);
            }
            if flow.sink.as_str() == data.exfiltration_sink
                && data
                    .exfiltration_origins
                    .iter()
                    .any(|origin| origin == flow.origin.as_str())
                && tool.approval.is_none()
            {
                // shortcut: no request-method fact yet, so a model-chosen URL
                // with a payload parameter is a send and a lone URL is a fetch.
                add(
                    Some(if tool.params.len() >= 2 {
                        "exfiltration"
                    } else {
                        "untrusted-content"
                    }),
                    false,
                );
            }
        }
        for fact in &model.facts {
            if let Fact::SecretSource { span, source, .. } = fact
                && *source == function.source
                && inside(function.span, *span)
            {
                add(Some("private-data"), false);
            }
        }
    }
    let lowered = name.to_lowercase();
    for class in CLASSES {
        let hinted = data
            .name_hints
            .get(class)
            .is_some_and(|hints| hints.iter().any(|hint| lowered.contains(hint.as_str())));
        // An approved tool is not an exfiltration channel, by name or by fact.
        if hinted && !(class == "exfiltration" && tool.approval.is_some()) {
            add(Some(class), true);
        }
    }
    found
}

/// Capabilities reachable from one agent, through handoffs, depth first.
fn agent_capabilities(
    model: &Model,
    agent: &Agent,
    seen: &mut BTreeSet<(SourceId, usize, usize)>,
    via: Option<&str>,
    out: &mut Vec<Capability>,
) {
    if !seen.insert((agent.source, agent.span.start, agent.span.end)) {
        return;
    }
    let data = classes();
    let label = |provider: &str| match via {
        Some(agent_name) => format!("{provider} (via handoff to {agent_name})"),
        None => provider.to_owned(),
    };
    for link in &agent.links {
        match link {
            AgentLink::Tool { source, span } => {
                let Some(tool) = model
                    .tools
                    .iter()
                    .find(|tool| tool.source == *source && tool.span == *span)
                else {
                    continue;
                };
                for mut capability in tool_capabilities(model, tool) {
                    capability.provider = label(&capability.provider);
                    out.push(capability);
                }
            }
            AgentLink::Hosted { source, span, kind } => {
                let class = kind.rsplit('.').next().unwrap_or(kind);
                for name in data.hosted_tools.get(class).into_iter().flatten() {
                    if let Some(class_name) = class_of(name) {
                        out.push(Capability {
                            class: class_name,
                            provider: label(class),
                            from_name: false,
                            source: *source,
                            span: *span,
                        });
                    }
                }
            }
            AgentLink::McpServer { source, span } => {
                if model
                    .mcp_servers
                    .iter()
                    .any(|server| server.source == *source && server.span == *span)
                {
                    for name in &data.mcp_server {
                        if let Some(class_name) = class_of(name) {
                            out.push(Capability {
                                class: class_name,
                                provider: label("MCP server tool results"),
                                from_name: false,
                                source: *source,
                                span: *span,
                            });
                        }
                    }
                }
            }
            AgentLink::Handoff { source, span } => {
                if let Some(target) = model
                    .agents
                    .iter()
                    .find(|a| a.source == *source && a.span == *span)
                {
                    let name = target.name.as_deref().unwrap_or("<unnamed agent>");
                    agent_capabilities(model, target, seen, Some(via.unwrap_or(name)), out);
                }
            }
        }
    }
}

impl Rule for Ag416LethalTrifecta {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        let model = cx.model;
        for agent in &model.agents {
            let mut caps = Vec::new();
            agent_capabilities(model, agent, &mut BTreeSet::new(), None, &mut caps);
            let mut evidence = Vec::new();
            let mut hinted = false;
            let mut held = Vec::new();
            for class in CLASSES {
                let mine: Vec<&Capability> = caps.iter().filter(|c| c.class == class).collect();
                if mine.is_empty() {
                    break;
                }
                // Facts beat names: a class backed by one fact is not name-only.
                let name_only = mine.iter().all(|c| c.from_name);
                hinted |= name_only;
                let providers: BTreeSet<&str> = mine.iter().map(|c| c.provider.as_str()).collect();
                let first = mine[0];
                evidence.push(Evidence {
                    kind: EvidenceKind::Source,
                    source: first.source,
                    span: first.span,
                    message: format!(
                        "{class}: {}{}",
                        providers.into_iter().collect::<Vec<_>>().join(", "),
                        if name_only {
                            " (inferred from the name)"
                        } else {
                            ""
                        }
                    ),
                });
                held.push(class);
            }
            if held.len() != CLASSES.len() {
                continue;
            }
            let name = agent.name.as_deref().unwrap_or("<unnamed agent>");
            out.push(Violation {
                source: agent.source,
                span: agent.span,
                message: format!(
                    "agent `{name}` can read private data, ingests untrusted content and \
                     has an exfiltration channel; injected instructions can send the data out"
                ),
                evidence,
                severity: Some(Severity::High),
                confidence: Some(if hinted {
                    Confidence::Low
                } else {
                    Confidence::Medium
                }),
            });
        }
    }
}

#[cfg(test)]
mod data_tests {
    use super::*;

    #[test]
    fn data_file_names_only_known_classes() {
        let data = classes();
        let labels = data
            .hosted_tools
            .values()
            .chain(data.sinks.values())
            .chain(data.origins.values())
            .flatten()
            .chain(&data.mcp_server)
            .chain(data.name_hints.keys());
        for label in labels {
            assert!(class_of(label).is_some(), "unknown class `{label}`");
        }
    }
}

#[cfg(test)]
mod unit_tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::testutil::{SOURCE, empty_model, run, tool};
    use agentcanary_core::ir::{Approval, Flow, FlowKind, FunctionRef, Origin, Sink, ToolParam};

    fn named(name: &str, at: usize, approval: Option<Approval>) -> Tool {
        let mut t = tool(Vec::new(), None, approval);
        t.name = Some(name.to_owned());
        t.span = Span::new(at, at + 10);
        t
    }

    fn agent(name: &str, at: usize, links: Vec<AgentLink>) -> Agent {
        Agent {
            span: Span::new(at, at + 5),
            source: SOURCE,
            framework: "openai-agents".to_owned(),
            name: Some(name.to_owned()),
            links,
        }
    }

    fn link(t: &Tool) -> AgentLink {
        AgentLink::Tool {
            source: t.source,
            span: t.span,
        }
    }

    fn with_function(mut t: Tool, at: usize) -> Tool {
        t.function = Some(FunctionRef {
            source: SOURCE,
            span: Span::new(at, at + 100),
            name: "f".to_owned(),
        });
        t
    }

    fn flow(origin: Origin, sink: Sink, at: usize) -> Flow {
        Flow::new(
            origin,
            FlowKind::Direct,
            sink,
            Span::new(at, at + 10),
            Span::new(0, 1),
            SOURCE,
            Confidence::High,
            None,
        )
    }

    #[test]
    fn name_hints_alone_report_with_low_confidence() {
        let mut model = empty_model();
        let tools = [
            named("read_file", 100, None),
            named("fetch_url", 200, None),
            named("send_email", 300, None),
        ];
        model
            .agents
            .push(agent("a", 0, tools.iter().map(link).collect()));
        model.tools = tools.to_vec();
        let found = run(&Ag416LethalTrifecta, &model);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].confidence, Some(Confidence::Low));
    }

    #[test]
    fn approved_sender_is_not_an_exfiltration_channel() {
        let mut model = empty_model();
        let approval = Approval {
            span: Span::new(0, 1),
            source: SOURCE,
            mechanism: "human-in-the-loop".to_owned(),
        };
        let tools = [
            named("read_file", 100, None),
            named("fetch_url", 200, None),
            named("send_email", 300, Some(approval)),
        ];
        model
            .agents
            .push(agent("a", 0, tools.iter().map(link).collect()));
        model.tools = tools.to_vec();
        let found = run(&Ag416LethalTrifecta, &model);
        assert_eq!(found.len(), 0);
    }

    #[test]
    fn facts_and_a_hosted_tool_complete_the_trifecta_with_medium_confidence() {
        let mut model = empty_model();
        let mut send = with_function(named("deliver", 300, None), 1000);
        send.params = ["url", "body"]
            .map(|name| ToolParam {
                name: name.to_owned(),
                annotation: None,
                schema_constrained: false,
            })
            .to_vec();
        let read = with_function(named("load", 100, None), 2000);
        model.flows = vec![
            flow(Origin::ModelOutput, Sink::Network, 1010),
            flow(Origin::Secret, Sink::ToolReturn, 2010),
        ];
        model.agents.push(agent(
            "a",
            0,
            vec![
                link(&send),
                link(&read),
                AgentLink::Hosted {
                    source: SOURCE,
                    span: Span::new(400, 410),
                    kind: "agents.WebSearchTool".to_owned(),
                },
            ],
        ));
        model.tools = vec![send, read];
        let found = run(&Ag416LethalTrifecta, &model);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].confidence, Some(Confidence::Medium));
        assert_eq!(found[0].evidence.len(), 3);
    }

    #[test]
    fn handoff_cycle_terminates_and_two_capabilities_stay_silent() {
        let mut model = empty_model();
        let tools = [named("read_file", 100, None), named("fetch_url", 200, None)];
        let (first, second) = (agent("a", 0, Vec::new()), agent("b", 50, Vec::new()));
        let handoff = |to: &Agent| AgentLink::Handoff {
            source: SOURCE,
            span: to.span,
        };
        let mut a = first.clone();
        a.links = vec![link(&tools[0]), handoff(&second)];
        let mut b = second.clone();
        b.links = vec![link(&tools[1]), handoff(&first)];
        model.agents = vec![a, b];
        model.tools = tools.to_vec();
        let found = run(&Ag416LethalTrifecta, &model);
        assert_eq!(found.len(), 0);
    }
}
