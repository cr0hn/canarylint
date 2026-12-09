use std::collections::hash_map::DefaultHasher;
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};

use crate::diagnostic::Diagnostic;

/// Stable identity of a finding, used by baselines.
///
/// The fingerprint hashes the rule ID, a normalized path and a *normalized*
/// code line (whitespace collapsed), so it survives straightforward line
/// movement but changes when the offending line's code changes. It never
/// includes secret values: the hashed line is reduced to a digest.
#[must_use]
pub fn fingerprint(path: &str, source: &str, diagnostic: &Diagnostic) -> String {
    let line = line_at(source, diagnostic.span.start);
    let mut hasher = DefaultHasher::new();
    hasher.write(b"agentcanary-fingerprint-v1");
    hasher.write_u8(0);
    diagnostic.rule_id.hash(&mut hasher);
    hasher.write_u8(0);
    normalize_path(path).hash(&mut hasher);
    hasher.write_u8(0);
    normalized_line(line).hash(&mut hasher);
    let digest = hasher.finish();
    let mut out = String::with_capacity(17);
    let _ = write!(out, "{digest:016x}");
    out
}

fn line_at(source: &str, offset: usize) -> &str {
    let start = source[..offset.min(source.len())]
        .rfind('\n')
        .map_or(0, |idx| idx + '\n'.len_utf8());
    let end = source[offset.min(source.len())..]
        .find('\n')
        .map_or(source.len(), |idx| offset.min(source.len()) + idx);
    &source[start..end]
}

fn normalized_line(line: &str) -> String {
    line.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn normalize_path(path: &str) -> String {
    path.replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostic::{Category, Confidence, Severity};
    use crate::model::Span;

    fn diag(start: usize, end: usize) -> Diagnostic {
        Diagnostic {
            rule_id: "AGL101".into(),
            title: "t".into(),
            severity: Severity::High,
            confidence: Confidence::High,
            source: 0.into(),
            span: Span::new(start, end),
            message: "m".into(),
            evidence: vec![],
            remediation: "r".into(),
        }
    }

    #[test]
    fn stable_across_line_movement_and_path_style() {
        let a = "import os\nos.system(cmd)\n";
        let b = "\n\nimport os\nos.system(cmd)\n";
        let fa = fingerprint("src/a.py", a, &diag(11, 24));
        let fb = fingerprint("src/a.py", b, &diag(24, 37));
        assert_eq!(fa, fb);
        assert_eq!(fa, fingerprint("src\\a.py", a, &diag(11, 24)));
    }

    #[test]
    fn changes_with_code_rule_or_file() {
        let a = "os.system(cmd)\n";
        let fb = fingerprint("a.py", a, &diag(0, 12));
        assert_ne!(fb, fingerprint("a.py", "os.system(cmd2)\n", &diag(0, 13)));
        assert_ne!(fb, fingerprint("b.py", a, &diag(0, 12)));
        let mut other = diag(0, 12);
        other.rule_id = "AGL102".into();
        assert_ne!(fb, fingerprint("a.py", a, &other));
    }

    #[test]
    fn category_prefix() {
        assert_eq!(Category::from_rule_id("AGL401"), Some(Category::Capability));
        assert_eq!(Category::from_rule_id("XGL401"), None);
        assert_eq!(Category::from_rule_id("AGL999"), None);
    }
}
