CARGO ?= cargo

.PHONY: docs help fmt fmt-check clippy test kani check

help: ## Show available commands
	@awk 'BEGIN {FS = ":.*##"} /^[a-zA-Z0-9_-]+:.*##/ {printf "%-12s %s\n", $$1, $$2}' $(MAKEFILE_LIST)

fmt: ## Format the workspace
	$(CARGO) fmt --all

fmt-check: ## Check formatting
	$(CARGO) fmt --all -- --check

clippy: ## Lint with warnings denied
	$(CARGO) clippy --workspace --all-targets -- -D warnings

test: ## Run the whole test suite
	$(CARGO) test --workspace --locked

kani: ## Run bounded Kani proofs (requires cargo-kani)
	$(CARGO) kani -p agentcanary-core

check: fmt-check clippy test ## Format check, clippy and tests

docs: ## Regenerate the rule pages and build the documentation site into site/ (needs target/release/agentcanary and uv)
	python3 scripts/rules_reference.py
	python3 scripts/site_pages.py
	uvx zensical build
