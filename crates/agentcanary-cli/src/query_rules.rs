//! Custom rules in the query format (`docs/development/custom-rules-query.md`).
//!
//! A query rule holds a boolean expression over the lists of the analysis
//! model: `flows`, `tools`, `invocations`, `servers`, `guardrails`, `facts`,
//! `agents` and `calls`. The scanner evaluates every rule once per scan;
//! each element that makes an enclosing `any` quantifier true produces one
//! finding at that element's position.
//!
//! The query language cannot read file text: it sees only the model the
//! adapters computed, so a query cannot leak a credential literal.

use agentcanary_core::diagnostic::{Confidence, Lifecycle, Severity};
use agentcanary_core::graph::AnalysisGraph;
use agentcanary_core::ir::{Fact, LimitValue, LoopBound, Model};
use agentcanary_core::model::{SourceId, Span};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};
use serde_yaml::Value as Yaml;

use crate::custom_rules::custom_metadata;
use crate::position::{Position, source_path, source_text};

// ---------- Loading ----------

/// Loads every query rule (an entry with a `where` field) from one rules
/// file. Entries carrying `match` belong to the pattern format and are
/// skipped; an entry with neither is a configuration error.
///
/// # Errors
///
/// A configuration error naming the file, the rule and the field: the
/// document is not a YAML mapping with a `rules` list, a required field is
/// missing, an identifier is invalid or reserved, the severity is unknown, a
/// message placeholder the query cannot fill is used, or the expression does
/// not parse or names a list, quantifier or field the model does not have.
pub fn load_query_rules(text: &str, file_name: &str) -> Result<Vec<QueryRule>, String> {
    let document: Yaml = serde_yaml::from_str(text)
        .map_err(|error| format!("{file_name}: the rule file is not valid YAML: {error}"))?;
    let Some(rules) = document.get("rules") else {
        return Err(format!(
            "{file_name}: field `rules`: the rule file has no `rules` list"
        ));
    };
    let Some(rules) = rules.as_sequence() else {
        return Err(format!(
            "{file_name}: field `rules`: the field `rules` must be a list"
        ));
    };
    let mut out = Vec::new();
    for (index, entry) in rules.iter().enumerate() {
        let id = entry.get("id").and_then(Yaml::as_str).unwrap_or("");
        match (
            entry.get("where").and_then(Yaml::as_str),
            entry.get("match"),
        ) {
            (None, None) if entry.get("cypher").is_some() => {}
            (None, None) => {
                return Err(config_error(
                    file_name,
                    id,
                    "where",
                    "the rule must have either `match` or `where`",
                ));
            }
            (None, Some(_)) => {}
            (Some(where_text), _) => {
                out.push(parse_rule(index, entry, where_text, file_name)?);
            }
        }
    }
    Ok(out)
}

/// Validates and parses one rule entry into a [`QueryRule`].
fn parse_rule(
    index: usize,
    entry: &Yaml,
    where_text: &str,
    file_name: &str,
) -> Result<QueryRule, String> {
    let id = required_string(entry, "id", file_name, &format!("rule {}", index + 1))?;
    if !valid_rule_id(&id) {
        return Err(config_error(
            file_name,
            &id,
            "id",
            "the identifier must start with a letter and contain only capital letters, digits and underscores",
        ));
    }
    if id.starts_with("AGL") {
        return Err(config_error(
            file_name,
            &id,
            "id",
            "`AGL` is reserved for built-in rules",
        ));
    }
    let name = required_string(entry, "name", file_name, &id)?;
    let message = required_string(entry, "message", file_name, &id)?;
    let severity = match entry.get("severity").and_then(Yaml::as_str) {
        None => Severity::Medium,
        Some(label) => Severity::parse(label).ok_or_else(|| {
            config_error(
                file_name,
                &id,
                "severity",
                &format!("`{label}` is not one of low, medium, high, critical"),
            )
        })?,
    };
    let confidence = match entry.get("confidence") {
        None | Some(Yaml::Null) => Confidence::Medium,
        Some(Yaml::String(label)) => Confidence::parse(label).ok_or_else(|| {
            config_error(file_name, &id, "confidence", "must be low, medium, or high")
        })?,
        Some(_) => {
            return Err(config_error(
                file_name,
                &id,
                "confidence",
                "must be low, medium, or high",
            ));
        }
    };
    let enabled = match entry.get("enabled") {
        None | Some(Yaml::Null) => true,
        Some(Yaml::Bool(enabled)) => *enabled,
        Some(_) => {
            return Err(config_error(
                file_name,
                &id,
                "enabled",
                "must be true or false",
            ));
        }
    };
    let where_expr =
        parse_where(where_text).map_err(|error| config_error(file_name, &id, "where", &error))?;
    let lists = query_lists(&where_expr);
    if lists.is_empty() {
        return Err(config_error(
            file_name,
            &id,
            "where",
            "the expression must quantify over one of the model's lists",
        ));
    }
    for comparison in comparisons(&where_expr) {
        check_path(&comparison.0, &comparison.1)
            .map_err(|error| config_error(file_name, &id, "where", &error))?;
    }
    validate_message(&message, &lists)
        .map_err(|error| config_error(file_name, &id, "message", &error))?;
    let remediation = entry
        .get("remediation")
        .and_then(Yaml::as_str)
        .unwrap_or_default()
        .to_owned();
    // A disabled query rule stays listed as stable and simply reports nothing.
    let meta = custom_metadata(
        &id,
        &name,
        "Custom query rule",
        severity,
        confidence,
        Lifecycle::Stable,
        &remediation,
    );
    Ok(QueryRule {
        meta,
        id,
        name,
        severity,
        confidence,
        enabled,
        message,
        remediation,
        path_prefix: entry
            .get("path-prefix")
            .and_then(Yaml::as_str)
            .filter(|prefix| !prefix.is_empty())
            .map(str::to_owned),
        where_expr,
        lists,
    })
}

/// A required string field of one rule entry.
fn required_string(
    entry: &Yaml,
    field: &str,
    file_name: &str,
    rule: &str,
) -> Result<String, String> {
    let value = entry.get(field).and_then(Yaml::as_str).unwrap_or("");
    if value.trim().is_empty() {
        return Err(config_error(
            file_name,
            rule,
            field,
            "the field is required",
        ));
    }
    Ok(value.to_owned())
}

