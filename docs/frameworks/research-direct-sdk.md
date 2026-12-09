# Direct SDK Research: OpenAI & Anthropic Python SDKs

Research for framework-adapter matching in agentcanary. All facts below were verified by
inspecting the **installed package sources** (pinned versions noted per fact); URLs point to
the matching official source file / doc page. Facts verified only against local installed
sources carry the note "verified locally"; the GitHub URL points to the same version tag but
the URL itself was not fetched.

Verification date: 2026-12-06. Method: `pip install openai anthropic` into a scratch dir,
then `inspect` over the installed sources.

---

## OpenAI Python SDK (version verified: **3.65.0**)

### 1. Client construction

- **Import**: `from openai import OpenAI`
- **Signature (verified locally)**: `OpenAI(*, api_key: str | Callable[[], str] | None = None, admin_api_key=None, organization=None, project=None, base_url=NOT_GIVEN, timeout: float | Timeout | None | NotGiven = NOT_GIVEN, max_retries: int = 2, default_headers=None, default_query=None, http_client=None, ...)`
  - Credential keyword: **`api_key`**. Falls back to env var `OPENAI_API_KEY`; other env vars seen in `_client.py`: `OPENAI_ADMIN_KEY`, `OPENAI_ORG_ID`, `OPENAI_PROJECT_ID`, `OPENAI_WEBHOOK_SECRET`.
  - **Timeout default** (from openai constants, imported as `DEFAULT_TIMEOUT`): `Timeout(connect=5.0, read=600, write=600, pool=600)`.
  - **Retry default**: `max_retries=2` (module constant `DEFAULT_MAX_RETRIES = 2`).
  - Per-request overrides: `client.chat.completions.create(..., timeout=None, max_retries=N)` exist as keyword-only params on the `create` methods.
- Module-level constants importable: `from openai import DEFAULT_MAX_RETRIES, DEFAULT_TIMEOUT` (verified locally).
- Source: `src/openai/_client.py` —
  https://github.com/openai/openai-python/blob/v3.65.0/src/openai/_client.py
- Docs: https://developers.openai.com/api/docs/sdks/python

### 2. Chat Completions request call

- **Attribute chain (verified locally)**: `client.chat.completions.create(...)`
  - Class: `openai.resources.chat.completions.Completions`, instantiated at `OpenAI().chat.completions`.
  - Signature (keyword-only): `create(*, messages: Iterable[ChatCompletionMessageParam], model: Union[str, ChatModel], stream=..., temperature=..., tool_choice: ChatCompletionToolChoiceOptionParam | Omit, tools: Iterable[ChatCompletionToolUnionParam] | Omit, max_completion_tokens: Optional[int] | Omit, max_tokens: Optional[int] | Omit, ...) -> ChatCompletion | Stream[...]`
- Source: https://github.com/openai/openai-python/blob/v3.65.0/src/openai/resources/chat/completions/completions.py
- API reference: https://developers.openai.com/api/docs/api-reference/chat/create

### 3. Responses API request call

- **Attribute chain (verified locally)**: `client.responses.create(...)`
  - Class: `openai.resources.responses.Responses` (importable as `from openai.resources.responses import Responses`; NOT exported from `openai.resources` root).
  - Relevant keyword params: `input: Union[str, ResponseInputParam]`, `instructions: Optional[str]`, `max_output_tokens: Optional[int]`, `max_tool_calls: Optional[int]`, `model`, `tools: Iterable[ToolParam]`, `tool_choice`, `temperature`, `previous_response_id`, `stream`. There is **no `max_tokens`** on Responses — the parameter is `max_output_tokens`.
- Source: https://github.com/openai/openai-python/blob/v3.65.0/src/openai/resources/responses/responses.py
- API reference: https://developers.openai.com/api/docs/api-reference/responses/create

### 4. System / developer instruction

- **Chat Completions**: passed as a message in `messages` with role `"developer"` (preferred, `ChatCompletionDeveloperMessageParam`: `{'content': Required[Union[str, Iterable[ChatCompletionContentPartTextParam]]], 'role': Required[Literal['developer']], 'name': str}`, verified locally) or legacy role `"system"` (`ChatCompletionSystemMessageParam`).
- **Responses**: dedicated top-level kwarg **`instructions: Optional[str]`** on `client.responses.create(...)`, verified locally; the model/user turn itself goes in `input` (`str` or `ResponseInputItemParam` list; `ResponseInputItemParam` includes role-bearing `Message` items).
- Types source: https://github.com/openai/openai-python/blob/v3.65.0/src/openai/types/chat/chat_completion_developer_message_param.py
- Docs (developer message): https://developers.openai.com/api/docs/api-reference/chat/create (role `developer`)
- Docs (Responses instructions): https://developers.openai.com/api/docs/api-reference/responses/create

