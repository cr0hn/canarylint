# CLI reference

Reference for the `agentcanary` binary built by
`cargo build --release -p agentcanary-cli` (`target/release/agentcanary`).
Every command, flag, format and exit code below was taken from the output of
`--help` and from runs of that binary; nothing here is aspirational.

```
Static analyzer for AI-agent Python code. Scans files and directories without
executing, importing or installing the analyzed project and without making
network calls.

Usage: agentcanary <COMMAND>

Commands:
  check      Scan Python files and report findings
  rules      List every rule with id, name, severity and lifecycle
  explain    Print a rule's full metadata
  inventory  Print the analysis model: sources, agents, tools, model invocations,
             MCP servers, guardrails, coverage notes and facts, with positions
  help       Print this message or the help of the given subcommand(s)

Options:
  -h, --help     Print help (see a summary with '-h')
  -V, --version  Print version
```

Global exit codes: `help`, `rules` and `explain` exit `0` on success and `2`
on usage errors. `check` has the three-way code described below.

## `agentcanary check`

```
Scan Python files and report findings.

Usage: agentcanary check [OPTIONS] [PATHS]...
```

Exit code, from `--help`:

- `0` — no finding meets the failure threshold (severity at or above
  `--severity`).
- `1` — at least one finding meets the failure threshold.
- `2` — a usage, configuration or analysis error prevented a reliable scan.
  A scan in which every discovered Python file failed to be read or parsed
  exits 2, never 0.

### Arguments

| Argument | Type | Default | Meaning |
| --- | --- | --- | --- |
| `[PATHS]...` | file or directory paths | `.` | Files or directories to scan. |

### Options

| Option | Type | Default | Meaning |
| --- | --- | --- | --- |
| `--output-format <FORMAT>` (alias `--format`) | enum: `concise`, `full`, `json`, `sarif`, `github`, `gitlab` (`text` is an alias of `full`) | `output-format` from the configuration, then `full` | Output format, with Ruff's names. Machine formats never carry ANSI colour codes. |
| `--statistics` | flag | off | Print the number of findings per rule (`count  code  title`, or a JSON array `{code, name, count}` with `json`, `sarif` or `gitlab`) instead of the findings. |
| `--exit-zero` | flag | off | Exit 0 when findings meet the failure threshold. Errors that prevent a reliable scan (exit 2) are not hidden. |
| `--show-files` | flag | off | Print the files that would be scanned, one per line, and exit 0. |
| `--show-settings` | flag | off | Print the effective settings as JSON (config file, format, select, exclusions...) and exit 0. |
| `--extend-select <PREFIX>` | string prefix, repeatable | none | Add rules to a selection. Only has an effect when `--select` or `select` narrows the rules (the default is every rule). |
| `--exclude <GLOB>` | glob, repeatable | none (default directories excluded) | Replaces the default excluded directories. |
| `--extend-exclude <GLOB>` | glob, repeatable | none | Excluded in addition to `--exclude` or the defaults. |
| `--no-respect-gitignore` | flag | off | Do not honour `.gitignore` and `.ignore` files. |
| `--force-exclude` | flag | off | Apply the exclusions to files passed explicitly on the command line (otherwise an explicit file is always scanned). |
| `--output <OUTPUT>` | path | none (stdout) | Write the report to this file instead of stdout. |
| `--select <SELECT>` | string prefix, repeatable | none (every rule) | Run only rules whose id starts with this prefix, e.g. `AGL2` or `AGL202`. An explicitly empty value means every rule. |
| `--ignore <IGNORE>` | string prefix, repeatable | none | Skip rules whose id starts with this prefix. Applied after `--select`. |
| `--preview` | flag | off | Also run preview rules. Stable rules always run. |
| `--severity <SEVERITY>` | enum: `low`, `medium`, `high`, `critical` | `low` | Show only findings at this severity or higher; findings at or above this level also form the failure threshold for the exit code. |
| `--min-confidence <MIN_CONFIDENCE>` | enum: `low`, `medium`, `high` | `low` | Hide findings whose confidence is below this level. |
| `--type-inference` / `--no-type-inference` | flag | `type-inference` from the configuration, then off | Resolve receivers through ty's type inference. Without it no ty database is built. On nanobot (153k lines) it takes the scan from 1.05 s / 420 MB to 1.50 s / 700 MB and changed no finding on the 65-project evaluation battery. |
| `--config <CONFIG>` | path or inline `KEY = VALUE`, repeatable | closest config file found walking up from the first scanned path | At most one configuration file plus any number of inline TOML overrides, which win over the file: `--config 'severity = "high"'`, `--config 'select = ["AGL2"]'`. An argument containing `=` that is not an existing file is an override. A file not named `agentcanary.toml` or `.agentcanary.toml` is read like a `pyproject.toml`. |
| `-h, --help` | — | — | Print help. |

### Output formats

