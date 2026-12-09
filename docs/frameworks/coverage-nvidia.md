# NVIDIA coverage notes

What `agentcanary` models for the NVIDIA stack, and what it does not. Verified surfaces:
[research-nvidia.md](research-nvidia.md). Adapter: `crates/agentcanary-frameworks/src/nvidia.rs`.

## Modeled

- `ChatNVIDIA` calls (`invoke`, `ainvoke`, `stream`, `astream`, `batch`) as model output; a
  runnable from `llm.bind_tools(...)`, `with_structured_output`, `bind`, `with_retry`,
  `with_config` or `with_fallbacks` keeps the tag.
- `openai.OpenAI(base_url="...nvidia.com...")` stays the OpenAI client; only the invocation
  provider is `nvidia`.
- NeMo Guardrails objects are `Guardrail` entities; their `generate*` / `invoke` are model calls.
  Bypasses reuse existing rules: ignored `check()` is AGL304; `options` with
  `rails.input/output False`, `raise_on_violation=False`, `enable_*_rails=False` and a raw model
  call beside a never-used `LLMRails`/`Guardrails` in the same function are AGL305.
- NAT: functions defined inside an `@register_function` builder are tools; their parameters
  are model-controlled. `runner.result(...)` / `result_stream(...)` is model output in files
  that use `nat`.

## Not modeled

- NAT YAML workflows. The CLI passes no configuration files to the adapters today (only the
  MCP JSON path exists in the library), so agents, `max_iterations`/`max_tool_calls`, MCP
  clients and servers (`server_auth`, `tool_names`), `do_auto_retry` and middleware in YAML are
  not read. Python-side `FunctionInfo.from_fn` is approximated by "every nested function in
  the builder"; `FunctionInfo.create(input_schema=...)` and `register_function_group` are not.
- `bind_tools` tools produce no `Tool` entity (coverage note); the model output is tracked.
- `check()` / `check_async` is flagged only when the call is an expression statement; a result
  assigned and never tested is not. `options` built in a variable is not read.
- `RunnableRails` composition (`rails | llm`) and rails passed to other functions are not
  followed; rails config YAML (`rails.input.flows`) is not read, so coverage is "guardrail
  present".
- `HITLMiddleware` approvals, `session.run` as a separate entity, `AsyncOpenAI` on NIM, NIM
  endpoints on self-hosted URLs (provenance only for literal `nvidia.com` hosts).
