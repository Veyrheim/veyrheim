# `veyrheim-macros`

[![crates.io](https://img.shields.io/crates/v/veyrheim-macros.svg)](https://crates.io/crates/veyrheim-macros)
[![docs.rs](https://docs.rs/veyrheim-macros/badge.svg)](https://docs.rs/veyrheim-macros)
![MSRV 1.94](https://img.shields.io/badge/MSRV-1.94%2B-orange.svg)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/Veyrheim/veyrheim/blob/main/LICENSE.md)

Procedural macros for [Veyrheim](https://veyrheim.dev): `#[derive(ApiResource)]`, `#[derive(ApiDto)]`, `#[provider(...)]`, and `#[processor(...)]`.

Most applications consume these macros through the [`veyrheim`](https://crates.io/crates/veyrheim) facade crate.

## Installation

```toml
[dependencies]
veyrheim-macros = "0.5"
```

## Macros provided

- `#[derive(ApiResource)]`: Parses `#[api(...)]` attributes on structs and unit-variant enums, checks operation provider/processor bindings and security expressions at compile time, and emits static `ResourceMetadata`, group-scoped DTOs, exhaustive `{Resource}Filterable` / `{Resource}Filters` types, `ValidateResource`, `ApiResource`, and `ResolveOperations`.
- `#[derive(ApiDto)]`: Emits compile-time OpenAPI 3.1 `DtoSchemaMetadata` and optional `garde` validation wiring for custom operation input and output DTOs.
- `#[provider(...)]` and `#[processor(...)]`: Generate the backing struct, `const fn new(...)`, and startup `from_registry` state injection directly from a trait `impl` block.

## Example

```rust,ignore
use veyrheim::{ApiDto, ApiError, ItemContext, ItemProvider};

#[derive(ApiDto, serde::Deserialize, garde::Validate)]
pub struct DiscountInput {
    /// Percentage discount to apply (1 to 90).
    #[api(example = "15")]
    #[garde(range(min = 1, max = 90))]
    pub percent: u8,
}

#[veyrheim::provider(db: DatabaseConnection)]
impl ItemProvider<Book> for BookItemProvider {
    async fn provide(&self, ctx: &ItemContext<Book>) -> Result<Option<Book>, ApiError> {
        // `&self.db` is injected from `App::state(db)` at startup.
        todo!()
    }
}
```

## Documentation and community

- [API documentation (`docs.rs/veyrheim-macros`)](https://docs.rs/veyrheim-macros)
- [Framework guides (`veyrheim.dev`)](https://veyrheim.dev)
- [ADR 0001: Core Architecture](https://github.com/Veyrheim/veyrheim/blob/main/docs/adr/0001-architecture.md)
- [ADR 0008: `ApiDto`, OpenAPI 3.1 Customization, and ORM Handlers](https://github.com/Veyrheim/veyrheim/blob/main/docs/adr/0008-apidto-openapi-and-orm-handlers.md)
- [Contributing guide](https://github.com/Veyrheim/.github/blob/main/CONTRIBUTING.md)
- [Security policy](https://github.com/Veyrheim/.github/blob/main/SECURITY.md)

## License

Licensed under the [MIT License](LICENSE.md).