- `concise`. One line per finding, as Ruff: `path:line:column: RULE message`.
  Operational errors follow as `path:line:column: error: message`.

  ```text
  ops_agent.py:8:2: AGL401 destructive tool `delete_database` has no approval observed ...
  ```

- `github`. One GitHub Actions workflow command per finding, so a CI step
  annotates the pull request:

  ```text
  ::error title=agentcanary (AGL401),file=ops_agent.py,line=8,col=2,endLine=8,endColumn=30::ops_agent.py:8:2: AGL401 destructive tool ...
  ```

  Values are escaped as GitHub requires (`%`, newlines, and `:` `,` in properties).

- `gitlab`. A GitLab Code Quality report: a JSON array of issues with
  `description`, `check_name` (the rule id), `fingerprint`, `severity`
  (`minor`, `major`, `critical`, `blocker` for low, medium, high, critical)
  and `location` (`path`, `positions.begin`/`end`).

- `full` (default; `text` is an alias). One finding per two header lines plus indented evidence
  lines, then a `remediation:` line:

  ```text
  ops_agent.py:8:2: AGL401 [high/medium, preview] Destructive tool without visible approval
  destructive tool `delete_database` has no approval observed on the modeled path; whether the capability is authorized cannot be decided from the analyzed code alone
      ops_agent.py:8:2: [primary] destructive tool declaration for `delete_database`
      ops_agent.py:8:2: [control] no approval mechanism observed on the path into this tool
      remediation: Enable a human-in-the-loop approval for the tool (for example `needs_approval` on OpenAI Agents tools, `requires_approval` on Pydantic AI tools, or `interrupt_before` in LangChain) or restrict the capability itself.
  ```

  Lines are `path:line:column: RULE [severity/confidence, lifecycle] title`
  followed by the rule's message. Evidence lines are marked `[source]`,
  `[sink]` or `[control]`. Operational errors go to stderr as
  `path:line:column: error: message`. When the report goes to stdout, a
  summary line also goes to stderr:

  ```text
  scanned 3 files (0 with errors), 1 findings
  ```

  With `--output`, the report (text, JSON or SARIF) goes to the file and the
  stderr summary is not printed.

- `json`. One object with `schema_version`, `tool`, `summary`, `coverage`,
  `errors` and `findings`; each finding carries `rule_id`, `title`,
  `message`, `severity`, `confidence`, `lifecycle`, `path`, byte-exact
  `start`/`end` positions (`line`, `column`), `evidence` entries, a
  `fingerprint` and `remediation`.

- `sarif`. A SARIF 2.1.0 run with one result per finding; a finding rule
  never carries a secret value in its text.

### Scanned files

Exclusions come from `exclude` (default: the directories listed below),
`extend-exclude`, `.gitignore` (`respect-gitignore`) and, for test code,
`include-tests`; see [`configuration.md`](configuration.md). A pattern
without a `/` matches a file or directory of that name at any depth; one
with a `/` is anchored at the scanned directory; a directory excludes
everything below it.

- Only files with the extension `.py` (case-insensitive).
- Directory arguments are walked recursively; `.gitignore` and `.ignore`
  files are honoured, including above the walk root, inside and outside a
  git repository.
- Symlinks are never followed.
- Directories named `.venv`, `venv`, `.git`, `node_modules`, `__pycache__`,
  `build`, `dist`, `.tox`, `.mypy_cache`, `.pytest_cache`, `site-packages`
  are skipped wherever they appear.
- Files larger than 2 MiB are an operational error, not a scan.
- A file with a syntax error is still counted and scanned; the error is
  reported and the rest of the pipeline keeps working. If every file failed
  to be read or parsed, the scan exits 2.
- If no Python files are found at all, the scan is a usage error (exit 2).

### Configuration and precedence

The configuration file is a `[tool.agentcanary]` table; the keys, their types
and their validation are documented in
[`configuration.md`](configuration.md). Precedence, verified by running the
scanner both ways:

1. An option passed explicitly on the command line wins over the same key in
   the configuration file: `--select`, `--ignore`, `--severity`,
   `--min-confidence`, `--preview`. (`--preview` is additive: the flag or a
   `preview = true` file key enables preview rules.)
2. The configuration file overrides the built-in defaults. It is the closest
   `agentcanary.toml`, `.agentcanary.toml` or `pyproject.toml` with a
   `[tool.agentcanary]` table walking up from the first scanned path;
   `--config <file>` replaces that search, and inline `--config 'KEY = VALUE'`
   overrides win over the file. `--extend-select`, `--extend-exclude` add to
   the file's lists; `--exclude` replaces the file's `exclude`.
3. Within the configuration file, a `per-file-ignores` match removes a
   finding for its files, overriding `select` for them — but never an
   explicit command-line `--select` of the same rule.

