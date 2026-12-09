//! Custom rules in the Cypher format (`docs/development/custom-rules-cypher.md`).
//!
//! A Cypher rule holds one read-only query over the facts graph
//! (`crate::facts_graph`). Each returned row is one finding. The location is
//! the first returned node that carries its position, or the explicit `file`
//! and `line` columns. Experimental until 1.0: the graph schema may change.
//!
//! Loading runs the query once against an empty graph, which catches syntax
//! errors, mutating statements and unknown message placeholders before the
//! scan. A row that cannot be located is found only at scan time; the rule
//! then reports a configuration error through [`Rule::config_error`].

use std::sync::Mutex;

use agentcanary_core::diagnostic::{Confidence, Lifecycle, Severity};
use agentcanary_core::graph::{AnalysisGraph, GraphBuilder, GraphError, PropValue};
use agentcanary_core::ir::Model;
use agentcanary_core::model::{SourceId, Span};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};
use serde_yaml::Value as Yaml;

use crate::custom_rules::{custom_metadata, validate_id};

/// Rows one rule may return; more are dropped and noted as coverage.
pub const ROW_CAP: usize = 1000;

/// The keys a Cypher rule entry may carry.
const ACCEPTED_KEYS: [&str; 10] = [
    "id",
    "name",
    "description",
    "severity",
    "confidence",
    "enabled",
    "message",
    "remediation",
    "metadata",
    "cypher",
];

/// A loaded Cypher rule.
#[derive(Debug)]
pub struct CypherRule {
    meta: RuleMetadata,
    file: String,
    cypher: String,
    message: String,
    enabled: bool,
    /// `(configuration error, coverage note)` of the last `check`.
    state: Mutex<(Option<String>, Option<String>)>,
}

fn config_error(file: &str, rule: &str, field: &str, problem: &str) -> String {
    format!("{file}: rule {rule:?}: field {field:?}: {problem}")
}

/// Loads every Cypher rule (an entry with a `cypher` field) of one rule file.
///
/// # Errors
///
/// A configuration error naming the file and the rule: a missing or invalid
/// field, a query that does not parse or mutates, or a message placeholder
/// the query does not return.
pub fn load_cypher_rules(text: &str, file: &str) -> Result<Vec<CypherRule>, String> {
    let document: Yaml = serde_yaml::from_str(text)
        .map_err(|error| format!("{file}: the rule file is not valid YAML: {error}"))?;
    let Some(entries) = document.get("rules").and_then(Yaml::as_sequence) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        if entry.get("cypher").is_some() {
            out.push(parse_rule(index, entry, file)?);
        }
    }
    Ok(out)
}

