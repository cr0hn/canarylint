<div align="center">
  <img src="https://raw.githubusercontent.com/cr0hn/canarylint/main/assets/canarylint-logo.svg" width="120" height="120" alt="canarylint logo">

# canarylint

**Find the mistakes that let a Python AI agent leak data, run actions nobody approved or loop without limits, before you deploy it.**

A fast linter for common mistakes and bad practices in AI agents written in Python.

[![License: MIT](https://img.shields.io/badge/License-MIT-f5c400.svg)](LICENSE)

[Install](#install) · [First scan](#first-scan) · [Every change](#run-it-on-every-change) · [Rules](#rules) · [Configure](#configure) · [How good is it](#how-good-is-it) · [Frameworks](#supported-frameworks) · [Support](#support)
</div>

---

canarylint reads the source of a Python agent application and reports the
mistakes that are easy to make when you give a model tools: a tool that runs
commands or deletes data with no human approval, an agent loop with its limit
removed, an MCP server launched from an unpinned package, a provider key written
in the code, model output or a fetched page promoted to instructions. It is a
single Rust binary that integrates like Ruff and uv: configuration in
`pyproject.toml`, `uvx`, pre-commit, GitHub, GitLab and SARIF output, inline
suppressions. It runs locally, needs no API key, makes no network calls and
never runs or imports the code it scans.

<p align="center">
  <img src="https://raw.githubusercontent.com/cr0hn/canarylint/main/assets/demo.gif" alt="canarylint scanning five example agent apps and their fixed versions" width="760">
</p>

## What it catches, and what it does not

It catches, in the supported [frameworks](#supported-frameworks):

- **Tool power without approval.** A tool that runs commands, writes or deletes
  files, or spends, registered with no human approval, or with an approval that
  never reaches a person.
- **Loops and limits.** `max_turns=None`, a run with no limit where the runtime
  has none by default, a retry loop with no bound, a model call with no token
  ceiling or timeout.
- **Unpinned or unprotected MCP and A2A.** An MCP server launched from an
  unpinned package or an unrestricted command, a remote MCP server over plain
  HTTP or with no credentials, an A2A agent card with no security scheme.
- **AI keys and secrets in the wrong place.** A provider key in the code or in an
  MCP configuration, a secret sent to the model or returned by a tool.
- **Model output and external content trusted.** Model output or a fetched page
  promoted to instructions, model output choosing the function to call.
- **Delegation.** Sub-agents built from model-chosen values, sub-agents that
  inherit every tool, a co-worker that can reach an unapproved powerful tool.
- **Agent configuration files.** Claude settings that bypass permission prompts,
  unsafe hooks, instruction files that hide content.

It does not:

- **Replace a Python SAST tool.** Shell, SQL, path and SSRF flows, weak crypto
  and the rest of the Python vulnerability classes are Bandit and Semgrep
  territory. Run them alongside canarylint.
- **Audit MCP servers.** It checks how an agent uses MCP servers; the code of an
  MCP server and the tools it defines are out of scope.
- **Find everything.** It is a linter for common mistakes, not an auditor: it
  misses most of what a careful reviewer finds ([How good is it](#how-good-is-it)).
  What it cannot resolve appears as a coverage note in `canarylint inventory`,
  never as a clean result.
- **Test at runtime.** It does not judge whether a model obeys an injected
  instruction or how strong a guardrail is, and it scans only Python.

## Install

```console
$ uvx canarylint check .                # run without installing
$ uv tool install canarylint            # or: pipx install canarylint
$ pip install canarylint
$ brew install cr0hn/tap/canarylint     # macOS
```

The wheel ships the native binary (built with maturin, like Ruff); it needs no
Python code and no Rust toolchain.

Wheels exist for macOS (arm64, x86_64) and Linux (x86_64, aarch64). Elsewhere,
including Windows, pip builds from the source distribution and needs Rust:

```console
$ cargo install --git https://github.com/cr0hn/canarylint canarylint-cli
```

## First scan

A tool that drops a database, registered on a Pydantic AI agent with no approval.
`ops_agent.py`:

```python
import subprocess

from pydantic_ai import Agent

ops = Agent("openai:gpt-5")


@ops.tool_plain
def delete_database(server: str) -> str:
    """Drop the database on a server."""
    return subprocess.run(["dropdb", server], capture_output=True).stdout.decode()
```

Real output of canarylint 0.1.0 with the default rules:

```console
$ canarylint check .
ops_agent.py:8:2: AGL418 [medium/medium, stable] Tool with a powerful capability and no human approval
tool `delete_database` runs commands and no human approval is configured for it
    ops_agent.py:8:2: [primary] tool `delete_database` runs commands and no human approval is configured for it
    remediation: Configure the framework's approval for the tool: `needs_approval=True` on an OpenAI Agents tool, `requires_approval=True` with `DeferredToolRequests` on Pydantic AI, ...
scanned 1 files (0 with errors), 1 findings
```

The exit status is 1. The fix is to require approval and to let the request
reach a person by adding `DeferredToolRequests` to the output types:

```python
from pydantic_ai import Agent, DeferredToolRequests

ops = Agent("openai:gpt-5", output_type=[str, DeferredToolRequests])


@ops.tool_plain(requires_approval=True)
def delete_database(server: str) -> str:
    ...
```

With both, the scan prints `scanned 1 files (0 with errors), 0 findings` and
exits with 0. With only `requires_approval=True`, the default rules are quiet
but `--preview` reports AGL413: the approval is requested and cannot reach a
human.

| Command | What it does |
| --- | --- |
| `canarylint check [PATHS]...` | Scan files or directories (respects `.gitignore`). |
| `canarylint rules` | List every rule. |
| `canarylint explain AGL418` | Show a rule's description, rationale, remediation and limits. |
| `canarylint inventory [PATHS]...` | Show what the analyzer recognized: agents, tools, model calls, MCP servers, guardrails and coverage gaps. |

Five example apps with their fixed versions are in [examples/](examples/).
Full command reference: [docs/cli.md](docs/cli.md).

## Run it on every change

Like Ruff, a scan is cheap enough to run on every commit and every push: the
five example apps in `examples/` scan in about 0.1 s. Exit codes: `0` when no
finding reaches the `--severity` threshold, `1` when one does, `2` on a usage or
configuration error.

<p align="center">
  <img src="https://raw.githubusercontent.com/cr0hn/canarylint/main/assets/where-canarylint-fits.png" alt="canarylint runs as a pre-commit hook on your machine, and in GitHub Actions (SARIF to Code scanning, alerts on the pull request) and GitLab CI (Code Quality report)" width="760">
</p>

pre-commit (`.pre-commit-config.yaml`):

```yaml
repos:
  - repo: https://github.com/cr0hn/canarylint
    rev: v0.1.2
    hooks:
      - id: canarylint
```

The hook is `language: python`: pre-commit builds this repository with maturin, so
the machine running it needs a Rust toolchain. Without Rust, a local hook installs
the wheel from PyPI instead:

```yaml
repos:
  - repo: local
    hooks:
      - id: canarylint
        name: canarylint
        entry: canarylint check
        language: python
        additional_dependencies: ["canarylint==0.1.2"]
        types_or: [python, pyi]
```

GitHub Actions, with annotations on the pull request (`--output-format github`)
or findings uploaded to code scanning as SARIF:

```yaml
- run: canarylint check . --output-format sarif > canarylint.sarif
- uses: github/codeql-action/upload-sarif@v4
  if: always()
  with:
    sarif_file: canarylint.sarif
```

GitLab CI, as a Code Quality report:

```yaml
canarylint:
  script: canarylint check . --output-format gitlab > gl-code-quality.json
  artifacts:
    reports:
      codequality: gl-code-quality.json
```

Other formats: `concise`, `full` (default) and `json`. Details:
[docs/cli.md](docs/cli.md#output-formats).

## Rules

52 rules in four groups: **tool control** (what the model can make a tool do, and who approves it), **agent limits** (turns, budgets, retries), **prompt and model output** (what goes into the model and what comes back) and **configuration and deployment** (credentials, MCP and A2A transport, agent configuration files). `canarylint rules` lists them and `canarylint explain <ID>` gives the rationale, remediation and limits; each ID below links to its page.

**Default rules** (15) run on every scan. They were chosen by measured precision: [docs/development/rule-precision-2026-12-09.md](docs/development/rule-precision-2026-12-09.md).

| Group | ID | Title | Severity |
| --- | --- | --- | --- |
| Tool control | [AGL402](docs/rules/AGL402.md) | Privileged capability exceeds declared policy | high |
| Tool control | [AGL418](docs/rules/AGL418.md) | Tool with a powerful capability and no human approval | medium |
| Tool control | [AGL421](docs/rules/AGL421.md) | Model loaded with remote code and no pinned revision | high |
| Agent limits | [AGL501](docs/rules/AGL501.md) | Agent execution limit explicitly disabled | medium |
| Agent limits | [AGL503](docs/rules/AGL503.md) | Missing explicit run budget required by policy | medium |
| Agent limits | [AGL505](docs/rules/AGL505.md) | Agent run with no limit where the runtime has none by default | medium |
| Agent limits | [AGL506](docs/rules/AGL506.md) | Model call with no output-token ceiling or no timeout | medium |
| Prompt and model output | [AGL202](docs/rules/AGL202.md) | Sensitive data in model requests | critical |
| Prompt and model output | [AGL204](docs/rules/AGL204.md) | Sensitive data exposed in tool results | high |
| Prompt and model output | [AGL301](docs/rules/AGL301.md) | External content promoted to privileged instructions | high |
| Prompt and model output | [AGL303](docs/rules/AGL303.md) | Missing schema enforcement at sensitive tool boundary | high |
| Configuration and deployment | [AGL201](docs/rules/AGL201.md) | Hardcoded provider credential | high |
| Configuration and deployment | [AGL403](docs/rules/AGL403.md) | Insecure TLS verification at AI/MCP client | high |
| Configuration and deployment | [AGL404](docs/rules/AGL404.md) | Unrestricted MCP process configuration | high |
| Configuration and deployment | [AGL703](docs/rules/AGL703.md) | MCP server launched from an unpinned package | medium |

### Preview rules

**Preview rules** (37) run with `--preview` (or `preview = true`). They are useful in a review but less precise, so they are off by default.

| Group | ID | Title | Severity |
| --- | --- | --- | --- |
| Tool control | [AGL107](docs/rules/AGL107.md) | Framework component that executes model-written code | high |
| Tool control | [AGL401](docs/rules/AGL401.md) | Destructive tool without visible approval | high |
| Tool control | [AGL405](docs/rules/AGL405.md) | Agent runs with permission checks bypassed | high |
| Tool control | [AGL406](docs/rules/AGL406.md) | Framework code-execution tool runs model code on the host | high |
| Tool control | [AGL407](docs/rules/AGL407.md) | Framework code-execution tool falls back to an escapable sandbox | medium |
| Tool control | [AGL408](docs/rules/AGL408.md) | Framework file tool with model-chosen paths and no confinement | medium |
| Tool control | [AGL409](docs/rules/AGL409.md) | Framework SQL tool allowed to modify the database | high |
| Tool control | [AGL413](docs/rules/AGL413.md) | Tool approval that never reaches a human | medium |
| Tool control | [AGL414](docs/rules/AGL414.md) | Tool capability configured with its safeguard removed | high |
| Tool control | [AGL415](docs/rules/AGL415.md) | Model-written code executes on the host with no sandbox | high |
| Tool control | [AGL416](docs/rules/AGL416.md) | Lethal trifecta: private data, untrusted content and exfiltration | high |
| Tool control | [AGL417](docs/rules/AGL417.md) | Agent creates sub-agents from model-chosen values without limits or approval | high |
| Tool control | [AGL419](docs/rules/AGL419.md) | Agent loads every tool of a library or MCP server at once | medium |
| Tool control | [AGL420](docs/rules/AGL420.md) | Sub-agent inherits every tool of the main agent | medium |
| Tool control | [AGL422](docs/rules/AGL422.md) | CrewAI agent delegates to a co-worker with an unapproved powerful tool | medium |
| Tool control | [AGL425](docs/rules/AGL425.md) | An agent tool writes to its own guardrail or instruction files | high |
| Agent limits | [AGL502](docs/rules/AGL502.md) | Unbounded model retry loop | medium |
| Agent limits | [AGL507](docs/rules/AGL507.md) | Conversation memory that keeps and resends the whole history | medium |
| Prompt and model output | [AGL205](docs/rules/AGL205.md) | Persistent chat memory keyed by a constant, shared across users | high |
| Prompt and model output | [AGL206](docs/rules/AGL206.md) | Inbound bearer token forwarded to another service | high |
| Prompt and model output | [AGL304](docs/rules/AGL304.md) | Validation result ignored | high |
| Prompt and model output | [AGL305](docs/rules/AGL305.md) | Explicit fail-open guardrail | high |
| Prompt and model output | [AGL306](docs/rules/AGL306.md) | Tool description carries instructions aimed at the model | high |
| Prompt and model output | [AGL307](docs/rules/AGL307.md) | Request input composed into the system prompt | high |
| Prompt and model output | [AGL308](docs/rules/AGL308.md) | Model output picks the function to call without an allowlist | high |
| Prompt and model output | [AGL604](docs/rules/AGL604.md) | Model provider safety filter explicitly disabled | medium |
| Prompt and model output | [AGL608](docs/rules/AGL608.md) | External content written to agent memory without validation | high |
| Configuration and deployment | [AGL412](docs/rules/AGL412.md) | MCP stdio server inherits the whole environment | medium |
| Configuration and deployment | [AGL605](docs/rules/AGL605.md) | Remote MCP server reached over plain HTTP or without credentials | high |
| Configuration and deployment | [AGL606](docs/rules/AGL606.md) | A2A agent card declares no security scheme | medium |
| Configuration and deployment | [AGL607](docs/rules/AGL607.md) | Remote prompt pulled without a pinned commit | medium |
| Configuration and deployment | [AGL609](docs/rules/AGL609.md) | HTTP route without authentication runs an agent with a powerful tool | high |
| Configuration and deployment | [AGL701](docs/rules/AGL701.md) | Claude settings bypass permission prompts | high |
| Configuration and deployment | [AGL702](docs/rules/AGL702.md) | Claude settings widen trust | medium |
| Configuration and deployment | [AGL704](docs/rules/AGL704.md) | MCP configuration holds a secret inline | high |
| Configuration and deployment | [AGL705](docs/rules/AGL705.md) | Claude hook command is unsafe | high |
| Configuration and deployment | [AGL706](docs/rules/AGL706.md) | Agent instruction file hides or exfiltrates content | high |

## Configure

Add a `[tool.canarylint]` table to your `pyproject.toml`, or put the same keys
in an `canarylint.toml`. Everything is optional; command-line flags override
the file, and unknown keys are an error.

```toml
[tool.canarylint]
preview = true                 # also run the preview rules
select = ["AGL4", "AGL5"]      # only these rule prefixes
severity = "medium"            # report and fail from this severity up
type-inference = true          # opt-in: resolve receivers through ty (slower, more memory)

[tool.canarylint.per-file-ignores]
"tests/" = ["AGL"]
```

`type-inference` (or `--type-inference`) is off by default: it asks the type
checker [ty](https://github.com/astral-sh/ty) for the type of receivers the
engine cannot name. On nanobot (153k lines) it takes the scan from 1.05 s /
420 MB to 1.50 s / 700 MB, and it changed no finding on the 65-project
evaluation battery.

Keys, search order and precedence: [docs/configuration.md](docs/configuration.md).

### Silence a finding

Add a comment on the line, or the line above, with a reason:
`@ops.tool_plain  # canarylint: ignore[AGL418] -- approval is enforced by the gateway`.
A suppression without a reason is an error. A Ruff-style `# noqa: AGL418`
(or a bare `# noqa`) on the reported line also works, with no reason. Details:
[docs/configuration.md](docs/configuration.md#silence-a-finding).

### Your own rules

Drop an `canarylint-rules.yaml` in the scan root to add pattern rules, query
rules over the analysis model, or your own sources, sinks and sanitizers.
Formats: [patterns and sources/sinks](docs/development/custom-rules-format.md) ·
[queries](docs/development/custom-rules-query.md) ·
[Cypher, experimental](docs/development/custom-rules-cypher.md).

## How good is it

It is a linter for common agent mistakes, not an auditor that finds everything.
It reports few findings, and most of the default ones are real; it misses most
of what a careful human reviewer finds.

Measured on 2026-12-09 on 90 real agent apps. A finding is true or false by
reading the code.

| Set | Precision, default rules | Precision, all rules (`--preview`) | Recall vs blind reviewer (high+medium) |
|---|---|---|---|
| 65-app battery (used while building the rules) | 60/63 (95 %) | 70/77 (91 %) | 14/100 (14 %) in scope |
| Sealed holdout4 (25 apps, never used to tune) | 18/18 (100 %), after narrowing | 22/61 (36 %) unseen; 22/30 (73 %) after narrowing | 1/10 (10 %) in scope |

The honest unseen number is the first holdout4 measurement: 22/61 (36 %) with
all rules. Three noisy rules were then narrowed and the default set was chosen
by measured precision using the holdout4 labels, so the "after narrowing"
figures, including the default rules' 18/18, are no longer blind. Recall
against a blind reviewer is about 10 to 14 %. Per rule:
[docs/development/rule-precision-2026-12-09.md](docs/development/rule-precision-2026-12-09.md);
holdout4:
[docs/development/holdout4-results-2026-12-09.md](docs/development/holdout4-results-2026-12-09.md).

Against other tools, on the blind reviewer's 100 high+medium labels in the 65 apps
([docs/development/competitors-2026-12-09.md](docs/development/competitors-2026-12-09.md)):

| Tool | Recall | Findings | Within 3 lines of a label |
|---|---|---|---|
| canarylint | 14/100 | 95 | 17 % |
| autonomyproof | 7/100 | 8644 | 0.2 % |
| bandit | 7/100 | 252462 | 0.0 % |
| semgrep (ai-best-practices) | 0/100 | 570 | 2.1 % |
| semgrep (python) | 6/100 | 7181 | 0.2 % |

No tool finds most of what a human reviewer flags. canarylint finds the most
with by far the least noise. Method and limits:
[docs/development/competitors-2026-12-09.md](docs/development/competitors-2026-12-09.md).

## Supported frameworks

What the analyzer models for each framework. "Partial" means the adapter covers some of the capability; where each one stops is in [docs/frameworks/](docs/frameworks/).

| Framework | Tools recognised | Model-controlled params | Approval / human-in-the-loop | Run limits | Guardrails | Version-aware |
| --- | --- | --- | --- | --- | --- | --- |
| OpenAI Agents SDK | Yes | Yes | Yes | Yes | Yes | Yes |
| Claude Agent SDK and Anthropic tool runner | Yes | Yes | Yes | Yes | Partial | No |
| LangChain / LangGraph | Yes | Yes | Yes | Yes | No | Yes |
| CrewAI | Yes | Yes | Yes | Yes | Yes | Yes |
| Pydantic AI | Yes | Yes | Yes | Yes | Partial | Yes |
| MCP (SDK and FastMCP) | Yes | Yes | No | No | No | Yes |
| LlamaIndex | Yes | Yes | Partial | Partial | No | Yes |
| AutoGen / AG2 and Semantic Kernel | Yes | Yes | Partial | Partial | No | Yes |
| smolagents | Yes | Yes | No | No | No | No |

Also recognised: the direct OpenAI and Anthropic SDKs (model calls, instruction
fields, tool declarations, `timeout=None`), Anthropic Managed Agents, NVIDIA NIM
and NeMo Guardrails, and the NeMo Agent Toolkit.

Framework defaults change between releases, so entries are gated by the
installed version, read from the venv (`*.dist-info`), then `uv.lock`,
`poetry.lock`, `pdm.lock`, `Pipfile.lock`, pinned `requirements*.txt` and
finally `pyproject.toml`; files only, no Python is run. Recognition is
deliberately conservative: an API the analyzer has not verified produces a
coverage note in `canarylint inventory`, never a guess.

## Ideas taken from other projects

canarylint is built on other people's work and borrows ideas openly. We
read the tools that work on the same problem, run them on the same projects,
and adopt what they do better. Code is only ported from permissively licensed
projects (MIT, Apache-2.0, BSD), with attribution in [NOTICE](NOTICE); from
anything else we take the idea and write our own implementation.

| Project | Licence | What we took | State |
| --- | --- | --- | --- |
| [Ruff](https://github.com/astral-sh/ruff) | MIT | The Python parser and AST; the philosophy of a linter fast enough to run on every change | Dependency |
| [ty](https://github.com/astral-sh/ty) | MIT | Type inference, used as an oracle for receivers and sinks | Dependency |
| [Grafeo](https://grafeo.dev) | Apache-2.0 | The graph engine that stores and queries the facts | Dependency |
| [AutonomyProof](https://pypi.org/project/autonomyproof/) | Apache-2.0 | Running it on our projects showed it found findings we missed; that exposed missing smolagents support, now added. Its rules for memory isolation, token forwarding, sub-agent creation, high-impact actions and exposure are being ported | Partly done |
| [Nyx](https://github.com/nyx-sec/nyx) | GPL-3.0 | The idea of a function summary that records which parameters a function rejects by raising, so a call to such a validator protects its argument. Used by the rules that follow data into prompts and model requests. Reimplemented; no code copied | Done |
| [pycg-rs](https://github.com/nwyin/pycg-rs) | MIT | Tracking dictionary entries by literal key instead of as one value | Done within a function |
| [diplomat-agent](https://pypi.org/project/diplomat-agent/) | Apache-2.0 | Reporting tools whose dispatch cannot be resolved instead of staying silent | In progress |
| [Semgrep ai-best-practices rules](https://github.com/semgrep/semgrep-rules) | Semgrep Rules License | Checking agent configuration files (assistant settings, MCP config, hooks, skill files) and hidden Unicode in prompts. Idea only | In progress |

## Development

`cargo test --workspace`, `make check` and the evaluation scripts are described
in [docs/development/README.md](docs/development/README.md). Design:
[docs/development/engine-architecture.md](docs/development/engine-architecture.md).

## Support

Need help deploying AI agents securely in your company, or bringing canarylint into
your development process? I offer consulting and professional support:
[me@danielalfocea.com](mailto:me@danielalfocea.com?subject=canarylint%20support) ·
[LinkedIn](https://www.linkedin.com/in/garciagarciadaniel/)

## License

[MIT](LICENSE)
