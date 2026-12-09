# Evaluation protocol

This file fixes how agentcanary's accuracy is measured before any number is
reported. Numbers are only valid when produced by following this file.

## Part 1: labelled corpus (recall on supported patterns)

### Layout

- `tests/eval/cases/<rule>/<name>.py` — one small Python file, 5 to 15 lines,
  with a leading comment stating the rule it exercises.
- `tests/eval/expected.json` — one entry per case: `path`, `expect` (`finding` or
  `clean`), `rule`, and for `finding` cases the `line` the finding must point at.
- `tests/eval/README.md` — how the labels were assigned and by whom.

### Labelling rule

Labels are written by a person from the rule's definition in
`docs/development/rules-backlog.md`, by reading the case, before the scanner
is run on it. A label is never taken from what the scanner outputs. If the
person is unsure, the case is marked `ambiguous` and excluded from the counts.

### Required cases

At least one `finding` case and two `clean` cases per rule. For every rule
whose detection requires an origin that only an adapter can mark, one
additional `clean` case must use a shadowed import, so that a call to a name
that merely resembles the framework is not reported.

## Part 2: real projects (precision on real code)

The projects are those in `docs/development/corpus.md`.

1. Run the scanner on each project and save the full JSON report.
2. Take the first 50 findings in the report's deterministic order, and if the
   project has fewer, take all of them.
3. For each finding, read the code at the reported location and record one verdict:
   - `true-positive`: the described weakness exists in the code as written;
   - `false-positive`: the code is safe, or the control the rule looks for is
     present;
   - `ambiguous`: cannot be decided by reading the code.
4. A verdict is written before looking at other findings of the same rule.
5. Record the count of findings by rule, and the verdicts, in
   `docs/development/evaluation.md`.

A finding in a cookbook or demo project can be a true positive: the code is
unsafe as written even if it is illustrative. Record it as such and note
that the project is a demo.

## What is reported

- Recall on the labelled corpus: findings found / findings expected, per rule,
  with the list of missed cases.
- Precision on real projects: true positives / decided findings, with the
  ambiguous count stated separately.
- The size of both samples. These are measurements on small samples, not a
  claim about performance on arbitrary code.

## What must not be done

- No label copied from the scanner's own output.
- No finding counted as a true positive because "the rule is probably right".
- No case removed from the corpus after seeing a miss. A missed case is kept
  and reported; if the case was wrongly labelled, the correction is recorded
  with its reason.
