# research-crew (CrewAI)

A two-agent crew: a researcher that quantifies facts and a writer that turns
them into a brief. Pinned: `crewai==0.152.0`, `crewai-tools==0.58.0`.

## Bad practices in `crew.py`

AGL418 is a default rule; AGL406, AGL408 and AGL409 are preview rules.

- AGL418: `save_note` writes a file at any path the model chooses, and nobody
  approves the write.
- AGL406: `CodeInterpreterTool(unsafe_mode=True)` runs model-written code in the
  application process.
- AGL408: `FileWriterTool()` lets the model choose any path (crewai-tools below
  1.14 has no confinement).
- AGL409: `NL2SQLTool(..., allow_dml=True)` lets the model modify the database.

`fixed/crew.py` drops the code interpreter and both file writers (notes stay in
the task output) and uses a read-only database user.

```
$ agentcanary check examples/research-crew
examples/research-crew/crew.py:15:2: AGL418 [medium/medium, stable] Tool with a powerful capability and no human approval
scanned 2 files (0 with errors), 1 findings

$ agentcanary check examples/research-crew/fixed
scanned 1 files (0 with errors), 0 findings
```

With `--preview` the scan adds AGL406 (`crew.py:8:15`), AGL408 (`crew.py:10:16`) and AGL409 (`crew.py:12:12`); the fixed version stays clean.
