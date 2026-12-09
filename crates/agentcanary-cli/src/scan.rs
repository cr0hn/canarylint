//! File discovery and the `check` and `inventory` analysis pipelines.
//!
//! The scanner works purely on file text: it never executes, imports or
//! installs the analyzed project and never touches the network.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use agentcanary_core::diagnostic::{Confidence, Diagnostic, Lifecycle, Severity};
use agentcanary_core::fingerprint::fingerprint;
use agentcanary_core::model::SourceId;
use agentcanary_core::rule::{Rule, RuleContext, into_diagnostic};
use agentcanary_frameworks::{ConfigInput, run_all};
use agentcanary_python::Engine;

use crate::exit::ExitCode;
use crate::position::Position;
use agentcanary_core::spec::{Spec, SpecLayer};
use agentcanary_core::versions::Versions;
use std::sync::Arc;

use crate::registry::RuleRegistry;
use crate::rules_file::load_rule_files;

/// Files above this size are rejected with an operational error.
pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// Directories skipped by every directory scan.
pub const DEFAULT_EXCLUDED_DIRS: &[&str] = &[
    ".venv",
    "venv",
    ".git",
    "node_modules",
    "__pycache__",
    "build",
    "dist",
    ".tox",
    ".mypy_cache",
    ".pytest_cache",
    "site-packages",
];

/// Whether a directory entry name is test code: skipped by directory scans
/// unless `include_tests` is set (`test.py` covers per-case e2e test folders). Explicit file
/// arguments are never filtered.
fn is_test_entry(name: &str, is_dir: bool) -> bool {
    if is_dir {
        return name == "tests" || name == "test";
    }
    name == "conftest.py"
        || name == "test.py"
        || (name.ends_with(".py") && (name.starts_with("test_") || name.ends_with("_test.py")))
}

/// One file or path the scan could not handle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationalError {
    pub path: String,
    pub line: usize,
    pub column: usize,
    pub message: String,
}

/// One coverage note from the adapters, with resolved positions.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CoverageEntry {
    pub path: String,
    pub line: usize,
    pub column: usize,
    pub framework: Option<String>,
    pub message: String,
}

/// A diagnostic resolved against its source file.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RenderedFinding {
    pub rule_id: String,
    pub title: String,
    pub severity: Severity,
    pub confidence: Confidence,
    pub lifecycle: Lifecycle,
    pub path: String,
    pub start: Position,
    pub end: Position,
    pub message: String,
    pub evidence: Vec<RenderedEvidence>,
    pub remediation: String,
    pub fingerprint: String,
    /// Byte offset of the finding start; used for deterministic ordering,
    /// never serialized into reports.
    pub start_offset: usize,
}

/// Evidence resolved to a path and a 1-based position.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RenderedEvidence {
    pub kind: String,
    pub path: String,
    pub line: usize,
    pub column: usize,
    pub message: String,
}

/// The full result of one scan.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// Findings sorted by (path, start offset, rule id).
    pub findings: Vec<RenderedFinding>,
    pub errors: Vec<OperationalError>,
    pub coverage: Vec<CoverageEntry>,
    /// Files successfully read, registered and analyzed.
    pub files_scanned: usize,
    /// Distinct scanned files that carry at least one operational error.
    pub files_with_errors: usize,
    /// Findings removed by `# agentcanary: ignore[...]` suppression comments.
    pub suppressed: usize,
}

/// Options controlling one scan.
#[derive(Clone, Debug)]
pub struct ScanOptions {
    /// Rule-id prefixes to include; empty means every rule.
    pub select: Vec<String>,
    /// Rule-id prefixes to exclude, applied after `select`.
    pub ignore: Vec<String>,
    /// Run preview rules in addition to stable rules.
    pub preview: bool,
    /// Also scan test code (`tests/`, `test_*.py`, `conftest.py`...) found by
    /// a directory scan; skipped by default.
    pub include_tests: bool,
    /// Report findings at this severity or higher.
    pub min_severity: Severity,
    /// Report findings at this confidence or higher.
    pub min_confidence: Confidence,
    /// Rules disabled for some files, from `per-file-ignores`.
    pub per_file_ignores: Vec<crate::cli::PerFileIgnore>,
    /// Rule prefixes given explicitly on the command line with `--select`;
    /// a per-file ignore never overrides them.
    pub explicit_select: Vec<String>,
    /// Report suppression comments that matched no finding as `AGL900`
    /// findings.
    pub warn_unused_ignores: bool,
    /// The environment the type oracle reads; `None` discovers one (see [`python_environment`]).
    pub python: Option<PathBuf>,
    /// Open ty and ask it about receivers the engine leaves unresolved. Off: no ty database.
    pub type_inference: bool,
    /// Project policy from the configuration file (MCP allowlist, run-limit requirement).
    pub policy: agentcanary_core::ir::Policy,
    /// `exclude`: replaces the default excluded directories when set.
    pub exclude: Option<Vec<String>>,
    /// `extend-exclude`: excluded in addition to `exclude` or the defaults.
    pub extend_exclude: Vec<String>,
    /// `respect-gitignore`: honour `.gitignore` and `.ignore` files.
    pub respect_gitignore: bool,
    /// `force-exclude`: apply the exclusions to files passed explicitly too.
    pub force_exclude: bool,
    /// Leak the engine, the ty database and the model instead of dropping them
    /// at the end of the scan. Only for a process that exits right after.
    pub skip_teardown: bool,
}