/// Formats a configuration error with file, rule and field.
fn config_error(file_name: &str, rule: &str, field: &str, problem: &str) -> String {
    format!("{file_name}: rule {rule:?}: field {field:?}: {problem}")
}

/// A built query rule: finding text and its expression tree.
#[derive(Clone, Debug)]
pub struct QueryRule {
    /// The rule's listing metadata, owned.
    pub meta: RuleMetadata,
    pub id: String,
    pub name: String,
    pub severity: Severity,
    pub confidence: Confidence,
    pub enabled: bool,
    pub message: String,
    pub remediation: String,
    pub path_prefix: Option<String>,
    where_expr: Expr,
    /// The lists the expression quantifies over.
    pub lists: Vec<QueryList>,
}

// ---------- Expression language ----------

/// A literal on the right-hand side of a comparison.
#[derive(Clone, Debug, PartialEq)]
enum Literal {
    Str(String),
    Num(f64),
    Bool(bool),
}

/// A comparison operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BinOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Contains,
}

/// One of the model's lists a query can quantify over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryList {
    Flows,
    Tools,
    Invocations,
    Servers,
    Guardrails,
    Facts,
    Agents,
    Calls,
}

impl QueryList {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "flows" => Self::Flows,
            "tools" => Self::Tools,
            "invocations" => Self::Invocations,
            "servers" => Self::Servers,
            "guardrails" => Self::Guardrails,
            "facts" => Self::Facts,
            "agents" => Self::Agents,
            "calls" => Self::Calls,
            _ => return None,
        })
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Flows => "flows",
            Self::Tools => "tools",
            Self::Invocations => "invocations",
            Self::Servers => "servers",
            Self::Guardrails => "guardrails",
            Self::Facts => "facts",
            Self::Agents => "agents",
            Self::Calls => "calls",
        }
    }

    const fn element(self) -> ElementKind {
        match self {
            Self::Flows => ElementKind::Flow,
            Self::Tools => ElementKind::Tool,
            Self::Invocations => ElementKind::Invocation,
            Self::Servers => ElementKind::Server,
            Self::Guardrails => ElementKind::Guardrail,
            Self::Facts => ElementKind::Fact,
            Self::Agents => ElementKind::Agent,
            Self::Calls => ElementKind::Call,
        }
    }
}

/// A quantifier over a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Quant {
    Any,
    All,
    None,
    Count,
}

impl Quant {
    fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "any" => Self::Any,
            "all" => Self::All,
            "none" => Self::None,
            "count" => Self::Count,
            _ => return None,
        })
    }
}

/// The kind of element a quantifier walks, mirroring [`QueryList`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ElementKind {
    Flow,
    Tool,
    Invocation,
    Server,
    Guardrail,
    Fact,
    Agent,
    Argument,
    Call,
}

impl ElementKind {
    const fn name(self) -> &'static str {
        match self {
            Self::Flow => "a flow",
            Self::Tool => "a tool",
            Self::Invocation => "a model invocation",
            Self::Server => "an MCP server",
            Self::Guardrail => "a guardrail",
            Self::Fact => "a fact",
            Self::Agent => "an agent",
            Self::Argument => "a call argument",
            Self::Call => "a call",
        }
    }

    const fn fields(self) -> &'static str {
        match self {
            Self::Flow => "origin, kind, sink, source, start, end",
            Self::Tool => "framework, name, destructive, approved, parameters",
            Self::Invocation => "framework, provider, in_loop, limit",
            Self::Server => "framework, transport, executable",
            Self::Guardrail => "framework",
            Self::Fact => "kind, detail",
            Self::Agent => "framework, name",
            Self::Argument => "origin",
            Self::Call => "path, sink, arguments",
        }
    }
}

/// The outcome of resolving one field segment during validation.
enum FieldStep {
    /// The segment selects a comparable value.
    Value,
    /// The segment selects a nested element list, here `calls.arguments`.
    Element(ElementKind),
    /// The segment is not a field of the element.
    Unknown,
}

/// Resolves one field segment against one element kind. The only field
/// selecting a nested element is `calls.arguments`.
fn next_field(element: ElementKind, segment: &str) -> FieldStep {
    match (element, segment) {
        (ElementKind::Flow, "origin" | "kind" | "sink" | "source" | "start" | "end")
        | (ElementKind::Tool, "framework" | "name" | "destructive" | "approved" | "parameters")
        | (ElementKind::Invocation, "framework" | "provider" | "in_loop" | "limit")
        | (ElementKind::Server, "framework" | "transport" | "executable")
        | (ElementKind::Guardrail, "framework")
        | (ElementKind::Fact, "kind" | "detail")
        | (ElementKind::Agent, "framework" | "name")
        | (ElementKind::Call, "path" | "sink") => FieldStep::Value,
        (ElementKind::Call, "arguments") => FieldStep::Element(ElementKind::Argument),
        _ => FieldStep::Unknown,
    }
}

