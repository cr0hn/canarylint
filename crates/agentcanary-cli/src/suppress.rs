//! Inline suppression: the `# agentcanary: ignore[...]` comment.
//!
//! A finding on a line is not reported when that line, or the line directly
//! above it, carries a suppression comment of one of the forms
//!
//! ```text
//! # agentcanary: ignore[ID, ID] -- reason
//! # agentcanary: ignore -- reason
//! ```
//!
//! Comments are read from the source text, never from a tokenizer: a `#`
//! inside a string literal is not a suppression. Line endings are handled
//! for `\n`, `\r\n` and a lone `\r`, matching the parser's universal
//! newlines convention.

use std::collections::hash_map::DefaultHasher;
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};

use agentcanary_core::diagnostic::{Confidence, Lifecycle, Severity};

use crate::position::Position;
use crate::scan::RenderedFinding;

/// Rule id of the finding reported for an unused suppression comment.
pub const UNUSED_RULE_ID: &str = "AGL900";

/// A malformed suppression comment: the scan is a configuration error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuppressionError {
    pub path: String,
    pub line: usize,
    pub message: String,
}

impl SuppressionError {
    /// The message printed for this error, naming the file and the line.
    #[must_use]
    pub fn message(&self) -> String {
        format!("{}:{}: {}", self.path, self.line, self.message)
    }
}

/// One suppression comment found in one source file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suppression {
    /// Display path of the file holding the comment.
    pub path: String,
    /// One-based line of the comment.
    pub line: usize,
    /// One-based column of the `#`.
    pub column: usize,
    /// Byte offset of the `#` in the source text.
    pub offset: usize,
    /// Rule ids the comment covers, in written order. A prefix such as
    /// `AGL1` covers every rule whose id starts with it; an empty list
    /// covers every rule.
    pub ids: Vec<String>,
    /// Character length of the comment, from `#` to the end of the line.
    pub length_chars: usize,
    /// A Ruff-style `# noqa` comment: covers its own line only, needs no
    /// reason, can cover several findings and is never reported as unused
    /// (a bare `# noqa` often belongs to another tool).
    pub noqa: bool,
    /// Set by [`apply`] when the comment suppressed at least one finding.
    pub used: bool,
}

/// One `#` comment captured from the source text.
struct Comment {
    /// Byte offset of the `#`.
    offset: usize,
    /// Text of the comment after the `#`, to the end of the line.
    text: String,
}

/// Quote state while walking the source text.
#[derive(Clone, Copy, PartialEq)]
enum QuoteState {
    Code,
    Single,
    Double,
    TripleSingle,
    TripleDouble,
}

/// Captures every `#` comment in `source` with its byte offset.
///
/// The walk is a small state machine that tracks string literals: a `#`
/// inside a single, double or triple-quoted string is content, not a
/// comment. It handles backslash escapes inside strings and the `\n`,
/// `\r\n` and lone `\r` line terminators.
fn comments(source: &str) -> Vec<Comment> {
    let mut out: Vec<Comment> = Vec::new();
    let mut state = QuoteState::Code;
    let mut escaped = false;
    let mut open: Option<Comment> = None;
    let mut chars = source.char_indices().peekable();
    while let Some((offset, ch)) = chars.next() {
        // Line terminators end a comment, end single- and double-quoted
        // strings, and are content inside triple-quoted strings.
        if ch == '\n' || ch == '\r' {
            if ch == '\r' && chars.peek().is_some_and(|&(_, next)| next == '\n') {
                chars.next();
            }
            if let Some(done) = open.take() {
                out.push(done);
            }
            if !matches!(state, QuoteState::TripleSingle | QuoteState::TripleDouble) {
                state = QuoteState::Code;
            }
            escaped = false;
            continue;
        }
        if let Some(done) = open.as_mut() {
            done.text.push(ch);
            continue;
        }
        if escaped {
            escaped = false;
            continue;
        }
        match state {
            QuoteState::Code => match ch {
                '#' => {
                    open = Some(Comment {
                        offset,
                        text: String::new(),
                    })
                }
                '\'' => state = open_quote(&mut chars, '\''),
                '"' => state = open_quote(&mut chars, '"'),
                _ => {}
            },
            QuoteState::Single => match ch {
                '\'' => state = QuoteState::Code,
                '\\' => escaped = true,
                _ => {}
            },
            QuoteState::Double => match ch {
                '"' => state = QuoteState::Code,
                '\\' => escaped = true,
                _ => {}
            },
            QuoteState::TripleSingle => {
                if ch == '\'' && close_triple(&mut chars, '\'') {
                    state = QuoteState::Code;
                } else if ch == '\\' {
                    escaped = true;
                }
            }
            QuoteState::TripleDouble => {
                if ch == '"' && close_triple(&mut chars, '"') {
                    state = QuoteState::Code;
                } else if ch == '\\' {
                    escaped = true;
                }
            }
        }
    }
    if let Some(done) = open {
        out.push(done);
    }
    out
}