fn parse_rule(index: usize, entry: &Yaml, file: &str) -> Result<CypherRule, String> {
    let fallback = entry
        .get("id")
        .and_then(Yaml::as_str)
        .map_or_else(|| format!("rules[{index}]"), str::to_owned);
    let err = |field: &str, problem: &str| config_error(file, &fallback, field, problem);
    if let Some(map) = entry.as_mapping() {
        for key in map.keys().filter_map(Yaml::as_str) {
            if !ACCEPTED_KEYS.contains(&key) {
                return Err(err(
                    key,
                    "is not a known field of a `cypher` rule (`match` and `where` cannot be mixed with it)",
                ));
            }
        }
    }
    let text = |field: &str| -> Result<Option<String>, String> {
        match entry.get(field) {
            None | Some(Yaml::Null) => Ok(None),
            Some(Yaml::String(s)) => Ok(Some(s.clone())),
            Some(_) => Err(err(field, "must be a string")),
        }
    };
    let required = |field: &str| -> Result<String, String> {
        text(field)?
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| err(field, "the field is required"))
    };
    let id = required("id")?;
    validate_id(&id).map_err(|problem| config_error(file, &id, "id", &problem))?;
    let e = |field: &str, problem: &str| config_error(file, &id, field, problem);
    let name = required("name")?;
    let message = required("message")?;
    let cypher = required("cypher")?;
    let severity = match text("severity")? {
        None => Severity::Medium,
        Some(label) => Severity::parse(&label)
            .ok_or_else(|| e("severity", "must be low, medium, high or critical"))?,
    };
    let confidence = match text("confidence")? {
        None => Confidence::Medium,
        Some(label) => Confidence::parse(&label)
            .ok_or_else(|| e("confidence", "must be low, medium, or high"))?,
    };
    let enabled = match entry.get("enabled") {
        None | Some(Yaml::Null) => true,
        Some(Yaml::Bool(b)) => *b,
        Some(_) => return Err(e("enabled", "must be true or false")),
    };
    let remediation = text("remediation")?.unwrap_or_default();
    let description = text("description")?.unwrap_or_else(|| "Custom Cypher rule".to_owned());

    // Dry run on an empty graph: syntax, read-only and placeholders.
    let empty = GraphBuilder::new()
        .build()
        .map_err(|error| e("cypher", &error.to_string()))?;
    let rows = empty.query(&cypher, 1).map_err(|error| match error {
        GraphError::NotReadOnly => e("cypher", "the query must be read-only"),
        other => e("cypher", &format!("the query does not run: {other}")),
    })?;
    for placeholder in placeholders(&message) {
        if placeholder != "location" && !rows.columns.contains(&placeholder) {
            return Err(e(
                "message",
                &format!(
                    "the placeholder `{{{placeholder}}}` is not a column the query returns ({})",
                    rows.columns.join(", ")
                ),
            ));
        }
    }
    Ok(CypherRule {
        meta: custom_metadata(
            &id,
            &name,
            &description,
            severity,
            confidence,
            Lifecycle::Stable,
            &remediation,
        ),
        file: file.to_owned(),
        cypher,
        message,
        enabled,
        state: Mutex::new((None, None)),
    })
}

/// `{name}` placeholders of a message.
fn placeholders(message: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = message;
    while let Some(start) = rest.find('{') {
        let Some(end) = rest[start..].find('}') else {
            break;
        };
        out.push(rest[start + 1..start + end].to_owned());
        rest = &rest[start + end + 1..];
    }
    out
}

fn fill(message: &str, columns: &[String], row: &[PropValue], location: &str) -> String {
    let mut out = message.replace("{location}", location);
    for (name, value) in columns.iter().zip(row) {
        out = out.replace(&format!("{{{name}}}"), &value.to_text());
    }
    out
}

fn int(value: &PropValue) -> Option<usize> {
    match value {
        PropValue::Int(i) => usize::try_from(*i).ok(),
        _ => None,
    }
}

/// A position from a `file` and a `line`: the start of that line.
fn at_line(model: &Model, file: &str, line: usize) -> Option<(SourceId, Span)> {
    let index = model.sources.iter().position(|s| s.path == file)?;
    let text = &model.sources[index].text;
    let start: usize = text
        .split_inclusive('\n')
        .take(line.saturating_sub(1))
        .map(str::len)
        .sum();
    let start = start.min(text.len());
    Some((
        SourceId(u32::try_from(index).ok()?),
        Span::new(start, start),
    ))
}

/// A position from a map-like value: a node's internal span, or its
/// `file` and `line`.
fn at_node(model: &Model, node: &PropValue) -> Option<(SourceId, Span)> {
    if let (Some(src), Some(start), Some(end)) = (
        node.get("_src").and_then(int),
        node.get("_start").and_then(int),
        node.get("_end").and_then(int),
    ) {
        return Some((SourceId(u32::try_from(src).ok()?), Span::new(start, end)));
    }
    match (node.get("file"), node.get("line").and_then(int)) {
        (Some(PropValue::Str(file)), Some(line)) => at_line(model, file, line),
        _ => None,
    }
}

