# support-bot (OpenAI Agents SDK)

A customer support agent with two tools: look up a customer's orders and spawn
a specialist agent. Framework pinned in `pyproject.toml`: `openai-agents==0.2.8`.

## Bad practices in `app.py`

- AGL202: the provider key is interpolated into the agent `instructions`, so it
  is sent to the model and can be extracted by prompt injection.
- AGL301 and AGL417: `spawn_specialist` builds a new `Agent` from the `name` and
  `instructions` the model chose, with no approval and no cap on how many. The
  instruction flow is reported as AGL301 (stable), the sub-agent creation as
  AGL417 (preview).
- AGL501: `Runner.run_sync(..., max_turns=None)` removes the turn limit.

`fixed/app.py` keeps instructions static, hands over to a fixed billing
specialist and sets `max_turns=6`.

```
$ agentcanary check examples/support-bot
examples/support-bot/app.py:19:14: AGL301 [high/high, stable] External content promoted to privileged instructions
examples/support-bot/app.py:23:17: AGL202 [critical/high, stable] Sensitive data in model requests
examples/support-bot/app.py:32:14: AGL501 [medium/high, stable] Agent execution limit explicitly disabled
scanned 2 files (0 with errors), 3 findings

$ agentcanary check examples/support-bot/fixed
scanned 1 files (0 with errors), 0 findings
```

With `--preview` the scan adds AGL417 at `app.py:19:14` (the sub-agent built from model-chosen values); the fixed version stays clean.
