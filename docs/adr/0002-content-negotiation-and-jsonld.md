# ADR 0002: JSON-LD Content Negotiation, `application/json` Alias, and `@context` Strategy

- **Status:** Accepted (Phase 0)
- **Date:** 2026-12-05
- **Scope:** HTTP `Accept` and `Content-Type` negotiation rules, `application/json` compatibility behavior, and JSON-LD `@context` emission strategy.

---

## 1. Context

Veyrheim has a fixed scope decision: **JSON-LD + Hydra is the only format.** There is no plain JSON mode, no JSON:API, no HAL, and no multi-format serializer negotiation.

Two practical questions must be settled before Phase 1 implementation:

1. How strictly should Veyrheim handle `Accept: application/json` and `Content-Type: application/json` headers from clients (such as `curl` snippets, generic HTTP libraries, or Swagger UI defaults)?
2. How should `@context` be emitted across Phase 1 (MVP) and Phase 3 (full Hydra & `/contexts/{ShortName}`)?

---

## 2. Content Negotiation Rules

### 2.1 Responses (`Accept` Header)

- Every JSON-LD response sets `Content-Type: application/ld+json; charset=utf-8`.
- `Accept` parsing follows RFC 9110 media ranges and `q` quality weights:
  - Missing `Accept` header → accepted (`application/ld+json`).
  - `Accept` matching `application/ld+json`, `application/*`, or `*/*` with `q > 0` → accepted (`application/ld+json`).
  - Explicit exclusion (`application/ld+json;q=0` with no matching wildcard) or non-matching types (`text/html`, `application/xml`, `application/vnd.api+json`, etc.) → **`406 Not Acceptable`** (with a `hydra:Error` body).
- Exception: Documentation endpoints have their own fixed media types (`/docs` serves HTML for Swagger UI / ReDoc / Scalar; `/docs.json` serves `application/json` OpenAPI 3.1; `/docs.jsonld` serves `application/ld+json` Hydra `ApiDocumentation`).

### 2.2 Requests (`Content-Type` Header)

- **`POST` / `PUT`**: requires `Content-Type: application/ld+json` (media type parameters such as `; charset=utf-8` are permitted). Any other media type → **`415 Unsupported Media Type`**.
- **`PATCH`**: requires `Content-Type: application/merge-patch+json` (RFC 7396). Any other media type → **`415 Unsupported Media Type`**.
- **`GET` / `HEAD` / `DELETE`**: request body is not required; `Content-Type` is not enforced.

### 2.3 Open Question: `application/json` Compatibility Alias

Regardless of the choice below, **Veyrheim NEVER emits or expects plain non-JSON-LD payloads** — responses always carry `@context`, `@id`, `@type`, and `hydra:*` terms. The question is strictly whether `application/json` headers are treated as a media-type alias for JSON-LD.

| Option | Behavior | Pros | Cons |
| --- | --- | --- | --- |
| **A: Strict only** | `Accept: application/json` → `406`; `POST`/`PUT` `Content-Type: application/json` → `415`. No opt-in switch. | Purest spec compliance; zero client ambiguity. | Friction with generic tools, gateways, and HTTP clients that send `application/json` by default. |
| **B (Recommended): Strict by default, opt-in alias** | Default rejects `application/json` with `406`/`415`. Calling `App::new().allow_json_media_type_alias(true)` accepts `Accept: application/json` (still returning `Content-Type: application/ld+json; charset=utf-8`) and `Content-Type: application/json` on `POST`/`PUT` (`PATCH` still requires `application/merge-patch+json`). | Zero surprises for spec-strict deployments; painless escape hatch when integrating legacy clients or Swagger UI tooling. | One extra boolean config flag to document and test in both modes. |
| **C: Alias enabled by default** | Accepts `application/json` out of the box (still returning `application/ld+json`), with an opt-in strict mode. | Lowest friction for casual testing. | Violates the strict `406`/`415` default requirement out of the box. |

**Recommendation: Option B** — strict by default (matching the spec's `406`/`415` rules unconditionally unless opted in), with an explicit `.allow_json_media_type_alias(true)` toggle on `App`.

---

## 3. `@context` Generation Strategy

JSON-LD allows `@context` to be either an external IRI reference or an inline object:

1. **External reference (API Platform 4 default, target default from Phase 3 onward):**
   - Item and collection responses emit `"@context": "/contexts/Book"`.
   - `GET /contexts/{ShortName}` serves the generated JSON-LD context document containing `@vocab`, `hydra`, and per-property IRI mappings (e.g. `"title": "https://schema.org/name"`).
   - Minimizes response payload size and enables HTTP caching of context documents.
2. **Inline context (supported as an opt-in resource/app mode, and useful in Phase 1 MVP):**
   - Emits `"@context": { "@vocab": "...", "hydra": "http://www.w3.org/ns/hydra/core#", ... }` directly in each response.
   - Configurable via `App::new().jsonld_context_mode(ContextMode::External | ContextMode::Inline)` or per-resource attribute.

### Phase 1 → Phase 3 Progression

- In **Phase 1 (MVP)**, responses emit `"@context": "/contexts/{ShortName}"` (matching the final wire format immediately so Phase 1 snapshots do not churn in Phase 3) OR inline `@context` when configured, with `ContextMode` already modeled cleanly in `veyrheim-jsonld`.
- In **Phase 3**, `GET /contexts/{ShortName}`, `GET /` (Entrypoint), `GET /docs.jsonld` (`hydra:ApiDocumentation`), and the Hydra `Link` header are mounted automatically by `veyrheim-axum`.

---

## 4. Consequences

- All error responses (`406`, `415`, `400`, `404`, `422`, `500`) remain valid JSON-LD `hydra:Error` documents.
- Choosing Option B keeps strict compliance as the default while preventing friction for real-world client integrations.
