//! Custom rules in the pattern format (`docs/development/custom-rules-format.md`).
//!
//! A pattern rule holds no expression: it lists the origin, sinks, flow
//! kinds, framework, path prefix, loop state and call shape a matched flow
//! must meet. The scanner evaluates every enabled rule against the analysis
//! model, one finding per flow that meets `match` and none of `unless`.
//! Rules of the query format (a `where` field,
//! `docs/development/custom-rules-query.md`) belong to a sibling module and
//! are skipped here, so one rule file can hold both formats.
//!
//! Loading treats the rule file strictly as data. A malformed rule file is a
//! configuration error naming the file, the rule and the field; the scan
//! then exits 2 without reporting findings.

use std::collections::{HashMap, HashSet};

use std::borrow::Cow;

use agentcanary_core::diagnostic::{
    Category, Confidence, Evidence, EvidenceKind, Lifecycle, Severity,
};
use agentcanary_core::graph::AnalysisGraph;
use agentcanary_core::ir::{Flow, FlowKind, LoopBound, Model, Origin, Sink};
use agentcanary_core::model::{SourceId, Span};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};
use serde_yaml::{Mapping, Value};

use crate::position::{Position, source_path, source_text};

// ---------- Value tables ----------

/// The labels of a closed enum, joined for error messages.
fn allowed<T: Copy>(all: &[T], label: fn(T) -> &'static str) -> String {
    all.iter().map(|&v| label(v)).collect::<Vec<_>>().join(", ")
}

/// The framework families the adapters produce, plus `any`.
const FRAMEWORKS: [&str; 8] = [
    "any",
    "openai",
    "anthropic",
    "openai-agents",
    "pydantic-ai",
    "langchain",
    "crewai",
    "mcp",
];

// ---------- Call patterns ----------

/// A call-name pattern: a qualified call name where `*` stands for exactly
/// one dot segment. Matching is literal; the wildcard is the one extension
/// the format defines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallPattern {
    /// The pattern's segments; `None` is a `*` segment.
    segments: Vec<Option<String>>,
}

impl CallPattern {
    /// Compiles a written call value. An empty segment is an error.
    fn parse(text: &str) -> Result<Self, String> {
        let mut segments = Vec::new();
        for segment in text.split('.') {
            if segment.is_empty() {
                return Err("must be a qualified call name; no segment may be empty".to_owned());
            }
            segments.push(if segment == "*" {
                None
            } else {
                Some(segment.to_owned())
            });
        }
        Ok(Self { segments })
    }

    /// Whether a resolved qualified call name is this call.
    fn matches(&self, qualname: &str) -> bool {
        let written: Vec<&str> = qualname.split('.').collect();
        written.len() == self.segments.len()
            && written
                .iter()
                .zip(&self.segments)
                .all(|(observed, expected)| {
                    expected
                        .as_ref()
                        .is_none_or(|expected| expected.as_str() == *observed)
                })
    }
}

// ---------- A loaded rule ----------

/// One validated pattern rule.
#[derive(Clone, Debug)]
pub struct PatternRule {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub severity: Severity,
    pub confidence: Confidence,
    /// A disabled rule stays loaded and listed but never matches.
    pub enabled: bool,
    pub message: String,
    pub remediation: String,
    /// The origin the flow must carry, when the rule restricts it.
    pub origin: Option<Origin>,
    /// The sinks the flow may reach; empty means every sink.
    pub sinks: Vec<Sink>,
    /// The kinds the flow must travel by; empty means every kind.
    pub flows: Vec<FlowKind>,
    /// The framework family the file must use; `any` is unrestricted.
    pub framework: String,
    /// Only files under this prefix. Relative to the scan root, the same
    /// string the report paths are relative to.
    pub path_prefix: Option<String>,
    /// Whether the dangerous operation must (true) or must not (false) sit
    /// inside a loop.
    pub in_loop: Option<bool>,
    /// The dangerous operation must be this call.
    pub call: Option<CallPattern>,
    /// Calls that cancel a match.
    pub unless_calls: Vec<CallPattern>,
    /// The rule's listing metadata, owned.
    pub meta: RuleMetadata,
}

// ---------- Loading ----------

