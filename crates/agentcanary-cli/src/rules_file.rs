//! Discovery and loading of custom rule files for one scan.
//!
//! `agentcanary check` loads `agentcanary-rules.yaml` in the scan root when it
//! exists. The same file feeds both custom-rule formats: the pattern format
//! (`crate::custom_rules`) and the query format
//! (`crate::query_rules`). Each loader skips the entries of the other
//! format, so one file can hold both. A rule file is data; loading never
//! runs anything from it. A malformed rule file is a configuration error —
//! the scan exits 2 — never an operational one.

use std::path::Path;

use agentcanary_core::rule::Rule;
use agentcanary_core::spec::SpecLayer;

use crate::custom_rules;
use crate::query_rules;

/// The rule file a scan looks for, in the scan root.
const RULES_FILE: &str = "agentcanary-rules.yaml";

/// The scan root's rule file, if it exists: the display path (relative to
/// the scan root, or the file name) and its full text.
///
/// # Errors
///
/// Returns an error when the file exists but cannot be read.
fn find_rules_file(scan_root: Option<&Path>) -> Result<Option<(String, String)>, String> {
    let Some(root) = scan_root else {
        return Ok(None);
    };
    let path = root.join(RULES_FILE);
    let display = match path.strip_prefix(root) {
        Ok(relative) => relative.display().to_string(),
        Err(_) => path.display().to_string(),
    };
    if !path.is_file() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("cannot read rule file {display}: {error}"))?;
    Ok(Some((display, text)))
}

/// The scan root of one check invocation: the first argument that is a
/// directory. A single-file scan has a current-directory root, where a
/// rule file is still discovered, matching the documented location.
#[must_use]
fn scan_root_of(paths: &[std::path::PathBuf]) -> Option<std::path::PathBuf> {
    paths
        .iter()
        .find(|path| path.is_dir())
        .cloned()
        .or_else(|| {
            paths.first().map(|path| {
                path.parent()
                    .map(std::path::Path::to_path_buf)
                    .unwrap_or_default()
            })
        })
        .or_else(|| std::env::current_dir().ok())
}

/// A loaded rule file or pack: its rules and its `spec:` extension, if any.
pub struct Pack {
    pub rules: Vec<Box<dyn Rule>>,
    pub spec: Option<SpecLayer>,
}

/// Loads one rule pack: the pattern and query rules of a YAML text, pattern
/// rules first, each in file order, and its optional `spec:` section. The
/// loader behind both user rule files and `RuleRegistry::add_pack`. A file
/// with a `spec:` section and no `rules` key is a valid spec-only pack.
///
/// # Errors
///
/// Returns the first error found: invalid YAML, a malformed rule of either
/// format or a malformed `spec:` entry.
pub fn load_pack(file: &str, text: &str) -> Result<Pack, String> {
    let top: Option<serde_yaml::Value> = serde_yaml::from_str(text).ok();
    let spec_value = top.as_ref().and_then(|top| top.get("spec")).cloned();
    let spec_only = spec_value.is_some() && top.as_ref().is_some_and(|t| t.get("rules").is_none());
    let spec = spec_value
        .map(|value| SpecLayer::from_value(file, value).map_err(|error| error.to_string()))
        .transpose()?;
    let mut rules: Vec<Box<dyn Rule>> = Vec::new();
    if spec_only {
        return Ok(Pack { rules, spec });
    }
    for rule in custom_rules::load(file, text)
        .map_err(|error| error.message())?
        .rules
    {
        rules.push(Box::new(rule));
    }
    for rule in query_rules::load_query_rules(text, file)? {
        rules.push(Box::new(rule));
    }
    for rule in crate::cypher_rules::load_cypher_rules(text, file)? {
        rules.push(Box::new(rule));
    }
    Ok(Pack { rules, spec })
}

/// Loads the custom rule file of one scan, when its root has one.
///
/// # Errors
///
/// Returns the first error found: a rule file that cannot be read, is not
/// valid YAML, or holds a malformed rule of either format.
pub fn load_rule_files(paths: &[std::path::PathBuf]) -> Result<Pack, String> {
    let scan_root = scan_root_of(paths);
    match find_rules_file(scan_root.as_deref())? {
        Some((file, text)) => load_pack(&file, &text),
        None => Ok(Pack {
            rules: Vec::new(),
            spec: None,
        }),
    }
}