impl Default for ScanOptions {
    fn default() -> Self {
        ScanOptions {
            select: Vec::new(),
            ignore: Vec::new(),
            preview: false,
            include_tests: false,
            min_severity: Severity::Low,
            min_confidence: Confidence::Low,
            per_file_ignores: Vec::new(),
            explicit_select: Vec::new(),
            warn_unused_ignores: false,
            python: None,
            type_inference: false,
            policy: agentcanary_core::ir::Policy::default(),
            exclude: None,
            extend_exclude: Vec::new(),
            respect_gitignore: true,
            force_exclude: false,
            skip_teardown: false,
        }
    }
}

/// Globs for one `exclude` entry. A pattern without a slash matches a file
/// or directory of that name at any depth; one with a slash is anchored at
/// the scan path. A directory also excludes everything below it.
fn exclude_globs(pattern: &str) -> Vec<String> {
    let p = pattern.trim_start_matches("./").trim_end_matches('/');
    let p = p.trim_start_matches('/');
    if p.contains('/') {
        vec![p.to_owned(), format!("{p}/**")]
    } else {
        vec![format!("**/{p}"), format!("**/{p}/**")]
    }
}

/// The compiled exclusion set of a scan: `exclude` (or the default
/// directories) plus `extend-exclude`.
pub(crate) fn exclude_set(options: &ScanOptions) -> globset::GlobSet {
    let base: Vec<String> = options.exclude.clone().unwrap_or_else(|| {
        DEFAULT_EXCLUDED_DIRS
            .iter()
            .map(|name| (*name).to_owned())
            .collect()
    });
    let mut builder = globset::GlobSetBuilder::new();
    for pattern in base.iter().chain(&options.extend_exclude) {
        for glob in exclude_globs(pattern) {
            // An invalid pattern excludes nothing; the config check rejects it first.
            if let Ok(glob) = globset::Glob::new(&glob) {
                builder.add(glob);
            }
        }
    }
    builder
        .build()
        .unwrap_or_else(|_| globset::GlobSet::empty())
}

impl ScanOptions {
    /// Whether a rule with this metadata runs in this scan.
    pub(crate) fn rule_selected(&self, metadata: &agentcanary_core::rule::RuleMetadata) -> bool {
        if metadata.lifecycle == Lifecycle::Preview && !self.preview {
            return false;
        }
        if !self.select.is_empty()
            && !self
                .select
                .iter()
                .any(|prefix| metadata.id.starts_with(prefix.as_str()))
        {
            return false;
        }
        if self
            .ignore
            .iter()
            .any(|prefix| metadata.id.starts_with(prefix.as_str()))
        {
            return false;
        }
        true
    }
}

/// One discovered Python file ready for analysis.
#[derive(Debug)]
struct DiscoveredFile {
    /// Path as printed in reports: relative to the scan root when inside
    /// it, as given otherwise.
    display: String,
    text: String,
}

/// What one scan argument produced.
#[derive(Debug)]
enum WalkOutcome {
    Files(Vec<DiscoveredFile>),
    /// Problems for the argument itself or files inside it.
    Failures(Vec<OperationalError>),
}