/// One configuration problem: the file, the rule and the field at fault.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleError {
    pub file: String,
    pub rule: String,
    pub field: String,
    pub message: String,
}

impl RuleError {
    /// The printed message, naming the file, the rule and the field.
    #[must_use]
    pub fn message(&self) -> String {
        format!(
            "{file}: rule {rule}: {field}: {message}",
            file = self.file,
            rule = self.rule,
            field = self.field,
            message = self.message
        )
    }
}

/// One loaded rule file under its display name.
#[derive(Clone, Debug)]
pub struct LoadedRules {
    pub file: String,
    pub rules: Vec<PatternRule>,
}

/// The keys a rule entry may carry: the pattern format's fields plus
/// `where`, which marks the rule as a query rule for the sibling evaluator.
const ACCEPTED_RULE_KEYS: [&str; 13] = [
    "id",
    "name",
    "description",
    "severity",
    "confidence",
    "enabled",
    "message",
    "remediation",
    "match",
    "unless",
    "metadata",
    "where",
    "cypher",
];

/// The keys a `match` block may carry.
const ACCEPTED_MATCH_KEYS: [&str; 7] = [
    "origin",
    "sinks",
    "flows",
    "framework",
    "path-prefix",
    "in-loop",
    "call",
];

/// Loads one rule file into validated pattern rules.
///
/// Query rules (a `where` field) are skipped: the sibling evaluator reads
/// the same file and evaluates them.
///
/// # Errors
///
/// Returns the first configuration error found, naming the file, the rule
/// and the field.
pub fn load(file: &str, text: &str) -> Result<LoadedRules, RuleError> {
    let top: Value = serde_yaml::from_str(text).map_err(|error| RuleError {
        file: file.to_owned(),
        rule: String::new(),
        field: String::new(),
        message: format!("the file is not valid YAML: {error}"),
    })?;
    let Some(map) = top.as_mapping() else {
        return Err(RuleError {
            file: file.to_owned(),
            rule: String::new(),
            field: String::new(),
            message: "the file must be a mapping with a `rules` list".to_owned(),
        });
    };
    let err = |field: &str, message: String| RuleError {
        file: file.to_owned(),
        rule: String::new(),
        field: field.to_owned(),
        message,
    };
    let rules_value = map
        .get(Value::from("rules"))
        .ok_or_else(|| err("rules", "the field is required".to_owned()))?;
    let entries = rules_value
        .as_sequence()
        .ok_or_else(|| err("rules", "must be a list of rules".to_owned()))?;
    let mut out = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        if let Some(rule) = load_rule(file, index, entry)? {
            out.push(rule);
        }
    }
    Ok(LoadedRules {
        file: file.to_owned(),
        rules: out,
    })
}