/// Enters a string state after a quote character: three quotes mean a
/// triple-quoted string (consumed here), otherwise a simple one.
fn open_quote(
    chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
    quote: char,
) -> QuoteState {
    let mut seen = 1;
    while seen < 3 && chars.peek().is_some_and(|&(_, next)| next == quote) {
        chars.next();
        seen += 1;
    }
    match (quote, seen == 3) {
        ('\'', true) => QuoteState::TripleSingle,
        ('"', true) => QuoteState::TripleDouble,
        ('\'', false) => QuoteState::Single,
        _ => QuoteState::Double,
    }
}

/// Closes a triple-quoted string when two more quotes follow; consumes the
/// extra quotes and answers whether the triple closed.
fn close_triple(chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>, quote: char) -> bool {
    let mut seen = 1;
    while seen < 3 && chars.peek().is_some_and(|&(_, next)| next == quote) {
        chars.next();
        seen += 1;
    }
    seen == 3
}

/// What one comment is, after parsing.
#[derive(Debug)]
enum Parsed {
    /// Not a suppression comment.
    Other,
    /// `agentcanary: ignore` with the bracket ids it covers and whether a
    /// reason followed.
    Suppression { ids: Vec<String>, has_reason: bool },
    /// Ruff-style `noqa`, bare (empty ids) or with a code list.
    Noqa { ids: Vec<String> },
}

/// Parses a `noqa` segment: `noqa` or `noqa: CODE, CODE`. Case-insensitive.
fn parse_noqa(segment: &str) -> Option<Vec<String>> {
    let segment = segment.trim();
    let head = segment.get(..4)?;
    if !head.eq_ignore_ascii_case("noqa") {
        return None;
    }
    let rest = segment[4..].trim_start();
    if rest.is_empty() {
        return Some(Vec::new());
    }
    let list = rest.strip_prefix(':')?;
    Some(
        list.split(|c: char| c == ',' || c.is_whitespace())
            .filter(|code| !code.is_empty())
            .map(str::to_owned)
            .collect(),
    )
}