/// Discovers `*.py` files under `path`, honouring `.gitignore` and the
/// default-excluded directories, never following symlinks. Paths inside
/// `path` are reported relative to it; `path` itself stays as given.
fn discover(path: &Path, options: &ScanOptions) -> WalkOutcome {
    let include_tests = options.include_tests;
    let excluded = exclude_set(options);
    let display = path.display().to_string();
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(md) => md,
        Err(err) => {
            return WalkOutcome::Failures(vec![OperationalError {
                path: display.clone(),
                line: 1,
                column: 1,
                message: format!("cannot access {display}: {err}"),
            }]);
        }
    };
    if metadata.file_type().is_symlink() {
        return WalkOutcome::Failures(vec![OperationalError {
            path: display.clone(),
            line: 1,
            column: 1,
            message: format!("cannot scan {display}: symbolic links are not followed"),
        }]);
    }
    if metadata.is_file() {
        if options.force_exclude && excluded.is_match(path.strip_prefix("./").unwrap_or(path)) {
            return WalkOutcome::Files(Vec::new());
        }
        return match read_python_source(path) {
            Ok(Some(text)) => WalkOutcome::Files(vec![DiscoveredFile { display, text }]),
            Ok(None) => WalkOutcome::Files(Vec::new()),
            Err(message) => WalkOutcome::Failures(vec![OperationalError {
                path: display,
                line: 1,
                column: 1,
                message,
            }]),
        };
    }
    if !metadata.is_dir() {
        return WalkOutcome::Failures(vec![OperationalError {
            path: display.clone(),
            line: 1,
            column: 1,
            message: format!("{display} is not a regular file or directory"),
        }]);
    }

    let mut builder = ignore::WalkBuilder::new(path);
    // Standard filters honour `.gitignore` and `.ignore` files, including
    // those above the walk root; `require_git(false)` keeps that working
    // outside any git repository. Symlinked directories are never
    // followed.
    builder
        .standard_filters(true)
        .require_git(false)
        .follow_links(false);
    if !options.respect_gitignore {
        builder
            .git_ignore(false)
            .git_global(false)
            .git_exclude(false)
            .ignore(false)
            .parents(false);
    }
    let root = path.to_path_buf();
    builder.filter_entry(move |entry| {
        if entry.depth() == 0 {
            return true;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_dir = entry.file_type().is_some_and(|ft| ft.is_dir());
        let relative = entry.path().strip_prefix(&root).unwrap_or(entry.path());
        !(excluded.is_match(relative) || (!include_tests && is_test_entry(&name, is_dir)))
    });

    let mut files: Vec<PathBuf> = Vec::new();
    let mut failures = Vec::new();
    for entry in builder.build() {
        match entry {
            Ok(entry) => {
                if entry.file_type().is_none_or(|ft| !ft.is_file()) {
                    continue;
                }
                let file_path = entry.path().to_path_buf();
                match read_python_source(&file_path) {
                    Ok(Some(_)) | Ok(None) => files.push(file_path),
                    Err(message) => failures.push(OperationalError {
                        path: display_path(&file_path, Some(path)),
                        line: 1,
                        column: 1,
                        message,
                    }),
                }
            }
            Err(err) => {
                let message = err.to_string();
                failures.push(OperationalError {
                    path: display.clone(),
                    line: 1,
                    column: 1,
                    message: format!("cannot walk {display}: {message}"),
                });
            }
        }
    }
    files.sort();
    let mut discovered = Vec::with_capacity(files.len());
    for file_path in files {
        // Registration re-reads the file; discovery already vetted it.
        match read_python_source(&file_path) {
            Ok(Some(text)) => discovered.push(DiscoveredFile {
                display: display_path(&file_path, Some(path)),
                text,
            }),
            Ok(None) => {}
            Err(message) => failures.push(OperationalError {
                path: display_path(&file_path, Some(path)),
                line: 1,
                column: 1,
                message,
            }),
        }
    }
    if discovered.is_empty() && !failures.is_empty() {
        return WalkOutcome::Failures(failures);
    }
    WalkOutcome::Files(discovered)
}

/// A path for reports: relative to `root` when the path is inside it,
/// unchanged otherwise; never an absolute home path.
fn display_path(path: &Path, root: Option<&Path>) -> String {
    match root {
        Some(root) => match path.strip_prefix(root) {
            Ok(relative) => relative.display().to_string(),
            Err(_err) => path.display().to_string(),
        },
        None => path.display().to_string(),
    }
}

/// Reads one Python file if it qualifies: correct extension, not a symlink,
/// within the size limit, valid UTF-8.
///
/// `Ok(None)` means the path is not a Python file and is skipped quietly.
///
/// # Errors
///
/// Returns an operational message when the file cannot be read, exceeds
/// [`MAX_FILE_BYTES`], is a symlink, or is not valid UTF-8.
fn read_python_source(path: &Path) -> Result<Option<String>, String> {
    let is_python = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("py"));
    if !is_python {
        return Ok(None);
    }
    let display = path.display().to_string();
    let metadata =
        std::fs::symlink_metadata(path).map_err(|err| format!("cannot read {display}: {err}"))?;
    if metadata.file_type().is_symlink() {
        return Err(format!(
            "cannot read {display}: symbolic links are not followed"
        ));
    }
    if metadata.len() > MAX_FILE_BYTES {
        return Err(format!(
            "cannot read {display}: file is {} bytes, which exceeds the {MAX_FILE_BYTES} byte limit",
            metadata.len()
        ));
    }
    let bytes = std::fs::read(path).map_err(|err| format!("cannot read {display}: {err}"))?;
    match String::from_utf8(bytes) {
        Ok(text) => Ok(Some(text)),
        Err(_) => Err(format!(
            "cannot read {display}: the file is not valid UTF-8"
        )),
    }
}

/// Builds an engine from disk: discover files, then read and register them.
/// Returns the files that were registered, in registration order, alongside
/// operational errors for everything that failed.
fn load_sources(
    paths: &[PathBuf],
    options: &ScanOptions,
) -> (Vec<DiscoveredFile>, Vec<OperationalError>) {
    let mut files = Vec::new();
    let mut errors = Vec::new();
    for path in paths {
        match discover(path, options) {
            WalkOutcome::Files(discovered) => files.extend(discovered),
            WalkOutcome::Failures(mut failures) => errors.append(&mut failures),
        }
    }
    files.sort_by(|a, b| a.display.cmp(&b.display));
    (files, errors)
}

/// Everything the pipeline needs after loading: the engine, per-source
/// display paths, and accumulated errors.
struct Loaded {
    engine: Engine,
    /// Display path per registered source id, in registration order.
    source_paths: Vec<(SourceId, String)>,
    errors: Vec<OperationalError>,
}

/// Parses and registers every discovered file. Syntax issues become
/// operational errors; the file stays analyzable.
fn parse_sources(files: &[DiscoveredFile]) -> Loaded {
    let mut engine = Engine::new();
    let mut source_paths = Vec::with_capacity(files.len());
    let mut errors = Vec::new();
    let inputs: Vec<(&str, &str)> = files
        .iter()
        .map(|file| (file.display.as_str(), file.text.as_str()))
        .collect();
    for (file, (source, issues)) in files.iter().zip(engine.add_files(&inputs)) {
        source_paths.push((source, file.display.clone()));
        for issue in issues {
            let start = Position::at_byte(&file.text, issue.span.start);
            errors.push(OperationalError {
                path: file.display.clone(),
                line: start.line,
                column: start.column,
                message: format!("syntax error: {}", issue.message),
            });
        }
    }
    Loaded {
        engine,
        source_paths,
        errors,
    }
}