/// Loads one rule entry; `Ok(None)` marks a query rule (a `where` field)
/// for the sibling evaluator.
fn load_rule(file: &str, index: usize, entry: &Value) -> Result<Option<PatternRule>, RuleError> {
    let Some(map) = entry.as_mapping() else {
        return Err(RuleError {
            file: file.to_owned(),
            rule: format!("rules[{index}]"),
            field: String::new(),
            message: "must be a mapping with the rule's fields".to_owned(),
        });
    };
    // The id names every later error, so it is read first; the fallback
    // keeps rule-level errors nameable when the id itself is broken.
    let fallback = map
        .get(Value::from("id"))
        .and_then(Value::as_str)
        .map_or_else(|| format!("rules[{index}]"), str::to_owned);
    let err = |rule: &str, field: &str, message: String| RuleError {
        file: file.to_owned(),
        rule: rule.to_owned(),
        field: field.to_owned(),
        message,
    };
    for key in rule_keys(map) {
        if !ACCEPTED_RULE_KEYS.contains(&key.as_str()) {
            return Err(RuleError {
                file: file.to_owned(),
                rule: fallback.clone(),
                field: key.clone(),
                message: "is not a known field".to_owned(),
            });
        }
    }
    // A `cypher` field marks the Cypher format, loaded by `cypher_rules`.
    if map.get(Value::from("cypher")).is_some() {
        return Ok(None);
    }
    // A `where` field marks the query format; the sibling evaluator owns
    // it, with or without a `match` block.
    if map.get(Value::from("where")).is_some() {
        return Ok(None);
    }
    let id = string_field(map, "id")
        .map_err(|message| err(&fallback, "id", message))?
        .ok_or_else(|| err(&fallback, "id", "the field is required".to_owned()))?;
    if let Err(message) = validate_id(&id) {
        return Err(err(&fallback, "id", message));
    }
    let e = |field: &str, message: String| err(&id, field, message);
    let name = string_field(map, "name")
        .map_err(|message| e("name", message))?
        .ok_or_else(|| e("name", "the field is required".to_owned()))?;
    let description =
        string_field(map, "description").map_err(|message| e("description", message))?;
    let message = string_field(map, "message")
        .map_err(|m| e("message", m))?
        .ok_or_else(|| e("message", "the field is required".to_owned()))?;
    let remediation = string_field(map, "remediation").map_err(|m| e("remediation", m))?;
    let severity = match string_field(map, "severity").map_err(|m| e("severity", m))? {
        None => Severity::Medium,
        Some(label) => Severity::parse(&label).ok_or_else(|| {
            e(
                "severity",
                format!(
                    "{label:?} is not one of {}",
                    allowed(Severity::ALL, Severity::as_str)
                ),
            )
        })?,
    };
    let confidence = match string_field(map, "confidence").map_err(|m| e("confidence", m))? {
        None => Confidence::Medium,
        Some(label) => Confidence::parse(&label).ok_or_else(|| {
            e(
                "confidence",
                format!(
                    "{label:?} is not one of {}",
                    allowed(Confidence::ALL, Confidence::as_str)
                ),
            )
        })?,
    };
    let enabled = read_bool(map, "enabled").map_err(|m| e("enabled", m))?;
    if map
        .get(Value::from("metadata"))
        .is_some_and(|value| !value.is_null() && value.as_mapping().is_none())
    {
        return Err(e("metadata", "must be a mapping".to_owned()));
    }
    let match_map = mapping_field(map, "match")
        .map_err(|m| e("match", m))?
        .ok_or_else(|| e("match", "the field is required".to_owned()))?;
    for key in map_keys(&match_map) {
        if !ACCEPTED_MATCH_KEYS.contains(&key.as_str()) {
            return Err(e(
                &format!("match.{key}"),
                "is not a known field".to_owned(),
            ));
        }
    }
    let origin = match scalar_field(&match_map, "origin").map_err(|m| e("match.origin", m))? {
        None => None,
        Some(label) => Some(Origin::parse(&label).ok_or_else(|| {
            e(
                "match.origin",
                format!(
                    "{label:?} is not one of {}",
                    allowed(Origin::ALL, Origin::as_str)
                ),
            )
        })?),
    };
    let sinks = name_list(
        &match_map,
        "sinks",
        "sinks must be sink names",
        Sink::parse,
        &allowed(Sink::ALL, Sink::as_str),
    )
    .map_err(|m| e("match.sinks", m))?;
    let flows = name_list(
        &match_map,
        "flows",
        "flows must be flow names",
        FlowKind::parse,
        &allowed(FlowKind::ALL, FlowKind::as_str),
    )
    .map_err(|m| e("match.flows", m))?;
    let framework =
        match scalar_field(&match_map, "framework").map_err(|m| e("match.framework", m))? {
            None => "any".to_owned(),
            Some(value) => {
                if !FRAMEWORKS.contains(&value.as_str()) {
                    return Err(e(
                        "match.framework",
                        format!("{value:?} is not one of {}", FRAMEWORKS.join(", ")),
                    ));
                }
                value
            }
        };
    let path_prefix =
        scalar_field(&match_map, "path-prefix").map_err(|m| e("match.path-prefix", m))?;
    let in_loop = match scalar_field(&match_map, "in-loop").map_err(|m| e("match.in-loop", m))? {
        None => None,
        Some(value) => Some(
            value
                .parse::<bool>()
                .map_err(|_| e("match.in-loop", "must be true or false".to_owned()))?,
        ),
    };
    let call = match scalar_field(&match_map, "call").map_err(|m| e("match.call", m))? {
        None => None,
        Some(value) => {
            Some(CallPattern::parse(&value).map_err(|message| e("match.call", message))?)
        }
    };
    let unless_calls = load_unless(map, &id, file)?;

    let meta = custom_metadata(
        &id,
        &name,
        description.as_deref().unwrap_or("Custom pattern rule"),
        severity,
        confidence,
        if enabled {
            Lifecycle::Stable
        } else {
            Lifecycle::Disabled
        },
        remediation.as_deref().unwrap_or_default(),
    );
    Ok(Some(PatternRule {
        id,
        name,
        description,
        severity,
        confidence,
        enabled,
        message,
        remediation: remediation.unwrap_or_default(),
        origin,
        sinks,
        flows,
        framework,
        path_prefix,
        in_loop,
        call,
        unless_calls,
        meta,
    }))
}