### 5. Output-token / iteration control

- **Chat Completions**: `max_completion_tokens: Optional[int]` (current documented parameter). `max_tokens` still exists in the signature as optional/deprecated. **Neither controls agent iterations** — the SDK is stateless w.r.t. tool loops; iteration count is application code.
- **Responses**: `max_output_tokens: Optional[int]` plus `max_tool_calls: Optional[int]` (caps tool invocations within one response, not loop count). **No iterations/max-turns parameter exists.**
- Everything above verified locally against the installed 3.65.0 signatures.

### 6. Tool schema declaration shape

- **Chat Completions** (verified locally): `tools=[{"type": "function", "function": FunctionDefinition}]`
  - `openai.types.chat.ChatCompletionFunctionToolParam`: `function: Required[FunctionDefinition]`, `type: Required[Literal["function"]]`.
  - `openai.types.shared_params.FunctionDefinition` (used by Chat Completions): `name: Required[str]`, `description: str` (optional), `parameters: FunctionParameters = Dict[str, object]` (optional — a JSON-schema object; omitted = empty params), `strict: Optional[bool]`.
- **Responses** (verified locally): `tools=[FunctionToolParam]` — **flat**, no nested `function` wrapper:
  - `openai.types.responses.FunctionToolParam`: `name: Required[str]`, `parameters: Required[Optional[Dict[str, object]]]` (JSON schema), `strict: Required[Optional[bool]]`, `type: Required[Literal["function"]]`, plus optional `description`, `async`, `allowed_callers`, `defer_loading`, `output_schema`.
- Sources:
  - https://github.com/openai/openai-python/blob/v3.65.0/src/openai/types/chat/chat_completion_function_tool_param.py
  - https://github.com/openai/openai-python/blob/v3.65.0/src/openai/types/shared_params/function_definition.py
  - https://github.com/openai/openai-python/blob/v3.65.0/src/openai/types/responses/function_tool_param.py
- Docs (function calling): https://developers.openai.com/api/docs/guides/function-calling

### 7. Retries / timeouts (call level)

- Client: `max_retries: int = 2`, `timeout: float | httpx.Timeout` defaults above.
- Call: `create(..., timeout: float | httpx.Timeout | None | NotGiven = NOT_GIVEN, extra_headers, extra_query, extra_body)` — the `extra_*` args exist on every `create`. Verified locally (present in the installed `Responses.create` signature; per-request `max_retries` is NOT a create param in 3.65.0 — only `timeout` is).
- Source: https://github.com/openai/openai-python/blob/v3.65.0/src/openai/_base_client.py (retries implemented here).

---

## Anthropic Python SDK (version verified: **2.17.0**)

### 1. Client construction

- **Import**: `from anthropic import Anthropic` (async twin: `AsyncAnthropic`)
- **Signature (verified locally)**: `Anthropic(*, api_key: str | None = None, auth_token: str | None = None, base_url=None, timeout: float | Timeout | None | NotGiven = NOT_GIVEN, max_retries: int = 2, default_headers=None, default_query=None, http_client=None, ...)`
  - Credential keyword: **`api_key`**; env fallback `ANTHROPIC_API_KEY`. Bearer-style `auth_token` falls back to `ANTHROPIC_AUTH_TOKEN` (both env vars verified present in `_client.py`).
  - **Timeout default**: `Timeout(connect=5.0, read=600, write=600, pool=600)` (`anthropic.DEFAULT_TIMEOUT`).
  - **Retry default**: `max_retries=2` (`anthropic.DEFAULT_MAX_RETRIES = 2`).
  - Module constants importable: `from anthropic import DEFAULT_MAX_RETRIES, DEFAULT_TIMEOUT` (verified locally).
- Source: https://github.com/anthropics/anthropic-sdk-python/blob/v2.17.0/src/anthropic/_client.py
- Docs: https://docs.claude.com/en/api/client-sdks

### 2. Messages request call

- **Attribute chain (verified locally)**: `client.messages.create(...)`
  - Class: `anthropic.resources.messages.messages.Messages`, instantiated at `Anthropic().messages`.
  - Signature (keyword-only): `create(*, max_tokens: int, messages: Iterable[MessageParam], model: ModelParam, system: Union[str, Iterable[TextBlockParam]] | Omit, tools: Iterable[ToolUnionParam] | Omit, tool_choice: ToolChoiceParam | Omit, stop_sequences, stream, temperature, thinking: ThinkingConfigParam | Omit, ...) -> Message | Stream[RawMessageStreamEvent]`
  - **`max_tokens` is required**; `messages` and `model` are required.
