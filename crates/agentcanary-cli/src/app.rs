//! The whole command line: `check`, `rules`, `explain` and `inventory`,
//! run over a [`RuleRegistry`]. `src/main.rs` calls [`main_with`] with the
//! built-in registry; an extension binary calls it with its own.

use std::path::{Path, PathBuf};
use std::process::ExitCode as ProcessExitCode;

use crate::cli::{Cli, Command, FileConfig, discover_config, load_config_with, parse_overrides};
use crate::exit::ExitCode;
use crate::registry::{RuleRegistry, rule_lines};
use crate::render::{
    OutputFormat, RuleLine, Sink, concise_report, explain_report, github_report, gitlab_report,
    inventory_report, json_report, report_errors, report_summary, rules_report, sarif_report,
    statistics_report, text_report, write_json, write_text,
};
use crate::scan::{Report, ScanOptions, list_files, run_inventory, run_scan, scan_exit_code};
use clap::{CommandFactory as _, FromArgMatches as _};

/// Runs the CLI with the rules of `registry` and returns the process exit code.
pub fn main_with(registry: RuleRegistry) -> ProcessExitCode {
    // An extension binary (e.g. agentcanary-pro) names itself in --help and --version.
    let name = std::env::args_os()
        .next()
        .and_then(|arg| {
            Path::new(&arg)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "agentcanary".to_owned());
    let matches = Cli::command()
        .name(name.clone())
        .bin_name(name)
        .get_matches();
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(err) => err.exit(),
    };
    let exit = match cli.command {
        Command::Check(args) => run_check(&registry, *args),
        Command::Rules { format } => {
            // The listing names custom rules too when a rule file exists in
            // the current directory.
            let paths = vec![PathBuf::from(".")];
            let text = rules_report(
                rules_format(format),
                &rules_index_with_custom(&registry, &paths),
            );
            let result = write_text(&text, &Sink::Stdout);
            exit_of_result(result.map(|()| ExitCode::Success))
        }
        Command::Explain { rule_id } => {
            let Some(rule) = registry
                .lines()
                .into_iter()
                .find(|rule| rule.id.eq_ignore_ascii_case(&rule_id))
            else {
                eprintln!("agentcanary: unknown rule {rule_id:?}");
                return ProcessExitCode::from(ExitCode::Failure.value() as u8);
            };
            let text = explain_report(OutputFormat::Text, &rule);
            let result = write_text(&text, &Sink::Stdout);
            exit_of_result(result.map(|()| ExitCode::Success))
        }
        Command::Inventory { paths, format } => match run_inventory(&paths) {
            Ok(inventory) => {
                let text = inventory_report(format, &inventory);
                exit_of_result(write_text(&text, &Sink::Stdout).map(|()| ExitCode::Success))
            }
            Err(message) => {
                eprintln!("agentcanary: {message}");
                ExitCode::Failure
            }
        },
    };
    ProcessExitCode::from(u8::try_from(exit_of_result(Ok(exit)).value()).unwrap_or(2))
}