/// A boolean expression over the model's lists.
#[derive(Clone, Debug, PartialEq)]
enum Expr {
    True,
    False,
    /// `list.quant(var, cond)`.
    Quant {
        list: QueryList,
        quant: Quant,
        var: String,
        cond: Box<Expr>,
    },
    /// `path op literal`.
    Cmp {
        op: BinOp,
        path: String,
        literal: Literal,
    },
    And {
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Or {
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Not(Box<Expr>),
}

/// The lists an expression quantifies over, first-occurrence order.
fn query_lists(expr: &Expr) -> Vec<QueryList> {
    let mut out = Vec::new();
    collect_lists(expr, &mut out);
    out
}

fn collect_lists(expr: &Expr, out: &mut Vec<QueryList>) {
    match expr {
        Expr::True | Expr::False | Expr::Cmp { .. } => {}
        Expr::And { left, right } | Expr::Or { left, right } => {
            collect_lists(left, out);
            collect_lists(right, out);
        }
        Expr::Not(inner) => collect_lists(inner, out),
        Expr::Quant { list, cond, .. } => {
            if !out.contains(list) {
                out.push(*list);
            }
            collect_lists(cond, out);
        }
    }
}

/// Every comparison in an expression as `(path, innermost enclosing list)`,
/// in source order.
fn comparisons(expr: &Expr) -> Vec<(String, QueryList)> {
    let mut out = Vec::new();
    collect_comparisons(expr, &mut out, None);
    out
}

fn collect_comparisons(
    expr: &Expr,
    out: &mut Vec<(String, QueryList)>,
    innermost: Option<QueryList>,
) {
    match expr {
        Expr::True | Expr::False => {}
        Expr::Cmp { path, .. } => {
            out.push((path.clone(), innermost.unwrap_or(QueryList::Flows)));
        }
        Expr::And { left, right } | Expr::Or { left, right } => {
            collect_comparisons(left, out, innermost);
            collect_comparisons(right, out, innermost);
        }
        Expr::Not(inner) => collect_comparisons(inner, out, innermost),
        Expr::Quant { list, cond, .. } => {
            collect_comparisons(cond, out, Some(*list));
        }
    }
}

// ---------- Parsing ----------

/// A token of the expression language.
#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Ident(String),
    Str(String),
    Num(f64),
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    LParen,
    RParen,
    Comma,
    Dot,
}

/// Parses a whole `where` expression into an [`Expr`].
///
/// # Errors
///
/// The first syntax problem in the text.
fn parse_where(text: &str) -> Result<Expr, String> {
    let toks = tokenize(text)?;
    if toks.is_empty() {
        return Err("the expression is empty".to_owned());
    }
    let mut parser = Parser {
        toks: &toks,
        pos: 0,
    };
    let expr = parse_or(&mut parser)?;
    if let Some(tok) = parser.peek() {
        return Err(format!("unexpected trailing token {tok:?}"));
    }
    Ok(expr)
}

/// `or`, lowest precedence.
fn parse_or(parser: &mut Parser<'_>) -> Result<Expr, String> {
    let mut left = parse_and(parser)?;
    while let Some(Tok::Ident(word)) = parser.peek() {
        if word == "or" {
            parser.bump();
            let right = parse_and(parser)?;
            left = Expr::Or {
                left: Box::new(left),
                right: Box::new(right),
            };
        } else {
            break;
        }
    }
    Ok(left)
}

/// `and`.
fn parse_and(parser: &mut Parser<'_>) -> Result<Expr, String> {
    let mut left = parse_factor(parser)?;
    while let Some(Tok::Ident(word)) = parser.peek() {
        if word == "and" {
            parser.bump();
            let right = parse_factor(parser)?;
            left = Expr::And {
                left: Box::new(left),
                right: Box::new(right),
            };
        } else {
            break;
        }
    }
    Ok(left)
}

/// `not`, `true`, `false`, quantifiers, parenthesized expressions and
/// comparisons.
fn parse_factor(parser: &mut Parser<'_>) -> Result<Expr, String> {
    match parser.peek().cloned() {
        Some(Tok::Ident(word)) if word == "not" => {
            parser.bump();
            let inner = parse_factor(parser)?;
            Ok(Expr::Not(Box::new(inner)))
        }
        Some(Tok::Ident(word)) if word == "true" => {
            parser.bump();
            Ok(Expr::True)
        }
        Some(Tok::Ident(word)) if word == "false" => {
            parser.bump();
            Ok(Expr::False)
        }
        _ => parse_atom(parser),
    }
}

/// One atom: a parenthesized expression, a quantifier call, or a
/// comparison over a field path.
fn parse_atom(parser: &mut Parser<'_>) -> Result<Expr, String> {
    if parser.peek() == Some(&Tok::LParen) {
        parser.bump();
        let inner = parse_or(parser)?;
        parser.expect("')'", &Tok::RParen)?;
        return Ok(inner);
    }
    let Some(Tok::Ident(head)) = parser.peek().cloned() else {
        return Err(format!(
            "expected a list name, a field or '(', got {:?}",
            parser.peek().cloned().map(tok_describe)
        ));
    };
    parser.bump();
    // `list.quant(...)`: a list name, a dot, a quantifier word.
    if QueryList::parse(&head).is_some() && parser.peek() == Some(&Tok::Dot) {
        parser.bump();
        let Some(Tok::Ident(quant_word)) = parser.peek().cloned() else {
            return Err(format!(
                "expected `any`, `all`, `none` or `count` after `{head}.`"
            ));
        };
        parser.bump();
        let Some(list) = QueryList::parse(&head) else {
            return Err(format!("`{head}` is not one of the model's lists"));
        };
        let Some(quant) = Quant::parse(&quant_word) else {
            return Err(format!(
                "`{quant_word}` is not one of any, all, none, count"
            ));
        };
        return parse_quant_body(parser, list, quant);
    }
    // A comparison over a possibly dotted field path.
    let mut path = head;
    while parser.peek() == Some(&Tok::Dot) {
        parser.bump();
        let Some(Tok::Ident(segment)) = parser.peek().cloned() else {
            return Err(format!("expected a field name after `{path}.`"));
        };
        parser.bump();
        path.push('.');
        path.push_str(&segment);
    }
    parse_comparison(parser, path)
}

/// Parses `(var, cond)` after `list.quant`.
fn parse_quant_body(
    parser: &mut Parser<'_>,
    list: QueryList,
    quant: Quant,
) -> Result<Expr, String> {
    parser.expect("'('", &Tok::LParen)?;
    let Some(Tok::Ident(var)) = parser.peek().cloned() else {
        return Err(format!(
            "expected a variable name in {}.{}",
            list.name(),
            quant_word(quant)
        ));
    };
    parser.bump();
    parser.expect("','", &Tok::Comma)?;
    let cond = parse_or(parser)?;
    parser.expect("')'", &Tok::RParen)?;
    Ok(Expr::Quant {
        list,
        quant,
        var,
        cond: Box::new(cond),
    })
}

fn parse_comparison(parser: &mut Parser<'_>, path: String) -> Result<Expr, String> {
    let op = match parser.peek().cloned() {
        Some(Tok::Eq) => BinOp::Eq,
        Some(Tok::Ne) => BinOp::Ne,
        Some(Tok::Lt) => BinOp::Lt,
        Some(Tok::Le) => BinOp::Le,
        Some(Tok::Gt) => BinOp::Gt,
        Some(Tok::Ge) => BinOp::Ge,
        Some(Tok::Ident(word)) if word == "contains" => BinOp::Contains,
        _ => {
            return Err(format!(
                "expected a comparison operator after `{path}` ({})",
                "one of ==, !=, <, <=, >, >=, contains"
            ));
        }
    };
    parser.bump();
    let literal = match parser.bump() {
        Some(Tok::Str(value)) => Literal::Str(value),
        Some(Tok::Num(value)) => Literal::Num(value),
        Some(Tok::Ident(word)) if word == "true" => Literal::Bool(true),
        Some(Tok::Ident(word)) if word == "false" => Literal::Bool(false),
        other => {
            return Err(format!(
                "expected a string, a number or `true`/`false` after `{path}` {}, got {}",
                op_symbol(op),
                other.map_or_else(|| "the end of the expression".to_owned(), tok_describe),
            ));
        }
    };
    Ok(Expr::Cmp { op, path, literal })
}

const fn op_symbol(op: BinOp) -> &'static str {
    match op {
        BinOp::Eq => "==",
        BinOp::Ne => "!=",
        BinOp::Lt => "<",
        BinOp::Le => "<=",
        BinOp::Gt => ">",
        BinOp::Ge => ">=",
        BinOp::Contains => "contains",
    }
}