/// Loads `unless` entries as call patterns.
///
/// An `annotation` entry needs the separate annotation feature, which this
/// format does not implement. A rule whose `unless` entries are all
/// annotations is rejected at load time so it never matches flows the
/// author meant to exempt; a mixed list keeps the call entries, and only
/// the annotations are unused — reported by the loader so no exemption is
/// lost silently.
fn load_unless(map: &Mapping, id: &str, file: &str) -> Result<Vec<CallPattern>, RuleError> {
    let e = |field: &str, message: String| RuleError {
        file: file.to_owned(),
        rule: id.to_owned(),
        field: field.to_owned(),
        message,
    };
    let Some(value) = map.get(Value::from("unless")) else {
        return Ok(Vec::new());
    };
    if value.is_null() {
        return Ok(Vec::new());
    }
    let entries = value
        .as_sequence()
        .ok_or_else(|| e("unless", "must be a list of conditions".to_owned()))?;
    let mut calls = Vec::new();
    let mut annotations = 0usize;
    for (index, entry) in entries.iter().enumerate() {
        let field = format!("unless[{index}]");
        let Some(entry_map) = entry.as_mapping() else {
            return Err(e(&field, "must be a mapping with one condition".to_owned()));
        };
        if entry_map.len() != 1 {
            return Err(e(&field, "must hold exactly one condition".to_owned()));
        }
        let Some((key, value)) = entry_map.iter().next() else {
            return Err(e(&field, "must hold exactly one condition".to_owned()));
        };
        match key.as_str().unwrap_or_default() {
            "call" => {
                let text = value
                    .as_str()
                    .ok_or_else(|| e(&field, "the call must be a qualified name".to_owned()))?;
                calls.push(CallPattern::parse(text).map_err(|message| e(&field, message))?);
            }
            "annotation" => {
                if value.as_str().is_none() {
                    return Err(e(&field, "the annotation must be a name".to_owned()));
                }
                annotations += 1;
            }
            other => {
                return Err(e(
                    &field,
                    format!(
                        "{other:?} is not one of call, annotation; an annotation entry \
                             is not implemented by the pattern format"
                    ),
                ));
            }
        }
    }
    if calls.is_empty() && annotations > 0 {
        return Err(e(
            "unless",
            "holds only `annotation` entries, which the pattern format does not implement; \
             exempt specific calls with `call` entries instead"
                .to_owned(),
        ));
    }
    Ok(calls)
}

/// Reads a written YAML scalar as a boolean. Booleans are the only
/// documented value of `enabled`.
fn read_bool(map: &Mapping, key: &str) -> Result<bool, String> {
    match map.get(Value::from(key)) {
        None | Some(Value::Null) => Ok(true),
        Some(Value::Bool(flag)) => Ok(*flag),
        Some(_) => Err("must be true or false".to_owned()),
    }
}

/// Validates a rule id: only capital letters, digits and underscores; must
/// start with a capital letter; must not start with `AGL`, which is
/// reserved for built-in rules.
pub(crate) fn validate_id(id: &str) -> Result<(), String> {
    let valid = id
        .chars()
        .next()
        .is_some_and(|first| first.is_ascii_uppercase())
        && id
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    if !valid {
        return Err(format!(
            "{id:?} must start with a capital letter and contain only capital letters, \
             digits and underscores"
        ));
    }
    if id.starts_with("AGL") {
        return Err(format!(
            "{id:?} starts with AGL, which is reserved for built-in rules"
        ));
    }
    Ok(())
}

