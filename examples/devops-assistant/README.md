# devops-assistant (LangGraph)

A ReAct agent for an operations team that checks and restarts services on the
deploy host. Pinned: `langchain==1.0.2`, `langchain-openai==1.0.1`,
`langgraph==1.0.1`.

## Bad practices in `assistant.py`

- AGL201: the OpenAI key is hardcoded in `ChatOpenAI(...)`.
- AGL205: `RedisChatMessageHistory("devops-chat", ...)` uses one constant
  session id, so every operator shares the same stored conversation.
- AGL418: `restart_service` and `service_status` run system commands as agent
  tools with no human approval.

`fixed/assistant.py` reads the key from the environment, derives the session id
from tenant and operator, and uses `HumanInTheLoopMiddleware` (`create_agent`)
so a person approves each tool call, with `recursion_limit` 25.

```
$ agentcanary check examples/devops-assistant
examples/devops-assistant/assistant.py:8:34: AGL201 [high/high, stable] Hardcoded provider credential
examples/devops-assistant/assistant.py:14:2: AGL418 [medium/medium, stable] Tool with a powerful capability and no human approval
examples/devops-assistant/assistant.py:21:2: AGL418 [medium/medium, stable] Tool with a powerful capability and no human approval
scanned 2 files (0 with errors), 3 findings

$ agentcanary check examples/devops-assistant/fixed
scanned 1 files (0 with errors), 0 findings
```

With `--preview` the scan adds AGL205 at `assistant.py:11:11` (shared chat memory) and AGL506 on both files (the `ChatOpenAI` model has no output-token ceiling or timeout; the fixed version does not address this preview rule).