const fn quant_word(quant: Quant) -> &'static str {
    match quant {
        Quant::Any => "any",
        Quant::All => "all",
        Quant::None => "none",
        Quant::Count => "count",
    }
}

fn tok_describe(tok: Tok) -> String {
    match tok {
        Tok::Ident(word) => format!("`{word}`"),
        Tok::Str(value) => format!("the string {value:?}"),
        Tok::Num(value) => format!("the number {value}"),
        Tok::Eq => "`==`".to_owned(),
        Tok::Ne => "`!=`".to_owned(),
        Tok::Lt => "`<`".to_owned(),
        Tok::Le => "`<=`".to_owned(),
        Tok::Gt => "`>`".to_owned(),
        Tok::Ge => "`>=`".to_owned(),
        Tok::LParen => "`(`".to_owned(),
        Tok::RParen => "`)`".to_owned(),
        Tok::Comma => "`,`".to_owned(),
        Tok::Dot => "`.`".to_owned(),
    }
}

/// A cursor over tokens.
struct Parser<'a> {
    toks: &'a [Tok],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn bump(&mut self) -> Option<Tok> {
        let tok = self.toks.get(self.pos).cloned();
        if tok.is_some() {
            self.pos += 1;
        }
        tok
    }

    fn expect(&mut self, what: &str, wanted: &Tok) -> Result<(), String> {
        if self.peek() == Some(wanted) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!(
                "expected {what}, got {}",
                self.peek()
                    .cloned()
                    .map_or_else(|| "the end of the expression".to_owned(), tok_describe)
            ))
        }
    }
}

/// Splits a `where` expression into tokens.
fn tokenize(text: &str) -> Result<Vec<Tok>, String> {
    let mut toks = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        match byte {
            b' ' | b'\t' | b'\n' | b'\r' => i += 1,
            b'(' => {
                toks.push(Tok::LParen);
                i += 1;
            }
            b')' => {
                toks.push(Tok::RParen);
                i += 1;
            }
            b',' => {
                toks.push(Tok::Comma);
                i += 1;
            }
            b'.' => {
                toks.push(Tok::Dot);
                i += 1;
            }
            b'"' | b'\'' => {
                let (string, next) = read_string(text, i)?;
                toks.push(Tok::Str(string));
                i = next;
            }
            b'0'..=b'9' => i = push_number(text, i, &mut toks)?,
            b'=' => {
                if bytes.get(i + 1) == Some(&b'=') {
                    toks.push(Tok::Eq);
                    i += 2;
                } else {
                    return Err("expected `==` (a single `=` is not a comparison)".to_owned());
                }
            }
            b'!' => {
                if bytes.get(i + 1) == Some(&b'=') {
                    toks.push(Tok::Ne);
                    i += 2;
                } else {
                    return Err(
                        "`!` must be followed by `=` (negation is written `not`)".to_owned()
                    );
                }
            }
            b'<' => {
                if bytes.get(i + 1) == Some(&b'=') {
                    toks.push(Tok::Le);
                    i += 2;
                } else {
                    toks.push(Tok::Lt);
                    i += 1;
                }
            }
            b'>' => {
                if bytes.get(i + 1) == Some(&b'=') {
                    toks.push(Tok::Ge);
                    i += 2;
                } else {
                    toks.push(Tok::Gt);
                    i += 1;
                }
            }
            _ if byte.is_ascii_alphabetic() || byte == b'_' => {
                let start = i;
                while i < bytes.len()
                    && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'-')
                {
                    i += 1;
                }
                toks.push(Tok::Ident(text[start..i].to_owned()));
            }
            _ => {
                return Err(format!(
                    "the character {:?} at offset {i} does not appear in the expression language",
                    char_at(text, i)
                ));
            }
        }
    }
    Ok(toks)
}

/// The character starting at byte `i`, for error messages.
fn char_at(text: &str, i: usize) -> String {
    text[i..]
        .chars()
        .next()
        .map_or_else(|| format!("byte {i}"), |c| c.escape_default().to_string())
}

/// Reads a quoted string starting at `start`; `start` is a quote byte.
/// Returns the content and the offset after the closing quote.
fn read_string(text: &str, start: usize) -> Result<(String, usize), String> {
    let quote = text.as_bytes()[start];
    let bytes = text.as_bytes();
    let mut out = String::new();
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                let Some(&next) = bytes.get(i + 1) else {
                    return Err("a string ends with a dangling backslash".to_owned());
                };
                match next {
                    b'n' => out.push('\n'),
                    b't' => out.push('\t'),
                    b'r' => out.push('\r'),
                    b'\\' | b'"' | b'\'' => out.push(next as char),
                    _ => {
                        return Err(format!(
                            "the string escape `\\{}` is not one of \\n, \\t, \\r, \\\\, \\\" or \\''",
                            next as char
                        ));
                    }
                }
                i += 2;
            }
            byte if byte == quote => return Ok((out, i + 1)),
            _ => {
                let c = text[i..].chars().next().unwrap_or('\u{fffd}');
                out.push(c);
                i += c.len_utf8();
            }
        }
    }
    Err("the string is not closed".to_owned())
}