A malformed configuration file (`tool.agentcanary` not a table, wrong value
type, unknown key, empty list, invalid glob, unknown `AGL…` rule prefix) is a
configuration error: the scan stops with exit 2 and a message naming the
file, key and problem, for example:

```text
agentcanary: config file c_bad.toml: unknown `tool.agentcanary.nope`; expected one of select, ignore, per-file-ignores, preview, severity, min-confidence
```

## `agentcanary rules`

```
List every rule with id, name, severity and lifecycle

Usage: agentcanary rules [OPTIONS]
```

| Option | Type | Default | Meaning |
| --- | --- | --- | --- |
| `--format <FORMAT>` | enum: `full` (alias `text`), `json`, `sarif` | `full` | Output format. `concise`, `github` and `gitlab` are accepted and print the text listing. |

- `text`: one row per rule, tab-separated (`id` TAB `name` TAB `severity`
  TAB `lifecycle`) — 24 built-in rules in ID order, followed by custom
  rules loaded from `agentcanary-rules.yaml` in the current directory.
- `json`: an array of objects with `id`, `name`, `severity`, `lifecycle`,
  `category`, `confidence`, `frameworks`, `description`.
- `sarif`: accepted but produces no output today (the renderer returns an
  empty report); this is a gap, not a format to rely on.

Exit code `0` in every case; there are no error paths for this command.

## `agentcanary explain`

```
Print a rule's full metadata

Usage: agentcanary explain <RULE_ID>
```

| Argument | Type | Meaning |
| --- | --- | --- |
| `<RULE_ID>` | string, required | Rule id, for example `AGL202`. |

The id is matched case-insensitively (`agl305` works). Unknown or empty ids
are a usage error, printed to stderr, exit 2:

```text
agentcanary: unknown rule "AGL999"
```

Output (`--format` is not accepted on this command; text only), in full for
`AGL305`:

```text
id: AGL305
name: Explicit fail-open guardrail
category: trust-boundary
severity: high
confidence: high
lifecycle: preview
frameworks: openai-agents, pydantic-ai, langchain, crewai, mcp, nemo-guardrails

description: A recognized control failure is caught and execution continues to the operation the control was meant to block, so the guardrail degrades to allowing instead of blocking.

rationale: A control that opens on failure protects nothing exactly when it is needed most; an attacker only has to provoke the failure path.

remediation: Make the guarded operation fail closed: on control failure, abort or deny instead of proceeding.

limitations: The fact only exists for a recognized control whose failure path the adapter observed reaching the guarded operation; a guardrail that logs and re-raises is not a finding.
```

## `agentcanary inventory`

```
Print the analysis model: sources, agents, tools, model invocations, MCP
servers, guardrails, coverage notes and facts, with positions

Usage: agentcanary inventory [OPTIONS] [PATHS]...
```

| Argument/Option | Type | Default | Meaning |
| --- | --- | --- | --- |
| `[PATHS]...` | file or directory paths | `.` | Files or directories to scan. |
| `--format <FORMAT>` | enum: `text`, `json` | `text` | Output format. |

- `text`: one section per entity group — `sources:`, `agents:`, `tools:`,
  `model invocations:`, `mcp servers:`, `guardrails:`, `coverage:`,
  `facts:` — each entry a single-line JSON object with a `location`
  (`path`, `start`, `end`, in `line:column` form); empty groups print
  `(none)`.

  ```text
  sources:
    {"lines":21,"path":"full.py"}
  agents:
    {"framework":"openai-agents","location":{"end":{"column":2,"line":9},"path":"full.py","start":{"column":16,"line":6}},"name":"helper"}
  tools:
    {"approval":null,"destructive":false,"framework":"openai-agents","function":{"location":{...},"name":"fetch_file"},"location":{...},"name":"fetch_file","params":[{"annotation":"str","name":"path","schema_constrained":true}]}
  model invocations:
    {"framework":"openai-agents","in_loop":"not-in-loop","limit":null,"location":{...},"provider":null}
  mcp servers:
    (none)
  guardrails:
    (none)
  coverage:
    (none)
  facts:
    (none)
  ```

- `json`: one object with `sources`, `agents`, `tools`,
  `model_invocations`, `mcp_servers`, `guardrails`, `coverage`, `facts`.

The file-discovery rules of `check` apply. An inaccessible path is an error
to stderr, exit 2:

```text
agentcanary: cannot access nonexistent: No such file or directory (os error 2)
```

A syntax error in one scanned file does not fail the command: `inventory`
still prints the model built from what parsed. If no Python files are found
at all, the command is a usage error (exit 2), like `check`.

## Exit-code summary

| Code | `check` | `rules` / `explain` / `inventory` |
| --- | --- | --- |
| `0` | No finding met the failure threshold. | Success. |
| `1` | At least one finding met the failure threshold. | — |
| `2` | Usage or configuration error; no Python files found; every file failed to be read or parsed; an unwritable `--output` path. | Usage errors (unknown rule, inaccessible path, invalid format). |
