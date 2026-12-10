//! Helpers for the tests of crates that extend the CLI with their own rules.

use crate::registry::RuleRegistry;
use crate::scan::{Report, ScanOptions, scan_texts};

/// Scans in-memory Python files, `(display path, text)`, with the
/// registry's rules and default options, and returns the report.
///
/// # Panics
///
/// Panics when `files` is empty or the scan is unreliable; this is a test
/// helper.
#[must_use]
#[allow(clippy::expect_used)]
pub fn scan_with(registry: &RuleRegistry, files: &[(&str, &str)]) -> Report {
    scan_texts(registry, files, &ScanOptions::default()).expect("scan_with: scan failed")
}
