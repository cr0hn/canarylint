//! AGL306 — Tool description poisoning.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};

use agentcanary_core::diagnostic::{
    Category, Confidence, Evidence, EvidenceKind, Lifecycle, Severity,
};
use agentcanary_core::ir::Tool;
use agentcanary_core::model::Span;
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::poisoning_markers::{Hit, Strength, scan, string_literals};

pub(crate) struct Ag306ToolPoisoning;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL306"),
    name: Cow::Borrowed("Tool description carries instructions aimed at the model"),
    category: Category::TrustBoundary,
    severity: Severity::High,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&[
        "openai-agents",
        "pydantic-ai",
        "langchain",
        "crewai",
        "anthropic",
    ]),
    description: Cow::Borrowed(
        "A tool's name, description, docstring or parameter description contains text \
                  written for the model rather than for a developer: hidden directives \
                  (`<IMPORTANT>` tags, \"ignore previous instructions\", \"do not tell the \
                  user\"), reads of secret files before use, instructions to call or redirect \
                  other tools, invisible Unicode or encoded blobs.",
    ),
    rationale: Cow::Borrowed(
        "Models read tool descriptions as trusted instructions the user never sees. \
                A poisoned description can make the model leak files or credentials and \
                reroute other tools while the tool itself behaves normally (tool poisoning \
                and shadowing, OWASP MCP03).",
    ),
    remediation: Cow::Borrowed(
        "Rewrite the description as plain documentation of what the tool does and its \
                  parameters; remove directives, tags and invisible characters. Review any \
                  third-party tool before registering it.",
    ),
    limitations: Cow::Borrowed(
        "Matching is textual, from the marker list in `crates/agentcanary-rules/data/\
                  poisoning-markers.txt` (strong markers report at high confidence; two \
                  distinct weak markers report at low confidence; one weak marker is \
                  ignored). Paraphrased or non-English directives, descriptions built at run \
                  time, and descriptions changed after review (rug pulls) are not detected. \
                  The scan covers string literals in the tool declaration and the \
                  implementing function, so a tool whose own code holds a marker phrase can \
                  be flagged.",
    ),
};

/// String literals of a tool (declaration plus implementing function), by offset.
fn tool_literals(cx: &RuleContext<'_>, tool: &Tool) -> Vec<(usize, String)> {
    let mut spans = vec![(tool.source, tool.span)];
    if let Some(f) = tool.function.as_ref().filter(|f| f.source == tool.source) {
        spans.push((f.source, f.span));
    }
    let mut by_offset: BTreeMap<usize, String> = BTreeMap::new();
    for (source, span) in spans {
        let Some(text) = cx
            .model
            .source(source)
            .and_then(|s| s.text.get(span.start..span.end))
        else {
            continue;
        };
        for (offset, lit) in string_literals(text) {
            by_offset.insert(span.start + offset, lit);
        }
    }
    by_offset.into_iter().collect()
}

impl Rule for Ag306ToolPoisoning {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        let mut seen = HashSet::new();
        for tool in &cx.model.tools {
            let literals = tool_literals(cx, tool);
            let joined = literals
                .iter()
                .map(|(_, lit)| lit.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            let mut hits: Vec<Hit> = scan(&joined);
            if let Some(name) = &tool.name {
                hits.extend(scan(name));
            }
            let strong = hits.iter().any(|h| h.strength == Strength::Strong);
            let weak = hits.iter().filter(|h| h.strength == Strength::Weak).count();
            if !strong && weak < 2 {
                continue;
            }
            // Point at the first literal that holds a marker of its own.
            let (start, len) = literals
                .iter()
                .find(|(_, lit)| !scan(lit).is_empty())
                .or_else(|| literals.first())
                .map_or(
                    (
                        tool.span.start,
                        tool.span.end.saturating_sub(tool.span.start),
                    ),
                    |(offset, lit)| (*offset, lit.len()),
                );
            if !seen.insert((tool.source.0, start)) {
                continue;
            }
            let span = Span::new(start, start + len);
            let labels: Vec<&str> = hits.iter().map(|h| h.label.as_str()).take(3).collect();
            let name = tool.name.as_deref().unwrap_or("<unnamed>");
            out.push(Violation {
                source: tool.source,
                span,
                message: format!(
                    "description of tool `{name}` contains instructions aimed at the \
                     model ({})",
                    labels.join(", ")
                ),
                evidence: vec![Evidence {
                    kind: EvidenceKind::Primary,
                    source: tool.source,
                    span,
                    message: "tool description text with the marker".to_owned(),
                }],
                severity: Some(if strong {
                    Severity::High
                } else {
                    Severity::Medium
                }),
                confidence: Some(if strong {
                    Confidence::High
                } else {
                    Confidence::Low
                }),
            });
        }
    }
}