/// Runs the full analysis pipeline over loaded sources: the registry's
/// rules, then the scan root's rule file on top of them.
///
/// # Errors
///
/// Returns an error only when the scan cannot be reliable: no Python file
/// was discovered under the given paths, or the rule file is malformed.
pub fn run_scan(
    registry: &RuleRegistry,
    paths: &[PathBuf],
    options: &ScanOptions,
) -> Result<Report, String> {
    let (files, errors) = load_sources(paths, options);
    if files.is_empty() && errors.is_empty() {
        return Err("no Python files found in the given paths".to_owned());
    }
    // A malformed rule file is a configuration error: exit 2.
    let pack = load_rule_files(paths)?;
    let oracle = options
        .type_inference
        .then(|| type_oracle(paths, options.python.as_deref()))
        .flatten();
    let root = scan_root(paths);
    let env = python_environment(&root, options.python.as_deref());
    let versions = Versions::detect(&root, env.as_deref());
    let mut report = with_effective_spec(registry, pack.spec, &versions, || {
        scan_files(registry, &pack.rules, files, errors, options, oracle)
    })??;
    let mut config = crate::agent_config::scan_config_files(registry, paths, options);
    config.retain(|finding| {
        finding.severity >= options.min_severity
            && finding.confidence >= options.min_confidence
            && !options.per_file_ignores.iter().any(|entry| {
                entry.matches(&finding.path)
                    && entry
                        .rule_prefixes
                        .iter()
                        .any(|prefix| finding.rule_id.starts_with(prefix.as_str()))
            })
    });
    report.findings.extend(config);
    report.findings.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then_with(|| a.start_offset.cmp(&b.start_offset))
            .then_with(|| a.rule_id.cmp(&b.rule_id))
    });
    Ok(report)
}

/// The scan root ty works from: the first path, or its directory when it is a file. Display paths
/// are relative to it.
fn scan_root(paths: &[PathBuf]) -> PathBuf {
    let first = paths.first().cloned().unwrap_or_else(|| PathBuf::from("."));
    if first.is_file() {
        // A bare filename has the empty path as parent.
        first
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
    } else {
        first
    }
}

/// The Python environment ty reads: `--python`/`python` config, then `VIRTUAL_ENV`, then `.venv`
/// or `venv` in the scan root. `None` leaves ty to the bundled typeshed. Nothing is executed.
fn python_environment(root: &Path, explicit: Option<&Path>) -> Option<PathBuf> {
    explicit
        .map(Path::to_path_buf)
        .or_else(|| {
            std::env::var_os("VIRTUAL_ENV")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        })
        .or_else(|| {
            [".venv", "venv"]
                .into_iter()
                .map(|name| root.join(name))
                .find(|dir| dir.join("pyvenv.cfg").is_file())
        })
}

/// The ty type oracle over the scan root. A project ty rejects (bad environment) scans without
/// types: name resolution alone, as before ty.
fn type_oracle(
    paths: &[PathBuf],
    python: Option<&Path>,
) -> Option<Arc<dyn agentcanary_python::types::TypeOracle>> {
    let root = scan_root(paths);
    let env = python_environment(&root, python);
    match agentcanary_types::TyOracle::open(&root, env.as_deref()) {
        Ok(oracle) => Some(Arc::new(oracle)),
        Err(error) => {
            eprintln!("agentcanary: type inference disabled: {error}");
            None
        }
    }
}

/// Runs `body` with the effective spec of one scan: embedded, then the registry's packs, then the
/// user file's layer. The spec is read only inside this scope.
fn with_effective_spec<R>(
    registry: &RuleRegistry,
    user: Option<SpecLayer>,
    versions: &Versions,
    body: impl FnOnce() -> R,
) -> Result<R, String> {
    let mut layers = registry.spec_layers().to_vec();
    layers.extend(user);
    let spec = Spec::with_layers_for(&layers, versions).map_err(|error| error.to_string())?;
    Ok(agentcanary_core::spec::scoped(Arc::new(spec), body))
}

/// Scans in-memory `(display path, text)` files with the registry's rules
/// only; the entry point of `testing::scan_with`.
///
/// # Errors
///
/// Returns an error when `files` is empty.
pub fn scan_texts(
    registry: &RuleRegistry,
    files: &[(&str, &str)],
    options: &ScanOptions,
) -> Result<Report, String> {
    if files.is_empty() {
        return Err("no Python files found in the given paths".to_owned());
    }
    let mut discovered: Vec<DiscoveredFile> = files
        .iter()
        .map(|(display, text)| DiscoveredFile {
            display: (*display).to_owned(),
            text: (*text).to_owned(),
        })
        .collect();
    discovered.sort_by(|a, b| a.display.cmp(&b.display));
    with_effective_spec(registry, None, &Versions::default(), || {
        scan_files(registry, &[], discovered, Vec::new(), options, None)
    })?
}