/// Parses one captured comment. The text starts after the `#`.
///
/// # Errors
///
/// Returns a problem message for a suppression comment with an unclosed
/// bracket, an empty rule id, or a missing reason; the caller names the
/// file and the line.
fn parse_comment(text: &str) -> Result<Parsed, String> {
    let body = text.trim_start_matches(['#', ' ', '\t']);
    let Some(rest) = body.strip_prefix("agentcanary") else {
        if let Some(ids) = text.split('#').find_map(parse_noqa) {
            return Ok(Parsed::Noqa { ids });
        }
        return Ok(Parsed::Other);
    };
    let Some(rest) = rest.trim_start().strip_prefix(':') else {
        return Ok(Parsed::Other);
    };
    let Some(rest) = rest.trim_start().strip_prefix("ignore") else {
        return Ok(Parsed::Other);
    };
    match rest.chars().next() {
        None | Some(' ') | Some('\t') | Some('[') => {}
        // `ignored` and similar words are not a suppression.
        Some(_) => return Ok(Parsed::Other),
    }
    let rest = rest.trim_start();
    let (ids, rest) = if let Some(inner) = rest.strip_prefix('[') {
        let Some((list, rest)) = inner.split_once(']') else {
            return Err("suppression comment has an unclosed '['".to_owned());
        };
        let mut ids = Vec::new();
        for id in list.split(',') {
            let id = id.trim();
            if id.is_empty() {
                return Err("suppression comment has an empty rule id".to_owned());
            }
            ids.push(id.to_owned());
        }
        (ids, rest.trim_start())
    } else {
        (Vec::new(), rest.trim_start())
    };
    let rest = rest.trim();
    if let Some(reason) = rest.strip_prefix("--") {
        // A `--` with nothing after it is still no reason.
        return Ok(Parsed::Suppression {
            ids,
            has_reason: !reason.trim().is_empty(),
        });
    }
    if rest.is_empty() {
        return Ok(Parsed::Suppression {
            ids,
            has_reason: false,
        });
    }
    Err("suppression comment needs a reason: add '-- <reason>'".to_owned())
}

/// Finds every suppression comment in one source file.
///
/// # Errors
///
/// Returns a [`SuppressionError`] naming the file and the line of the first
/// malformed suppression comment: one without a reason, with an unclosed
/// bracket, or with an empty rule id.
pub fn scan_suppressions(path: &str, source: &str) -> Result<Vec<Suppression>, SuppressionError> {
    let mut out = Vec::new();
    for comment in comments(source) {
        match parse_comment(&comment.text) {
            Ok(Parsed::Other) => {}
            Ok(Parsed::Noqa { ids }) => {
                let position = Position::at_byte(source, comment.offset);
                out.push(Suppression {
                    path: path.to_owned(),
                    line: position.line,
                    column: position.column,
                    offset: comment.offset,
                    ids,
                    length_chars: comment.text.chars().count() + 1,
                    noqa: true,
                    used: false,
                });
            }
            Ok(Parsed::Suppression { ids, has_reason }) => {
                let position = Position::at_byte(source, comment.offset);
                if has_reason {
                    out.push(Suppression {
                        path: path.to_owned(),
                        line: position.line,
                        column: position.column,
                        offset: comment.offset,
                        ids,
                        length_chars: comment.text.chars().count() + 1,
                        noqa: false,
                        used: false,
                    });
                } else {
                    return Err(SuppressionError {
                        path: path.to_owned(),
                        line: position.line,
                        message: "suppression comment needs a reason: add '-- <reason>'".to_owned(),
                    });
                }
            }
            Err(message) => {
                let position = Position::at_byte(source, comment.offset);
                return Err(SuppressionError {
                    path: path.to_owned(),
                    line: position.line,
                    message,
                });
            }
        }
    }
    Ok(out)
}

/// Whether one suppression covers one finding: the same file, the finding
/// line or the line directly above it, and a matching rule id.
fn covers(suppression: &Suppression, finding: &RenderedFinding) -> bool {
    if suppression.path != finding.path {
        return false;
    }
    let near = finding.start.line == suppression.line
        || (!suppression.noqa && finding.start.line == suppression.line + 1);
    if !near {
        return false;
    }
    suppression.ids.is_empty()
        || suppression
            .ids
            .iter()
            .any(|id| finding.rule_id.starts_with(id.as_str()))
}

/// Removes findings covered by a suppression comment, marking every
/// comment that suppressed at least one finding as used. Answers how many
/// findings were removed.
pub fn apply(findings: &mut Vec<RenderedFinding>, suppressions: &mut [Suppression]) -> usize {
    let mut removed = 0;
    findings.retain_mut(|finding| {
        let Some(suppression) = suppressions.iter_mut().find(|suppression| {
            (suppression.noqa || !suppression.used) && covers(suppression, finding)
        }) else {
            return true;
        };
        suppression.used = true;
        removed += 1;
        false
    });
    removed
}