/// The location of one row: the explicit `file` and `line` columns, else
/// the first returned node that carries its position.
fn locate(model: &Model, columns: &[String], row: &[PropValue]) -> Option<(SourceId, Span)> {
    let column = |name: &str| {
        columns
            .iter()
            .position(|c| c == name)
            .and_then(|i| row.get(i))
    };
    if let (Some(PropValue::Str(file)), Some(line)) = (column("file"), column("line").and_then(int))
    {
        return at_line(model, file, line);
    }
    row.iter().find_map(|value| at_node(model, value))
}

impl Rule for CypherRule {
    fn reads_graph(&self) -> bool {
        true
    }

    fn metadata(&self) -> &RuleMetadata {
        &self.meta
    }

    fn config_error(&self) -> Option<String> {
        self.state.lock().ok()?.0.clone()
    }

    fn coverage_note(&self) -> Option<String> {
        self.state.lock().ok()?.1.clone()
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        if !self.enabled {
            return;
        }
        let id = self.meta.id.as_ref();
        let (error, note) = match self.run(cx.model, cx.graph, out) {
            Ok(truncated) => (
                None,
                truncated.then(|| {
                    format!(
                        "rule {id}: the query returned more than {ROW_CAP} rows; the rest are not reported"
                    )
                }),
            ),
            Err(message) => (Some(message), None),
        };
        if let Ok(mut state) = self.state.lock() {
            *state = (error, note);
        }
    }
}

impl CypherRule {
    /// Runs the query; returns whether the row cap was hit.
    fn run(
        &self,
        model: &Model,
        graph: &AnalysisGraph,
        out: &mut Vec<Violation>,
    ) -> Result<bool, String> {
        let id = self.meta.id.as_ref();
        let rows = graph
            .query(&self.cypher, ROW_CAP)
            .map_err(|error| config_error(&self.file, id, "cypher", &error.to_string()))?;
        for (number, row) in rows.rows.iter().enumerate() {
            let Some((source, span)) = locate(model, &rows.columns, row) else {
                return Err(config_error(
                    &self.file,
                    id,
                    "cypher",
                    &format!(
                        "row {} has no location: return a node with file and line, or `file` and `line` columns",
                        number + 1
                    ),
                ));
            };
            let at = crate::position::Position::at_byte(
                crate::position::source_text(model, source),
                span.start,
            );
            let location = format!(
                "{}:{}",
                crate::position::source_path(model, source),
                at.line
            );
            out.push(Violation {
                source,
                span,
                message: fill(&self.message, &rows.columns, row, &location),
                evidence: Vec::new(),
                severity: None,
                confidence: None,
            });
        }
        Ok(rows.truncated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(query: &str) -> String {
        format!(
            "rules:\n  - id: ORG1\n    name: n\n    message: \"m {{callee}}\"\n    cypher: \"{query}\"\n"
        )
    }

    const OK: &str = "MATCH (c:Call) RETURN c AS node, c.callee AS callee";

    #[test]
    fn valid_rule_loads() {
        let rules = load_cypher_rules(&rule(OK), "r.yaml").unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].meta.id, "ORG1");
    }

    #[test]
    fn files_without_cypher_rules_load_nothing() {
        let yaml =
            "rules:\n  - id: X1\n    name: n\n    message: m\n    match:\n      sinks: [shell]\n";
        assert!(load_cypher_rules(yaml, "r.yaml").unwrap().is_empty());
    }

    #[test]
    fn mutating_query_is_rejected_naming_file_and_rule() {
        let error = load_cypher_rules(&rule("CREATE (n:X) RETURN n"), "r.yaml").unwrap_err();
        assert!(
            error.contains("r.yaml") && error.contains("ORG1"),
            "{error}"
        );
        assert!(error.contains("read-only"), "{error}");
    }

    #[test]
    fn syntax_error_is_rejected() {
        let error = load_cypher_rules(&rule("MATCH (c RETURN"), "r.yaml").unwrap_err();
        assert!(
            error.contains("r.yaml") && error.contains("ORG1"),
            "{error}"
        );
    }