fn scan_files(
    registry: &RuleRegistry,
    user_rules: &[Box<dyn Rule>],
    files: Vec<DiscoveredFile>,
    mut errors: Vec<OperationalError>,
    options: &ScanOptions,
    oracle: Option<Arc<dyn agentcanary_python::types::TypeOracle>>,
) -> Result<Report, String> {
    let mut loaded = parse_sources(&files);
    if let Some(oracle) = oracle {
        loaded.engine.set_type_oracle(oracle);
    }
    errors.extend(loaded.errors);

    let configs: Vec<ConfigInput> = Vec::new();
    let mut model = run_all(&mut loaded.engine, &configs);
    model.policy = options.policy.clone();
    // The model carries the display paths so rules need no engine.
    for (source, path) in &loaded.source_paths {
        if let Some(entry) = model.sources.get_mut(source.0 as usize) {
            entry.path.clone_from(path);
        }
    }
    let selected: Vec<&dyn Rule> = registry
        .rules()
        .iter()
        .chain(user_rules)
        .map(AsRef::as_ref)
        .filter(|rule| options.rule_selected(rule.metadata()))
        .collect();
    // Only user rule files query the facts graph; skip the Grafeo build otherwise.
    let graph = if selected.iter().any(|rule| rule.reads_graph()) {
        crate::facts_graph::build(&model, &loaded.engine, &loaded.source_paths)?
    } else {
        agentcanary_core::graph::GraphBuilder::new()
            .build()
            .map_err(|error| error.to_string())?
    };
    let cx = RuleContext {
        model: &model,
        graph: &graph,
    };

    // One loop runs every rule: built-in, registered and user-file rules,
    // in that order. Findings of all of them go through the steps below
    // (severity and confidence floor, per-file ignores, inline suppression,
    // ordering) unchanged.
    let mut findings = Vec::new();
    let mut rule_notes = Vec::new();
    for rule in selected {
        let mut violations = Vec::new();
        rule.check(&cx, &mut violations);
        // A user rule that cannot run as written is a configuration error.
        if let Some(error) = rule.config_error() {
            return Err(error);
        }
        if let Some(note) = rule.coverage_note() {
            rule_notes.push(CoverageEntry {
                path: String::new(),
                line: 0,
                column: 0,
                framework: Some("cypher".to_owned()),
                message: note,
            });
        }
        for violation in violations {
            let diagnostic = into_diagnostic(rule.metadata(), violation);
            findings.push(render_finding(
                &diagnostic,
                rule.metadata(),
                &loaded.engine,
                &loaded.source_paths,
            ));
        }
    }

    findings.retain(|finding| {
        finding.severity >= options.min_severity && finding.confidence >= options.min_confidence
    });
    // A per-file ignore removes a finding in the files its pattern matches,
    // unless the same rule was selected explicitly on the command line.
    findings.retain(|finding| {
        let ignored = options.per_file_ignores.iter().any(|entry| {
            entry.matches(&finding.path)
                && entry
                    .rule_prefixes
                    .iter()
                    .any(|prefix| finding.rule_id.starts_with(prefix.as_str()))
        });
        let explicitly_selected = options
            .explicit_select
            .iter()
            .any(|prefix| finding.rule_id.starts_with(prefix.as_str()));
        !ignored || explicitly_selected
    });
    // Inline suppression: a `# agentcanary: ignore[...]` comment on the
    // finding line or the line above it removes the finding. The scan is a
    // configuration error — exit 2 — when a suppression comment carries no
    // reason.
    let mut suppressions = Vec::new();
    for (source, path) in &loaded.source_paths {
        if path.is_empty() {
            // The frameworks crate's fallback for configuration-derived
            // facts holds no scanned Python text.
            continue;
        }
        match crate::suppress::scan_suppressions(path, loaded.engine.source_text(*source)) {
            Ok(mut found) => suppressions.append(&mut found),
            Err(error) => return Err(error.message()),
        }
    }
    let suppressed = crate::suppress::apply(&mut findings, &mut suppressions);
    if options.warn_unused_ignores {
        let mut warnings = crate::suppress::unused_findings(&suppressions);
        warnings.retain(|warning| {
            warning.severity >= options.min_severity && warning.confidence >= options.min_confidence
        });
        findings.extend(warnings);
    }

    findings.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then_with(|| a.start_offset.cmp(&b.start_offset))
            .then_with(|| a.rule_id.cmp(&b.rule_id))
    });

    let mut coverage = render_coverage(&model, &loaded.engine, &loaded.source_paths);
    coverage.append(&mut rule_notes);
    let scanned: usize = loaded.source_paths.len();
    let with_errors: usize = errors
        .iter()
        .map(|error| error.path.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    let report = Report {
        findings,
        errors,
        coverage,
        files_scanned: scanned,
        files_with_errors: with_errors,
        suppressed,
    };
    if options.skip_teardown {
        // The process exits next; freeing the ASTs, IR and salsa DB only costs time.
        std::mem::forget(loaded.engine);
        std::mem::forget(loaded.source_paths);
        std::mem::forget(model);
        std::mem::forget(graph);
    }
    Ok(report)
}