/// Reads a decimal number starting at `start`, pushing one token.
fn push_number(text: &str, start: usize, toks: &mut Vec<Tok>) -> Result<usize, String> {
    let bytes = text.as_bytes();
    let mut i = start;
    while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
        i += 1;
    }
    let literal = &text[start..i];
    let number: f64 = literal
        .parse()
        .map_err(|_| format!("`{literal}` is not a valid number"))?;
    toks.push(Tok::Num(number));
    Ok(i)
}

// ---------- Field and message validation ----------

/// Fails when a comparison path leaves the element it reads from. The first
/// path segment must be a bound variable (checked syntactically: it is the
/// quantifier's variable), the remaining segments must be fields of the
/// element of the innermost quantifier's list.
fn check_path(path: &str, list: &QueryList) -> Result<(), String> {
    let segments: Vec<&str> = path.split('.').collect();
    if segments.len() < 2 {
        return Err(format!(
            "the comparison `{path}` must read a field of the bound element, e.g. `{}.field`",
            segments[0]
        ));
    }
    let mut element = list.element();
    for segment in &segments[1..] {
        match next_field(element, segment) {
            FieldStep::Value => {}
            FieldStep::Element(next) => element = next,
            FieldStep::Unknown => {
                return Err(format!(
                    "unknown field `{segment}` of {}: expected one of {}",
                    element.name(),
                    element.fields(),
                ));
            }
        }
    }
    Ok(())
}

/// Fails when a placeholder in `message` is unknown or needs a list the
/// query does not quantify over.
fn validate_message(message: &str, lists: &[QueryList]) -> Result<(), String> {
    for placeholder in extract_placeholders(message) {
        let valid = match placeholder.as_str() {
            "location" => true,
            "origin" => lists.contains(&QueryList::Flows),
            "sink" => lists.contains(&QueryList::Flows) || lists.contains(&QueryList::Calls),
            "kind" => lists.contains(&QueryList::Facts),
            "framework" => {
                lists.contains(&QueryList::Tools)
                    || lists.contains(&QueryList::Invocations)
                    || lists.contains(&QueryList::Servers)
                    || lists.contains(&QueryList::Guardrails)
                    || lists.contains(&QueryList::Agents)
            }
            "name" => lists.contains(&QueryList::Tools) || lists.contains(&QueryList::Agents),
            other => {
                return Err(format!("unknown placeholder `{other}`"));
            }
        };
        if !valid {
            return Err(format!(
                "the placeholder `{placeholder}` needs a list the query does not quantify over"
            ));
        }
    }
    Ok(())
}

/// `{name}` placeholders in a message.
fn extract_placeholders(message: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = message.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if let (Some(b'{'), Some(end)) = (bytes.get(i), message[i + 1..].find('}')) {
            out.push(message[i + 1..i + 1 + end].to_owned());
            i += end + 2;
            continue;
        }
        i += 1;
    }
    out
}

/// A rule identifier: starts with a letter, holds only capital letters,
/// digits and underscores.
fn valid_rule_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    matches!(bytes.first(), Some(first) if first.is_ascii_alphabetic())
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || *byte == b'_')
}

// ---------- Evaluation ----------

/// A value a comparison reads.
#[derive(Clone, Debug, PartialEq)]
enum CmpValue {
    Str(String),
    Num(f64),
    Bool(bool),
    /// A list of strings: equality against a literal means the list holds
    /// an element equal to it, and `contains` likewise.
    List(Vec<String>),
}

/// One element of one of the model's lists, bound inside a quantifier.
#[derive(Clone, Debug)]
struct Row {
    /// The source file the element appeared in.
    source: SourceId,
    /// The element's own position, where a matched finding points.
    span: Span,
    /// Which list the row belongs to.
    list: QueryList,
    flow_origin: Option<&'static str>,
    flow_kind: Option<&'static str>,
    flow_sink: Option<&'static str>,
    flow_start: Option<usize>,
    flow_end: Option<usize>,
    tool_framework: Option<String>,
    tool_name: Option<String>,
    tool_destructive: bool,
    tool_approved: bool,
    tool_parameters: Vec<String>,
    invocation_framework: Option<String>,
    invocation_provider: Option<String>,
    invocation_in_loop: Option<LoopBound>,
    invocation_limit: Option<LimitValue>,
    server_framework: Option<String>,
    server_transport: Option<String>,
    server_executable: Option<String>,
    guardrail_framework: Option<String>,
    fact_kind: Option<&'static str>,
    fact_detail: Option<String>,
    agent_framework: Option<String>,
    agent_name: Option<String>,
    call_path: Option<String>,
    call_sink: Option<&'static str>,
    /// First origin of each argument of a call, in argument order. Shortcut:
    /// no query path reads this yet; expose the whole set when one does.
    call_arguments: Vec<&'static str>,
}

impl Default for Row {
    fn default() -> Self {
        Row {
            source: SourceId(0),
            span: Span::new(0, 0),
            list: QueryList::Flows,
            flow_origin: None,
            flow_kind: None,
            flow_sink: None,
            flow_start: None,
            flow_end: None,
            tool_framework: None,
            tool_name: None,
            tool_destructive: false,
            tool_approved: false,
            tool_parameters: Vec::new(),
            invocation_framework: None,
            invocation_provider: None,
            invocation_in_loop: None,
            invocation_limit: None,
            server_framework: None,
            server_transport: None,
            server_executable: None,
            guardrail_framework: None,
            fact_kind: None,
            fact_detail: None,
            agent_framework: None,
            agent_name: None,
            call_path: None,
            call_sink: None,
            call_arguments: Vec::new(),
        }
    }
}

