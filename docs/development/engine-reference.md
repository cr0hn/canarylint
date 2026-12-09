# Python engine reference (as implemented)

This describes `crates/agentcanary-python` as it exists in the code, not as an
earlier contract described it. Where this file and `contracts.md` disagree on
the engine, this file is right. The core IR in `contracts.md` is unchanged.

## Types re-exported from `agentcanary_python`

`Engine`, `Function`, `FunctionId`, `CallId`, `CallInfo`, `ArgInfo`, `ReturnInfo`,
`Parameter`, `SyntaxIssue`, `HardcodedCredential`, `SourceManager`, `Module`,
`CallSite`, `FunctionInfo`.

`FunctionId` and `CallId` are opaque: they have no public field, and only an
`Engine` hands them out.

## Engine

| Method | Returns |
| --- | --- |
| `Engine::new()` | an empty engine |
| `add_file(&mut self, path, text)` | `(SourceId, Vec<SyntaxIssue>)`; the file is analysed even with syntax errors |
| `functions(&self)` | `&[Function]`, every function in registration order |
| `functions_in(&self, SourceId)` | `Vec<&Function>`, the functions of one file |
| `function(&self, FunctionId)` | `Option<&Function>` |
| `mark_call_origin(&mut self, CallId, Origin)` | marks where the result of a call comes from |
| `mark_tool_function(&mut self, FunctionId)` | marks a function as a tool implementation |
| `hardcoded_credentials(&self)` | `Vec<HardcodedCredential>`; never contains the literal value |
| `literal_text(&self, span)` | `Option<&str>`; use only after deciding the literal is not sensitive |
| `source_text(&self, SourceId)` / `source_slice(&self, SourceId, span)` | source text |
| `validate_expression(&self, span)` | `Option<Origin>` for any expression by span |

Marks must be set after `add_file` and before `Function::calls` is read, so
that every later read sees them.

## Function

| Field or method | Type |
| --- | --- |
| `id` | `FunctionId` |
| `source` | `SourceId` |
| `span` | `Span` covering the whole `def` |
| `name` | `String` |
| `parameters` | `Vec<Parameter { name, annotation: Option<String> }>` |
| `class_path` | `Vec<String>`, empty for a free function |
| `calls(&self, &Engine)` | `Vec<CallInfo>` |
| `returns(&self, &Engine)` | `Vec<ReturnInfo>` |
| `assignments_to_secret(&self, &Engine)` | `Vec<Span>` |

## CallInfo

| Field | Type |
| --- | --- |
| `id` | `CallId` |
| `span` | `Span` covering the whole call |
| `qualname` | `Option<String>`; `None` when the callee is shadowed or dynamic |
| `arguments` | `Vec<ArgInfo>` |
| `in_loop` | `agentcanary_core::ir::LoopBound` |

## ArgInfo

| Field | Type |
| --- | --- |
| `name` | `Option<String>`; `None` for a positional argument |
| `span` | `Span` |
| `origin` | `agentcanary_core::ir::Origin` |
| `flow` | `agentcanary_core::ir::FlowKind` |
| `value_text` | `Option<String>`; only for a literal that is not secret-shaped |

## Origins

| Origin | Source |
| --- | --- |
| `ModelOutput` | a call marked by an adapter, or a parameter of a tool-marked function |
| `ToolResult` | a tool-marked function, or a call marked by an adapter |
| `Secret` | a read of `os.environ`, `os.getenv` or a recognized secret store |
| `ExternalContent` | a call that `flow::sink_of` maps to `Network` or `Filesystem`, used as a value |
| `UserInput` | a parameter of a function that is not a tool |
| `Unknown` | anything the engine cannot resolve, and any scope that exceeds a budget |

A string literal is never an origin.

## Sinks and resolution

- `flow::sink_of(&str) -> Option<Sink>` maps a qualified name to a `Sink`.
- `resolve::resolve_call_target(&Module, &ExprCall) -> Option<String>`.

## Budgets

`flow::NODE_BUDGET` is 4096 and `flow::MAX_DEPTH` is 64. When a scope exceeds
either, every fact from that scope degrades to `Origin::Unknown` and loses
its literal text.