    #[test]
    fn bad_placeholder_missing_field_mixed_kind_and_reserved_id_are_rejected() {
        let yaml = rule(OK).replace("{callee}", "{nope}");
        assert!(
            load_cypher_rules(&yaml, "r.yaml")
                .unwrap_err()
                .contains("nope")
        );
        let yaml = rule(OK).replace("    message: \"m {callee}\"\n", "");
        assert!(
            load_cypher_rules(&yaml, "r.yaml")
                .unwrap_err()
                .contains("message")
        );
        let yaml = format!("{}    where: \"x\"\n", rule(OK));
        assert!(
            load_cypher_rules(&yaml, "r.yaml")
                .unwrap_err()
                .contains("where")
        );
        let yaml = rule(OK).replace("ORG1", "AGL900");
        assert!(
            load_cypher_rules(&yaml, "r.yaml")
                .unwrap_err()
                .contains("AGL")
        );
    }

    fn model_with(path: &str, text: &str) -> Model {
        Model {
            sources: vec![agentcanary_core::ir::ModelSource {
                path: path.to_owned(),
                text: text.to_owned(),
            }],
            flows: Vec::new(),
            agents: Vec::new(),
            tools: Vec::new(),
            model_invocations: Vec::new(),
            mcp_servers: Vec::new(),
            guardrails: Vec::new(),
            coverage: Vec::new(),
            facts: Vec::new(),
            policy: agentcanary_core::ir::Policy::default(),
        }
    }

    fn row(entries: &[(&str, PropValue)]) -> (Vec<String>, Vec<PropValue>) {
        (
            entries.iter().map(|(k, _)| (*k).to_owned()).collect(),
            entries.iter().map(|(_, v)| v.clone()).collect(),
        )
    }

    #[test]
    fn location_from_explicit_columns() {
        let model = model_with("a.py", "x\ny\nz\n");
        let (columns, values) = row(&[
            ("file", PropValue::Str("a.py".into())),
            ("line", PropValue::Int(3)),
        ]);
        let (source, span) = locate(&model, &columns, &values).unwrap();
        assert_eq!((source, span.start), (SourceId(0), 4));
    }

    #[test]
    fn location_from_node_span_or_file_and_line() {
        let model = model_with("a.py", "x\ny\nz\n");
        let node = PropValue::Map(vec![
            ("_src".into(), PropValue::Int(0)),
            ("_start".into(), PropValue::Int(2)),
            ("_end".into(), PropValue::Int(3)),
        ]);
        let (columns, values) = row(&[("n", PropValue::Int(1)), ("node", node)]);
        assert_eq!(
            locate(&model, &columns, &values).unwrap().1,
            Span::new(2, 3)
        );
        let node = PropValue::Map(vec![
            ("file".into(), PropValue::Str("a.py".into())),
            ("line".into(), PropValue::Int(2)),
        ]);
        let (columns, values) = row(&[("node", node)]);
        assert_eq!(locate(&model, &columns, &values).unwrap().1.start, 2);
    }

    #[test]
    fn no_location_when_nothing_carries_one() {
        let model = model_with("a.py", "x\n");
        let (columns, values) = row(&[("callee", PropValue::Str("f".into()))]);
        assert!(locate(&model, &columns, &values).is_none());
        let (columns, values) = row(&[
            ("file", PropValue::Str("other.py".into())),
            ("line", PropValue::Int(1)),
        ]);
        assert!(locate(&model, &columns, &values).is_none());
    }

    #[test]
    fn message_placeholders_fill_from_columns() {
        let columns = vec!["callee".to_owned(), "n".to_owned()];
        let values = vec![PropValue::Str("os.system".into()), PropValue::Int(2)];
        assert_eq!(
            fill("{callee}/{n} at {location}", &columns, &values, "a.py:3"),
            "os.system/2 at a.py:3"
        );
    }
}
