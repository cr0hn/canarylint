# data-analyst (Pydantic AI)

An agent that answers business questions from a sales warehouse through tools.
Pinned: `pydantic-ai==0.7.2`.

## Bad practices in `analyst.py`

- AGL204: `connection_info` returns the provider key, so it becomes part of a
  tool result the model reads.
- AGL418: `drop_table` runs a destructive command with no approval.
- AGL413: `run_report` has `requires_approval=True`, but the agent's output type
  has no `DeferredToolRequests`, so the approval never reaches a person.
- AGL301: `refresh_playbook` assigns a fetched web page to `agent.instructions`.
- AGL501: `UsageLimits(request_limit=None)` removes the request limit.

`fixed/analyst.py` returns no secret, gates `drop_table` with
`requires_approval=True`, adds `DeferredToolRequests` to the output type, drops
the instruction refresh and sets `request_limit=20`.

```
$ agentcanary check examples/data-analyst
examples/data-analyst/analyst.py:29:12: AGL204 [high/high, stable] Sensitive data exposed in tool results
examples/data-analyst/analyst.py:32:2: AGL418 [medium/medium, stable] Tool with a powerful capability and no human approval
examples/data-analyst/analyst.py:46:5: AGL301 [high/high, stable] External content promoted to privileged instructions
examples/data-analyst/analyst.py:50:52: AGL501 [medium/high, stable] Agent execution limit explicitly disabled
scanned 2 files (0 with errors), 4 findings

$ agentcanary check examples/data-analyst/fixed
scanned 1 files (0 with errors), 0 findings
```

With `--preview` the scan adds AGL413 at `analyst.py:38:31` (the approval that reaches nobody); the fixed version stays clean.