/// Decides the exit code for a finished scan.
///
/// The scan is unreliable — exit 2 — when nothing was analyzed at all, when
/// every analyzed file failed to parse, or when every discovered file failed
/// to be read. Otherwise the exit code reflects the surviving findings,
/// which were already filtered to the `--severity` threshold: any remaining
/// finding meets the failure threshold by definition.
#[must_use]
pub fn scan_exit_code(report: &Report) -> ExitCode {
    if report.files_scanned == 0 {
        return ExitCode::Failure;
    }
    if report.files_with_errors >= report.files_scanned && report.files_scanned > 0 {
        return ExitCode::Failure;
    }
    if report.findings.is_empty() {
        ExitCode::Success
    } else {
        ExitCode::Findings
    }
}

/// Renders one diagnostic against engine source text.
fn render_finding(
    diagnostic: &Diagnostic,
    metadata: &agentcanary_core::rule::RuleMetadata,
    engine: &Engine,
    source_paths: &[(SourceId, String)],
) -> RenderedFinding {
    let path = source_display_path(diagnostic.source, source_paths);
    let text = engine.source_text(diagnostic.source);
    let start = Position::at_byte(text, diagnostic.span.start);
    let end = Position::at_byte(text, diagnostic.span.end);
    let evidence = diagnostic
        .evidence
        .iter()
        .map(|item| {
            let evidence_text = engine.source_text(item.source);
            let position = Position::at_byte(evidence_text, item.span.start);
            RenderedEvidence {
                kind: kind_label(item.kind),
                path: source_display_path(item.source, source_paths),
                line: position.line,
                column: position.column,
                message: item.message.clone(),
            }
        })
        .collect::<Vec<_>>();
    let mut evidence = evidence;
    if let Some(message) = assumed_version_note(diagnostic, text) {
        evidence.push(RenderedEvidence {
            kind: "note".to_owned(),
            path: path.clone(),
            line: start.line,
            column: start.column,
            message,
        });
    }
    RenderedFinding {
        rule_id: diagnostic.rule_id.clone(),
        title: diagnostic.title.clone(),
        severity: diagnostic.severity,
        confidence: diagnostic.confidence,
        lifecycle: metadata.lifecycle,
        path: path.clone(),
        start,
        end,
        message: diagnostic.message.clone(),
        evidence,
        remediation: diagnostic.remediation.clone(),
        fingerprint: fingerprint(&path, text, diagnostic),
        start_offset: diagnostic.span.start,
    }
}

/// "version of <pkg> unknown; rule assumes <range>" when the finding's call hits a
/// version-gated spec entry that applies only because the version is unpinned.
fn assumed_version_note(diagnostic: &Diagnostic, text: &str) -> Option<String> {
    let spec = agentcanary_core::spec::python();
    if spec.assumed.is_empty() {
        return None;
    }
    std::iter::once(diagnostic.span)
        .chain(
            diagnostic
                .evidence
                .iter()
                .filter(|e| {
                    e.source == diagnostic.source
                        && e.kind == agentcanary_core::diagnostic::EvidenceKind::Sink
                })
                .map(|e| e.span),
        )
        .find_map(|span| {
            let call = text.get(span.start..span.end)?;
            spec.assumed_note(call.split('(').next().unwrap_or(call), |root| {
                imports_root(text, root)
            })
        })
}

/// Whether `text` has an `import <root>` or `from <root>` line, at any depth of the module path.
fn imports_root(text: &str, root: &str) -> bool {
    text.lines().any(|line| {
        let line = line.trim_start();
        let Some(rest) = line
            .strip_prefix("import ")
            .or_else(|| line.strip_prefix("from "))
        else {
            return false;
        };
        rest.trim_start()
            .strip_prefix(root)
            .is_some_and(|after| !after.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
    })
}

#[cfg(test)]
mod import_tests {
    use super::imports_root;

    #[test]
    fn root_module_must_be_imported() {
        let source = "from agents import Agent\nimport os, crewai_tools\n";
        assert!(imports_root(source, "agents"));
        assert!(
            !imports_root(source, "crewai"),
            "crewai_tools is not crewai"
        );
        assert!(imports_root("from crewai.agent import Agent", "crewai"));
        assert!(!imports_root("x = 'import crewai'", "crewai"));
    }
}

/// Adapts the IR evidence kind to its serialized label.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn kind_label(kind: agentcanary_core::diagnostic::EvidenceKind) -> String {
    match kind {
        agentcanary_core::diagnostic::EvidenceKind::Primary => "primary",
        agentcanary_core::diagnostic::EvidenceKind::Source => "source",
        agentcanary_core::diagnostic::EvidenceKind::Sink => "sink",
        agentcanary_core::diagnostic::EvidenceKind::Control => "control",
    }
    .to_owned()
}

/// The display path of a source id; empty when unknown (source id zero is
/// the frameworks crate's fallback for configuration-derived facts).
fn source_display_path(source: SourceId, source_paths: &[(SourceId, String)]) -> String {
    source_paths
        .iter()
        .find(|(id, _)| *id == source)
        .map(|(_, path)| path.clone())
        .unwrap_or_default()
}

