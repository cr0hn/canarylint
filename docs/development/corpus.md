# Evaluation corpus

Real, publicly available Python projects pinned to exact commits, used as build
inputs for agentcanary's evaluation and fixtures. All clones live outside the
repository under `~/.cache/agentcanary-corpus/`. Nothing here is executed during
analysis; the code is read-only input.

Selection rules applied:

- License: every project has a permissive `LICENSE` (MIT unless noted). Projects
  that were considered and rejected are listed at the bottom.
- Size: 2,000–60,000 lines of Python (larger projects were rejected).
- Framework coverage: each project imports at least one supported framework,
  confirmed with `grep -rE` over `*.py` files (hit counts listed per project).
- Pinning: shallow clone of the default branch; commit recorded with
  `git rev-parse HEAD`. Re-verify any clone with
  `git -C <path> rev-parse HEAD`.

Counts were produced with:

```sh
# number of .py files
find <path> -name '*.py' | wc -l
# total lines in .py files
find <path> -name '*.py' -print0 | xargs -0 cat | wc -l
# framework import hits
grep -rE '^\s*(import anthropic|from anthropic)' <path> --include='*.py' | wc -l
```

Framework match patterns used for the grep counts:

| Framework | Grep pattern |
| --- | --- |
| Anthropic direct SDK | `^\s*(import anthropic\|from anthropic)` |
| OpenAI direct SDK | `^\s*(import openai\|from openai)` |
| OpenAI Agents SDK | `^\s*(from agents import\|import agents)` |
| Pydantic AI | `^\s*(import pydantic_ai\|from pydantic_ai)` |
| LangChain | `^\s*(import langchain…\|from langchain…)` (incl. `langchain_core`, `langchain_openai`, `langchain_google_genai`) |
| LangGraph | `^\s*(import langgraph\|from langgraph)` |
| CrewAI | `^\s*(import crewai\|from crewai)` |
| MCP Python SDK | `^\s*(import mcp\|from mcp)` |
| FastMCP | `^\s*(import fastmcp\|from fastmcp)` |

Projects are listed smallest to largest so the evaluator can pick the two
smallest first.

---

## Fetching

`python3 scripts/fetch_corpus.py tests/eval/holdout4_real_projects.json` clones a set at its pinned
commits into `~/.cache/agentcanary-corpus-holdout4` (same for `holdout3_real_projects.json` and
`probe_real_projects.json`). The five projects below are pinned in this file: `git clone <repository>`
and `git checkout <commit>` into the local path shown.

---

## 1. langchain-ai/chat-langchain

- Repository: https://github.com/langchain-ai/chat-langchain
- Commit: `d9d7f859db35516e2863ac591912c9d735b3d059`
- License: MIT — read from `chat-langchain/LICENSE` (`head -1 LICENSE` → "MIT License")
- Local path: `~/.cache/agentcanary-corpus/chat-langchain`
- `.py` files: 74 (`find . -name '*.py' | wc -l`)
- Lines in `.py` files: 14,030 (`find . -name '*.py' -print0 | xargs -0 cat | wc -l`)
- Framework imports (grep hit counts):
  - LangChain: 43 (`^\s*from langchain` excluding `langchain_core`/`langchain_google_genai`)
  - `langchain_core`: 61 (`^\s*(from langchain_core|import langchain_core)`)
  - `langchain_google_genai`: 3 (`^\s*(from langchain_google_genai|import langchain_google_genai)`)
  - LangGraph: 22 (`^\s*(import langgraph|from langgraph)`)
  - FastMCP: 1 (`^\s*(import fastmcp|from fastmcp)`, in `tests/unit/test_mcp_timeout.py`)
- What it is: LangChain's own RAG documentation-assistant app, a managed
  LangGraph deep agent deployed in production (not a tutorial).

## 2. openai/chatgpt-retrieval-plugin

- Repository: https://github.com/openai/chatgpt-retrieval-plugin
- Commit: `b28ddce58474441da332d4e15c6dd60ddaa953ab`
- License: MIT — read from `chatgpt-retrieval-plugin/LICENSE` (`head -1 LICENSE` → "MIT License")
- Local path: `~/.cache/agentcanary-corpus/chatgpt-retrieval-plugin`
- `.py` files: 51 (`find . -name '*.py' | wc -l`)
- Lines in `.py` files: 9,876 (`find . -name '*.py' -print0 | xargs -0 cat | wc -l`)
- Framework imports (grep hit counts):
  - OpenAI direct SDK: 2 (`^\s*(import openai|from openai)`; `services/openai.py`, one test)
- What it is: OpenAI's reference REST API service (FastAPI) that stores and
  searches documents for ChatGPT retrieval, built directly on the OpenAI SDK.

## 3. anthropics/anthropic-cookbook

- Repository: https://github.com/anthropics/anthropic-cookbook
- Commit: `8ad5de647d4f0f50c95d74aabc8aa20a3f70cdd3`
- License: MIT — read from `anthropic-cookbook/LICENSE` (`head -1 LICENSE` → "MIT License")
- Local path: `~/.cache/agentcanary-corpus/anthropic-cookbook`
- `.py` files: 123 (`find . -name '*.py' | wc -l`)
- Lines in `.py` files: 33,270 (`find . -name '*.py' -print0 | xargs -0 cat | wc -l`)
- Framework imports (grep hit counts):
  - Anthropic direct SDK: 18 (`^\s*(import anthropic|from anthropic)`)
    breakdown: 9× `from anthropic import Anthropic`, 7× `import anthropic`,
    1× `from anthropic.lib import …`, 1× `from anthropic import beta_tool`
