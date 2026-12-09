# Labelled eval corpus (protocol Part 1)

This directory holds the labelled corpus used to measure recall on supported
patterns, following `docs/development/evaluation-protocol.md`.

## Layout

- `cases/<rule>/<topic>_finding.py` — a case the rule is defined to report.
- `cases/<rule>/<topic>_clean_<n>.py` — a case the rule must not report. The
  per-file reason lives in the second comment line: a static literal excluded
  by the rule's false-positive boundary, a recognized parameterized/safe API,
  a recognized control actually present (path validation, host allowlist,
  schema check, raising validator, fail-closed guardrail, `requires_approval`,
  finite limits…), a clean variant of the same family (direct SDK call where
  the rule is framework-scoped), or a shadowed import (a local variable given
  the SDK object's name so no model/adapter origin exists).
- `expected.json` — one entry per case: `path` (relative to this directory),
  `expect` (`finding` or `clean`), `rule`, and for `finding` cases the `line`
  the finding must point at. `clean` entries have no `line` field.

Every case file starts with `# rule: AGLxxx` and a second comment stating in
one sentence why it is labelled finding or clean. Case files are 5–15 lines
(enforced when the corpus was built), and all of them parse as Python. They
are inert text: nothing in this corpus is executed by the evaluation, and no
case contains a real credential, a real URL other than `example.com`, or a
live service. The one key-shaped literal (`AGL201`) is a dummy value.

## How the labels were assigned

1. The 24 rule definitions were read from `docs/development/rules-backlog.md`
   first, and the Verified-API facts were taken from
   `docs/frameworks/research-agent-frameworks.md`,
   `docs/frameworks/research-mcp.md` and
   `docs/frameworks/research-direct-sdk.md`.
2. Labels were then written from the rule definition by reading each case —
   not from the scanner's output. The scanner was not run against this
   corpus before labelling (it did not exist in a runnable state when the
   labels were written, and the protocol forbids it anyway).
3. A `finding` label means: the rule definition, applied to the case as
   written, describes this case as reportable. For the three rules whose
   backlog definition is a *review request* rather than a proven defect —
   **AGL104** (model-driven filesystem access, "uncertain cases stay
   preview"), **AGL105** (unrestricted outbound URL selection, "review
   finding unless a policy violation is established") and **AGL302**
   (unvalidated model output at a critical sink, "unknown sanitizers lower
   confidence") — the `finding` case is a case the rule is *defined* to
   report, and each such file says so in its second comment.
4. A `clean` label means the case sits inside the rule's own
   false-positive boundary: a static literal (`AGL101`, `AGL102`), a
   recognized parameterized/safe API (`AGL103`, `AGL106`), an explicit
   control (path validation `AGL104`, host allowlist `AGL105`, schema+value
   validation `AGL302`, raising validator `AGL304`, fail-closed guardrail
   `AGL305`, `requires_approval=True` `AGL401`, capability inside the
   allowlist `AGL402`, CA-bundle pinning `AGL403`, declarative tool
   executable `AGL404`, finite limits `AGL501`/`AGL503`, bounded retry loop
   `AGL502`, absent (not disabled) timeout `AGL504`, no secret in the
   persisted/requested/logged/returned value `AGL201`, `AGL202`, `AGL203`,
   `AGL204`, `AGL301`, `AGL601`), or no recognized origin at all.

The evaluation harness may compare labels against scanner output later; the
labels in `expected.json` are ground truth from the step above. If a case is
found mislabelled later, the correction and its reason are recorded in this
README, and the case is kept (never removed to hide a miss).

## Shadowed-import clean cases

For every rule whose detection requires an origin that only an adapter can
mark (AGL101–106, AGL202–204, AGL301, AGL302, AGL601), one `clean` case uses
a *shadowed import*: a local variable or parameter given the name the adapter
keys on (`client`, `agent`, `server`, `mcp`) that is not the SDK object. The
sink call in those cases must not be reported, and the case doubles as a
check that the adapter keys on the verified constructor/import, not on a
bare identifier. Several rules outside that required list also carry a
shadowed case (AGL201, AGL203, AGL303–305, AGL401–404, AGL502, AGL601
variants) because their detection equally keys on a recognized SDK shape.
AGL501/AGL503 key on a framework limit *option* and AGL504 on a timeout
*argument*, so their extra clean cases use the direct-SDK call (no such
option exists, per the research notes) or a finite value instead of a
shadowed name.

## Substitute constructs (API could not be verified)

The rule definitions name some sinks no framework research note verifies
directly. Per protocol, those cases are written against the closest
Verified construct, and each file's comments say so. The list:

| Rule | Case | Desired API that is not verified | Verified construct used |
| --- | --- | --- | --- |
| AGL101 | `shell_finding.py` | an SDK tool-call event object carrying model output | model output observed via the verified `Runner.run(...).final_output` return value of `openai-agents` 0.26.2 |
| AGL102 | `exec_finding.py` | an SDK tool-call event object carrying model output | verified `Agent.run_sync(...).output` return value of `pydantic-ai-slim` 2.79.0 |
| AGL103 | `sql_finding.py` | an SDK tool-call event object carrying model output | verified `Agent.run_sync(...).output` return value of `pydantic-ai-slim` 2.79.0 |
| AGL402 | `policy_exceeded_finding.py` | a verified "register shell capability" API | verified `create_agent`-style tool registration on `pydantic-ai-slim` 2.79.0 (`Agent(tools=[...])`); the registered tool actually runs `subprocess` |
| AGL503 | `budget_missing_finding.py` | a CrewAI run call (`Crew` execution surface verified, but a single-agent `run` call is not) | verified `Agent.run_sync(...)` of `pydantic-ai-slim` 2.79.0 with no `usage_limits` argument; the rule is about a run without a budget, and a pydantic-ai run is a framework run (direct-SDK calls are out of scope per the backlog) |
| AGL601 | `secret_persistence_finding.py` | a recognized agent-memory write API (no framework note verifies an agent memory persistence call) | verified langgraph `MemorySaver` checkpointer/store surface (langchain `create_agent` verifies `checkpointer=`/`store=`, and langgraph is the engine under it) |

No other case needed a substitute: every other API used appears with its
exact import path in one of the three research notes.

## Counts

- 24 rules (AGL101–AGL106, AGL201–204, AGL301–305, AGL401–404, AGL501–504,
  AGL601).
- 72 cases: one finding + two clean per rule (verified with
  `jq '[.[]|.rule]|unique|length' expected.json` → 24 and `jq 'length'
  expected.json` → 72).
- Every finding entry has a `line` that exists in its file and points at the
  sink line (verified mechanically while building `expected.json`).
