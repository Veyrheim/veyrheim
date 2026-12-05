.DEFAULT_GOAL := help

CARGO ?= cargo
RUSTDOCFLAGS_STRICT := -D warnings
DEV_HOST ?= 127.0.0.1
DEV_PORT ?= 3000
TEST_POSTGRES_URL ?= postgres://veyrheim:veyrheim@127.0.0.1:54329/veyrheim
TEST_MYSQL_URL ?= mysql://root:veyrheim@127.0.0.1:33069/veyrheim

.PHONY: help \
        dev cli install-cli db-up db-down \
        fmt lint test test-db bench ci \
        release-check release clean

help: ## Show available make targets grouped by category
	@awk 'BEGIN {FS = ":.*##"; printf "\nUsage:\n  make \033[36m<target>\033[0m\n"} \
		/^##@/ { printf "\n\033[1m%s\033[0m\n", substr($$0, 5) } \
		/^[a-zA-Z0-9_-]+:.*?##/ { printf "  \033[36m%-20s\033[0m %s\n", $$1, $$2 } \
		END { printf "\n" }' $(MAKEFILE_LIST)

##@ Development

dev: ## Run the seeded bookstore dev server with hot reload
	$(CARGO) run -q -p veyrheim-cli -- serve -p bookstore --host $(DEV_HOST) --port $(DEV_PORT) --open --open-path /

cli: ## Run the workspace veyrheim CLI (pass arguments via ARGS="...")
	$(CARGO) run -q -p veyrheim-cli -- $(ARGS)

install-cli: ## Install the local veyrheim binary into Cargo's bin directory
	$(CARGO) install --path crates/veyrheim-cli --locked

db-up: ## Start local PostgreSQL 17 and MySQL 8.4 test containers
	docker compose up -d --wait

db-down: ## Stop and remove local test database containers
	docker compose down -v

##@ Quality & Testing

fmt: ## Format all workspace Rust code
	$(CARGO) fmt --all

lint: ## Check formatting, Clippy (-D warnings), and strict rustdoc
	$(CARGO) fmt --all -- --check
	$(CARGO) clippy --workspace --all-targets --all-features -- -D warnings
	RUSTDOCFLAGS="$(RUSTDOCFLAGS_STRICT)" $(CARGO) doc --workspace --all-features --no-deps

test: ## Run workspace tests with --all-features and --no-default-features
	$(CARGO) test --workspace --all-features
	$(CARGO) test --workspace --no-default-features

test-db: ## Run workspace tests including ignored PostgreSQL and MySQL integration tests
	TEST_POSTGRES_URL="$(TEST_POSTGRES_URL)" TEST_MYSQL_URL="$(TEST_MYSQL_URL)" $(CARGO) test --workspace --all-features -- --include-ignored

bench: ## Run Criterion HTTP overhead benchmarks
	$(CARGO) bench -p veyrheim-http --bench http_overhead --all-features

ci: lint test ## Run the full local CI verification suite

##@ Release & Maintenance

release-check: ## Verify crate metadata, publish order, packaging, and workflow files
	./scripts/release.sh check

release: ## Cut a local release commit and annotated tag (TARGET=crates|cli VERSION=X.Y.Z [DRY_RUN=1])
	@if [ -z "$(TARGET)" ] || [ -z "$(VERSION)" ]; then \
		echo "Usage: make release TARGET=crates|cli VERSION=X.Y.Z [DRY_RUN=1]" >&2; \
		exit 1; \
	fi
	./scripts/release.sh $(TARGET) $(VERSION) $(if $(DRY_RUN),--dry-run,)

clean: ## Remove Cargo build artifacts
	$(CARGO) clean