impl Row {
    /// The value of one field path on this element, or `None` when the path
    /// names nothing this row carries.
    fn field(&self, path: &str) -> Option<CmpValue> {
        let segments: Vec<&str> = path.split('.').collect();
        if segments.len() < 2 {
            return None;
        }
        match (self.list.element(), segments.get(1..).unwrap_or(&[])) {
            (ElementKind::Flow, ["origin"]) => self
                .flow_origin
                .map(|origin| CmpValue::Str(origin.to_owned())),
            (ElementKind::Flow, ["kind"]) => {
                self.flow_kind.map(|kind| CmpValue::Str(kind.to_owned()))
            }
            (ElementKind::Flow, ["sink"]) => {
                self.flow_sink.map(|sink| CmpValue::Str(sink.to_owned()))
            }
            (ElementKind::Flow, ["source"]) => Some(CmpValue::Str(self.source.0.to_string())),
            (ElementKind::Flow, ["start"]) => {
                self.flow_start.map(|start| CmpValue::Num(start as f64))
            }
            (ElementKind::Flow, ["end"]) => self.flow_end.map(|end| CmpValue::Num(end as f64)),
            (ElementKind::Tool, ["framework"]) => self.tool_framework.clone().map(CmpValue::Str),
            (ElementKind::Tool, ["name"]) => self.tool_name.clone().map(CmpValue::Str),
            (ElementKind::Tool, ["destructive"]) => Some(CmpValue::Bool(self.tool_destructive)),
            (ElementKind::Tool, ["approved"]) => Some(CmpValue::Bool(self.tool_approved)),
            (ElementKind::Tool, ["parameters"]) => {
                Some(CmpValue::List(self.tool_parameters.clone()))
            }
            (ElementKind::Invocation, ["framework"]) => {
                self.invocation_framework.clone().map(CmpValue::Str)
            }
            (ElementKind::Invocation, ["provider"]) => {
                self.invocation_provider.clone().map(CmpValue::Str)
            }
            (ElementKind::Invocation, ["in_loop"]) => self
                .invocation_in_loop
                .map(|bound| CmpValue::Str(bound.as_str().to_owned())),
            (ElementKind::Invocation, ["limit"]) => self
                .invocation_limit
                .as_ref()
                .map(|limit| CmpValue::Str(limit_label(limit))),
            (ElementKind::Server, ["framework"]) => {
                self.server_framework.clone().map(CmpValue::Str)
            }
            (ElementKind::Server, ["transport"]) => {
                self.server_transport.clone().map(CmpValue::Str)
            }
            (ElementKind::Server, ["executable"]) => {
                self.server_executable.clone().map(CmpValue::Str)
            }
            (ElementKind::Guardrail, ["framework"]) => {
                self.guardrail_framework.clone().map(CmpValue::Str)
            }
            (ElementKind::Fact, ["kind"]) => {
                self.fact_kind.map(|kind| CmpValue::Str(kind.to_owned()))
            }
            (ElementKind::Fact, ["detail"]) => self.fact_detail.clone().map(CmpValue::Str),
            (ElementKind::Agent, ["framework"]) => self.agent_framework.clone().map(CmpValue::Str),
            (ElementKind::Agent, ["name"]) => self.agent_name.clone().map(CmpValue::Str),
            (ElementKind::Call, ["path"]) => self.call_path.clone().map(CmpValue::Str),
            (ElementKind::Call, ["sink"]) => {
                self.call_sink.map(|sink| CmpValue::Str(sink.to_owned()))
            }
            (ElementKind::Argument, ["origin"]) => Some(CmpValue::Str(
                self.call_arguments
                    .first()
                    .map_or_else(String::new, |origin| (*origin).to_owned()),
            )),
            _ => None,
        }
    }

    /// The values message placeholders take from this element.
    fn placeholders(&self, path: &str, line: usize, column: usize) -> PlaceholderValues {
        let framework = match self.list.element() {
            ElementKind::Tool => self.tool_framework.clone(),
            ElementKind::Invocation => self.invocation_framework.clone(),
            ElementKind::Server => self.server_framework.clone(),
            ElementKind::Guardrail => self.guardrail_framework.clone(),
            ElementKind::Agent => self.agent_framework.clone(),
            _ => None,
        };
        let name = self
            .tool_name
            .clone()
            .or_else(|| self.agent_name.clone())
            .or_else(|| self.invocation_provider.clone())
            .or_else(|| self.call_path.clone());
        PlaceholderValues {
            location: format!("{path}:{line}:{column}"),
            origin: self.flow_origin.map(str::to_owned),
            sink: self
                .flow_sink
                .map(str::to_owned)
                .or_else(|| self.call_sink.map(str::to_owned)),
            kind: self.fact_kind.map(str::to_owned),
            framework,
            name,
        }
    }
}

/// Values the matched element contributes to message placeholders.
#[derive(Clone, Debug, Default)]
struct PlaceholderValues {
    location: String,
    origin: Option<String>,
    sink: Option<String>,
    kind: Option<String>,
    framework: Option<String>,
    name: Option<String>,
}

impl Rule for QueryRule {
    fn reads_graph(&self) -> bool {
        true
    }

    fn metadata(&self) -> &RuleMetadata {
        &self.meta
    }

    /// One violation per element that made an `any` quantifier true, at that
    /// element's position, ordered by file path and offset.
    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        if !self.enabled {
            return;
        }
        let model = cx.model;
        let mut found: Vec<(String, Violation)> = Vec::new();
        let rows = materialize(model, cx.graph);
        eval_expr(
            &self.where_expr,
            &rows,
            &mut Vec::new(),
            &mut |row, path, line, column| {
                if self.path_prefix_excludes(model, row.source) {
                    return;
                }
                let values = row.placeholders(path, line, column);
                found.push((
                    path.to_owned(),
                    Violation {
                        source: row.source,
                        span: row.span,
                        message: fill_placeholders(&self.message, &values),
                        evidence: Vec::new(),
                        severity: None,
                        confidence: None,
                    },
                ));
            },
            model,
        );
        found.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| a.1.span.start.cmp(&b.1.span.start))
        });
        out.extend(found.into_iter().map(|(_, violation)| violation));
    }
}

