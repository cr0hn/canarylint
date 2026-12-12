//! Rendering of scan reports and inventories as text, JSON and SARIF.

use std::io::Write;
use std::path::Path;

use canarylint_core::diagnostic::Severity;
use serde_json::{Value, json};

use crate::scan::{Inventory, OperationalError, RenderedFinding, Report};

/// Output formats of `check` and `rules`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    Text,
    Concise,
    Json,
    Sarif,
    Github,
    Gitlab,
}

/// The tool version reported in machine formats.
const TOOL_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Where a report goes.
pub enum Sink {
    /// Standard output.
    Stdout,
    /// A file at the given path.
    File(std::path::PathBuf),
}

impl Sink {
    /// Opens the sink for writing.
    ///
    /// # Errors
    ///
    /// Returns an error when the output file cannot be created.
    pub fn writer(&self) -> Result<Box<dyn Write>, String> {
        match self {
            Self::Stdout => Ok(Box::new(std::io::stdout())),
            Self::File(path) => std::fs::File::create(path)
                .map(|file| Box::new(file) as Box<dyn Write>)
                .map_err(|err| format!("cannot write output file {}: {err}", path.display())),
        }
    }
}

/// Renders the rules listing.
///
/// * text: `AGL201  Hardcoded provider credential  high  stable`
/// * json: one entry per rule with id, name, severity and lifecycle.
#[must_use]
pub fn rules_report(format: OutputFormat, rules: &[RuleLine]) -> String {
    let format = match format {
        OutputFormat::Concise | OutputFormat::Github | OutputFormat::Gitlab => OutputFormat::Text,
        other => other,
    };
    match format {
        OutputFormat::Text => {
            let mut out = String::new();
            for rule in rules {
                out.push_str(&format!(
                    "{}\t{}\t{}\t{}\n",
                    rule.id, rule.name, rule.severity, rule.lifecycle
                ));
            }
            out
        }
        OutputFormat::Json => {
            let entries: Vec<Value> = rules
                .iter()
                .map(|rule| {
                    json!({
                        "id": rule.id,
                        "name": rule.name,
                        "severity": rule.severity,
                        "lifecycle": rule.lifecycle,
                        "category": rule.category,
                        "confidence": rule.confidence,
                        "frameworks": rule.frameworks,
                        "description": rule.description,
                    })
                })
                .collect();
            serde_json::to_string_pretty(&entries).unwrap_or_else(|_| "[]".to_owned())
        }
        _ => String::new(),
    }
}

/// One rule row for `canarylint rules` and `canarylint explain` and one entry
/// of the SARIF rules table. Built-in rows carry static text; custom-rule
/// rows carry scan data, so every field is a `Cow`: borrowed for built-ins,
/// owned for customs, with no leak of either.
#[derive(Clone, Debug)]
pub struct RuleLine {
    pub id: std::borrow::Cow<'static, str>,
    pub name: std::borrow::Cow<'static, str>,
    pub category: std::borrow::Cow<'static, str>,
    pub severity: std::borrow::Cow<'static, str>,
    pub confidence: std::borrow::Cow<'static, str>,
    pub lifecycle: std::borrow::Cow<'static, str>,
    pub frameworks: std::borrow::Cow<'static, [&'static str]>,
    pub description: std::borrow::Cow<'static, str>,
    pub rationale: std::borrow::Cow<'static, str>,
    pub remediation: std::borrow::Cow<'static, str>,
    pub limitations: std::borrow::Cow<'static, str>,
}

