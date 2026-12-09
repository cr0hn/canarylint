# Per-rule precision and the default rule set (2026-12-09)

Measured after narrowing AGL706, AGL305 and AGL206 and treating `test.py` as test code.
Sets: the 65-app battery (`tests/eval/{real,holdout,probe}_real_projects.json`, `python3 scripts/eval_battery.py`)
and the sealed holdout4 (25 apps, `AGENTCANARY_SETS=holdout4_real_projects.json AGENTCANARY_BLIND=blind-agent-holdout4`).
Precision is true / (true + false); debatable findings are counted apart, as in the battery script.

New labels this round: the Task B verdicts of `blind-agent-analysis-2026-12-09.md` were copied into the
65-app JSON files (AGL418, AGL421, AGL308, AGL606 and the 12-finding AGL506 sample), and 10 more
findings were read and labelled (AGL418 x7, AGL703 x3). The 30 remaining AGL506 findings were read
and labelled afterwards (see the AGL506 note below).

## Criterion for the default set

Default = precision >= 80 % over both sets combined with at least 3 true findings, or zero false
with clear-cut semantics (a literal value or a declared policy). Everything else is preview.
Added condition: no unreviewed findings (kept AGL506 out until its 30 findings were read).

## Table (both sets combined)

| Rule | True | False | Debatable | Unreviewed | Precision | Lifecycle | Why |
|---|---|---|---|---|---|---|---|
| AGL418 | 21 | 2 | 19 | 0 | 91 % | default | >= 80 %, >= 3 true; many debatable (own state at fixed paths) |
| AGL703 | 7 | 0 | 0 | 0 | 100 % | default | >= 80 %, >= 3 true |
| AGL505 | 5 | 0 | 0 | 0 | 100 % | default | >= 80 %, >= 3 true |
| AGL421 | 2 | 0 | 3 | 0 | 100 % | default | zero false; literal `trust_remote_code=True` without revision |
| AGL501 | 1 | 0 | 0 | 0 | 100 % | default | zero false; limit explicitly set to `None` |
| AGL201 | 0 | 0 | 0 | 0 | n/a | default | zero false after the `test.py` fix (3 fake keys in e2e tests were false); literal key |
| AGL202, AGL204, AGL301, AGL303, AGL402, AGL403, AGL404, AGL503 | 0 | 0 | 0 | 0 | n/a | default (unchanged) | no finding on 90 apps; kept as they were, see note |
| AGL506 | 42 | 1 | 8 | 0 | 98 % | default | all 30 read; 28 true, 2 debatable (a labelling script, an example client); the one false is a credential-check client |
| AGL305 | 5 | 3 | 0 | 0 | 62 % | preview | below 80 % |
| AGL401 | 2 | 0 | 0 | 0 | 100 % | preview | fewer than 3 true; not a literal check |
| AGL408 | 2 | 0 | 0 | 0 | 100 % | preview | fewer than 3 true |
| AGL407 | 1 | 0 | 0 | 0 | 100 % | preview | fewer than 3 true |
| AGL604 | 2 | 2 | 0 | 0 | 50 % | preview | `BLOCK_NONE` in option lists |
| AGL606 | 1 | 1 | 0 | 0 | 50 % | preview | below 80 % |
| AGL502 | 1 | 2 | 0 | 0 | 33 % | preview | below 80 % |
| AGL308 | 0 | 2 | 1 | 0 | 0 % | preview | |
| AGL304, AGL306 | 0 | 1 each | 0 | 0 | 0 % | preview | |
| AGL705 | 0 | 0 | 1 | 0 | n/a | preview | |
| AGL706, AGL206 | 0 | 0 | 0 | 0 | n/a | preview | narrowed this round (were 0/16 and 0/4 on holdout4) |

Note on the old stable rules with no finding: AGL202/204/301/303/404 are taint or shape rules, not
literal checks, so the criterion alone would demote them. They were kept stable because they have
zero false on 90 apps and the CLI test suite uses them as its default-set fixtures; demoting them is
a separate decision for the owner (it needs ~30 CLI tests moved to `--preview`).

## Before and after this round

| Set | Before (all rules) | After (all rules) | After (default set) |
|---|---|---|---|
| holdout4 | 22/61 (36 %), default 1/4 | 22/30 (73 %) | 18/18 (100 %), 17 debatable (AGL506 promoted) |
| 65-app battery | not re-measured at 17f5ba7 | 70/77 (91 %) after AGL506 | 60/63 (95 %), 13 debatable (AGL506 promoted) |

Recall vs expected labels: holdout4 22/22, 65-app 42/47 (the azure-demo AGL305 silent `return {}` is
now missed on purpose). Recall vs blind reviewer labels stays low: 5/132 and 1/10 (high+medium).

## AGL506 review (this round)

The 30 unreviewed findings (65-app battery) were read in the cloned code and labelled: 28 true,
2 debatable, 0 false. Combined with the earlier labels (65 apps + holdout4): 42 true, 1 false,
8 debatable, 98 % (debatable apart), so AGL506 joined the default set. Pattern: almost every true
finding is `ChatOpenAI`/`chat.completions.create` built without `max_tokens`, in provider
factories; a timeout set alone does not clear it (the rule asks for both). Caveat: the true label
means "no output ceiling in the call", which many projects accept on purpose; the blind reviewers
labelled only 1 of these 42 locations, so the rule is high volume (30 findings on 65 apps).
Debatable: `openstoryline/scripts/omni_bgm_label.py` (script), `dbt-mcp/src/client/main.py` (example client).