impl QueryRule {
    /// Whether the finding's file sits outside the rule's `path-prefix`.
    fn path_prefix_excludes(&self, model: &Model, source: SourceId) -> bool {
        let Some(prefix) = self.path_prefix.as_deref() else {
            return false;
        };
        !source_path(model, source).starts_with(prefix)
    }
}

/// Evaluates one expression; when the whole expression is true, every
/// element that made an `any` quantifier true is emitted with its
/// reporting path and 1-based position.
fn eval_expr(
    expr: &Expr,
    rows: &[Row],
    bindings: &mut Vec<(String, QueryList)>,
    emit: &mut dyn FnMut(&Row, &str, usize, usize),
    model: &Model,
) -> bool {
    let mut hits: Vec<Row> = Vec::new();
    let result = eval_expr_collecting(expr, rows, bindings, &mut hits);
    if result {
        let mut emitted = Vec::new();
        for row in &hits {
            let key = (row.source, row.span.start);
            if emitted.contains(&key) {
                continue;
            }
            emitted.push(key);
            let path = source_path(model, row.source);
            let start = Position::at_byte(source_text(model, row.source), row.span.start);
            emit(row, path, start.line, start.column);
        }
    }
    result
}

/// Evaluates one expression, collecting the rows that made each `any`
/// quantifier true; the caller keeps them only when the result is true, so
/// a negated quantifier emits nothing.
fn eval_expr_collecting(
    expr: &Expr,
    rows: &[Row],
    bindings: &mut Vec<(String, QueryList)>,
    hits: &mut Vec<Row>,
) -> bool {
    match expr {
        Expr::True => true,
        Expr::False => false,
        Expr::And { left, right } => {
            eval_expr_collecting(left, rows, bindings, hits)
                && eval_expr_collecting(right, rows, bindings, hits)
        }
        Expr::Or { left, right } => {
            eval_expr_collecting(left, rows, bindings, hits)
                || eval_expr_collecting(right, rows, bindings, hits)
        }
        Expr::Not(inner) => !eval_expr_collecting(inner, rows, bindings, hits),
        Expr::Quant {
            list,
            quant,
            var,
            cond,
        } => {
            let mut count: usize = 0;
            let mut any_hit = false;
            let mut all_hit = true;
            let mut none_hit = true;
            bindings.push((var.clone(), *list));
            for row in rows.iter().filter(|row| row.list == *list) {
                let hit = eval_condition(cond, bindings, row);
                if hit {
                    count += 1;
                    any_hit = true;
                    none_hit = false;
                    if matches!(quant, Quant::Any) {
                        hits.push(row.clone());
                    }
                } else {
                    all_hit = false;
                }
            }
            bindings.pop();
            match quant {
                Quant::Any => any_hit,
                Quant::All => all_hit,
                Quant::None => none_hit,
                Quant::Count => count > 0,
            }
        }
        Expr::Cmp { .. } => false,
    }
}

/// Evaluates a condition against one bound row; comparisons read the row,
/// nested quantifiers are load-time errors and cannot occur.
fn eval_condition(cond: &Expr, bindings: &[(String, QueryList)], row: &Row) -> bool {
    match cond {
        Expr::True => true,
        Expr::False => false,
        Expr::And { left, right } => {
            eval_condition(left, bindings, row) && eval_condition(right, bindings, row)
        }
        Expr::Or { left, right } => {
            eval_condition(left, bindings, row) || eval_condition(right, bindings, row)
        }
        Expr::Not(inner) => !eval_condition(inner, bindings, row),
        Expr::Quant { .. } => false, // Rejected at load time; not reached.
        Expr::Cmp { op, path, literal } => {
            let Some(value) = row.field(path) else {
                return false;
            };
            let _ = bindings;
            compare(*op, &value, literal)
        }
    }
}

/// Compares one field value against one literal.
fn compare(op: BinOp, left: &CmpValue, literal: &Literal) -> bool {
    let right = match literal {
        Literal::Str(value) => CmpValue::Str(value.clone()),
        Literal::Num(value) => CmpValue::Num(*value),
        Literal::Bool(value) => CmpValue::Bool(*value),
    };
    match op {
        BinOp::Eq => left == &right,
        BinOp::Ne => left != &right,
        BinOp::Contains => contains(left, literal),
        BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
            let (CmpValue::Num(a), CmpValue::Num(b)) = (left, &right) else {
                // Rejected at load time for non-numeric operands.
                return false;
            };
            match op {
                BinOp::Lt => a < b,
                BinOp::Le => a <= b,
                BinOp::Gt => a > b,
                BinOp::Ge => a >= b,
                _ => false,
            }
        }
    }
}

/// `contains` on a string or a list haystack.
fn contains(left: &CmpValue, literal: &Literal) -> bool {
    match (left, literal) {
        (CmpValue::Str(haystack), Literal::Str(needle)) => haystack.contains(needle.as_str()),
        (CmpValue::List(haystack), Literal::Str(needle)) => {
            haystack.iter().any(|item| item == needle)
        }
        _ => false,
    }
}

