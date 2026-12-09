# Custom rules: the query format

The CLI implements a subset of this query format. It has integration tests
but has not yet received an independent review.

This is the second form of custom rule. The first is the pattern format in
`custom-rules-format.md`. Both are evaluated during the scan, so that their
findings appear in the normal report next to the built-in findings.

## Why a query instead of code

The analyzer never executes or imports the project it analyses, so it cannot
run a rule written in Python. A rule written as code is a query over the
analysis model: the same facts that `agentcanary inventory` prints as JSON. A
user can express conditions that the pattern format cannot, without executing
anything.

## File location

`agentcanary check <dir>` loads `agentcanary-rules.yaml` from the first directory
argument. For file-only scans, it uses the first file’s parent directory.
Additional rule files cannot be configured.

## File structure

```yaml
rules:
  - id: ORG010
    name: Model answer reaches a shell
    severity: high
    message: >
      A value from {origin} reaches {sink} at {location}.
    remediation: >
      Avoid passing model output to a shell.
    where: >
      flows.any(f,
        f.origin == "model-output"
        and f.sink == "shell")
```

The query format uses `id`, `name`, `message`, `severity`, `confidence`,
`enabled`, `remediation` and `where`. Confidence defaults to `medium`;
`enabled: false` disables the rule. `path-prefix` is currently rejected by
the shared loader.

## The model a query sees

| Name | What it holds | Fields |
| --- | --- | --- |
| `flows` | every tracked value that reaches a sensitive operation | `origin`, `kind`, `sink`, `source`, `start`, `end` |
| `tools` | every tool the model can call | `framework`, `name`, `destructive`, `approved`, `parameters` |
| `invocations` | every model request | `framework`, `provider`, `in_loop`, `limit` |
| `servers` | every MCP server | `framework`, `transport`, `executable` |
| `guardrails` | every guardrail | `framework` |
| `facts` | validation results discarded, fail-open controls, disabled timeouts and limits, written credentials | `kind`, `detail` |
| `agents` | every agent | `framework`, `name` |
| `calls` | every call the analyzer resolved | `path`, `sink` (argument traversal is not currently supported) |

Positions (`start`, `end`) are byte offsets into the file. The report turns
them into line and column.

## The expression language

A query is a boolean expression over the lists above.

| Form | Meaning |
| --- | --- |
| `name.any(v, condition)` | true when at least one element `v` meets `condition` |
| `name.all(v, condition)` | true when every element meets `condition` |
| `name.none(v, condition)` | true when no element meets `condition` |
| `name.count(v, condition)` | the number of elements that meet `condition` |
| `a == b`, `a != b` | equality on a field and a string |
| `a contains b` | a string or list contains a value |
| `and`, `or`, `not` | the usual connectives, with parentheses |
| `a.start >= n` | order comparison on numbers |

There is no arithmetic or string concatenation, and
no call to anything outside the lists above. A query cannot read the file
text: it sees the model only, so a query cannot leak a credential literal.

## Placeholders in the message

`{origin}`, `{sink}`, `{kind}`, `{framework}`, `{name}`, `{location}`. Each
takes the value of the element that made the query true. A message that uses
a placeholder the query did not produce is a configuration error.

## Validation

The scan stops with exit code 2 and a message naming the file, the rule and
the field when the file is not valid YAML, when a required field is missing,
when an identifier is not valid or starts with `AGL`, or when an expression
uses a name that is not one of the lists or fields above.

## Limits

- A query decides over facts the analyzer computed. It cannot express "the
  value was checked by a function whose body I describe"; that needs the
  analyzer to compute the fact first.
- A query runs once per scan. It cannot write anything and cannot change what
  the built-in rules report.
- Quantifiers cannot be nested and queries do not traverse a graph or associate
  a separate call with a particular flow. A project-wide absence of a call
  is not evidence that a specific path lacks validation.

## Not decided

- Whether a rule file is also evaluated by `agentcanary inventory`, so that a
  user can see which of their rules matched without a full report.