- What it is: Anthropic's official cookbook of copy-pasteable Python examples
  for Claude (RAG, tool use, evaluation, agents).

## 4. Azure-Samples/azure-search-openai-demo

- Repository: https://github.com/Azure-Samples/azure-search-openai-demo
- Commit: `6ea003962ea1bd3569eaf0c7d78bc5a111da9219`
- License: MIT — read from `azure-demo/LICENSE` (`head -1 LICENSE` → "MIT License")
- Local path: `~/.cache/agentcanary-corpus/azure-demo`
- `.py` files: 115 (`find . -name '*.py' | wc -l`)
- Lines in `.py` files: 29,123 (`find . -name '*.py' -print0 | xargs -0 cat | wc -l`)
- Framework imports (grep hit counts):
  - OpenAI direct SDK: 32 (`^\s*(import openai|from openai)` across 19 files)
  - LangChain: 2 (`^\s*from langchain`, in `evals/generate_ground_truth.py`:
    `langchain_core.documents`, `langchain_openai`)
- What it is: Microsoft's production-grade "Chat with your data" reference
  application (FastAPI backend + React frontend over Azure AI Search), a
  third-party application rather than a SDK tutorial.

## 5. modelcontextprotocol/python-sdk

- Repository: https://github.com/modelcontextprotocol/python-sdk
- Commit: `77001c96f9507be0f4d009b83210a384a5e08bda`
- License: MIT — read from `python-sdk/LICENSE` (`head -1 LICENSE` → "MIT License")
- Local path: `~/.cache/agentcanary-corpus/python-sdk`
- `.py` files: 870 overall (149,868 lines; see breakdown below — only `src/`
  plus `examples/` are recommended for evaluation to stay in the size band)
- Lines in `.py` files: 149,868 (`find . -name '*.py' -print0 | xargs -0 cat | wc -l`)
  - breakdown by directory:
    - `src/`: 136 files, 38,775 lines (`find src -name '*.py' -print0 | xargs -0 cat | wc -l`)
    - `examples/`: 225 files, 12,050 lines (`find examples -name '*.py' -print0 | xargs -0 cat | wc -l`)
    - `tests/`: makes up the remainder; it exceeds the 60k-line band and is
      excluded from evaluation use
- Framework imports (grep hit counts):
  - MCP Python SDK: 2,387 overall (`^\s*(import mcp|from mcp)`;
    496 in `src/`, 1,126 in `tests/`, 414 in `examples/`)
  - OpenAI direct SDK: 1 (`^\s*(import openai|from openai)`, in `examples/mcpserver/memory.py`)
  - Pydantic AI: 1 (`^\s*(import pydantic_ai|from pydantic_ai)`, same file)
- What it is: the official MCP Python SDK plus its server/client examples;
  the canonical source of MCP agent code.

Note: `src/` alone (38,775 lines) or `src/` + `examples/` (50,825 lines)
fits the size band; the repo as a whole does not, which is why its breakdown
is given per directory.

---

## Projects considered and rejected

- **openai/openai-agents-python** (commit `a63c6112882b1c6d9bee9a74b057208d6dd10d92`):
  rejected — too large: 1,041 `.py` files, 500,262 lines (band: 2,000–60,000);
  the `examples/` tree alone is a good candidate for a future targeted fetch.
- **pydantic/pydantic-ai** (commit `ba7d24e967df589123fbcdd696ae341addc197a9`):
  rejected — too large: 3,076 `.py` files, 1,570,445 lines; license is fine
  (MIT), only the size rule excluded it.
- **crewAIInc/crewAI** (commit `4a8b2e56c9d81348f1cfc2eea899eb3e6c079946`):
  rejected — too large: 1,576 `.py` files, 562,795 lines.
- **jlowin/fastmcp** (commit `8202f045cc455278eafc4cb5b7327ae0f939f0de`):
  rejected — too large: 1,195 `.py` files, 352,406 lines; license is fine
  (Apache-2.0).
- **crewAIInc/crewAI-examples** (commit `da94a91e691e1cf5b3151416bb15b5b62729bea8`):
  rejected — no LICENSE file in the repository root or anywhere in the tree.
- **openai/openai-cookbook** (commit `dfd760b4de0bd175b51ad05b9b5260c36dfea09c`):
  rejected — too large: 521 `.py` files, 98,678 lines (band: 2,000–60,000).
- **langchain-ai/rag-from-scratch** (commit `1fdb7d0e4f1d3e731c8397332452715512f1866`):
  rejected — no `.py` files (0 files, 0 lines) — the repo is notebooks-only.
- **langchain-ai/memory-agent** (commit `d825fc518761b53f62faf7605d205df22a380b24`):
  rejected — too small: 12 `.py` files, 321 lines, below the 2,000-line floor.
- **openai/swarm** (commit `6af0b4caf37dca4526dfd98e9fbd8ce36e7eeb22`):
  rejected — deprecated in favor of the OpenAI Agents SDK; superseded by the
  SDK's own examples.
