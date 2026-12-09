# Custom rules in the Cypher format

**Experimental until 1.0.** The graph schema is not frozen; labels and properties
may be added, renamed or removed between releases.

A Cypher rule is an entry of `agentcanary-rules.yaml` (or of a pack added with
`RuleRegistry::add_pack`) with a `cypher` field. It runs one read-only query over
the facts graph built for the scan (`crates/agentcanary-cli/src/facts_graph.rs`,
engine design in `engine-architecture.md`). The same file may hold pattern rules
([format](custom-rules-format.md)) and query rules ([format](custom-rules-query.md));
an entry carries exactly one of `match`, `where` or `cypher`.

## Fields

| Field | Required | Meaning |
|---|---|---|
| `id` | yes | Capital letters, digits, underscores; starts with a capital; never `AGL...` |
| `name` | yes | Short title |
| `message` | yes | Finding text; `{column}` is replaced by the returned column of that name, `{location}` by `file:line` |
| `cypher` | yes | The query |
| `severity` | no | `low`, `medium` (default), `high`, `critical` |
| `confidence` | no | `low`, `medium` (default), `high` |
| `enabled` | no | `false` keeps the rule listed and never runs it |
| `description`, `remediation` | no | Listing text |

## Rows become findings

- One row, one finding.
- Location, in this order: the explicit `file` (string) and `line` (integer) columns,
  which point at the start of that line of a scanned file; else the first returned
  node, which points at the node's own span. Return the node itself
  (`RETURN c AS node, ...`), not only its properties.
- A row with no location is a configuration error naming the rule; the scan exits 2
  and reports no findings. This is detected when the row is produced, so a query that
  returns no rows never errors.
- Severity, confidence, `--select`, `--ignore`, per-file ignores and inline
  `# agentcanary: ignore[...]` apply as for any rule.
- Placeholders must name a column the query returns; this is checked at load time.
  Lists print comma-joined, nodes as `key=value` pairs.

## Errors and limits

- Load time, exit 2, message `file: rule "ID": field "cypher": ...`: syntax error,
  unknown function, a mutating statement (`CREATE`, `SET`, `DELETE`, `MERGE`...), an
  unknown placeholder. The check runs the query on an empty graph.
- Run time, exit 2: a row without location, or a backend error.
- Read-only twice over: a `statement_writes` pre-check and a `ReadOnly` session
  without external access.
- Row cap: 1000 rows per rule. When more exist the rest are dropped and a coverage
  note (`framework: cypher`) names the rule.
- No timeout: Grafeo has none. Bound variable-length paths (`[*1..5]`) and avoid
  unconstrained cross products.

## The graph, as built today

Every node built from source also carries `file`, `line`, `col`, `end_line`,
`end_col` (1-based) and the internal `_src`, `_start`, `_end` (source id and byte
span) and `_ord` (insertion order, for `ORDER BY`).

| Label | Properties |
|---|---|
| `File` | `path`, `parse_ok` |
| `Function` | `name`, `qualname`, `is_module`, `is_tool`, `complete` |
| `Call` | `callee` (qualified name or null), `resolved`, `in_loop`, `sink` (or null), `arg_origins` |
| `Flow` | `origin`, `sink`, `kind`, `confidence` |
| `Agent` | `name`, `framework` |
| `Tool` | `name`, `framework`, `destructive` |
| `ModelInvocation` | `framework`, `in_loop` |
| `McpServer` | `framework`, `transport` |
| `Guardrail` | `framework` |
| `Fact` | `kind` |

Relationships: `CONTAINS` from `File` to `Function` and from `Function` to `Call`.
No dataflow edges exist yet. `Flow` nodes are the engine's results, located at the
sink; `Call.arg_origins` is a list of strings, so `'model-output' IN c.arg_origins`
works. `is_tool` is always `false` today.

Values of `origin`, `sink`, `kind`, `confidence` and `in_loop` are the labels the
JSON report prints (`model-output`, `shell`, ...).

## Examples

A call that receives model output in any argument:

```yaml
- id: ORG003
  name: Model output passed to a call
  message: "{callee} receives model output at {location}"
  cypher: >
    MATCH (c:Call)
    WHERE 'model-output' IN c.arg_origins AND c.callee IS NOT NULL
    RETURN c AS node, c.callee AS callee
```

Explicit location columns:

```yaml
- id: ORG004
  name: Destructive tool
  message: "destructive tool {name}"
  cypher: "MATCH (t:Tool) WHERE t.destructive RETURN t.name AS name, t.file AS file, t.line AS line"
```

## Implementation notes

`crates/agentcanary-cli/src/cypher_rules.rs`. `PropValue::Map` in
`agentcanary-core/src/graph.rs` carries returned nodes (properties plus `_id`,
`_labels`). The `Rule` trait has two default methods, `config_error` and
`coverage_note`, which `scan.rs` reads after each rule's `check`.
