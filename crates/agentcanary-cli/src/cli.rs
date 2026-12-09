//! Command-line parsing with `clap` and `[tool.agentcanary]` config loading.

use std::path::PathBuf;

use crate::registry::RuleRegistry;
use agentcanary_core::diagnostic::{Confidence, Severity};
use clap::{Args, Parser, Subcommand, ValueEnum};

/// The `agentcanary` command line.
#[derive(Debug, Parser)]
#[command(
    name = "agentcanary",
    version,
    about = "Static analyzer for AI-agent Python code.",
    long_about = "Static analyzer for AI-agent Python code. Scans files and directories \
                  without executing, importing or installing the analyzed project and \
                  without making network calls."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

/// The subcommands of `agentcanary`.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Scan Python files and report findings.
    ///
    /// Exit code 0 when no unsuppressed finding meets the failure threshold
    /// (severity at or above `--severity`), 1 when at least one finding
    /// meets it, and 2 when a usage, configuration or analysis error
    /// prevented a reliable scan. A scan in which every discovered Python
    /// file failed to be read or parsed exits 2, never 0.
    Check(Box<CheckArgs>),
    /// List every rule with id, name, severity and lifecycle.
    Rules {
        /// Output format.
        #[arg(long, value_enum, default_value_t = OutputFormatArg::Full)]
        format: OutputFormatArg,
    },
    /// Print a rule's full metadata.
    Explain {
        /// Rule id, for example `AGL202`.
        rule_id: String,
    },
    /// Print the analysis model: sources, agents, tools, model invocations,
    /// MCP servers, guardrails, coverage notes and facts, with positions.
    Inventory {
        /// Files or directories to scan. Defaults to the current directory.
        #[arg(default_value = ".")]
        paths: Vec<PathBuf>,
        /// Output format.
        #[arg(long, value_enum, default_value_t = InventoryFormat::Text)]
        format: InventoryFormat,
    },
}

/// Arguments of `agentcanary check`.
#[derive(Debug, Args)]
pub struct CheckArgs {
    /// Files or directories to scan. Defaults to the current directory.
    #[arg(default_value = ".")]
    pub paths: Vec<PathBuf>,
    /// Output format (Ruff names): `concise`, `full` (alias `text`), `json`,
    /// `sarif`, `github` or `gitlab`. Machine formats never carry ANSI colour
    /// codes. Defaults to `output-format` in the configuration file, then `full`.
    #[arg(long = "output-format", alias = "format", value_enum)]
    pub output_format: Option<OutputFormatArg>,
    /// Print the number of findings per rule instead of the findings.
    #[arg(long)]
    pub statistics: bool,
    /// Exit with code 0 even when findings meet the failure threshold.
    /// Errors that prevent a reliable scan still exit 2.
    #[arg(long = "exit-zero")]
    pub exit_zero: bool,
    /// Print the files that would be scanned, one per line, and exit.
    #[arg(long = "show-files")]
    pub show_files: bool,
    /// Print the effective settings as JSON and exit.
    #[arg(long = "show-settings")]
    pub show_settings: bool,
    /// Also run rules whose id starts with this prefix. Repeatable. Only has
    /// an effect when a selection (`--select` or `select`) narrows the rules.
    #[arg(long = "extend-select")]
    pub extend_select: Vec<String>,
    /// Paths to skip, as globs; replaces the default excluded directories.
    /// Repeatable.
    #[arg(long)]
    pub exclude: Vec<String>,
    /// Paths to skip in addition to the default excluded directories.
    /// Repeatable.
    #[arg(long = "extend-exclude")]
    pub extend_exclude: Vec<String>,
    /// Do not honour `.gitignore` and `.ignore` files.
    #[arg(long = "no-respect-gitignore")]
    pub no_respect_gitignore: bool,
    /// Apply the exclusions to files passed explicitly on the command line.
    #[arg(long = "force-exclude")]
    pub force_exclude: bool,
    /// Write the report to this file instead of stdout.
    #[arg(long)]
    pub output: Option<PathBuf>,
    /// Run only rules whose id starts with this prefix, e.g. `AGL2` or
    /// `AGL202`. Repeatable; empty means every rule.
    #[arg(long = "select")]
    pub select: Vec<String>,
    /// Skip rules whose id starts with this prefix. Repeatable and applied
    /// after `--select`.
    #[arg(long = "ignore")]
    pub ignore: Vec<String>,
    /// Also run preview rules. Stable rules always run.
    #[arg(long)]
    pub preview: bool,
    /// Show only findings at this severity or higher; findings at or above
    /// this level also form the failure threshold for the exit code.
    #[arg(long, value_enum, default_value_t = SeverityArg::Low)]
    pub severity: SeverityArg,
    /// Hide findings whose confidence is below this level.
    #[arg(long, value_enum, default_value_t = ConfidenceArg::Low)]
    pub min_confidence: ConfidenceArg,
    /// A configuration file (`agentcanary.toml`, `.agentcanary.toml` or a
    /// `pyproject.toml` with `[tool.agentcanary]`) or an inline `KEY = VALUE`
    /// TOML override such as `--config 'severity = "high"'`. Repeatable:
    /// at most one file, any number of overrides, which win over the file.
    /// Without a file, the closest one found searching upward from the first
    /// scanned path is used.
    #[arg(long)]
    pub config: Vec<String>,
    /// Report every `# agentcanary: ignore[...]` comment that matched no
    /// finding, as an `AGL900` finding.
    #[arg(long = "warn-unused-ignores")]
    pub warn_unused_ignores: bool,
    /// Also scan test code (`tests/`, `test/`, `test_*.py`, `*_test.py`,
    /// `conftest.py`) found while scanning a directory; skipped by default.
    #[arg(long = "include-tests")]
    pub include_tests: bool,
    /// Virtual environment (or interpreter path) whose installed packages the type checker reads.
    /// Defaults to `VIRTUAL_ENV`, then `.venv` or `venv` in the scan root. Nothing is executed.
    #[arg(long)]
    pub python: Option<PathBuf>,
    /// Resolve receivers through ty's type inference (off by default: it multiplies the scan's
    /// time and memory and changes no finding on the evaluation battery).
    #[arg(long = "type-inference", overrides_with = "no_type_inference")]
    pub type_inference: bool,
    /// Turn type inference off, overriding the configuration file.
    #[arg(long = "no-type-inference", overrides_with = "type_inference")]
    pub no_type_inference: bool,
}

