# Contributing

Issues and pull requests are welcome. There is no CI: run the checks below before you open a PR.

## Build and test

```
cargo build --release
make check        # cargo fmt --check, clippy -D warnings, cargo test --workspace --locked
```

The toolchain is pinned in `rust-toolchain.toml`. Python wheels: `scripts/build_wheels.sh` (needs `maturin`).

## Rules

- A rule is Rust code in `crates/agentcanary-rules`; its metadata is what `agentcanary rules` prints.
- Every rule needs positive and negative cases under `tests/eval/cases/<RULE>/`, listed in
  `tests/eval/expected.json`. `cargo test` checks them.
- The per-rule documentation pages are generated: build the release binary, then run
  `python3 scripts/rules_reference.py` (writes `docs/rules/`). Do not edit those pages by hand.
- The site: `make docs` (needs `uv`). `docs/index.md` and `docs/getting-started.md` are generated
  from `README.md` by `scripts/site_pages.py`.

## Measuring

`docs/development/evaluation-protocol.md` explains how accuracy is measured and `docs/development/corpus.md`
how to fetch the projects it uses. Do not tune a rule on a sealed holdout set.

## Style

Conventional commits (`feat:`, `fix:`, `docs:`). Clippy is `-D warnings`; no `unsafe`.