/// Coverage notes with resolved positions.
fn render_coverage(
    model: &agentcanary_core::ir::Model,
    engine: &Engine,
    source_paths: &[(SourceId, String)],
) -> Vec<CoverageEntry> {
    model
        .coverage
        .iter()
        .map(|note| {
            let text = engine.source_text(note.source);
            let offset = note.span.map_or(0, |span| span.start);
            let position = Position::at_byte(text, offset);
            CoverageEntry {
                path: source_display_path(note.source, source_paths),
                line: position.line,
                column: position.column,
                framework: note.framework.clone(),
                message: note.message.clone(),
            }
        })
        .collect()
}

/// The analysis model rendered for `agentcanary inventory`.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Inventory {
    pub sources: Vec<InventorySource>,
    pub agents: Vec<serde_json::Value>,
    pub tools: Vec<serde_json::Value>,
    pub model_invocations: Vec<serde_json::Value>,
    pub mcp_servers: Vec<serde_json::Value>,
    pub guardrails: Vec<serde_json::Value>,
    pub coverage: Vec<CoverageEntry>,
    pub facts: Vec<serde_json::Value>,
    /// Detected framework packages: name, version (or declared range) and where it came from.
    pub packages: Vec<serde_json::Value>,
}

/// Distributions the inventory reports versions for (PEP 503 names).
const FRAMEWORK_PACKAGES: &[&str] = &[
    "openai",
    "openai-agents",
    "anthropic",
    "claude-agent-sdk",
    "langchain",
    "langchain-core",
    "langchain-community",
    "langchain-openai",
    "langchain-anthropic",
    "langgraph",
    "crewai",
    "pydantic-ai",
    "pydantic-ai-slim",
    "mcp",
    "fastmcp",
    "nemoguardrails",
    "nvidia-nat",
    "llama-index",
    "llama-index-core",
    "llama-index-experimental",
    "autogen-agentchat",
    "litellm",
];

/// One analyzed source file in the inventory.
#[derive(Clone, Debug, serde::Serialize)]
pub struct InventorySource {
    pub path: String,
    pub lines: usize,
}

/// The display paths of the files a scan would analyse, sorted.
#[must_use]
pub fn list_files(paths: &[PathBuf], options: &ScanOptions) -> Vec<String> {
    load_sources(paths, options)
        .0
        .into_iter()
        .map(|file| file.display)
        .collect()
}