/// Output formats of `check` and `rules`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormatArg {
    /// One line per finding: `path:line:col: CODE message`.
    Concise,
    /// Each finding with its evidence and remediation.
    #[value(alias = "text")]
    Full,
    Json,
    Sarif,
    /// GitHub Actions workflow commands.
    Github,
    /// GitLab Code Quality report.
    Gitlab,
}

/// Output formats of `inventory`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum InventoryFormat {
    Text,
    Json,
}

/// Severities accepted on the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SeverityArg {
    Low,
    Medium,
    High,
    Critical,
}

impl SeverityArg {
    /// The corresponding core severity.
    #[must_use]
    pub const fn core(self) -> Severity {
        match self {
            Self::Low => Severity::Low,
            Self::Medium => Severity::Medium,
            Self::High => Severity::High,
            Self::Critical => Severity::Critical,
        }
    }

    /// Parses a severity from configuration text.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Severity::parse(text).map(Self::from)
    }
}

impl From<Severity> for SeverityArg {
    fn from(value: Severity) -> Self {
        match value {
            Severity::Low => Self::Low,
            Severity::Medium => Self::Medium,
            Severity::High => Self::High,
            Severity::Critical => Self::Critical,
        }
    }
}

/// Confidences accepted on the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ConfidenceArg {
    Low,
    Medium,
    High,
}

impl ConfidenceArg {
    /// The corresponding core confidence.
    #[must_use]
    pub const fn core(self) -> Confidence {
        match self {
            Self::Low => Confidence::Low,
            Self::Medium => Confidence::Medium,
            Self::High => Confidence::High,
        }
    }
}

impl From<Confidence> for ConfidenceArg {
    fn from(value: Confidence) -> Self {
        match value {
            Confidence::Low => Self::Low,
            Confidence::Medium => Self::Medium,
            Confidence::High => Self::High,
        }
    }
}

/// Filters and options loaded from a configuration file.
///
/// A command line flag always wins over the same setting in the file.
#[derive(Debug, Default)]
pub struct FileConfig {
    pub select: Vec<String>,
    pub ignore: Vec<String>,
    pub preview: Option<bool>,
    pub severity: Option<SeverityArg>,
    pub min_confidence: Option<ConfidenceArg>,
    /// Patterns disabling rules for matching files only.
    pub per_file_ignores: Vec<PerFileIgnore>,
    /// `python`: the environment the type checker reads.
    pub python: Option<PathBuf>,
    /// `output-format` (or the older `format`): the report format.
    pub format: Option<OutputFormatArg>,
    /// `extend-select`: prefixes added to `select`.
    pub extend_select: Vec<String>,
    /// `exclude`: replaces the default excluded directories.
    pub exclude: Option<Vec<String>>,
    /// `extend-exclude`: excluded in addition.
    pub extend_exclude: Vec<String>,
    /// `respect-gitignore`.
    pub respect_gitignore: Option<bool>,
    /// `force-exclude`.
    pub force_exclude: Option<bool>,
    /// The file the settings were read from, if any.
    pub source: Option<PathBuf>,
    /// `warn-unused-ignores`: report suppressions that matched nothing.
    pub warn_unused_ignores: Option<bool>,
    /// `include-tests`: also scan test files found in directory scans.
    pub include_tests: Option<bool>,
    /// `type-inference`: resolve receivers through ty.
    pub type_inference: Option<bool>,
    /// `mcp.allowed-commands` and `require-explicit-run-limit`: the project policy.
    pub policy: agentcanary_core::ir::Policy,
}

impl FileConfig {
    /// Whether `rule_id` is disabled for the file reported as `path`.
    ///
    /// `path` is the file path as printed in reports, relative to the scan
    /// root when the scan had a root, as given otherwise; the same string
    /// `per-file-ignores` patterns are matched against.
    ///
    /// A pattern whose rule list contains `rule_id`, or a prefix of it that
    /// is itself known, disables the rule.
    #[must_use]
    pub fn is_ignored(&self, rule_id: &str, path: &str) -> bool {
        self.per_file_ignores
            .iter()
            .any(|entry| entry.matches(path) && entry.disables(rule_id))
    }
}

/// One `per-file-ignores` entry: a path pattern and the rules it disables.
#[derive(Debug, Clone)]
pub struct PerFileIgnore {
    /// The pattern as written in the configuration table.
    pub pattern: String,
    /// The configured rule IDs or prefixes, as written.
    pub rule_prefixes: Vec<String>,
    /// The compiled matcher for the pattern.
    matcher: PerFileIgnoreMatcher,
}