/// Renders one rule's full metadata (`canarylint explain`).
#[must_use]
pub fn explain_report(format: OutputFormat, rule: &RuleLine) -> String {
    let format = match format {
        OutputFormat::Concise | OutputFormat::Github | OutputFormat::Gitlab => OutputFormat::Text,
        other => other,
    };
    match format {
        OutputFormat::Json => serde_json::to_string_pretty(&json!({
            "id": rule.id,
            "name": rule.name,
            "category": rule.category,
            "severity": rule.severity,
            "confidence": rule.confidence,
            "lifecycle": rule.lifecycle,
            "frameworks": rule.frameworks,
            "description": rule.description,
            "rationale": rule.rationale,
            "remediation": rule.remediation,
            "limitations": rule.limitations,
        }))
        .unwrap_or_else(|_| "{}".to_owned()),
        OutputFormat::Sarif
        | OutputFormat::Concise
        | OutputFormat::Github
        | OutputFormat::Gitlab => String::new(),
        OutputFormat::Text => {
            let mut out = String::new();
            let _ = std::fmt::Write::write_fmt(
                &mut out,
                format_args!(
                    "id: {}\nname: {}\ncategory: {}\nseverity: {}\nconfidence: {}\n\
                     lifecycle: {}\nframeworks: {}\n\ndescription: {}\n\nrationale: {}\n\n\
                     remediation: {}\n\nlimitations: {}\n",
                    rule.id,
                    rule.name,
                    rule.category,
                    rule.severity,
                    rule.confidence,
                    rule.lifecycle,
                    rule.frameworks.join(", "),
                    rule.description,
                    rule.rationale,
                    rule.remediation,
                    rule.limitations,
                ),
            );
            out
        }
    }
}

/// Renders the inventory as JSON; the text format humanizes the same
/// structure section by section.
#[must_use]
pub fn inventory_report(format: crate::cli::InventoryFormat, inventory: &Inventory) -> String {
    let value = json!(inventory);
    match format {
        crate::cli::InventoryFormat::Json => {
            serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_owned())
        }
        crate::cli::InventoryFormat::Text => {
            let mut out = String::new();
            let mut push = |header: &str, entries: &[Value]| {
                let _ = std::fmt::Write::write_fmt(&mut out, format_args!("{header}\n"));
                if entries.is_empty() {
                    let _ = std::fmt::Write::write_fmt(&mut out, format_args!("  (none)\n"));
                }
                for entry in entries {
                    let _ = std::fmt::Write::write_fmt(
                        &mut out,
                        format_args!("  {}\n", compact(entry)),
                    );
                }
            };
            push(
                "packages:",
                &value["packages"].as_array().cloned().unwrap_or_default(),
            );
            push(
                "sources:",
                &value["sources"].as_array().cloned().unwrap_or_default(),
            );
            push(
                "agents:",
                &value["agents"].as_array().cloned().unwrap_or_default(),
            );
            push(
                "tools:",
                &value["tools"].as_array().cloned().unwrap_or_default(),
            );
            push(
                "model invocations:",
                &value["model_invocations"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default(),
            );
            push(
                "mcp servers:",
                &value["mcp_servers"].as_array().cloned().unwrap_or_default(),
            );
            push(
                "guardrails:",
                &value["guardrails"].as_array().cloned().unwrap_or_default(),
            );
            push(
                "coverage:",
                &value["coverage"].as_array().cloned().unwrap_or_default(),
            );
            push(
                "facts:",
                &value["facts"].as_array().cloned().unwrap_or_default(),
            );
            out
        }
    }
}

/// One-line rendering of a JSON value.
fn compact(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Null => "-".to_owned(),
        other => serde_json::to_string(other).unwrap_or_else(|_| "{}".to_owned()),
    }
}

/// The JSON report document.
#[must_use]
pub fn json_report(report: &Report) -> Value {
    json!({
        "schema_version": 1,
        "tool": {
            "name": "canarylint",
            "version": TOOL_VERSION,
        },
        "findings": report.findings.iter().map(finding_json).collect::<Vec<_>>(),
        "errors": report.errors.iter().map(|error| json!({
            "path": error.path,
            "line": error.line,
            "column": error.column,
            "message": error.message,
        })).collect::<Vec<_>>(),
        "coverage": report.coverage.iter().map(|entry| json!({
            "path": entry.path,
            "line": entry.line,
            "column": entry.column,
            "framework": entry.framework,
            "message": entry.message,
        })).collect::<Vec<_>>(),
        "summary": {
            "files_scanned": report.files_scanned,
            "files_with_errors": report.files_with_errors,
            "findings": report.findings.len(),
            "suppressed": report.suppressed,
        },
    })
}

