# Unrecognized SDK calls: recognition by evidence and coverage notes

This is a product decision taken during development. It applies to every
adapter and to the shared pipeline in `agentcanary-frameworks/src/lib.rs`.

## Problem

When the analyzer does not recognize the framework behind a call, the result
of that call has origin `Unknown`, so no flow rule reports anything. For the
user this is indistinguishable from "the code is safe".

## Decision

Recognition by method name is rejected. Marking every call named `create`, `run`,
`invoke`, `generate`, `complete` or `chat` as model output would report
`session.run(sql)`, `queue.create(...)`, `executor.run(...)` and similar calls
that have nothing to do with a model.

Instead, a call is treated as a model request when one of these holds:

| Evidence | Origin of the call result | Confidence |
| --- | --- | --- |
| A verified adapter recognizes the call | `ModelOutput` | per adapter |
| The call has a keyword argument `model` whose value is a string literal that looks like a model name | `ModelOutput` | `Low` |
| The call is made on an object constructed by a known AI SDK constructor (`OpenAI`, `AsyncOpenAI`, `Anthropic`) and no adapter recognized the call | `ModelOutput` | `Low` |

A string "looks like a model name" when it contains a dash or a colon and
starts with an ASCII letter, for example `gpt-4o-mini` or `claude-sonnet-4-5`.
A string with spaces or with no dash or colon does not count.

## Coverage notes

- A call with a keyword argument `model` that does not meet either evidence
  rule produces a `CoverageNote`: "call with a model argument was not
  recognized as a known framework request; its result is treated as unknown".
- An entity produced by the low-confidence rules above must carry
  `Confidence::Low`, and the flow rules must lower their confidence
  accordingly; they already do for weak origins.

## Not in scope

Guessing from the method name alone. No adapter may mark a call as a model
request only because of the name of the method.

## Acceptance

Tests in `agentcanary-frameworks` for: a `model="gpt-4o"` literal on an
unrecognized call yields a model invocation with low confidence and
`ModelOutput` origin; `session.run(sql)` with no model argument yields nothing;
`model="my model"` yields only a coverage note; a call on an `OpenAI()` client
yields `ModelOutput` with low confidence when no adapter recognized the call.