/// The string keys of a mapping, in written order.
fn map_keys(map: &Mapping) -> Vec<String> {
    map.iter()
        .filter_map(|(key, _)| key.as_str().map(str::to_owned))
        .collect()
}

fn rule_keys(map: &Mapping) -> Vec<String> {
    map_keys(map)
}

/// Reads an optional string field. `Ok(None)` is a missing or null field;
/// an error is a present field of the wrong type or an empty string.
fn string_field(map: &Mapping, key: &str) -> Result<Option<String>, String> {
    match map.get(Value::from(key)) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => {
            if text.trim().is_empty() {
                return Err("the field is required and may not be empty".to_owned());
            }
            Ok(Some(text.clone()))
        }
        Some(_) => Err("must be a string".to_owned()),
    }
}

/// Reads an optional mapping field.
fn mapping_field(map: &Mapping, key: &str) -> Result<Option<Mapping>, String> {
    match map.get(Value::from(key)) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Mapping(inner)) => Ok(Some(inner.clone())),
        Some(_) => Err("must be a mapping".to_owned()),
    }
}

/// Reads an optional scalar field, rendered as text: strings verbatim,
/// booleans and numbers in their written form.
fn scalar_field(map: &Mapping, key: &str) -> Result<Option<String>, String> {
    match map.get(Value::from(key)) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(flag)) => Ok(Some(flag.to_string())),
        Some(Value::Number(number)) => Ok(Some(number.to_string())),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err("must be a scalar value".to_owned()),
    }
}

/// Reads an optional list field of names through `parse`, rejecting any
/// name outside `allowed`.
fn name_list<T: Copy>(
    map: &Mapping,
    key: &str,
    type_message: &str,
    parse: impl Fn(&str) -> Option<T>,
    allowed: &str,
) -> Result<Vec<T>, String> {
    let Some(value) = map.get(Value::from(key)) else {
        return Ok(Vec::new());
    };
    if value.is_null() {
        return Ok(Vec::new());
    }
    let Some(entries) = value.as_sequence() else {
        return Err("must be a list".to_owned());
    };
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        let Some(label) = entry.as_str() else {
            return Err(type_message.to_owned());
        };
        let Some(parsed) = parse(label) else {
            return Err(format!("{label:?} is not one of {}", allowed));
        };
        out.push(parsed);
    }
    Ok(out)
}

// ---------- Evaluation ----------

/// One flow of the model and the call facts observed where its sink sits.
#[derive(Clone, Debug)]
struct FlowSite {
    qualname: Option<String>,
    in_loop: LoopBound,
}

impl Rule for PatternRule {
    fn reads_graph(&self) -> bool {
        true
    }

    fn metadata(&self) -> &RuleMetadata {
        &self.meta
    }

    /// One violation per flow that meets `match` and none of `unless`, in
    /// model order.
    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        if !self.enabled {
            return;
        }
        let model = cx.model;
        let needs_site =
            self.call.is_some() || self.in_loop.is_some() || !self.unless_calls.is_empty();
        let sites = if needs_site {
            flow_sites(cx.graph)
        } else {
            HashMap::new()
        };
        // One finding per value and sink: a value with several origins yields
        // one flow per origin, and a rule without `origin` must not repeat.
        let mut seen = HashSet::new();
        for flow in &model.flows {
            let site = sites.get(&(flow.source, flow.sink_span));
            if !flow_matches(self, flow, model, site)
                || !seen.insert((flow.source, flow.sink_span, flow.origin_span, flow.kind))
            {
                continue;
            }
            out.push(violation_for(self, flow, model));
        }
    }
}

/// Collects the resolved call name and loop state of every call, keyed by
/// the file and the byte span of the call: spans repeat across files, so the
/// source id keeps the key unique.
fn flow_sites(graph: &AnalysisGraph) -> HashMap<(SourceId, Span), FlowSite> {
    crate::facts_graph::calls(graph)
        .into_iter()
        .map(|call| {
            (
                (call.source, call.span),
                FlowSite {
                    qualname: call.callee,
                    in_loop: call.in_loop,
                },
            )
        })
        .collect()
}