/// Materializes every list of the model into rows the evaluator walks.
/// `calls` comes from the graph: the model does not carry calls.
fn materialize(model: &Model, graph: &AnalysisGraph) -> Vec<Row> {
    let mut rows = Vec::new();
    for flow in &model.flows {
        rows.push(Row {
            source: flow.source,
            span: flow.sink_span,
            list: QueryList::Flows,
            flow_origin: Some(flow.origin.as_str()),
            flow_kind: Some(flow.kind.as_str()),
            flow_sink: Some(flow.sink.as_str()),
            flow_start: Some(flow.sink_span.start),
            flow_end: Some(flow.sink_span.end),
            ..Row::default()
        });
    }
    for tool in &model.tools {
        rows.push(Row {
            source: tool.source,
            span: tool.span,
            list: QueryList::Tools,
            tool_framework: Some(tool.framework.clone()),
            tool_name: tool
                .name
                .clone()
                .or_else(|| tool.function.as_ref().map(|function| function.name.clone())),
            tool_destructive: tool.destructive,
            tool_approved: tool.approval.is_some(),
            tool_parameters: tool.params.iter().map(|param| param.name.clone()).collect(),
            ..Row::default()
        });
    }
    for invocation in &model.model_invocations {
        rows.push(Row {
            source: invocation.source,
            span: invocation.span,
            list: QueryList::Invocations,
            invocation_framework: Some(invocation.framework.clone()),
            invocation_provider: invocation.provider.clone(),
            invocation_in_loop: Some(invocation.in_loop),
            invocation_limit: invocation.limit.as_ref().map(|limit| limit.value.clone()),
            ..Row::default()
        });
    }
    for server in &model.mcp_servers {
        rows.push(Row {
            source: server.source,
            span: server.span,
            list: QueryList::Servers,
            server_framework: Some(server.framework.clone()),
            server_transport: server.transport.clone(),
            server_executable: server.executable.clone(),
            ..Row::default()
        });
    }
    for guardrail in &model.guardrails {
        rows.push(Row {
            source: guardrail.source,
            span: guardrail.span,
            list: QueryList::Guardrails,
            guardrail_framework: Some(guardrail.framework.clone()),
            ..Row::default()
        });
    }
    for fact in &model.facts {
        let (kind, detail, source, span) = fact_parts(fact);
        rows.push(Row {
            source,
            span,
            list: QueryList::Facts,
            fact_kind: Some(kind),
            fact_detail: detail,
            ..Row::default()
        });
    }
    for agent in &model.agents {
        rows.push(Row {
            source: agent.source,
            span: agent.span,
            list: QueryList::Agents,
            agent_framework: Some(agent.framework.clone()),
            agent_name: agent.name.clone(),
            ..Row::default()
        });
    }
    rows.extend(call_rows(graph));
    rows
}

/// The query-visible parts of one fact: its kind, its detail field, its
/// source and span.
fn fact_parts(fact: &Fact) -> (&'static str, Option<String>, SourceId, Span) {
    match fact {
        Fact::ValidationDiscarded {
            span,
            source,
            function,
        } => (
            "validation-discarded",
            function.as_ref().map(|function| function.name.clone()),
            *source,
            *span,
        ),
        Fact::FailOpen { span, source, .. } => ("fail-open", None, *source, *span),
        Fact::SecretSource { span, source, kind } => {
            ("secret-source", Some(kind.clone()), *source, *span)
        }
        Fact::HardcodedCredential {
            span,
            source,
            parameter,
        } => (
            "hardcoded-credential",
            Some(parameter.clone()),
            *source,
            *span,
        ),
        Fact::TlsVerificationDisabled {
            span,
            source,
            client,
        } => (
            "tls-verification-disabled",
            Some(client.clone()),
            *source,
            *span,
        ),
        Fact::TimeoutDisabled { span, source, call } => {
            ("timeout-disabled", Some(call.clone()), *source, *span)
        }
        Fact::LimitDisabled {
            span,
            source,
            limit,
        } => ("limit-disabled", Some(limit.clone()), *source, *span),
        Fact::McpUnsafeConfig {
            span,
            source,
            detail,
            ..
        } => ("mcp-unsafe-config", Some(detail.clone()), *source, *span),
        Fact::PermissionChecksBypassed {
            span,
            source,
            mechanism,
        } => (
            "permission-checks-bypassed",
            Some(mechanism.clone()),
            *source,
            *span,
        ),
        Fact::FrameworkRisk {
            span,
            source,
            detail,
            ..
        } => ("framework-risk", Some(detail.clone()), *source, *span),
        Fact::CodeExecutingComponent {
            span,
            source,
            component,
        } => (
            "code-executing-component",
            Some(component.clone()),
            *source,
            *span,
        ),
        Fact::ApprovalUnroutable { span, source, .. } => {
            ("approval-unroutable", None, *source, *span)
        }
        Fact::UnsafeToolOption {
            span,
            source,
            option,
            ..
        } => ("unsafe-tool-option", Some(option.clone()), *source, *span),
        Fact::HostCodeExecution {
            span,
            source,
            mechanism,
        } => (
            "host-code-execution",
            Some(mechanism.clone()),
            *source,
            *span,
        ),
    }
}

/// Builds the `calls` rows from the graph's resolved calls: every call in
/// every function of every source, in registration order.
fn call_rows(graph: &AnalysisGraph) -> Vec<Row> {
    crate::facts_graph::calls(graph)
        .into_iter()
        .map(|call| Row {
            source: call.source,
            span: call.span,
            list: QueryList::Calls,
            call_path: call.callee,
            call_sink: call.sink.map(agentcanary_core::ir::Sink::as_str),
            call_arguments: call
                .arg_origins
                .iter()
                .map(|origin| origin.as_str())
                .collect(),
            ..Row::default()
        })
        .collect()
}

/// The written form of a limit value.
fn limit_label(value: &LimitValue) -> String {
    match value {
        LimitValue::Disabled => "disabled".to_owned(),
        LimitValue::Other => "other".to_owned(),
        LimitValue::Number(number) => number.to_string(),
    }
}

/// Fills the placeholders of `message` from the matched element's values.
fn fill_placeholders(message: &str, values: &PlaceholderValues) -> String {
    let mut out = String::with_capacity(message.len());
    let bytes = message.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if let (Some(b'{'), Some(end)) = (bytes.get(i), message[i + 1..].find('}')) {
            let key = &message[i + 1..i + 1 + end];
            out.push_str(&placeholder_value(key, values));
            i += end + 2;
            continue;
        }
        let c = message[i..].chars().next().unwrap_or('\u{fffd}');
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// The value one placeholder takes from a matched element.
fn placeholder_value(key: &str, values: &PlaceholderValues) -> String {
    match key {
        "location" => values.location.clone(),
        "origin" => values.origin.clone().unwrap_or_default(),
        "sink" => values.sink.clone().unwrap_or_default(),
        "kind" => values.kind.clone().unwrap_or_default(),
        "framework" => values.framework.clone().unwrap_or_default(),
        "name" => values.name.clone().unwrap_or_default(),
        _ => String::new(),
    }
}
