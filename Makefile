.DEFAULT_GOAL := help

CARGO ?= cargo
RUSTDOCFLAGS_STRICT := -D warnings
MSRV := 1.94.0
DEV_HOST ?= 127.0.0.1
DEV_PORT ?= 3000
DEV_URL := http://$(DEV_HOST):$(DEV_PORT)
PROD_LOG ?= bookstore=info,warn

.PHONY: help \
        dev dev-books run-bookstore open-docs open-redoc open-scalar open-books smoke-bookstore \
        build-bookstore run-bookstore-prod \
        test test-all test-no-default test-doc test-bookstore insta-review bench bench-quick \
        fmt fmt-check clippy check build msrv ci \
        doc doc-open docs-install docs-dev docs-build docs-check \
        clean

help: ## Show available make targets grouped by category
	@awk 'BEGIN {FS = ":.*##"; printf "\nUsage:\n  make \033[36m<target>\033[0m\n"} \
		/^##@/ { printf "\n\033[1m%s\033[0m\n", substr($$0, 5) } \
		/^[a-zA-Z0-9_-]+:.*?##/ { printf "  \033[36m%-20s\033[0m %s\n", $$1, $$2 } \
		END { printf "\n" }' $(MAKEFILE_LIST)

##@ Development (Bookstore)

dev: ## Start the seeded bookstore dev server and open the landing page in your browser
	@echo "Starting Bookstore dev server at $(DEV_URL)..."
	@echo "  Landing Page:  $(DEV_URL)/"
	@echo "  Entrypoint:    $(DEV_URL)/api"
	@echo "  Hydra Docs:    $(DEV_URL)/api/docs.jsonld"
	@echo "  Swagger UI:    $(DEV_URL)/api/docs"
	@echo "  ReDoc UI:      $(DEV_URL)/api/redoc"
	@echo "  Scalar UI:     $(DEV_URL)/api/scalar"
	@echo "  OpenAPI JSON:  $(DEV_URL)/api/docs.json"
	@echo "  Books JSON-LD: $(DEV_URL)/api/books"
	@( \
		for _ in $$(seq 1 120); do \
			if curl -sf "$(DEV_URL)/api/docs.json" >/dev/null 2>&1; then \
				if command -v open >/dev/null 2>&1; then \
					open "$(DEV_URL)/"; \
				elif command -v xdg-open >/dev/null 2>&1; then \
					xdg-open "$(DEV_URL)/"; \
				fi; \
				break; \
			fi; \
			sleep 0.5; \
		done \
	) & \
	WAITER_PID=$$!; \
	trap 'kill $$WAITER_PID 2>/dev/null || true' EXIT INT TERM; \
	BIND_ADDR="$(DEV_HOST):$(DEV_PORT)" $(CARGO) run -p bookstore

dev-books: ## Start the seeded bookstore dev server and open /api/books JSON-LD in your browser
	@echo "Starting Bookstore dev server at $(DEV_URL)..."
	@( \
		for _ in $$(seq 1 120); do \
			if curl -sf "$(DEV_URL)/api/docs.json" >/dev/null 2>&1; then \
				if command -v open >/dev/null 2>&1; then \
					open "$(DEV_URL)/api/books"; \
				elif command -v xdg-open >/dev/null 2>&1; then \
					xdg-open "$(DEV_URL)/api/books"; \
				fi; \
				break; \
			fi; \
			sleep 0.5; \
		done \
	) & \
	WAITER_PID=$$!; \
	trap 'kill $$WAITER_PID 2>/dev/null || true' EXIT INT TERM; \
	BIND_ADDR="$(DEV_HOST):$(DEV_PORT)" $(CARGO) run -p bookstore

run-bookstore: ## Run the seeded bookstore example server (no browser launch)
	BIND_ADDR="$(DEV_HOST):$(DEV_PORT)" $(CARGO) run -p bookstore

open-docs: ## Open Swagger UI for a running bookstore dev server
	@if command -v open >/dev/null 2>&1; then open "$(DEV_URL)/api/docs"; \
	elif command -v xdg-open >/dev/null 2>&1; then xdg-open "$(DEV_URL)/api/docs"; \
	else echo "Open $(DEV_URL)/api/docs in your browser"; fi

open-redoc: ## Open ReDoc UI for a running bookstore dev server
	@if command -v open >/dev/null 2>&1; then open "$(DEV_URL)/api/redoc"; \
	elif command -v xdg-open >/dev/null 2>&1; then xdg-open "$(DEV_URL)/api/redoc"; \
	else echo "Open $(DEV_URL)/api/redoc in your browser"; fi