/// Whether one flow meets every `match` condition and none of `unless`.
fn flow_matches(rule: &PatternRule, flow: &Flow, model: &Model, site: Option<&FlowSite>) -> bool {
    if rule.origin.is_some_and(|origin| flow.origin != origin) {
        return false;
    }
    if !rule.sinks.is_empty() && !rule.sinks.contains(&flow.sink) {
        return false;
    }
    if !rule.flows.is_empty() && !rule.flows.contains(&flow.kind) {
        return false;
    }
    if (rule.framework != "any" || rule.path_prefix.is_some())
        && !file_matches(rule, flow.source, model)
    {
        return false;
    }
    if let Some(expected) = rule.in_loop {
        let observed = site.is_some_and(|site| site.in_loop != LoopBound::NotInLoop);
        if observed != expected {
            return false;
        }
    }
    let qualname = site.and_then(|site| site.qualname.as_deref());
    if let Some(pattern) = &rule.call
        && !qualname.is_some_and(|qualname| pattern.matches(qualname))
    {
        return false;
    }
    !rule
        .unless_calls
        .iter()
        .any(|pattern| qualname.is_some_and(|qualname| pattern.matches(qualname)))
}

/// Whether the file a flow was observed in uses the rule's framework and
/// sits under its path prefix.
fn file_matches(rule: &PatternRule, source: SourceId, model: &Model) -> bool {
    if let Some(prefix) = &rule.path_prefix {
        let path = source_path(model, source);
        // The display path is relative to the scan root, the same form the
        // prefix is written in. A prefix of the root covers every file.
        let matches_prefix =
            path == prefix.trim_end_matches('/') || path.starts_with(prefix.as_str());
        if !matches_prefix {
            return false;
        }
    }
    if rule.framework != "any" {
        let uses = model
            .agents
            .iter()
            .any(|agent| agent.source == source && agent.framework == rule.framework)
            || model
                .tools
                .iter()
                .any(|tool| tool.source == source && tool.framework == rule.framework)
            || model.model_invocations.iter().any(|invocation| {
                invocation.source == source && invocation.framework == rule.framework
            })
            || model
                .mcp_servers
                .iter()
                .any(|server| server.source == source && server.framework == rule.framework)
            || model.guardrails.iter().any(|guardrail| {
                guardrail.source == source && guardrail.framework == rule.framework
            })
            || model.coverage.iter().any(|note| {
                note.source == source && note.framework.as_deref() == Some(rule.framework.as_str())
            });
        if !uses {
            return false;
        }
    }
    true
}

/// Builds one violation at the flow's sink position, with the message
/// placeholders filled from the matched flow.
fn violation_for(rule: &PatternRule, flow: &Flow, model: &Model) -> Violation {
    let path = source_path(model, flow.source);
    let start = Position::at_byte(source_text(model, flow.source), flow.sink_span.start);
    let location = format!("{path}:{}:{}", start.line, start.column);
    let message = rule
        .message
        .replace("{location}", &location)
        .replace("{origin}", flow.origin.as_str())
        .replace("{sink}", flow.sink.as_str());
    Violation {
        source: flow.source,
        span: flow.sink_span,
        message,
        evidence: vec![
            Evidence {
                kind: EvidenceKind::Source,
                source: flow.source,
                span: flow.origin_span,
                message: format!("value originates from {}", flow.origin.as_str()),
            },
            Evidence {
                kind: EvidenceKind::Sink,
                source: flow.source,
                span: flow.sink_span,
                message: format!("value reaches the {} sink here", flow.sink.as_str()),
            },
        ],
        severity: None,
        confidence: None,
    }
}

/// The metadata of a user rule: owned text, category `custom`.
#[must_use]
pub fn custom_metadata(
    id: &str,
    name: &str,
    description: &str,
    severity: Severity,
    confidence: Confidence,
    lifecycle: Lifecycle,
    remediation: &str,
) -> RuleMetadata {
    RuleMetadata {
        id: id.to_owned().into(),
        name: name.to_owned().into(),
        category: Category::Custom,
        severity,
        confidence,
        lifecycle,
        frameworks: Cow::Borrowed(&[]),
        description: description.to_owned().into(),
        rationale: Cow::Borrowed(""),
        remediation: remediation.to_owned().into(),
        limitations: Cow::Borrowed(""),
    }
}