/// Runs `agentcanary check` end to end.
fn run_check(registry: &RuleRegistry, args: crate::cli::CheckArgs) -> ExitCode {
    let config = match load_config(&args.config, &args.paths, registry) {
        Ok(config) => config,
        Err(message) => {
            eprintln!("agentcanary: {message}");
            return ExitCode::Failure;
        }
    };
    // The configuration file fills any option the command line left at its
    // default; an explicitly passed flag wins over the file.
    let severity = config.severity.unwrap_or(args.severity);
    let min_confidence = config.min_confidence.unwrap_or(args.min_confidence);
    let mut select = if args.select.is_empty() {
        config.select.clone()
    } else {
        args.select.clone()
    };
    // Extending an empty selection would narrow "every rule" to the extension.
    if !select.is_empty() {
        select.extend(config.extend_select.iter().cloned());
        select.extend(args.extend_select.iter().cloned());
    }
    let ignore = if args.ignore.is_empty() {
        config.ignore.clone()
    } else {
        args.ignore.clone()
    };
    let preview = args.preview || config.preview.unwrap_or(false);
    let options = ScanOptions {
        select,
        ignore,
        preview,
        include_tests: args.include_tests || config.include_tests.unwrap_or(false),
        min_severity: severity.core(),
        min_confidence: min_confidence.core(),
        per_file_ignores: config.per_file_ignores.clone(),
        explicit_select: args.select.clone(),
        warn_unused_ignores: args.warn_unused_ignores
            || config.warn_unused_ignores.unwrap_or(false),
        python: args.python.clone().or_else(|| config.python.clone()),
        type_inference: if args.type_inference || args.no_type_inference {
            args.type_inference
        } else {
            config.type_inference.unwrap_or(false)
        },
        policy: config.policy.clone(),
        exclude: if args.exclude.is_empty() {
            config.exclude.clone()
        } else {
            Some(args.exclude.clone())
        },
        extend_exclude: config
            .extend_exclude
            .iter()
            .chain(&args.extend_exclude)
            .cloned()
            .collect(),
        respect_gitignore: !args.no_respect_gitignore && config.respect_gitignore.unwrap_or(true),
        force_exclude: args.force_exclude || config.force_exclude.unwrap_or(false),
        skip_teardown: true,
    };
    let format = args
        .output_format
        .or(config.format)
        .unwrap_or(crate::cli::OutputFormatArg::Full);

    if args.show_files {
        let text: String = list_files(&args.paths, &options)
            .iter()
            .map(|file| format!("{file}\n"))
            .collect();
        return exit_of_result(write_text(&text, &Sink::Stdout).map(|()| ExitCode::Success));
    }
    if args.show_settings {
        let settings = serde_json::json!({
            "config_file": config.source.as_ref().map(|p| p.display().to_string()),
            "output_format": format!("{:?}", format).to_lowercase(),
            "select": options.select,
            "ignore": options.ignore,
            "preview": options.preview,
            "severity": options.min_severity.as_str(),
            "min_confidence": options.min_confidence.as_str(),
            "include_tests": options.include_tests,
            "type_inference": options.type_inference,
            "exclude": options.exclude,
            "extend_exclude": options.extend_exclude,
            "respect_gitignore": options.respect_gitignore,
            "force_exclude": options.force_exclude,
            "warn_unused_ignores": options.warn_unused_ignores,
        });
        let text = format!(
            "{}\n",
            serde_json::to_string_pretty(&settings).unwrap_or_default()
        );
        return exit_of_result(write_text(&text, &Sink::Stdout).map(|()| ExitCode::Success));
    }

    let report = match run_scan(registry, &args.paths, &options) {
        Ok(report) => report,
        Err(message) => {
            eprintln!("agentcanary: {message}");
            return ExitCode::Failure;
        }
    };
    report_errors(&report.errors);

    let sink = match &args.output {
        Some(path) => Sink::File(path.clone()),
        None => Sink::Stdout,
    };
    // Custom rules are listed in the SARIF rules table with the built-ins,
    // so `agentcanary rules` and the table stay consistent for consumers.
    // A rule file that fails to load is reported by the scan itself; this
    // listing is best effort.
    let index = rules_index_with_custom(registry, &args.paths);
    let format = check_format(format);
    let result = if args.statistics {
        let machine = matches!(
            format,
            OutputFormat::Json | OutputFormat::Sarif | OutputFormat::Gitlab
        );
        write_text(&statistics_report(&report, machine), &sink)
    } else {
        render_check(
            &cwd_relative(report.clone(), &args.paths, format),
            format,
            &sink,
            &index,
        )
    };
    if let Err(message) = result {
        eprintln!("agentcanary: {message}");
        return ExitCode::Failure;
    }
    if args.output.is_none() {
        report_summary(&report);
    }
    let code = scan_exit_code(&report);
    if args.exit_zero && code == ExitCode::Findings {
        ExitCode::Success
    } else {
        code
    }
}