impl PerFileIgnore {
    /// Compiles one entry from the configuration text.
    ///
    /// # Errors
    ///
    /// Returns an error when a `*` pattern cannot be compiled as a glob.
    pub fn compile(
        path: &std::path::Path,
        pattern: &str,
        rule_prefixes: Vec<String>,
    ) -> Result<Self, PerFileIgnoreError> {
        let matcher = PerFileIgnoreMatcher::compile(pattern).map_err(|mut error| {
            error.path = path.display().to_string();
            error.key = format!("tool.agentcanary.per-file-ignores.{pattern:?}");
            error
        })?;
        Ok(Self {
            pattern: pattern.to_owned(),
            rule_prefixes,
            matcher,
        })
    }

    /// Whether `path` matches this entry's pattern, normalized to
    /// UTF-8-relative forward-slash paths.
    #[must_use]
    pub fn matches(&self, path: &str) -> bool {
        self.matcher.matches(path)
    }

    /// Whether any configured rule prefix in this entry covers `rule_id`;
    /// prefixes were validated when the configuration loaded.
    fn disables(&self, rule_id: &str) -> bool {
        self.rule_prefixes
            .iter()
            .any(|prefix| rule_id.starts_with(prefix.as_str()))
    }
}

/// Matching behavior for one [`PerFileIgnore`] pattern.
#[derive(Debug, Clone)]
enum PerFileIgnoreMatcher {
    /// Every file at or under the pattern's directory.
    Directory(String),
    /// A `*` glob matched against the path relative to the scan root.
    Glob(globset::GlobMatcher),
}

impl PerFileIgnoreMatcher {
    /// Classifies and compiles one configuration pattern.
    ///
    /// An empty or all-slashes pattern never matches and is rejected.
    fn compile(pattern: &str) -> Result<Self, PerFileIgnoreError> {
        let normalized = pattern.replace('\\', "/");
        let trimmed = normalized.trim_matches('/');
        if trimmed.is_empty() {
            return Err(PerFileIgnoreError {
                path: String::default(),
                key: String::default(),
                reason: "the path pattern is empty".to_owned(),
            });
        }
        if normalized.contains('*') {
            let compiled = globset::Glob::new(trimmed)
                .map_err(|error| PerFileIgnoreError {
                    path: String::default(),
                    key: String::default(),
                    reason: format!("glob pattern {trimmed:?} cannot be compiled: {error}"),
                })?
                .compile_matcher();
            return Ok(Self::Glob(compiled));
        }
        Ok(Self::Directory(normalized))
    }

    /// Whether `path` (already normalized and made relative to the scan
    /// root) is governed by this pattern.
    fn matches(&self, path: &str) -> bool {
        match self {
            // A plain path matches the file itself, and every file under
            // it when it names a directory (`tests/` and `tests` behave
            // the same).
            Self::Directory(dir) => {
                let dir = dir.trim_end_matches('/');
                path == dir || path.starts_with(dir) && path[dir.len()..].starts_with('/')
            }
            Self::Glob(glob) => glob.is_match(path),
        }
    }
}

/// A validation error in one `per-file-ignores` entry.
#[derive(Debug, Clone, PartialEq)]
pub struct PerFileIgnoreError {
    /// The file the entry was read from.
    pub path: String,
    /// The configuration key carrying the entry, for example
    /// `tool.agentcanary.per-file-ignores."tests/"`.
    pub key: String,
    /// What is wrong with the entry.
    pub reason: String,
}

impl std::fmt::Display for PerFileIgnoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "config file {}: `tool.agentcanary.per-file-ignores.{key:?}`: {reason}",
            self.path,
            key = self.key,
            reason = self.reason,
        )
    }
}

impl std::error::Error for PerFileIgnoreError {}

/// Whether `prefix` names at least one rule of the registry, or is a
/// plausible custom-rule prefix.
///
/// Custom rule IDs from rule files must not start with `AGL`, which is
/// reserved for built-ins (`docs/development/custom-rules-format.md`), so a
/// prefix outside `AGL` is accepted for rules of the user's rule file; an
/// `AGL` prefix that no registered rule starts with is an error.
fn known_prefix(prefix: &str, registry: &RuleRegistry) -> bool {
    !prefix.starts_with("AGL")
        || registry
            .rules()
            .iter()
            .any(|rule| rule.metadata().id.starts_with(prefix))
}

/// Keys accepted directly under `[tool.agentcanary]`.
const ACCEPTED_KEYS: [&str; 19] = [
    "output-format",
    "type-inference",
    "extend-select",
    "exclude",
    "extend-exclude",
    "respect-gitignore",
    "force-exclude",
    "include-tests",
    "mcp",
    "require-explicit-run-limit",
    "python",
    "format",
    "warn-unused-ignores",
    "select",
    "ignore",
    "per-file-ignores",
    "preview",
    "severity",
    "min-confidence",
];

/// Loads `tool.agentcanary` from `path`. A missing file is not an error: the
/// caller only reads a default location when it exists.
///
/// # Errors
///
/// Returns an error when the file exists but cannot be read, is not valid
/// TOML, or holds a `[tool.agentcanary]` table of the wrong shape: an entry
/// with the wrong type, an unknown key, an empty selection list, an empty
/// pattern key, a rule ID no built-in rule starts with, or a glob pattern
/// that cannot be matched.
pub fn load_file_config(
    path: &std::path::Path,
    registry: &RuleRegistry,
) -> Result<FileConfig, String> {
    load_config_with(Some(path), &toml::map::Map::new(), registry)
}

