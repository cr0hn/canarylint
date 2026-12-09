# Configuration

`agentcanary check` reads its configuration from the closest of these files,
searching upward from the first scanned path (not the current directory):
`agentcanary.toml`, `.agentcanary.toml` (keys at top level) or a
`pyproject.toml` with a `[tool.agentcanary]` table (a `pyproject.toml` without
it is skipped). In one directory the dedicated files win over `pyproject.toml`.
`--config <file>` replaces the search; a file not named `agentcanary.toml` or
`.agentcanary.toml` is read like a `pyproject.toml`. `--config` also takes
inline TOML overrides, repeatable, which win over the file (same keys as
below, top level): `--config 'severity = "high"'`. An argument that contains
`=` and is not an existing file is an override.

Unlike Ruff, discovery happens once, from the first scanned path, not once per
file: a nested configuration file does not apply to the files below it when a
parent directory is scanned. `per-file-ignores` is a top-level table here
(`[tool.agentcanary.per-file-ignores]`), not under a `lint` table, and
there is no `extend-ignore` (deprecated in Ruff): use `ignore`.

Every key is optional. A project without a `[tool.agentcanary]` table scans
exactly like a project without any configuration file.

## Accepted keys

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `select` | list of strings | `[]` (every rule) | Run only rules whose id starts with one of these prefixes. |
| `ignore` | list of strings | `[]` | Skip rules whose id starts with one of these prefixes. Applied after `select`. |
| `per-file-ignores` | table of path patterns → rule prefixes | `{}` | Disable rules for matching files only. |
| `preview` | boolean | `false` | Also run preview rules. Stable rules always run. |
| `severity` | string | `"low"` | Report findings at this severity or higher; also the failure threshold for the exit code. One of `low`, `medium`, `high`, `critical`. |
| `min-confidence` | string | `"low"` | Hide findings whose confidence is below this level. One of `low`, `medium`, `high`. |
| `extend-select` | list of strings | `[]` | Rule prefixes added to `select`. No effect when `select` is empty (every rule already runs). |
| `output-format` | string | `"full"` | Report format of `check`: `concise`, `full`, `json`, `sarif`, `github` or `gitlab`. `text` is an alias of `full`; the older key `format` is accepted as an alias of `output-format`. |
| `exclude` | list of globs | the default excluded directories (`.venv`, `venv`, `.git`, `node_modules`, `__pycache__`, `build`, `dist`, `.tox`, `.mypy_cache`, `.pytest_cache`, `site-packages`) | Paths to skip. Replaces the defaults, as in Ruff. A pattern without `/` matches that name at any depth; one with `/` is anchored at the scanned directory; a directory excludes everything below it. |
| `extend-exclude` | list of globs | `[]` | Paths to skip in addition to `exclude` (or the defaults). |
| `respect-gitignore` | boolean | `true` | Honour `.gitignore` and `.ignore` files while walking directories. |
| `force-exclude` | boolean | `false` | Apply `exclude` and `extend-exclude` to files passed explicitly on the command line. By default an explicit file is always scanned. |
| `extend` | path string | unset | Another configuration file to inherit. Relative to the file holding `extend`. Its keys are the base; the extending file wins, and the `per-file-ignores` and `mcp` tables merge key by key. A target named `pyproject.toml` is read from its `[tool.agentcanary]` table, any other name from its top level. Chains are followed; a cycle is an error. |
| `warn-unused-ignores` | boolean | `false` | Report `# agentcanary: ignore[...]` comments that matched nothing. |
| `include-tests` | boolean | `false` | Also scan test code in directory scans. By default `tests/` and `test/` directories and `test_*.py`, `*_test.py` and `conftest.py` files are skipped. A file or directory passed explicitly on the command line is always scanned. |
| `python` | string | auto-detected | Virtual environment (or interpreter) whose packages the type checker reads. Only used with `type-inference`. |
| `type-inference` | boolean | `false` | Resolve method calls on receivers the engine cannot name (`client.chat.completions.create` on a parameter, a `Path` returned by a helper) through ty's type inference. On nanobot (153k lines) it takes the scan from 1.05 s / 420 MB to 1.50 s / 700 MB and changed no finding on the 65-project evaluation battery. |

| `mcp.allowed-commands` | list of strings | unset | Executables an MCP stdio server may launch (`command=` of the server parameters). A server launching anything else is reported by `AGL402` and `AGL404`. There is no built-in list: when unset, both rules report nothing. |
| `require-explicit-run-limit` | boolean | `false` | Makes `AGL503` report agent runs with no explicit limit. When `false`, `AGL503` reports nothing. |

## Exclusions

```toml
[tool.agentcanary]
extend-exclude = ["migrations", "src/generated/"]
respect-gitignore = false
force-exclude = true
```

`exclude` replaces the default directories, so repeat the ones you still want
(`exclude = [".venv", "build", "legacy"]`). `agentcanary check --show-files`
prints the files a scan would analyse. `extend` example:

