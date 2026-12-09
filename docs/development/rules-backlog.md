# Rule backlog

Detection targets for the first release. Each entry is a specification of what
to detect, not a claim that the API exists in every supported framework. A rule
ships as `preview` until its positive, negative and unknown fixtures pass.

Categories by rule ID prefix: 1xx AI-influenced dangerous operations, 2xx
sensitive data, 3xx trust boundaries and validation, 4xx capabilities,
approvals and MCP configuration, 5xx operational limits, 6xx persistence.

## AI-influenced dangerous operations

| ID | Name | Detection target | False-positive boundary |
| --- | --- | --- | --- |
| AGL101 | AI-influenced shell execution | Model or tool output reaches a shell command sink | Static literal commands are not findings |
| AGL102 | AI-influenced dynamic code execution | Model or tool output reaches `eval`/`exec` or an equivalent sink | Static literal code is not a finding |
| AGL103 | Unsafe model-driven SQL construction | Model or tool output reaches SQL text | Recognized parameterized APIs are excluded |
| AGL104 | Model-driven filesystem access | Model or tool output reaches file access with no observed root or path validation | Uncertain cases stay preview |
| AGL105 | Unrestricted outbound URL selection | Model or tool output selects a network destination with no observed constraint | Review finding unless a policy violation is established |
| AGL106 | Unsafe deserialization of AI-influenced content | An unsafe deserializer receives model or tool output | Safe parsing APIs are excluded |

## Sensitive data

| ID | Name | Detection target | False-positive boundary |
| --- | --- | --- | --- |
| AGL201 | Hardcoded provider credential | A credential parameter of a recognized SDK client holds a credible secret literal | Dummy values excluded; the value is never printed |
| AGL202 | Sensitive data in model requests | A secret reaches a model request or an instruction field | Only recognized secret sources |
| AGL203 | Sensitive data written to logs | A secret reaches a logging call in an AI integration | — |
| AGL204 | Sensitive data exposed in tool results | A secret is returned through a tool boundary | — |

## Trust boundaries and validation

| ID | Name | Detection target | False-positive boundary |
| --- | --- | --- | --- |
| AGL301 | External content promoted to privileged instructions | External content or tool output is assigned to a privileged instruction field | Interpolation into ordinary content is not a finding |
| AGL302 | Unvalidated model output at a critical sink | Model output reaches a configured sensitive sink with no recognized schema or value validation | Unknown sanitizers lower confidence |
| AGL303 | Missing schema enforcement at sensitive tool boundary | A tool API accepts unconstrained inputs and its implementation reaches a sensitive operation | Recognized equivalent constraints are excluded |
| AGL304 | Validation result ignored | A boolean or result-based security validation is discarded before a related sensitive operation | APIs that enforce by raising are not findings |
| AGL305 | Explicit fail-open guardrail | A recognized control failure is caught and the sensitive operation stays reachable | — |

## Capabilities, approvals and MCP configuration

| ID | Name | Detection target | False-positive boundary |
| --- | --- | --- | --- |
| AGL401 | Destructive tool without visible approval | A recognized destructive capability has no observed approval on the modeled path | Preview unless policy makes authorization statically decidable |
| AGL402 | Privileged capability exceeds declared policy | An observed capability conflicts with a configured allowlist | — |
| AGL403 | Insecure TLS verification at AI/MCP client | A transport option explicitly disables certificate verification | Absence of the parameter alone is not a finding |
| AGL404 | Unrestricted MCP process configuration | A recognized configuration violates the declared executable or argument policy | Not every stdio server is a finding |
| AGL405 | Agent runs with permission checks bypassed | `permission_mode="bypassPermissions"` (or the skip-permissions flag) with no `PreToolUse` hook or deny rule | Literal options only; preview |

## Operational limits

| ID | Name | Detection target | False-positive boundary |
| --- | --- | --- | --- |
| AGL501 | Agent execution limit explicitly disabled | A framework option removes or disables a supported limit | Check actual defaults |
| AGL502 | Unbounded model retry loop | A model call in a modeled loop with no observable bound or exit | Provably bounded loops excluded; uncertain cases preview |
| AGL503 | Missing explicit run budget required by policy | An agent run violates a configured project requirement for limits | Not a claim that framework defaults are unbounded |
| AGL504 | Explicitly disabled network timeout | A timeout parameter disables a supported timeout | An absent parameter is not a finding |
| AGL505 | Agent run with no limit where the runtime has none by default | Tool runner without `max_iterations`, Claude Agent SDK without `max_turns`/`max_budget_usd`, Managed Agents session without `budget` | Only runtimes whose documented default is no limit; preview |

## Persistence

| ID | Name | Detection target | False-positive boundary |
| --- | --- | --- | --- |
| AGL601 | Unsafe secret persistence | A known secret flows into recognized agent memory or trace persistence | — |

## Release target

At least 20 stable rules with evidence across all integration families. Preview
rules and provider-specific variants of one detection do not count toward the
total.

## Framework scope of the limit rules

`AGL501` and `AGL503` require a framework option that bounds agent runs.
The OpenAI and Anthropic SDKs have no such option (verified against OpenAI
3.65.0 and Anthropic 2.17.0, see `docs/frameworks/research-direct-sdk.md`), so
neither rule is emitted for a direct SDK model call. An adapter marks a model
invocation as limited only when the framework exposes a configurable limit.

`AGL504` is emitted only for an explicit argument value that disables a
supported timeout, or for one that sets the timeout to an unbounded value.
A missing timeout argument is never a finding.