/// Reads the `[tool.agentcanary]` table (or the top level of a dedicated
/// file) of `path`; empty when the file has no such table.
fn read_table(
    path: &std::path::Path,
    extended: bool,
) -> Result<toml::map::Map<String, toml::Value>, String> {
    let bytes = std::fs::read(path)
        .map_err(|err| format!("cannot read config file {}: {err}", path.display()))?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let doc: toml::Value = toml::from_str(&text)
        .map_err(|err| format!("config file {} is not valid TOML: {err}", path.display()))?;
    // Dedicated files hold the keys at top level; any other file is read like a pyproject.
    // An extended file is pyproject-style only when it is named `pyproject.toml`.
    let dedicated = if extended {
        path.file_name()
            .is_some_and(|name| name != "pyproject.toml")
    } else {
        is_dedicated_config(path)
    };
    let table = if dedicated {
        Some(&doc)
    } else {
        doc.get("tool").and_then(|tool| tool.get("agentcanary"))
    };
    match table {
        None => Ok(toml::map::Map::new()),
        Some(table) => table.as_table().cloned().ok_or_else(|| {
            format!(
                "config file {}: `tool.agentcanary` must be a table",
                path.display()
            )
        }),
    }
}

/// Reads `path` and, following `extend`, the file it extends. Values of the
/// extending file win; the `per-file-ignores` and `mcp` tables merge key by key.
fn read_table_extended(
    path: &std::path::Path,
    seen: &mut Vec<PathBuf>,
) -> Result<toml::map::Map<String, toml::Value>, String> {
    let extended = !seen.is_empty();
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if seen.contains(&canonical) {
        return Err(format!(
            "config file {}: `extend` forms a cycle",
            path.display()
        ));
    }
    seen.push(canonical);
    let mut table = read_table(path, extended)?;
    let Some(extend) = table.remove("extend") else {
        return Ok(table);
    };
    let target = extend.as_str().ok_or_else(|| {
        format!(
            "config file {}: `tool.agentcanary.extend` must be a path string",
            path.display()
        )
    })?;
    let target = path
        .parent()
        .map_or_else(|| PathBuf::from(target), |dir| dir.join(target));
    let mut merged = read_table_extended(&target, seen)?;
    merge_tables(&mut merged, table);
    Ok(merged)
}

/// Overlays `top` on `base`: sub-tables merge key by key, anything else is replaced.
fn merge_tables(
    base: &mut toml::map::Map<String, toml::Value>,
    top: toml::map::Map<String, toml::Value>,
) {
    for (key, value) in top {
        match (base.get_mut(&key), value) {
            (Some(toml::Value::Table(old)), toml::Value::Table(new)) => merge_tables(old, new),
            (_, value) => {
                base.insert(key, value);
            }
        }
    }
}

/// Parses the inline `--config KEY = VALUE` overrides into one table.
///
/// # Errors
///
/// Returns an error when an override is not valid TOML.
pub fn parse_overrides(
    overrides: &[String],
) -> Result<toml::map::Map<String, toml::Value>, String> {
    let mut merged = toml::map::Map::new();
    for text in overrides {
        let table: toml::map::Map<String, toml::Value> = toml::from_str(text)
            .map_err(|err| format!("invalid --config override {text:?}: {err}"))?;
        merge_tables(&mut merged, table);
    }
    Ok(merged)
}

/// Loads the configuration from `path` (when given, following `extend`) with
/// the inline `overrides` applied on top.
///
/// # Errors
///
/// Same as [`load_file_config`], plus an `extend` that cannot be read or cycles.
pub fn load_config_with(
    path: Option<&std::path::Path>,
    overrides: &toml::map::Map<String, toml::Value>,
    registry: &RuleRegistry,
) -> Result<FileConfig, String> {
    let mut table = match path {
        Some(path) => read_table_extended(path, &mut Vec::new())?,
        None => toml::map::Map::new(),
    };
    merge_tables(&mut table, overrides.clone());
    let label = path.unwrap_or_else(|| std::path::Path::new("--config"));
    let mut config = parse_table(&table, label, registry)?;
    config.source = path.map(std::path::Path::to_path_buf);
    Ok(config)
}