```toml
# team/agentcanary.toml
select = ["AGL2", "AGL4"]
severity = "medium"

# project/agentcanary.toml
extend = "../team/agentcanary.toml"
severity = "high"      # wins over the team file
extend-select = ["AGL5"]
```

## `per-file-ignores`

A table whose keys are path patterns and whose values are lists of rule IDs
or prefixes:

```toml
[tool.agentcanary.per-file-ignores]
"examples/book/insecure/*.py" = ["AGL202", "AGL204"]
"tests/" = ["AGL"]
```

- A key ending in `/` matches every file under that directory.
- A key with a `*` is a glob matched against the path relative to the scan
  root, for example `**/test_*.py`.
- A key that is a plain path matches that file and, when it names a
  directory (with or without the trailing `/`), every file under it.
- A rule listed by prefix disables every rule whose id starts with that
  prefix; a full rule id (`AGL202`) disables exactly that rule.

A rule disabled for a file is not run for that file. A per-file ignore
overrides the configuration `select`; it cannot override an explicit
command-line `--select` of the same rule.

The patterns are matched against the same path printed in reports: relative
to the scan root when the scan had a root, as given otherwise.

## Validation

A configuration file that holds any of the following is a configuration
error: the scan stops with exit code 2 and a message naming the file, the
key and the problem.

- An empty key in `per-file-ignores`, or a key that is only slashes.
- An empty list for `select`, `ignore` or any `per-file-ignores` key.
- An unknown field in `[tool.agentcanary]`.
- An `output-format` that is not one of the formats above; an `exclude` or
  `extend-exclude` that is not a list of valid globs; a non-boolean
  `respect-gitignore` or `force-exclude`; an `extend` that is not a readable
  file or forms a cycle; an invalid inline `--config` override.
- A rule ID in `select`, `ignore` or `per-file-ignores` that neither starts
  a known built-in rule id nor is a custom-rule prefix (custom rule ids do
  not start with `AGL`, which is reserved; an unknown `AGL…` id is an
  error).
- An empty list, an empty string or a non-string in `mcp.allowed-commands`,
  an unknown key under `mcp`, or a non-boolean `require-explicit-run-limit`.
- A glob pattern that cannot be compiled, or a `per-file-ignores` value
  that is not a list of strings.

## Precedence

- The command line overrides the configuration file: an explicitly passed
  `--select`, `--ignore`, `--severity`, `--min-confidence` or `--preview`
  wins over the same key in `[tool.agentcanary]`.
- Inline `--config 'KEY = VALUE'` overrides win over the configuration file.
  `--extend-select` and `--extend-exclude` add to the file's lists;
  `--exclude` replaces the file's `exclude`; `--no-respect-gitignore` and
  `--force-exclude` turn their keys on; `--type-inference` and
  `--no-type-inference` set `type-inference` either way.
- The configuration file overrides the built-in defaults.
- Within the configuration file, a per-file ignore overrides `select` for
  the files it matches; it cannot override an explicit command-line
  `--select` of the same rule.

## Example

```toml
[tool.agentcanary]
select = ["AGL2", "AGL4"]
ignore = ["AGL404"]
severity = "medium"
min-confidence = "low"
preview = true

[tool.agentcanary.per-file-ignores]
"tests/" = ["AGL"]
"scripts/migration/*.py" = ["AGL204"]
```

A dedicated file holds the same keys without the `[tool.agentcanary]` header:

```toml
# agentcanary.toml
select = ["AGL4", "AGL5"]
severity = "medium"

[per-file-ignores]
"tests/" = ["AGL"]
```

Once the package is published, add it to a project as a dev dependency:

```console
$ uv add --dev agentcanary
$ poetry add --group dev agentcanary
```

## Silence a finding

Put a comment on the line, or the line above, **with a reason**:

```python
os.system(cmd)  # agentcanary: ignore[AGL202] -- fixed command, reviewed
```

A suppression without a reason is an error.

Ruff-style comments are accepted too: `# noqa: AGL418, AGL202` (codes separated
by commas or spaces, prefixes allowed) or a bare `# noqa` for every rule. As in
Ruff, a `noqa` covers findings reported on its own line only (not the line
below), and one comment covers every matching finding on that line. It needs no
reason: the reason requirement belongs to `agentcanary: ignore`, which stays
mandatory, and there is no setting to relax or extend it. `noqa` comments are
never reported by `--warn-unused-ignores`, because a bare `# noqa` often
silences another tool. Run with `--warn-unused-ignores` to
find suppressions that no longer match anything. The full rules (prefixes,
multiple IDs, machine formats) are in
[custom rules: inline suppression](development/custom-rules-format.md#inline-suppression).

## Keys that are not (yet) read

This document lists every key the scanner accepts today. Other keys —
including anything described in a draft document — are rejected as unknown
fields, so a typo never silently changes the scan.
