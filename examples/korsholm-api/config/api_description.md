# Korsholm Atelier Commerce API

Production JSON-LD / Hydra REST API powering the **Korsholm Atelier** ready-to-wear clothing storefront, customer accounts, shopping bag, promotional campaigns, order fulfillment, and warehouse inventory.

## Quickstart for integrators

1. **Authenticate** via `POST /api/auth/login` or `POST /api/auth/register` to obtain a signed JWT bearer token.
2. Click **Authorize** above and paste the token (`Bearer` prefix is added automatically).
3. **Browse the catalog** using `GET /api/products`, `GET /api/categories`, `GET /api/collections`, and `GET /api/products/{product_id}/variants`.
4. **Shop & Checkout**: add SKUs via `POST /api/cart-items`, inspect live totals via `GET /api/cart`, validate a discount via `POST /api/promo-codes/validate`, and place an order atomically via `POST /api/carts/{id}/checkout`.

## Media types & hypermedia

- Standard requests & responses use `application/ld+json` (JSON-LD 1.1 with Hydra collections, pagination views, and IRI templates).
- Partial updates (`PATCH`) use `application/merge-patch+json` (RFC 7396).
- Validation failures return `422 Unprocessable Entity` with a `ConstraintViolation` payload listing each `propertyPath` and `message`.

## Sandbox & local testing

See the project `README.md` for seeded local development credentials and sample promotional codes.
