# Veyrheim Documentation Site

Framework documentation for **Veyrheim**, built with [Fumadocs](https://fumadocs.dev) (Next.js 16 + Fumadocs MDX + static export + local Orama search + `llms.txt`).

## Commands

From the repository root:

```bash
make docs-install   # pnpm --dir docs/site install
make docs-dev       # Start local dev server at http://localhost:3000
make docs-check     # Type-check and build static export into docs/site/out
```

## Content Layout

- `content/docs/index.mdx` & `quickstart.mdx` — Getting started
- `content/docs/guides/` — Data layer, Hydra/OpenAPI, security/hooks, Mercure/caching
- `content/docs/tooling/` — `veyrheim-test`, `veyrheim-cli`, Axum benchmarks
- `content/docs/architecture/` — Workspace overview, ADR index, API Platform parity matrix
