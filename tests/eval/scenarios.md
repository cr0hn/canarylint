# Multi-file scenarios (protocol Part 2)

Nine directories under `scenarios/`, each a small multi-file project plus an
`expected.json` declaring what the scanner must and must not report when the
whole directory is scanned. Unlike `cases/`, a scenario exercises rules that
need cross-file context: imports between the scenario's own files, model
output produced in one module and consumed in another, and clean files that
share the project with the vulnerable ones.

## expected.json

- `scenario`, `description`: name and one-line rationale of the project.
- `files`: the scenario's Python files.
- `expected`: list of `{rule, file, line}`; `file` is relative to `tests/eval/`.
- `must_not_report`: rule IDs that must not appear anywhere in the scenario.

## How to run

    cargo build -p agentcanary-cli
    python3 scripts/eval_scenarios.py

Set `AGENTCANARY_BIN` to use a different scanner binary (default
`./target/debug/agentcanary`). The script scans every scenario directory as a
whole with `agentcanary check <dir> --format json --preview` and prints one row
per scenario plus a total line. Exit status: 0 when every expected entry is
hit and no `must_not_report` rule fired, 1 otherwise, 2 when a scenario could
not be run (binary missing or `expected.json` malformed); a malformed corpus
is reported as an `ERROR` row, never as a crash.

Count definitions:

- **hit** — an expected `{rule, file, line}` entry matched by a scanner
  finding: same rule ID, same file name, same line. Each finding is consumed
  at most once, so two expected entries at the same line need two findings.
- **miss** — an expected entry with no matching finding.
- **false** — a `must_not_report` rule ID appears among the scenario's
  findings (counted once per rule, even if it fires on several lines).
- **extra** — a finding whose rule is neither expected nor in
  `must_not_report` (informational, not a failure).
