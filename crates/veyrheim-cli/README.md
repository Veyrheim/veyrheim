# `veyrheim-cli`

[![GitHub Releases](https://img.shields.io/github/v/release/Veyrheim/veyrheim?filter=cli-v*&label=cli%20release)](https://github.com/Veyrheim/veyrheim/releases)
![MSRV 1.94](https://img.shields.io/badge/MSRV-1.94%2B-orange.svg)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/Veyrheim/veyrheim/blob/main/LICENSE.md)

The 41-command developer console for [Veyrheim](https://veyrheim.dev): project creation, hot-reload dev server, interactive AST-aware code generators, route and security introspection, SQL-first migrations, schema diffing, and TypeScript client generation.

`veyrheim-cli` sets `publish = false` and ships as prebuilt binaries on GitHub Releases under `cli-vX.Y.Z` tags.

## Installation

Install the latest prebuilt binary on macOS or Linux:

```bash
curl -fsSL https://veyrheim.vercel.app/install.sh | sh
```

Or build from a local checkout:

```bash
make install-cli
```

## Command groups

- **General**: `list`, `about`, `doctor`, `completions`.
- **Lifecycle**: `new`, `serve`, `build`, `start`.
- **Inspection and debug**: `route:list`, `route:match`, `debug:resource`, `debug:security`, `debug:state`, `openapi:export`, `hydra:export`, `cache:purge`.
- **Make (code generation)**: `make:resource`, `make:entity`, `make:mapper`, `make:provider`, `make:processor`, `make:dto`, `make:voter`, `make:authenticator`, `make:hook`, `make:filter`, `make:test`, `make:seeder`, `make:migration`.
- **Database**: `db:create`, `db:drop`, `db:query`, `db:seed`, `db:schema:validate`.
- **Migrations**: `migrations:generate`, `migrations:diff`, `migrations:migrate`, `migrations:rollback`, `migrations:status`, `migrations:fresh`.
- **Codegen**: `generate:ts`.

Every colon-namespaced command supports kebab-case aliases and unambiguous colon-segment abbreviations (such as `r:l`, `ma:r`, and `db:s:v`).

## Quickstart

```bash
veyrheim new acme-api --db sqlite
cd acme-api
veyrheim make:resource Article --fields "title:String,views:i32,summary:Option<String>"
veyrheim migrations:diff
veyrheim migrations:migrate
veyrheim route:list
veyrheim serve --open
```

## Documentation and community

- [CLI and codegen guide (`veyrheim.dev`)](https://veyrheim.dev/docs/tooling/cli-and-codegen)
- [ADR 0007: CLI Console, `AppManifest` Introspection, and SQL Migrations](https://github.com/Veyrheim/veyrheim/blob/main/docs/adr/0007-cli-console-and-migrations.md)
- [Contributing guide](https://github.com/Veyrheim/.github/blob/main/CONTRIBUTING.md)
- [Security policy](https://github.com/Veyrheim/.github/blob/main/SECURITY.md)

## License

Licensed under the [MIT License](LICENSE.md).
