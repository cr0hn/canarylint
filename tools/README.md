# tools

Intermediate scripts and experiments that are not part of the product.

| Path | What it is |
| --- | --- |
| `score_competitors.py` | Scores competitor raw outputs (autonomyproof, bandit, semgrep, semgrep-python, agentic-radar) against the blind agent labels with the battery's matching (same path, line diff <= 3): recall high+medium and low, findings, on-target rate, recall by kind. `python3 tools/score_competitors.py --ours <eval_battery --json>`. |