open-scalar: ## Open Scalar UI for a running bookstore dev server
	@if command -v open >/dev/null 2>&1; then open "$(DEV_URL)/api/scalar"; \
	elif command -v xdg-open >/dev/null 2>&1; then xdg-open "$(DEV_URL)/api/scalar"; \
	else echo "Open $(DEV_URL)/api/scalar in your browser"; fi

open-books: ## Open /api/books JSON-LD for a running bookstore dev server
	@if command -v open >/dev/null 2>&1; then open "$(DEV_URL)/api/books"; \
	elif command -v xdg-open >/dev/null 2>&1; then xdg-open "$(DEV_URL)/api/books"; \
	else echo "Open $(DEV_URL)/api/books in your browser"; fi

smoke-bookstore: ## Start bookstore briefly on port 3101, verify / and /api/books, and print response
	@$(CARGO) build -p bookstore --quiet
	@BIND_ADDR="127.0.0.1:3101" ./target/debug/bookstore >/dev/null 2>&1 & \
	PID=$$!; \
	trap 'kill $$PID 2>/dev/null || true' EXIT; \
	for _ in $$(seq 1 40); do \
		if curl -sf "http://127.0.0.1:3101/api/docs.json" >/dev/null 2>&1; then break; fi; \
		sleep 0.25; \
	done; \
	curl -sf -H "Accept: application/ld+json" "http://127.0.0.1:3101/api/books" | python3 -m json.tool; \
	kill $$PID 2>/dev/null || true; \
	wait $$PID 2>/dev/null || true

##@ Production (Bookstore)

build-bookstore: ## Build optimized production release binary for bookstore
	$(CARGO) build -p bookstore --release
	@ls -lh target/release/bookstore

run-bookstore-prod: build-bookstore ## Run the release bookstore binary (RUST_LOG=$(PROD_LOG)) for prod performance
	@echo "Running Bookstore (release) at $(DEV_URL)..."
	RUST_LOG="$(PROD_LOG)" BIND_ADDR="$(DEV_HOST):$(DEV_PORT)" ./target/release/bookstore

##@ Testing

test: ## Run all tests across the workspace with all features
	$(CARGO) test --workspace --all-features

test-no-default: ## Run all tests with --no-default-features to verify feature gating
	$(CARGO) test --workspace --no-default-features

test-all: test test-no-default ## Run both --all-features and --no-default-features test suites

test-doc: ## Run all rustdoc examples
	$(CARGO) test --workspace --doc --all-features

test-bookstore: ## Run bookstore example integration tests
	$(CARGO) test -p bookstore --all-features

insta-review: ## Review pending insta snapshots interactively (requires cargo-insta)
	$(CARGO) insta review

bench: ## Run Criterion benchmarks comparing Veyrheim against a raw HTTP router
	$(CARGO) bench -p veyrheim-http --bench http_overhead --all-features

bench-quick: ## Run a fast Criterion benchmark pass comparing Veyrheim against a raw HTTP router
	$(CARGO) bench -p veyrheim-http --bench http_overhead --all-features -- --quick

##@ Quality & CI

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

msrv: ## Check workspace against MSRV toolchain (requires rustup toolchain $(MSRV))
	$(CARGO) +$(MSRV) check --workspace --all-targets --all-features

ci: fmt-check clippy test-all doc ## Run the full local CI verification suite

##@ Documentation

doc: ## Build workspace rustdoc with warnings denied
	RUSTDOCFLAGS="$(RUSTDOCFLAGS_STRICT)" $(CARGO) doc --workspace --all-features --no-deps

doc-open: ## Build and open workspace rustdoc in browser
	RUSTDOCFLAGS="$(RUSTDOCFLAGS_STRICT)" $(CARGO) doc --workspace --all-features --no-deps --open

docs-install: ## Install Fumadocs documentation site dependencies (pnpm)
	pnpm --dir docs/site install

docs-dev: ## Start the Fumadocs documentation dev server (http://localhost:3000)
	pnpm --dir docs/site dev

docs-build: ## Build the static Fumadocs documentation site into docs/site/out
	pnpm --dir docs/site run build

docs-check: ## Type-check and build the Fumadocs documentation site
	pnpm --dir docs/site run types:check
	pnpm --dir docs/site run build

##@ Maintenance

clean: ## Remove build artifacts and generated documentation output
	$(CARGO) clean
	rm -rf docs/site/.next docs/site/.source docs/site/out
