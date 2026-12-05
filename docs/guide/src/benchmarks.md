# Performance & Axum Baseline Benchmarks

Veyrheim generates static resource metadata, typed DTOs, and handler pipelines at compile time so
runtime request overhead remains close to hand-written Axum handlers.

## Running the Benchmark Suite

The workspace includes a Criterion benchmark suite in
`crates/veyrheim-axum/benches/vs_raw_axum.rs` comparing a full Veyrheim `App` against a hand-written
raw `axum::Router` serving identical JSON-LD / Hydra payloads from an in-memory store (isolating
framework overhead from SQL or network latency):

```bash
# Full Criterion statistical benchmark run
make bench

# Quick pass (~5 seconds)
make bench-quick
```

## Workloads Measured

1. **`get_item`** (`GET /items/{id}`) — single JSON-LD item envelope.
   - `raw_axum`: `Path<Uuid>` extraction + manual JSON-LD object serialization.
   - `veyrheim_jsonld`: full RFC 9110 `Accept` content negotiation, security/hook checks,
     `ItemProvider` dispatch, typed `ReadDto` + JSON-LD envelope serialization, and Hydra `Link`
     header injection.
2. **`get_collection_30`** (`GET /items?page=1&itemsPerPage=30`) — paginated `hydra:Collection` of
   30 items.
   - `raw_axum`: manual JSON-LD collection construction.
   - `veyrheim_hydra_collection`: query string parsing, filter/order/pagination extraction,
     `CollectionProvider` dispatch, 30-item JSON-LD normalization, and `hydra:view` + `hydra:search`
     generation.
3. **`post_create`** (`POST /items`) — JSON-LD resource creation (`201 Created`).
   - `raw_axum`: `Json<RawCreateInput>` deserialization + manual `201` JSON-LD response.
   - `veyrheim_validated_jsonld`: `Content-Type: application/ld+json` validation, typed `WriteDto`
     deserialization, `garde` validation, `Processor` dispatch, `Location` / `Content-Location` /
     Hydra `Link` headers, and JSON-LD serialization.

## Reference Measurements

Measured with `make bench-quick` (`rustc 1.100.1`, release/bench profile, Apple Silicon):

| Benchmark | Raw Axum | Veyrheim | Delta |
| --- | --- | --- | --- |
| `get_item` (`GET /items/{id}`) | `1.26 µs` | `1.90 µs` | `+0.64 µs` |
| `get_collection_30` (`GET /items?page=1&itemsPerPage=30`) | `22.05 µs` | `21.72 µs` | `-0.33 µs` |
| `post_create` (`POST /items` + `garde` validation) | `2.42 µs` | `3.08 µs` | `+0.66 µs` |

Takeaways:

- Single-item reads and validated writes add **under 1 microsecond** of framework overhead over raw
  Axum while delivering strict content negotiation, `garde` validation, Hydra `Link` headers,
  lifecycle/security pipelines, and RFC 9457 Hydra errors.
- On 30-item collections, Veyrheim's typed DTO serialization matches or slightly outperforms
  hand-written `serde_json::json!` map construction even while emitting full `hydra:view` and
  `hydra:search` metadata.
- For production deployments of the reference bookstore example, use `make build-bookstore` and
  `make run-bookstore-prod` (optimized with thin LTO, single codegen unit, symbol stripping, and
  `RUST_LOG=bookstore=info,warn`).
