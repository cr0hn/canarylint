# Custom rules: the pattern format

The current CLI implements this format in `agentcanary-rules.yaml`; it runs
alongside built-in rules. The implementation is recent and has not received
an independent review. Matching is limited to facts the analyzer produces.

## Design goals

- A rule can be written without programming: it describes the call it looks
  for, where the value that reaches it may come from, and which dangerous
  operation it must not reach.
- Fields match facts the analyzer produced. A rule that matches nothing is
  silent.
- The format is stable: a rule written today must keep working when the
  analyzer adds facts.

## File location

`agentcanary check <dir>` loads `agentcanary-rules.yaml` from the first directory
argument. When only files are supplied, it looks in the parent directory of
the first file. Configuring additional files via `[tool.agentcanary]` is not
supported.

## File structure

```yaml
rules:
  - id: ORG001
    name: No database query from the model
    description: >
      A query built from the model's answer reaches the database
      without passing through a parameterized query.
    severity: high
    confidence: medium
    enabled: true
    message: >
      The model's answer reaches a database query at {location}. Use a
      parameterized query and pass the answer as a parameter.
    remediation: >
      Build the query with placeholders and pass the value as a bound
      parameter.
    match:
      origin: model-output
      sinks: [sql]
      flows: [direct, composed, through-call]
      framework: any
      path-prefix: src/
    unless:
      - call: db.execute_params
```

## Fields

| Field | Required | Meaning |
| --- | --- | --- |
| `id` | yes | Stable identifier. Must start with a letter and contain only capital letters, digits and underscores; must not start with `AGL`, which is reserved for built-in rules. |
| `name` | yes | One line, shown in the report. |
| `description` | no | What the rule detects. |
| severity | no | `low`, `medium`, `high` or `critical`. Default `medium`. |
| `confidence` | no | `low`, `medium` or `high`. Default `medium`. |
| `enabled` | no | `false` leaves the rule loaded but inactive. Default `true`. |
| `message` | yes | What the finding says. May use `{location}`, `{origin}` and `{sink}`. |
| `remediation` | no | How to fix it. |
| `match` | yes | What must be observed. See below. |
| `unless` | no | Conditions that cancel a match. |
| `metadata` | no | Free key-value map for the team, never interpreted. |

## `match`

All listed conditions must hold.

| Key | Values | Meaning |
| --- | --- | --- |
| `origin` | `model-output`, `tool-result`, `secret`, `external-content`, `user-input`, `unknown` | Where the value comes from. `unknown` matches a value whose origin the analyzer could not determine. |
| `sinks` | one or more of `shell`, `dynamic-code`, `sql`, `filesystem`, `network`, `deserialization`, `log`, `tool-return`, `instruction`, `model-request`, `persistence`, `other` | The dangerous operation the value reaches. |
| `flows` | `direct`, `composed`, `through-call`, `function-argument`, `function-return` | How the value travels. Default: all. |
| `framework` | `any` or a family: `openai`, `anthropic`, `openai-agents`, `pydantic-ai`, `langchain`, `crewai`, `mcp` | Restricts the rule to code that uses that framework. Default `any`. |
| `path-prefix` | a path relative to the scan root | Only files under that path. |
| `in-loop` | `true`, `false` | Whether the dangerous operation sits inside a loop. |
| `call` | a qualified call name, with `*` as a wildcard segment | The dangerous operation must be this call. |

A rule with only `origin` and `sinks` is the common case.

## `unless`

Each entry is one condition that cancels the match when it holds.

| Key | Meaning |
| --- | --- |
| `call` | The operation is this call, for example a parameterized query API. |
| `annotation` | Not implemented. A list containing only annotations is rejected. Do not mix annotations with call conditions: annotations do not exempt anything. |

## Inline suppression

A finding on a line is not reported when that line, or the line directly
above it, carries a suppression comment:

```python
os.system(cmd)  # agentcanary: ignore[AGL101] -- approved fixed command
# agentcanary: ignore[AGL101, ORG001] -- reason for both
os.system(cmd)
```

- The bracket holds one or more rule IDs separated by commas; a prefix such
  as `AGL1` covers every rule whose ID starts with it. A comment with no
  bracket covers every rule on that line.
- The text after `--` is the reason, required in every form. A suppression
  without a reason is a configuration error: the scan exits 2 with a message
  naming the file and the line of the comment, and suppresses nothing.
- The comment is read from the source text, not from a tokenizer, so a `#`
  inside a string literal is not a suppression.
- A suppression that matches no finding is silent. With
  `agentcanary check --warn-unused-ignores` it is reported as an `AGL900`
  finding, severity `low`, on the line of the comment.
- Machine formats leave suppressed findings out: JSON and SARIF report the
  surviving findings only, and the JSON summary counts the removed ones
  under `suppressed`.

## Teach agentcanary your own sources and sinks

The same `agentcanary-rules.yaml` can add to what agentcanary knows about calls,
in a `spec:` section:

```yaml
spec:
  sinks:
    - id: mydb.run            # a function that runs SQL text
      call: mydb.run
      kind: sql
      arg: { pos: 0 }
  sanitizers:
    - id: my-sanitize         # its result is safe for every sink
      call: myapp.security.my_sanitize
      clears: all
  disable: [shell.os]         # stop treating os.system / os.popen as a shell sink
```

Now `mydb.run(f"select {model_output}")` reports AGL103, and wrapping the value in
`my_sanitize(...)` removes the finding. An entry with the id of a built-in one
replaces it; `disable` removes built-in entries by id. The schema is the one of
[`python.yaml`](../../crates/agentcanary-core/spec/python.yaml), and a malformed
entry stops the scan (exit 2) naming the file and the id. A file with only
`spec:` is valid.

## Errors

The scan stops with exit code 2 and a message naming the file, the rule and the
field when:

- the file is not valid YAML;
- a required field is missing or empty;
- an identifier is not valid, or starts with `AGL`;
- a value is not one of the listed values.

## Limits of this format

The format expresses conditions over facts the analyzer produces. It cannot
express a condition the analyzer does not compute, such as "the value was
checked by a function whose body I describe". Such a rule needs the analyzer to compute the relevant fact first.