/// Builds the analysis model for `agentcanary inventory`.
///
/// # Errors
///
/// Returns an error when no Python file was discovered under the paths.
pub fn run_inventory(paths: &[PathBuf]) -> Result<Inventory, String> {
    let (files, mut errors) = load_sources(paths, &ScanOptions::default());
    if files.is_empty() && errors.is_empty() {
        return Err("no Python files found in the given paths".to_owned());
    }
    let mut loaded = parse_sources(&files);
    errors.extend(loaded.errors);
    if !errors.is_empty() {
        let joined = errors
            .iter()
            .map(|error| error.message.as_str())
            .collect::<Vec<_>>()
            .join("; ");
        return Err(joined);
    }

    let configs: Vec<ConfigInput> = Vec::new();
    let model = run_all(&mut loaded.engine, &configs);

    let mut path_by_id: HashMap<u32, String> = HashMap::new();
    for (source, path) in &loaded.source_paths {
        path_by_id.insert(source.0, path.clone());
    }
    let sources = loaded
        .source_paths
        .iter()
        .map(|(source, path)| {
            let text = loaded.engine.source_text(*source);
            InventorySource {
                path: path.clone(),
                lines: text.lines().count(),
            }
        })
        .collect();
    let positions = |source: SourceId, offset: usize| {
        let text = loaded.engine.source_text(source);
        Position::at_byte(text, offset)
    };
    let location = |source: SourceId, span: agentcanary_core::model::Span| {
        let start = positions(source, span.start);
        let end = positions(source, span.end);
        serde_json::json!({
            "path": path_by_id.get(&source.0).cloned().unwrap_or_default(),
            "start": {"line": start.line, "column": start.column},
            "end": {"line": end.line, "column": end.column},
        })
    };
    let agents = model
        .agents
        .iter()
        .map(|agent| {
            serde_json::json!({
                "location": location(agent.source, agent.span),
                "framework": agent.framework,
                "name": agent.name,
            })
        })
        .collect();
    let tools = model
        .tools
        .iter()
        .map(|tool| {
            serde_json::json!({
                "location": location(tool.source, tool.span),
                "framework": tool.framework,
                "name": tool.name,
                "function": tool.function.as_ref().map(|function| {
                    serde_json::json!({
                        "location": location(function.source, function.span),
                        "name": function.name,
                    })
                }),
                "params": tool.params.iter().map(|param| {
                    serde_json::json!({
                        "name": param.name,
                        "annotation": param.annotation,
                        "schema_constrained": param.schema_constrained,
                    })
                }).collect::<Vec<_>>(),
                "approval": tool.approval.as_ref().map(|approval| {
                    serde_json::json!({
                        "location": location(approval.source, approval.span),
                        "mechanism": approval.mechanism,
                    })
                }),
                "destructive": tool.destructive,
            })
        })
        .collect();
    let invocations = model
        .model_invocations
        .iter()
        .map(|invocation| {
            serde_json::json!({
                "location": location(invocation.source, invocation.span),
                "framework": invocation.framework,
                "provider": invocation.provider,
                "in_loop": invocation.in_loop,
                "limit": invocation.limit.as_ref().map(|limit| {
                    serde_json::json!({
                        "name": limit.name,
                        "value": limit.value,
                        "location": location(invocation.source, limit.span),
                    })
                }),
            })
        })
        .collect();
    let servers = model
        .mcp_servers
        .iter()
        .map(|server| {
            serde_json::json!({
                "location": location(server.source, server.span),
                "framework": server.framework,
                "transport": server.transport,
                "executable": server.executable,
                "tls_verify_disabled": server.tls_verify_disabled,
            })
        })
        .collect();
    let guardrails = model
        .guardrails
        .iter()
        .map(|guardrail| {
            serde_json::json!({
                "location": location(guardrail.source, guardrail.span),
                "framework": guardrail.framework,
            })
        })
        .collect();
    let facts = model
        .facts
        .iter()
        .map(|fact| {
            let (kind, source, span, detail) = match fact {
                agentcanary_core::ir::Fact::ValidationDiscarded {
                    span,
                    source,
                    function,
                } => (
                    "validation-discarded",
                    *source,
                    *span,
                    function.as_ref().map(|f| f.name.clone()),
                ),
                agentcanary_core::ir::Fact::FailOpen { span, source, .. } => {
                    ("fail-open", *source, *span, None)
                }
                agentcanary_core::ir::Fact::SecretSource { span, source, kind } => {
                    ("secret-source", *source, *span, Some(kind.clone()))
                }
                agentcanary_core::ir::Fact::HardcodedCredential {
                    span,
                    source,
                    parameter,
                } => (
                    "hardcoded-credential",
                    *source,
                    *span,
                    Some(parameter.clone()),
                ),
                agentcanary_core::ir::Fact::TlsVerificationDisabled {
                    span,
                    source,
                    client,
                } => (
                    "tls-verification-disabled",
                    *source,
                    *span,
                    Some(client.clone()),
                ),
                agentcanary_core::ir::Fact::TimeoutDisabled { span, source, call } => {
                    ("timeout-disabled", *source, *span, Some(call.clone()))
                }
                agentcanary_core::ir::Fact::LimitDisabled {
                    span,
                    source,
                    limit,
                } => ("limit-disabled", *source, *span, Some(limit.clone())),
                agentcanary_core::ir::Fact::McpUnsafeConfig {
                    span,
                    source,
                    detail,
                    ..
                } => ("mcp-unsafe-config", *source, *span, Some(detail.clone())),
                agentcanary_core::ir::Fact::PermissionChecksBypassed {
                    span,
                    source,
                    mechanism,
                } => (
                    "permission-checks-bypassed",
                    *source,
                    *span,
                    Some(mechanism.clone()),
                ),
                agentcanary_core::ir::Fact::FrameworkRisk {
                    span,
                    source,
                    detail,
                    ..
                } => ("framework-risk", *source, *span, Some(detail.clone())),
                agentcanary_core::ir::Fact::CodeExecutingComponent {
                    span,
                    source,
                    component,
                } => (
                    "code-executing-component",
                    *source,
                    *span,
                    Some(component.clone()),
                ),
                agentcanary_core::ir::Fact::ApprovalUnroutable { span, source, .. } => {
                    ("approval-unroutable", *source, *span, None)
                }
                agentcanary_core::ir::Fact::UnsafeToolOption {
                    span,
                    source,
                    option,
                    ..
                } => ("unsafe-tool-option", *source, *span, Some(option.clone())),
                agentcanary_core::ir::Fact::HostCodeExecution {
                    span,
                    source,
                    mechanism,
                } => (
                    "host-code-execution",
                    *source,
                    *span,
                    Some(mechanism.clone()),
                ),
            };
            serde_json::json!({
                "kind": kind,
                "location": location(source, span),
                "detail": detail,
            })
        })
        .collect();
    let root = scan_root(paths);
    let env = python_environment(&root, None);
    let versions = Versions::detect(&root, env.as_deref());
    let packages = versions
        .iter()
        .filter(|(name, _)| FRAMEWORK_PACKAGES.contains(&name.as_str()))
        .map(|(name, detected)| {
            serde_json::json!({
                "package": name,
                "version": detected.known.to_string(),
                "exact": matches!(detected.known, agentcanary_core::versions::Known::Exact(_)),
                "source": detected.origin,
            })
        })
        .collect();
    Ok(Inventory {
        packages,
        sources,
        agents,
        tools,
        model_invocations: invocations,
        mcp_servers: servers,
        guardrails,
        coverage: render_coverage(&model, &loaded.engine, &loaded.source_paths),
        facts,
    })
}

#[cfg(test)]
mod exclude_tests {
    use super::{ScanOptions, exclude_globs, exclude_set};
    use std::path::Path;

    #[test]
    fn bare_names_match_at_any_depth_and_slashed_patterns_are_anchored() {
        assert_eq!(exclude_globs("build/"), ["**/build", "**/build/**"]);
        assert_eq!(exclude_globs("./src/gen"), ["src/gen", "src/gen/**"]);
        let options = ScanOptions {
            extend_exclude: vec!["src/gen".to_owned()],
            ..ScanOptions::default()
        };
        let set = exclude_set(&options);
        assert!(set.is_match(Path::new("a/venv/x.py")));
        assert!(set.is_match(Path::new("src/gen/x.py")));
        assert!(!set.is_match(Path::new("other/src/gen/x.py")));
    }
}