/// One finding as a JSON value, matching the documented schema.
#[must_use]
pub fn finding_json(finding: &RenderedFinding) -> Value {
    json!({
        "rule_id": finding.rule_id,
        "title": finding.title,
        "severity": finding.severity,
        "confidence": finding.confidence,
        "lifecycle": finding.lifecycle,
        "path": finding.path,
        "start": {"line": finding.start.line, "column": finding.start.column},
        "end": {"line": finding.end.line, "column": finding.end.column},
        "message": finding.message,
        "evidence": finding.evidence.iter().map(|item| json!({
            "kind": item.kind,
            "path": item.path,
            "line": item.line,
            "column": item.column,
            "message": item.message,
        })).collect::<Vec<_>>(),
        "remediation": finding.remediation,
        "fingerprint": finding.fingerprint,
    })
}

/// The SARIF 2.1.0 document.
///
/// The rules table lists every rule that can run; results carry the
/// findings, one per unsuppressed diagnostic.
#[must_use]
pub fn sarif_report(report: &Report, rules: &[RuleLine]) -> Value {
    json!({
        "$schema": "https://raw.githubusercontent.com/oasis-tcs/sarif-spec/master/Schemata/sarif-schema-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": {
                "driver": {
                    "name": "canarylint",
                    "version": TOOL_VERSION,
                    "informationUri": env!("CARGO_PKG_REPOSITORY"),
                    "rules": rules.iter().map(|rule| {
                        json!({
                            "id": rule.id,
                            "name": rule.name,
                            "shortDescription": {"text": rule.name},
                            "fullDescription": {"text": rule.description},
                            "help": sarif_help(rule),
                            "properties": {
                                "tags": ["security"],
                                "security-severity": security_severity(&rule.severity),
                            },
                            "defaultConfiguration": {"level": sarif_level(&rule.severity)},
                        })
                    }).collect::<Vec<_>>(),
                },
            },
            "results": report.findings.iter().map(|finding| {
                json!({
                    "ruleId": finding.rule_id,
                    "message": {"text": finding.message},
                    "level": sarif_level_label(finding.severity),
                    "locations": [{
                        "physicalLocation": {
                            "artifactLocation": {
                                "uri": finding.path,
                            },
                            "region": {
                                "startLine": finding.start.line,
                                "startColumn": finding.start.column,
                                "endLine": finding.end.line,
                                "endColumn": finding.end.column,
                            },
                        },
                    }],
                    "partialFingerprints": {
                        "canarylint Finding v1": finding.fingerprint,
                    },
                })
            }).collect::<Vec<_>>(),
        }],
    })
}

/// SARIF `help` for a rule: GitHub Code Scanning shows the markdown.
fn sarif_help(rule: &RuleLine) -> Value {
    let sections = [
        ("Why it matters", &rule.rationale),
        ("How to fix it", &rule.remediation),
        ("Limitations", &rule.limitations),
    ];
    let mut text = rule.description.to_string();
    let mut markdown = rule.description.to_string();
    for (title, body) in sections {
        if body.is_empty() {
            continue;
        }
        text.push_str(&format!("\n\n{title}: {body}"));
        markdown.push_str(&format!("\n\n## {title}\n\n{body}"));
    }
    json!({"text": text, "markdown": markdown})
}

/// CVSS-like score GitHub Code Scanning maps to Critical/High/Medium/Low.
fn security_severity(severity: &str) -> &'static str {
    match severity {
        "critical" => "9.5",
        "high" => "8.0",
        "medium" => "5.5",
        _ => "3.0",
    }
}

/// SARIF result level for a finding severity.
fn sarif_level_label(severity: Severity) -> &'static str {
    sarif_level(severity.as_str())
}

/// SARIF rule level from a severity label.
fn sarif_level(severity: &str) -> &'static str {
    match severity {
        "critical" | "high" => "error",
        "medium" => "warning",
        _ => "note",
    }
}

