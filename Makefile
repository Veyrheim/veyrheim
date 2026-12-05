.DEFAULT_GOAL := help

CARGO ?= cargo
RUSTDOCFLAGS_STRICT := -D warnings
MSRV := 1.94.0

.PHONY: help fmt fmt-check clippy check build test test-all test-no-default test-doc \
        test-bookstore doc doc-open book book-serve insta-review run-bookstore \
        msrv audit ci clean

help: ## Show available make targets
	@awk 'BEGIN {FS = ":.*##"; printf "\nUsage:\n  make \033[36m<target>\033[0m\n\nTargets:\n"} \
		/^[a-zA-Z0-9_-]+:.*?##/ { printf "  \033[36m%-18s\033[0m %s\n", $$1, $$2 }' $(MAKEFILE_LIST)

fmt: ## Format all workspace Rust code
	$(CARGO) fmt --all

fmt-check: ## Check workspace formatting without modifying files
	$(CARGO) fmt --all -- --check

clippy: ## Run Clippy with -D warnings across all targets and features
	$(CARGO) clippy --workspace --all-targets --all-features -- -D warnings

check: ## Type-check all workspace targets and features
	$(CARGO) check --workspace --all-targets --all-features

build: ## Build all workspace crates with all features
	$(CARGO) build --workspace --all-features

test: ## Run all tests across the workspace with all features
	$(CARGO) test --workspace --all-features

test-no-default: ## Run all tests with --no-default-features to verify feature gating
	$(CARGO) test --workspace --no-default-features

test-doc: ## Run all rustdoc examples
	$(CARGO) test --workspace --doc --all-features

test-bookstore: ## Run bookstore example integration tests
	$(CARGO) test -p bookstore --all-features

test-all: test test-no-default ## Run both --all-features and --no-default-features test suites

doc: ## Build workspace rustdoc with warnings denied
	RUSTDOCFLAGS="$(RUSTDOCFLAGS_STRICT)" $(CARGO) doc --workspace --all-features --no-deps

doc-open: ## Build and open workspace rustdoc in browser
	RUSTDOCFLAGS="$(RUSTDOCFLAGS_STRICT)" $(CARGO) doc --workspace --all-features --no-deps --open

book: ## Build the mdBook user guide (requires mdbook)
	mdbook build docs/guide

book-serve: ## Serve the mdBook user guide locally with live reload
	mdbook serve docs/guide --open

insta-review: ## Review pending insta snapshots interactively (requires cargo-insta)
	$(CARGO) insta review

run-bookstore: ## Run the bookstore example application
	$(CARGO) run -p bookstore

msrv: ## Check workspace against MSRV toolchain (requires rustup toolchain $(MSRV))
	$(CARGO) +$(MSRV) check --workspace --all-targets --all-features

ci: fmt-check clippy test-all doc ## Run the full local CI verification suite

clean: ## Remove build artifacts and generated mdBook output
	$(CARGO) clean
	rm -rf docs/guide/book