/// Builds the findings reported for suppression comments that matched no
/// finding: rule id [`UNUSED_RULE_ID`], severity `low`, on the line of the
/// comment.
#[must_use]
pub fn unused_findings(suppressions: &[Suppression]) -> Vec<RenderedFinding> {
    suppressions
        .iter()
        .filter(|suppression| !suppression.used && !suppression.noqa)
        .map(|suppression| {
            let ids = if suppression.ids.is_empty() {
                "every rule".to_owned()
            } else {
                suppression.ids.join(", ")
            };
            let path = suppression.path.clone();
            let line = suppression.line;
            RenderedFinding {
                rule_id: UNUSED_RULE_ID.to_owned(),
                title: "Unused suppression comment".to_owned(),
                severity: Severity::Low,
                confidence: Confidence::High,
                lifecycle: Lifecycle::Stable,
                path: path.clone(),
                start: Position {
                    line,
                    column: suppression.column,
                },
                end: Position {
                    line,
                    column: suppression.column + suppression.length_chars,
                },
                message: format!(
                    "Suppression comment for {ids} on line {line} matched no finding; \
                     remove it or fix the rule ids it lists."
                ),
                evidence: Vec::new(),
                remediation: "Remove the suppression comment, or correct the rule ids it \
                              lists: an unused suppression hides nothing and only adds \
                              review noise."
                    .to_owned(),
                fingerprint: suppression_fingerprint(&path, line),
                start_offset: suppression.offset,
            }
        })
        .collect()
}