/// Like Ruff, the human and CI-annotation formats print paths relative to the working directory.
/// Findings carry paths relative to the scanned directory (JSON and SARIF keep that, so
/// fingerprints and baselines stay stable); a single directory argument is prefixed back on.
/// shortcut: several scan arguments keep scan-relative paths, upgrade when that confuses users.
fn cwd_relative(mut report: Report, paths: &[PathBuf], format: OutputFormat) -> Report {
    let [dir] = paths else { return report };
    if matches!(format, OutputFormat::Json | OutputFormat::Sarif) || !dir.is_dir() {
        return report;
    }
    let arg = dir.display().to_string();
    let dir = dir.strip_prefix("./").unwrap_or(dir);
    if dir.as_os_str().is_empty() || dir == Path::new(".") {
        return report;
    }
    let prefix = |path: &mut String| {
        // An error about the argument itself already carries it.
        if !path.is_empty() && *path != arg {
            *path = dir.join(&*path).display().to_string();
        }
    };
    for finding in &mut report.findings {
        prefix(&mut finding.path);
        for item in &mut finding.evidence {
            prefix(&mut item.path);
        }
    }
    for error in &mut report.errors {
        prefix(&mut error.path);
    }
    for note in &mut report.coverage {
        prefix(&mut note.path);
    }
    report
}

/// Renders the check report in the requested format into the sink.
fn render_check(
    report: &Report,
    format: OutputFormat,
    sink: &Sink,
    rules: &[RuleLine],
) -> Result<(), String> {
    match format {
        OutputFormat::Text => write_text(&text_report(report), sink),
        OutputFormat::Json => write_json(&json_report(report), sink),
        OutputFormat::Sarif => write_json(&sarif_report(report, rules), sink),
        OutputFormat::Concise => write_text(&concise_report(report), sink),
        OutputFormat::Github => write_text(&github_report(report), sink),
        OutputFormat::Gitlab => write_json(&gitlab_report(report), sink),
    }
}

/// Loads the configuration file: the explicit path, or the closest one found
/// searching upward from the first scan path.
fn load_config(
    explicit: &[String],
    paths: &[PathBuf],
    registry: &RuleRegistry,
) -> Result<FileConfig, String> {
    // An argument with `=` that is not a file is an inline override.
    let (overrides, files): (Vec<&String>, Vec<&String>) = explicit
        .iter()
        .partition(|arg| arg.contains('=') && !Path::new(arg.as_str()).is_file());
    if files.len() > 1 {
        return Err("--config accepts at most one configuration file".to_owned());
    }
    let overrides = parse_overrides(&overrides.into_iter().cloned().collect::<Vec<_>>())?;
    let found = match files.first() {
        Some(path) => Some(PathBuf::from(path.as_str())),
        None => paths.first().and_then(|first| discover_config(first)),
    };
    load_config_with(found.as_deref(), &overrides, registry)
}

/// One row per registered rule, in run order, followed by the rules of the
/// rule file in the scan's root when the listing is driven by a check
/// invocation. `agentcanary rules` and the SARIF rules table both take these.
fn rules_index_with_custom(registry: &RuleRegistry, paths: &[PathBuf]) -> Vec<RuleLine> {
    let mut rows = registry.lines();
    if let Ok(pack) = crate::rules_file::load_rule_files(paths) {
        rows.extend(rule_lines(&pack.rules));
    }
    rows
}

fn check_format(format: crate::cli::OutputFormatArg) -> OutputFormat {
    use crate::cli::OutputFormatArg as A;
    match format {
        A::Full => OutputFormat::Text,
        A::Concise => OutputFormat::Concise,
        A::Json => OutputFormat::Json,
        A::Sarif => OutputFormat::Sarif,
        A::Github => OutputFormat::Github,
        A::Gitlab => OutputFormat::Gitlab,
    }
}

fn rules_format(format: crate::cli::OutputFormatArg) -> OutputFormat {
    check_format(format)
}

/// Converts a fallible step into an exit code.
fn exit_of_result(result: Result<ExitCode, String>) -> ExitCode {
    match result {
        Ok(code) => code,
        Err(message) => {
            eprintln!("agentcanary: {message}");
            ExitCode::Failure
        }
    }
}