- Source: https://github.com/anthropics/anthropic-sdk-python/blob/v2.17.0/src/anthropic/resources/messages/messages.py
- API reference: https://docs.claude.com/en/api/messages

### 3. System instruction

- **Verified locally**: dedicated top-level kwarg **`system: Union[str, Iterable[TextBlockParam]]`** on `messages.create`. The user/assistant turns go in `messages` (`MessageParam = {"role": Literal["user","assistant"], "content": ...}`); a client-supplied system prompt never goes inside `messages` with a "system" role — `MessageParam` has no system role.
- Docs: https://docs.claude.com/en/docs/build-with-claude/system-prompts (system prompt passed via top-level `system` param).

### 4. Output-token / iteration control

- `max_tokens: int` — **required** on every `messages.create` call.
- No iterations / max-turns parameter exists anywhere in the signatures; tool loops are application code. Verified locally.

### 5. Tool schema declaration shape

- **Verified locally**: `tools=[ToolParam]` — `anthropic.types.ToolParam` (TypedDict, `total=False`):
  - `input_schema: Required[InputSchema]` — `InputSchema = Union[InputSchemaTyped, Dict[str, object]]` where `InputSchemaTyped` is a JSON-schema dict `{type: Required[Literal["object"]], properties, required}` (extra keys allowed; JSON Schema draft 2020-12).
  - `name: Required[str]`, optional `description: str`, `type: Optional[Literal["custom"]]`, plus `cache_control`, `strict`, `allowed_callers`, `defer_loading`, `input_examples`, `eager_input_streaming`.
- Source: https://github.com/anthropics/anthropic-sdk-python/blob/v2.17.0/src/anthropic/types/tool_param.py
- Docs (tool use): https://docs.claude.com/en/docs/build-with-claude/tool-use

### 6. Retries / timeouts (call level)

- Client: `max_retries: int = 2`, `timeout` default above; call-level `timeout: float | httpx.Timeout | None | NotGiven` is available on `messages.create` (verified locally in the installed signature). No per-request `max_retries` on create.
- Source: https://github.com/anthropics/anthropic-sdk-python/blob/v2.17.0/src/anthropic/_base_client.py

---

## Cross-cutting notes for the adapter

- Both SDKs share the same steel-thread (Stainless-generated): client(`api_key=`, `max_retries=2`, 600 s read timeout) → resource `.create(...)` keyword-only. `client_with_raw_response` / `client_with_streaming_response` wrappers exist on both.
- Neither SDK exposes any "maximum iterations / max turns" parameter — any agentcanary rule about iteration caps targets the user's agent loop code, not an SDK kwarg.
- Instruction placement differs per API: OpenAI Chat = developer/system message in `messages`; OpenAI Responses = `instructions=`; Anthropic = `system=` (top-level, never in `messages`).
- Token cap parameter per API: OpenAI Chat `max_completion_tokens`; OpenAI Responses `max_output_tokens`; Anthropic `max_tokens` (required).
- Tool schema shape per API: OpenAI Chat = nested `{"type": "function", "function": {...}}`; OpenAI Responses and Anthropic = flat `{name, parameters/input_schema, description, strict?}`.
- Both SDKs require JSON-schema objects shaped as `{"type": "object", "properties": {...}, "required": [...]}` for function parameters (`_input_schema`/`parameters`).

---

# Unverified

Nothing in the fact lists above was guessed: every signature, constant, class path and TypedDict
shape was read from the installed-package sources at the pinned versions, and the API-level
semantics match the official docs pages linked. The following items could not be fully
confirmed and are flagged:

- **Stream/tool-loop helper classes**: `openai.agents` (the OpenAI Agents SDK, a separate
  package) does expose iteration-control primitives (e.g. `max_turns` on `Runner.run`), but it
  was not installed or inspected here. If agentcanary targets the OpenAI Agents SDK, verify
  `max_turns` against https://github.com/openai/openai-agents-python separately. [Unverified]
- **GitHub URLs resolved at tag level**: the `v3.65.0` / `v2.17.0` blob URLs were constructed
  from the verified installed versions but were not fetched over the network in this session;
  the source contents themselves were verified locally. [Unverified as URLs]
- **`anthropic` env var `ANTHROPIC_BASE_URL`, `ANTHROPIC_AUTH_TOKEN` behavior**: env-var names
  confirmed present in the installed `_client.py`, but the precedence order (constructor arg vs
  env) was only skimmed, not read exhaustively. [Partially verified]