/// Stable identity of an unused-suppression finding, hashed from the rule
/// id, the file and the comment line; it never includes the reason text.
fn suppression_fingerprint(path: &str, line: usize) -> String {
    let mut hasher = DefaultHasher::new();
    hasher.write(b"agentcanary-unused-suppression-v1");
    hasher.write_u8(0);
    UNUSED_RULE_ID.hash(&mut hasher);
    hasher.write_u8(0);
    path.hash(&mut hasher);
    hasher.write_u8(0);
    line.hash(&mut hasher);
    let digest = hasher.finish();
    let mut out = String::with_capacity(17);
    let _ = write!(out, "{digest:016x}");
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{Parsed, apply, comments, parse_comment, scan_suppressions, unused_findings};

    fn ids_of(text: &str) -> Option<Vec<String>> {
        match parse_comment(text) {
            Ok(Parsed::Suppression { ids, has_reason }) if has_reason => Some(ids),
            other => panic!("unexpected parse of {text:?}: {other:?}"),
        }
    }

    fn rejected(text: &str) {
        match parse_comment(text) {
            Err(_) => {}
            other => panic!("expected an error for {text:?}, got {other:?}"),
        }
    }

    fn not_a_suppression(text: &str) {
        match parse_comment(text) {
            Ok(Parsed::Other) => {}
            other => panic!("expected Other for {text:?}, got {other:?}"),
        }
    }

    #[test]
    fn parses_one_several_and_prefix_ids() {
        assert_eq!(
            ids_of(" agentcanary: ignore[AGL101] -- ok"),
            Some(vec!["AGL101".into()])
        );
        assert_eq!(
            ids_of("agentcanary: ignore[AGL101, ORG001] -- reason for both"),
            Some(vec!["AGL101".into(), "ORG001".into()])
        );
        assert_eq!(
            ids_of(" agentcanary:ignore[AGL1] -- prefix"),
            Some(vec!["AGL1".into()])
        );
        assert_eq!(
            ids_of("# #agentcanary: ignore[AGL2] -- double hash"),
            Some(vec!["AGL2".into()])
        );
    }

    #[test]
    fn no_bracket_covers_every_rule() {
        assert_eq!(
            ids_of(" agentcanary: ignore -- all of it"),
            Some(Vec::new())
        );
    }

    #[test]
    fn missing_reason_is_rejected() {
        // A comment with no reason parses with `has_reason` false and the
        // scan level turns it into an error naming the file and the line.
        for text in [
            " agentcanary: ignore[AGL101]",
            " agentcanary: ignore",
            " agentcanary: ignore[AGL101] --",
            " agentcanary: ignore --   ",
        ] {
            match parse_comment(text) {
                Ok(Parsed::Suppression {
                    has_reason: false, ..
                }) => {}
                other => panic!("expected a missing reason for {text:?}, got {other:?}"),
            }
        }
        for text in [
            " agentcanary: ignore[AGL101] forgot the dashes",
            " agentcanary: ignore[AGL101,] -- empty id",
            " agentcanary: ignore[AGL101 -- unclosed bracket",
        ] {
            rejected(text);
        }
    }

    #[test]
    fn other_comments_are_not_suppressions() {
        not_a_suppression(" nothing noqa-like: here");
        not_a_suppression(" type: ignore");
        not_a_suppression(" the agentcanary: ignore word inside a sentence");
        not_a_suppression(" agentcanary ignored");
        not_a_suppression(" agentcanary allow[AGL101]");
        not_a_suppression(" AGENTCANARY: IGNORE[AGL101]");
    }

    #[test]
    fn noqa_forms_parse() {
        let noqa = |t: &str| match parse_comment(t) {
            Ok(Parsed::Noqa { ids }) => ids,
            other => panic!("expected noqa for {t:?}, got {other:?}"),
        };
        assert!(noqa(" noqa").is_empty());
        assert!(noqa(" NOQA").is_empty());
        assert_eq!(noqa(" noqa: AGL418"), vec!["AGL418"]);
        assert_eq!(noqa(" noqa:AGL418,AGL202"), vec!["AGL418", "AGL202"]);
        assert_eq!(
            noqa(" type: ignore # noqa: E501 AGL1"),
            vec!["E501", "AGL1"]
        );
        not_a_suppression(" noqanot");
    }

    #[test]
    fn noqa_is_same_line_multi_use_and_never_unused() {
        let mut suppressions = scan_suppressions("app.py", "x = 1  # noqa: AGL101\n").unwrap();
        let mut findings = vec![
            finding("app.py", 1, "AGL101"),
            finding("app.py", 1, "AGL101"),
            finding("app.py", 2, "AGL101"),
        ];
        assert_eq!(apply(&mut findings, &mut suppressions), 2);
        assert_eq!(findings.len(), 1, "the next line is not covered");
        assert!(unused_findings(&scan_suppressions("a.py", "# noqa\n").unwrap()).is_empty());
    }

    #[test]
    fn hash_in_strings_is_not_a_comment() {
        let source = "x = '# agentcanary: ignore[AGL101]' # agentcanary: \
ignore[ORG001] -- real comment\n";
        let found = comments(source);
        assert_eq!(found.len(), 1, "only the second hash is a comment");
        assert_eq!(
            found[0].text,
            " agentcanary: ignore[ORG001] -- real comment"
        );

        let triple = "# agentcanary: ignore -- before\n\"\"\"\n# agentcanary: \
ignore -- inside a docstring\n\"\"\"\nx = 1\n";
        let found = comments(triple);
        assert_eq!(
            found
                .iter()
                .filter(|comment| comment.text.contains("inside a docstring"))
                .count(),
            0,
            "the docstring hash is content"
        );
    }

    #[test]
    fn crlf_and_lone_cr_terminators_are_comments_end() {
        let crlf = "x = 1 # agentcanary: ignore[AGL101] -- ok\r\ny = 2\n";
        assert_eq!(comments(crlf).len(), 1);
        let lone = "x = 1 # agentcanary: ignore[AGL101] -- ok\ry = 2\n";
        assert_eq!(comments(lone).len(), 1);
        let unterminated = "x = 1 # agentcanary: ignore -- at end of file";
        assert_eq!(comments(unterminated).len(), 1);
    }

    #[test]
    fn missing_reason_names_file_and_line() {
        let source = "x = 1\ny = 2  # agentcanary: ignore[AGL101]\n";
        let error = scan_suppressions("app.py", source).unwrap_err();
        assert_eq!(error.path, "app.py");
        assert_eq!(error.line, 2);
        assert!(error.message().contains("app.py:2:"));
    }

    #[test]
    fn apply_marks_used_and_reports_unused() {
        let source = "a = 1  # agentcanary: ignore[ORG001] -- unused\n\
b = 2  # agentcanary: ignore[AGL101] -- used\n";
        let mut suppressions = scan_suppressions("app.py", source).unwrap();
        assert_eq!(suppressions.len(), 2);
        let mut findings = Vec::new();
        findings.push(finding("app.py", 2, "AGL101"));
        let removed = apply(&mut findings, &mut suppressions);
        assert_eq!(removed, 1);
        assert!(findings.is_empty(), "the covered finding is gone");
        let unused = unused_findings(&suppressions);
        assert_eq!(unused.len(), 1, "the ORG001 comment stayed unused");
        assert_eq!(unused[0].rule_id, "AGL900");
        assert_eq!(unused[0].path, "app.py");
        assert_eq!(unused[0].start.line, 1);
    }

    #[test]
    fn apply_is_scoped_to_the_comment_file() {
        let mut suppressions = scan_suppressions(
            "one.py",
            "# agentcanary: \
ignore[AGL101] -- ok\n",
        )
        .unwrap();
        let mut findings = vec![finding("two.py", 2, "AGL101")];
        let removed = apply(&mut findings, &mut suppressions);
        assert_eq!(removed, 0, "another file's comment does not cover it");
        assert_eq!(findings.len(), 1);
        findings.push(finding("one.py", 2, "AGL101"));
        let removed = apply(&mut findings, &mut suppressions);
        assert_eq!(removed, 1, "its own comment covers it");
        assert_eq!(findings.len(), 1, "only the two.py finding survives");
        assert_eq!(findings[0].path, "two.py");
    }

    #[test]
    fn line_above_covers_but_two_above_does_not() {
        // The comment sits on line 1; the finding on line 2 is the line
        // directly above it in scan order (the comment line + 1).
        let mut suppressions =
            scan_suppressions("app.py", "# agentcanary: ignore[AGL101] -- ok\n").unwrap();
        let mut findings = vec![finding("app.py", 2, "AGL101")];
        assert_eq!(apply(&mut findings, &mut suppressions), 1);

        let mut suppressions =
            scan_suppressions("app.py", "\n# agentcanary: ignore[AGL101] -- ok\n").unwrap();
        let mut findings = vec![finding("app.py", 4, "AGL101")];
        let removed = apply(&mut findings, &mut suppressions);
        assert_eq!(removed, 0, "two lines above is not covered");
        assert_eq!(findings.len(), 1);
    }

    fn finding(path: &str, line: usize, rule_id: &str) -> crate::scan::RenderedFinding {
        crate::scan::RenderedFinding {
            rule_id: rule_id.to_owned(),
            title: "t".to_owned(),
            severity: agentcanary_core::diagnostic::Severity::High,
            confidence: agentcanary_core::diagnostic::Confidence::High,
            lifecycle: agentcanary_core::diagnostic::Lifecycle::Stable,
            path: path.to_owned(),
            start: crate::position::Position { line, column: 1 },
            end: crate::position::Position { line, column: 5 },
            message: "m".to_owned(),
            evidence: Vec::new(),
            remediation: "r".to_owned(),
            fingerprint: "f".to_owned(),
            start_offset: 0,
        }
    }
}