fn parse_table(
    table: &toml::map::Map<String, toml::Value>,
    path: &std::path::Path,
    registry: &RuleRegistry,
) -> Result<FileConfig, String> {
    for key in table.keys() {
        if !ACCEPTED_KEYS.contains(&key.as_str()) {
            return Err(format!(
                "config file {}: unknown `tool.agentcanary.{key}`; expected one of {}",
                path.display(),
                ACCEPTED_KEYS.join(", ")
            ));
        }
    }
    for key in ["select", "ignore", "extend-select"] {
        if let Some(toml::Value::Array(values)) = table.get(key)
            && values.is_empty()
        {
            return Err(format!(
                "config file {}: `tool.agentcanary.{key}` must not be an empty list",
                path.display()
            ));
        }
    }
    let read_list = |name: &str| -> Result<Vec<String>, String> {
        match table.get(name) {
            None => Ok(Vec::new()),
            Some(toml::Value::Array(values)) => values
                .iter()
                .map(|value| {
                    let prefix = value
                        .as_str()
                        .ok_or_else(|| {
                            format!(
                                "config file {}: `tool.agentcanary.{name}` entries must be strings",
                                path.display()
                            )
                        })?
                        .to_owned();
                    if !known_prefix(&prefix, registry) {
                        return Err(format!(
                            "config file {}: `tool.agentcanary.{name}` {prefix:?} does not \
                             name a known rule or prefix",
                            path.display()
                        ));
                    }
                    Ok(prefix)
                })
                .collect(),
            Some(_) => Err(format!(
                "config file {}: `tool.agentcanary.{name}` must be a list of rule prefixes",
                path.display()
            )),
        }
    };
    let severity = match table.get("severity") {
        None => None,
        Some(value) => {
            let text = value
                .as_str()
                .ok_or_else(|| {
                    format!(
                        "config file {}: `tool.agentcanary.severity` must be a string",
                        path.display()
                    )
                })?
                .to_owned();
            Some(SeverityArg::parse(&text).ok_or_else(|| {
                format!(
                    "config file {}: `tool.agentcanary.severity` {text:?} is not one of \
                     low, medium, high, critical",
                    path.display()
                )
            })?)
        }
    };
    let min_confidence = match table.get("min-confidence") {
        None => None,
        Some(value) => {
            let text = value
                .as_str()
                .ok_or_else(|| {
                    format!(
                        "config file {}: `tool.agentcanary.min-confidence` must be a string",
                        path.display()
                    )
                })?
                .to_owned();
            Some(
                Confidence::parse(&text)
                    .map(ConfidenceArg::from)
                    .ok_or_else(|| {
                        format!(
                            "config file {}: `tool.agentcanary.min-confidence` {text:?} is not \
                             one of low, medium, high",
                            path.display()
                        )
                    })?,
            )
        }
    };
    let preview = match table.get("preview") {
        None => None,
        Some(value) => Some(value.as_bool().ok_or_else(|| {
            format!(
                "config file {}: `tool.agentcanary.preview` must be a boolean",
                path.display()
            )
        })?),
    };
    let python = match table.get("python") {
        None => None,
        Some(value) => Some(PathBuf::from(value.as_str().ok_or_else(|| {
            format!(
                "config file {}: `tool.agentcanary.python` must be a path string",
                path.display()
            )
        })?)),
    };
    let format = match table.get("output-format").or_else(|| table.get("format")) {
        None => None,
        Some(value) => {
            let text = value.as_str().unwrap_or_default();
            Some(
                <OutputFormatArg as ValueEnum>::from_str(text, true).map_err(|_| {
                    format!(
                        "config file {}: `tool.agentcanary.output-format` must be one of \
                         concise, full, json, sarif, github, gitlab",
                        path.display()
                    )
                })?,
            )
        }
    };
    let read_bool = |name: &str| -> Result<Option<bool>, String> {
        match table.get(name) {
            None => Ok(None),
            Some(value) => value.as_bool().map(Some).ok_or_else(|| {
                format!(
                    "config file {}: `tool.agentcanary.{name}` must be a boolean",
                    path.display()
                )
            }),
        }
    };
    let read_globs = |name: &str| -> Result<Option<Vec<String>>, String> {
        let Some(value) = table.get(name) else {
            return Ok(None);
        };
        let bad = || {
            format!(
                "config file {}: `tool.agentcanary.{name}` must be a list of glob patterns",
                path.display()
            )
        };
        let mut out = Vec::new();
        for item in value.as_array().ok_or_else(bad)? {
            let text = item.as_str().ok_or_else(bad)?;
            globset::Glob::new(text.trim_end_matches('/')).map_err(|err| {
                format!(
                    "config file {}: `tool.agentcanary.{name}` pattern {text:?}: {err}",
                    path.display()
                )
            })?;
            out.push(text.to_owned());
        }
        Ok(Some(out))
    };
    let warn_unused_ignores = match table.get("warn-unused-ignores") {
        None => None,
        Some(value) => Some(value.as_bool().ok_or_else(|| {
            format!(
                "config file {}: `tool.agentcanary.warn-unused-ignores` must be a boolean",
                path.display()
            )
        })?),
    };
    let include_tests = match table.get("include-tests") {
        None => None,
        Some(value) => Some(value.as_bool().ok_or_else(|| {
            format!(
                "config file {}: `tool.agentcanary.include-tests` must be a boolean",
                path.display()
            )
        })?),
    };
    let per_file_ignores = match table.get("per-file-ignores") {
        None => Vec::new(),
        Some(value) => {
            let patterns = value.as_table().ok_or_else(|| {
                format!(
                    "config file {}: `tool.agentcanary.per-file-ignores` must be a table \
                     of path patterns with lists of rule prefixes",
                    path.display()
                )
            })?;
            let mut entries = Vec::with_capacity(patterns.len());
            for (pattern, rules) in patterns {
                if pattern.trim().is_empty() {
                    return Err(format!(
                        "config file {}: `tool.agentcanary.per-file-ignores` has an empty \
                         path pattern key",
                        path.display()
                    ));
                }
                let rules = rules.as_array().ok_or_else(|| {
                    format!(
                        "config file {}: `tool.agentcanary.per-file-ignores.{pattern:?}` must \
                         be a list of rule prefixes",
                        path.display()
                    )
                })?;
                if rules.is_empty() {
                    return Err(format!(
                        "config file {}: `tool.agentcanary.per-file-ignores.{pattern:?}` must \
                         name at least one rule",
                        path.display()
                    ));
                }
                let rule_prefixes = rules
                    .iter()
                    .map(|value| {
                        let prefix = value
                            .as_str()
                            .ok_or_else(|| {
                                format!(
                                    "config file {}: \
                                     `tool.agentcanary.per-file-ignores.{pattern:?}` entries \
                                     must be strings",
                                    path.display()
                                )
                            })?
                            .to_owned();
                        if !known_prefix(&prefix, registry) {
                            return Err(format!(
                                "config file {}: \
                                 `tool.agentcanary.per-file-ignores.{pattern:?}` {prefix:?} does \
                                 not name a known rule or prefix",
                                path.display()
                            ));
                        }
                        Ok(prefix)
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                match PerFileIgnore::compile(path, pattern, rule_prefixes) {
                    Ok(entry) => entries.push(entry),
                    Err(error) => return Err(error.to_string()),
                }
            }
            entries
        }
    };
    let policy = read_policy(table, path)?;
    Ok(FileConfig {
        policy,
        select: read_list("select")?,
        ignore: read_list("ignore")?,
        extend_select: read_list("extend-select")?,
        exclude: read_globs("exclude")?,
        extend_exclude: read_globs("extend-exclude")?.unwrap_or_default(),
        respect_gitignore: read_bool("respect-gitignore")?,
        force_exclude: read_bool("force-exclude")?,
        type_inference: read_bool("type-inference")?,
        source: None,
        preview,
        severity,
        min_confidence,
        python,
        format,
        warn_unused_ignores,
        include_tests,
        per_file_ignores,
    })
}

/// Reads the project policy: `[mcp] allowed-commands` and `require-explicit-run-limit`.
fn read_policy(
    table: &toml::map::Map<String, toml::Value>,
    path: &std::path::Path,
) -> Result<agentcanary_core::ir::Policy, String> {
    let mut policy = agentcanary_core::ir::Policy::default();
    if let Some(mcp) = table.get("mcp") {
        let mcp = mcp.as_table().ok_or_else(|| {
            format!(
                "config file {}: `tool.agentcanary.mcp` must be a table",
                path.display()
            )
        })?;
        if let Some(key) = mcp.keys().find(|key| key.as_str() != "allowed-commands") {
            return Err(format!(
                "config file {}: unknown `tool.agentcanary.mcp.{key}`; expected `allowed-commands`",
                path.display()
            ));
        }
        if let Some(commands) = mcp.get("allowed-commands") {
            let bad = || {
                format!(
                    "config file {}: `tool.agentcanary.mcp.allowed-commands` must be a \
                     non-empty list of non-empty strings",
                    path.display()
                )
            };
            policy.allowed_mcp_executables = commands
                .as_array()
                .ok_or_else(bad)?
                .iter()
                .map(|value| match value.as_str() {
                    Some(text) if !text.is_empty() => Ok(text.to_owned()),
                    _ => Err(bad()),
                })
                .collect::<Result<_, _>>()?;
            if policy.allowed_mcp_executables.is_empty() {
                return Err(bad());
            }
        }
    }
    if let Some(value) = table.get("require-explicit-run-limit") {
        policy.require_explicit_run_limit = value.as_bool().ok_or_else(|| {
            format!(
                "config file {}: `tool.agentcanary.require-explicit-run-limit` must be a boolean",
                path.display()
            )
        })?;
    }
    Ok(policy)
}

/// Whether `path` is a dedicated config file (top-level keys, no `[tool.agentcanary]`).
fn is_dedicated_config(path: &std::path::Path) -> bool {
    matches!(
        path.file_name().and_then(|name| name.to_str()),
        Some("agentcanary.toml" | ".agentcanary.toml")
    )
}

/// Finds the configuration file for a scan starting at `start`: searching
/// `start` (or its parent when a file) and each ancestor, the first directory
/// holding `agentcanary.toml`, `.agentcanary.toml` (in that order) or a
/// `pyproject.toml` with a `[tool.agentcanary]` table wins.
#[must_use]
pub fn discover_config(start: &std::path::Path) -> Option<PathBuf> {
    let start = std::path::absolute(start).ok()?;
    let start = start.canonicalize().unwrap_or(start);
    let first = if start.is_file() {
        start.parent()?
    } else {
        start.as_path()
    };
    first.ancestors().find_map(|dir| {
        ["agentcanary.toml", ".agentcanary.toml"]
            .iter()
            .map(|name| dir.join(name))
            .find(|candidate| candidate.is_file())
            .or_else(|| {
                let pyproject = dir.join("pyproject.toml");
                let text = std::fs::read_to_string(&pyproject).ok()?;
                // An unparsable pyproject counts as a match so its error is reported.
                let has_table = toml::from_str::<toml::Value>(&text)
                    .map(|doc| {
                        doc.get("tool")
                            .and_then(|tool| tool.get("agentcanary"))
                            .is_some()
                    })
                    .unwrap_or(true);
                has_table.then_some(pyproject)
            })
    })
}

#[cfg(test)]
mod tests {
    use super::{RuleRegistry, SeverityArg, discover_config, load_file_config};
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn discovery_walks_up_and_prefers_dedicated_files() {
        let dir = tempdir().expect("temp dir");
        let root = dir.path().canonicalize().expect("canonical");
        let nested = root.join("a/b");
        fs::create_dir_all(&nested).expect("nested");
        fs::write(nested.join("x.py"), "").expect("source");
        assert_eq!(discover_config(&nested), None);
        // A pyproject without the table is skipped.
        fs::write(root.join("pyproject.toml"), "[project]\nname = \"x\"\n").expect("write");
        assert_eq!(discover_config(&nested), None);
        fs::write(root.join("pyproject.toml"), "[tool.agentcanary]\n").expect("write");
        assert_eq!(discover_config(&nested), Some(root.join("pyproject.toml")));
        // A file as start searches from its parent.
        assert_eq!(
            discover_config(&nested.join("x.py")),
            Some(root.join("pyproject.toml"))
        );
        // Dedicated files win in the same directory; the plain name beats the dotted one.
        fs::write(root.join(".agentcanary.toml"), "").expect("write");
        assert_eq!(
            discover_config(&nested),
            Some(root.join(".agentcanary.toml"))
        );
        fs::write(root.join("agentcanary.toml"), "").expect("write");
        assert_eq!(
            discover_config(&nested),
            Some(root.join("agentcanary.toml"))
        );
        // The closest directory wins over a dedicated file further up.
        fs::write(nested.join("pyproject.toml"), "[tool.agentcanary]\n").expect("write");
        assert_eq!(
            discover_config(&nested),
            Some(nested.join("pyproject.toml"))
        );
    }

    #[test]
    fn dedicated_file_uses_top_level_keys() {
        let dir = tempdir().expect("temp dir");
        let path = dir.path().join("agentcanary.toml");
        fs::write(
            &path,
            "severity = \"high\"\nformat = \"json\"\nwarn-unused-ignores = true\n",
        )
        .expect("write");
        let config = load_file_config(&path, &RuleRegistry::builtin()).expect("config loads");
        assert_eq!(config.severity, Some(SeverityArg::High));
        assert_eq!(config.format, Some(super::OutputFormatArg::Json));
        assert_eq!(config.warn_unused_ignores, Some(true));
        fs::write(&path, "format = \"xml\"\n").expect("write");
        assert!(load_file_config(&path, &RuleRegistry::builtin()).is_err());
    }

    #[test]
    fn parses_tool_table() {
        let dir = tempdir().expect("temp dir");
        let path = dir.path().join("pyproject.toml");
        fs::write(
            &path,
            "[tool.agentcanary]\nselect = [\"AGL1\"]\nignore = [\"AGL204\"]\npreview = true\nseverity = \"high\"\nmin-confidence = \"medium\"\n",
        )
        .expect("write config");
        let config = load_file_config(&path, &RuleRegistry::builtin()).expect("config loads");
        assert_eq!(config.select, vec!["AGL1".to_owned()]);
        assert_eq!(config.ignore, vec!["AGL204".to_owned()]);
        assert_eq!(config.preview, Some(true));
        assert_eq!(config.severity, Some(SeverityArg::High));
    }

    #[test]
    fn missing_tool_table_is_default() {
        let dir = tempdir().expect("temp dir");
        let path = dir.path().join("pyproject.toml");
        fs::write(&path, "[project]\nname = \"x\"\n").expect("write config");
        let config = load_file_config(&path, &RuleRegistry::builtin()).expect("config loads");
        assert!(config.select.is_empty());
        assert!(config.ignore.is_empty());
        assert_eq!(config.preview, None);
        assert_eq!(config.severity, None);
        assert_eq!(config.min_confidence, None);
        assert!(config.per_file_ignores.is_empty());
    }

    #[test]
    fn parses_policy_keys() {
        let dir = tempdir().expect("temp dir");
        let path = dir.path().join("agentcanary.toml");
        fs::write(
            &path,
            "require-explicit-run-limit = true\n[mcp]\nallowed-commands = [\"uvx\", \"npx\"]\n",
        )
        .expect("write config");
        let config = load_file_config(&path, &RuleRegistry::builtin()).expect("config loads");
        assert_eq!(config.policy.allowed_mcp_executables, ["uvx", "npx"]);
        assert!(config.policy.require_explicit_run_limit);
    }

    #[test]
    fn invalid_policy_keys_are_errors() {
        for body in [
            "[tool.agentcanary.mcp]\nallowed-commands = []\n",
            "[tool.agentcanary.mcp]\nallowed-commands = [\"\"]\n",
            "[tool.agentcanary.mcp]\nallowed-commands = \"uvx\"\n",
            "[tool.agentcanary.mcp]\nallowed = [\"uvx\"]\n",
            "[tool.agentcanary]\nmcp = 3\n",
            "[tool.agentcanary]\nrequire-explicit-run-limit = \"yes\"\n",
        ] {
            let dir = tempdir().expect("temp dir");
            let path = dir.path().join("pyproject.toml");
            fs::write(&path, body).expect("write config");
            assert!(
                load_file_config(&path, &RuleRegistry::builtin()).is_err(),
                "{body}"
            );
        }
    }

    #[test]
    fn invalid_severity_is_error() {
        let dir = tempdir().expect("temp dir");
        let path = dir.path().join("pyproject.toml");
        fs::write(&path, "[tool.agentcanary]\nseverity = \"loud\"\n").expect("write config");
        assert!(load_file_config(&path, &RuleRegistry::builtin()).is_err());
    }

    #[test]
    fn plain_severity_parsing() {
        assert_eq!(SeverityArg::parse("low"), Some(SeverityArg::Low));
        assert_eq!(SeverityArg::parse("nope"), None);
    }

    /// Writes a config file and loads it, mapping the error to its text.
    fn load(text: &str) -> Result<super::FileConfig, String> {
        let dir = tempdir().expect("temp dir");
        let path = dir.path().join("pyproject.toml");
        fs::write(&path, text).expect("write config");
        super::load_file_config(&path, &RuleRegistry::builtin())
    }

    #[test]
    fn parses_type_inference() {
        let on = load("[tool.agentcanary]\ntype-inference = true\n").expect("config loads");
        assert_eq!(on.type_inference, Some(true));
        let unset = load("[tool.agentcanary]\n").expect("config loads");
        assert_eq!(unset.type_inference, None);
        let error = load("[tool.agentcanary]\ntype-inference = 1\n").expect_err("not a boolean");
        assert!(error.contains("type-inference"), "{error}");
    }

    #[test]
    #[allow(clippy::similar_names)]
    fn parses_per_file_ignores() {
        let config = load(concat!(
            "[tool.agentcanary.per-file-ignores]\n",
            "\"tests/\" = [\"AGL\"]\n",
            "\"examples/*_test.py\" = [\"AGL202\", \"AGL204\"]\n",
        ))
        .expect("config loads");
        assert_eq!(config.per_file_ignores.len(), 2);
        let dir_entry = &config.per_file_ignores[1];
        let glob_entry = &config.per_file_ignores[0];
        assert_eq!(dir_entry.rule_prefixes, vec!["AGL".to_owned()]);
        assert!(dir_entry.matches("tests/test_shell.py"));
        assert!(dir_entry.matches("tests"));
        assert!(!dir_entry.matches("src/app.py"));
        assert!(glob_entry.matches("examples/login_test.py"));
        assert!(!glob_entry.matches("examples/login.py"));
        assert!(
            glob_entry
                .rule_prefixes
                .iter()
                .any(|prefix| "AGL202".starts_with(prefix.as_str()))
        );
    }

    #[test]
    fn is_ignored_matches_rule_and_file() {
        let config = load(concat!(
            "[tool.agentcanary.per-file-ignores]\n",
            "\"tests/\" = [\"AGL202\"]\n",
        ))
        .expect("config loads");
        assert!(config.is_ignored("AGL202", "tests/helper.py"));
        assert!(!config.is_ignored("AGL204", "tests/helper.py"));
        assert!(!config.is_ignored("AGL202", "src/app.py"));
    }

    #[test]
    fn unknown_per_file_rule_is_error() {
        let error = load("[tool.agentcanary.per-file-ignores]\n\"tests/\" = [\"AGL999\"]\n")
            .expect_err("unknown rule is an error");
        assert!(error.contains("per-file-ignores"), "error: {error}");
        assert!(error.contains("AGL999"), "error: {error}");
    }

    #[test]
    fn empty_per_file_key_is_error() {
        let error = load("[tool.agentcanary.per-file-ignores]\n\"\" = [\"AGL\"]\n")
            .expect_err("empty key is an error");
        assert!(error.contains("empty"), "error: {error}");
    }

    #[test]
    fn empty_per_file_rule_list_is_error() {
        let error = load("[tool.agentcanary.per-file-ignores]\n\"tests/\" = []\n")
            .expect_err("empty list is an error");
        assert!(error.contains("at least one rule"), "error: {error}");
    }

    #[test]
    fn empty_select_list_is_error() {
        let error =
            load("[tool.agentcanary]\nselect = []\n").expect_err("empty select is an error");
        assert!(error.contains("select"), "error: {error}");
    }

    #[test]
    fn unknown_field_is_error() {
        let error = load("[tool.agentcanary]\nseverities = \"high\"\n")
            .expect_err("unknown field is an error");
        assert!(
            error.contains("unknown `tool.agentcanary.severities`"),
            "error: {error}"
        );
    }

    #[test]
    fn unknown_select_rule_is_error() {
        let error = load("[tool.agentcanary]\nselect = [\"AGL999\"]\n")
            .expect_err("unknown select rule is an error");
        assert!(error.contains("AGL999"), "error: {error}");
        assert!(error.contains("select"), "error: {error}");
    }

    #[test]
    fn custom_prefix_is_accepted() {
        let config = load("[tool.agentcanary]\nignore = [\"ORG1\"]\n").expect("config loads");
        assert_eq!(config.ignore, vec!["ORG1".to_owned()]);
    }

    #[test]
    fn registry_rule_ids_outside_the_builtins_are_known_prefixes() {
        use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};
        struct Extra(RuleMetadata);
        impl Rule for Extra {
            fn metadata(&self) -> &RuleMetadata {
                &self.0
            }
            fn check(&self, _cx: &RuleContext<'_>, _out: &mut Vec<Violation>) {}
        }
        let mut registry = RuleRegistry::builtin();
        let meta = crate::custom_rules::custom_metadata(
            "AGL950",
            "extra",
            "d",
            agentcanary_core::Severity::Low,
            agentcanary_core::Confidence::Low,
            agentcanary_core::Lifecycle::Stable,
            "r",
        );
        registry.add_rule(Box::new(Extra(meta))).expect("added");
        assert!(super::known_prefix("AGL95", &registry));
        assert!(!super::known_prefix("AGL95", &RuleRegistry::builtin()));
    }
}