/// One finding rendered in the text format:
/// `path:line:col: rule_id [severity/confidence, lifecycle] title`.
#[must_use]
pub fn text_finding(finding: &RenderedFinding) -> String {
    let mut out = String::new();
    let _ = std::fmt::Write::write_fmt(
        &mut out,
        format_args!(
            "{}:{}:{}: {} [{}/{}, {}] {}\n",
            finding.path,
            finding.start.line,
            finding.start.column,
            finding.rule_id,
            finding.severity.as_str(),
            finding.confidence.as_str(),
            finding.lifecycle.as_str(),
            finding.title,
        ),
    );
    let _ = std::fmt::Write::write_fmt(&mut out, format_args!("{}\n", finding.message));
    for item in &finding.evidence {
        let _ = std::fmt::Write::write_fmt(
            &mut out,
            format_args!(
                "    {}:{}:{}: [{}] {}\n",
                item.path, item.line, item.column, item.kind, item.message,
            ),
        );
    }
    let _ = std::fmt::Write::write_fmt(
        &mut out,
        format_args!("    remediation: {}\n", finding.remediation),
    );
    out
}

/// Renders the whole scan in the text format: findings first, then
/// operational errors, then coverage notes that have a position.
#[must_use]
pub fn text_report(report: &Report) -> String {
    let mut out = String::new();
    for finding in &report.findings {
        out.push_str(&text_finding(finding));
    }
    for error in &report.errors {
        let _ = std::fmt::Write::write_fmt(
            &mut out,
            format_args!(
                "{}:{}:{}: error: {}\n",
                error.path, error.line, error.column, error.message,
            ),
        );
    }
    for note in &report.coverage {
        if note.path.is_empty() {
            continue;
        }
        let _ = std::fmt::Write::write_fmt(
            &mut out,
            format_args!("note: {}:{} {}\n", note.path, note.line, note.message),
        );
    }
    out
}

/// Writes a report value to a sink as pretty JSON.
///
/// # Errors
///
/// Returns an error when the sink cannot be opened or written.
pub fn write_json(value: &Value, sink: &Sink) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|err| err.to_string())?;
    let mut writer = sink.writer()?;
    writer
        .write_all(text.as_bytes())
        .and_then(|()| writer.write_all(b"\n"))
        .and_then(|()| writer.flush())
        .map_err(|err| format!("cannot write report: {err}"))
}

/// Writes raw text to a sink.
///
/// # Errors
///
/// Returns an error when the sink cannot be opened or written.
pub fn write_text(text: &str, sink: &Sink) -> Result<(), String> {
    let mut writer = sink.writer()?;
    writer
        .write_all(text.as_bytes())
        .and_then(|()| writer.flush())
        .map_err(|err| format!("cannot write report: {err}"))
}

/// Reports operational errors on stderr.
pub fn report_errors(errors: &[OperationalError]) {
    let stderr = std::io::stderr();
    let mut handle = stderr.lock();
    for error in errors {
        let _ = writeln!(
            handle,
            "{}:{}:{}: error: {}",
            error.path, error.line, error.column, error.message,
        );
    }
}

/// Summarizes a finished scan on stderr when the report goes to stdout.
pub fn report_summary(report: &Report) {
    let stderr = std::io::stderr();
    let mut handle = stderr.lock();
    let _ = writeln!(
        handle,
        "scanned {} files ({} with errors), {} findings",
        report.files_scanned,
        report.files_with_errors,
        report.findings.len(),
    );
}

/// Paths are printed relative to the scan root when inside it; this helper
/// relativizes `path` against `root` and never walks above the root.
#[must_use]
pub fn relative_to(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .map(|rel| rel.display().to_string())
        .unwrap_or_else(|_err| path.display().to_string())
}

/// One line per finding, `path:line:col: CODE message`, then the operational errors.
#[must_use]
pub fn concise_report(report: &Report) -> String {
    let mut out = String::new();
    for finding in &report.findings {
        out.push_str(&format!(
            "{}:{}:{}: {} {}\n",
            finding.path,
            finding.start.line,
            finding.start.column,
            finding.rule_id,
            finding.message
        ));
    }
    for error in &report.errors {
        out.push_str(&format!(
            "{}:{}:{}: error: {}\n",
            error.path, error.line, error.column, error.message
        ));
    }
    out
}

/// Escapes a GitHub Actions workflow command value (`property` also escapes `:` and `,`).
fn github_escape(text: &str, property: bool) -> String {
    let mut out = text
        .replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A");
    if property {
        out = out.replace(':', "%3A").replace(',', "%2C");
    }
    out
}

/// GitHub Actions annotations: one `::error` command per finding.
#[must_use]
pub fn github_report(report: &Report) -> String {
    let mut out = String::new();
    for f in &report.findings {
        out.push_str(&format!(
            "::error title=canarylint ({}),file={},line={},col={},endLine={},endColumn={}::{}\n",
            github_escape(&f.rule_id, true),
            github_escape(&f.path, true),
            f.start.line,
            f.start.column,
            f.end.line,
            f.end.column,
            github_escape(
                &format!(
                    "{}:{}:{}: {} {}",
                    f.path, f.start.line, f.start.column, f.rule_id, f.message
                ),
                false
            ),
        ));
    }
    out
}

/// GitLab Code Quality report: a JSON array of issues.
#[must_use]
pub fn gitlab_report(report: &Report) -> Value {
    Value::Array(
        report
            .findings
            .iter()
            .map(|f| {
                let severity = match f.severity {
                    Severity::Low => "minor",
                    Severity::Medium => "major",
                    Severity::High => "critical",
                    Severity::Critical => "blocker",
                };
                json!({
                    "description": f.message,
                    "check_name": f.rule_id,
                    "fingerprint": f.fingerprint,
                    "severity": severity,
                    "location": {
                        "path": f.path,
                        "positions": {
                            "begin": {"line": f.start.line, "column": f.start.column},
                            "end": {"line": f.end.line, "column": f.end.column},
                        },
                    },
                })
            })
            .collect(),
    )
}

/// Findings per rule, most frequent first then by id: `(rule_id, title, count)`.
#[must_use]
pub fn statistics(report: &Report) -> Vec<(String, String, usize)> {
    let mut rows: Vec<(String, String, usize)> = Vec::new();
    for f in &report.findings {
        match rows.iter_mut().find(|row| row.0 == f.rule_id) {
            Some(row) => row.2 += 1,
            None => rows.push((f.rule_id.clone(), f.title.clone(), 1)),
        }
    }
    rows.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    rows
}

/// The `--statistics` output: JSON for the machine formats, text otherwise.
#[must_use]
pub fn statistics_report(report: &Report, json_output: bool) -> String {
    let rows = statistics(report);
    if json_output {
        let value = Value::Array(
            rows.iter()
                .map(|(code, name, count)| json!({"code": code, "name": name, "count": count}))
                .collect(),
        );
        return format!(
            "{}\n",
            serde_json::to_string_pretty(&value).unwrap_or_default()
        );
    }
    let mut out = String::new();
    for (code, name, count) in rows {
        out.push_str(&format!("{count:<6} {code}  {name}\n"));
    }
    out
}

#[cfg(test)]
mod ruff_style_tests {
    use super::{github_escape, statistics};
    use crate::scan::Report;

    #[test]
    fn github_escapes_workflow_command_values() {
        assert_eq!(github_escape("a%b\nc", false), "a%25b%0Ac");
        assert_eq!(github_escape("a:b,c", true), "a%3Ab%2Cc");
        assert_eq!(github_escape("a:b,c", false), "a:b,c");
    }

    #[test]
    fn statistics_of_an_empty_report_is_empty() {
        let report = Report {
            findings: Vec::new(),
            errors: Vec::new(),
            coverage: Vec::new(),
            files_scanned: 1,
            files_with_errors: 0,
            suppressed: 0,
        };
        assert!(statistics(&report).is_empty());
    }
}
