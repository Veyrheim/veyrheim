//! Custom typed DTO processor for `POST /books/{id}/discount` (`ROLE_ADMIN` only).

use rust_decimal::Decimal;
use sea_orm::ActiveValue::Set;
use sea_orm::{ActiveModelTrait, DatabaseConnection};
use serde::{Deserialize, Serialize};
use veyrheim::orm::OrmResultExt;
use veyrheim::{ApiError, ProcessContext, Processor, processor};

use crate::book::{Book, entity};

/// Typed input DTO for `POST /books/{id}/discount`.
#[derive(Debug, Deserialize)]
pub struct DiscountInput {
    /// Percentage discount between `1` and `90`.
    pub percent: u8,
}

/// Typed output DTO returned by `POST /books/{id}/discount`.
#[derive(Debug, Serialize)]
pub struct DiscountOutput {
    /// Canonical book IRI.
    pub book: String,
    /// Original retail price before discount.
    pub original_price: Decimal,
    /// Newly persisted discounted price.
    pub discounted_price: Decimal,
    /// Applied percentage discount.
    pub percent: u8,
}

/// Applies a percentage discount to an existing [`Book`] and persists the updated price.
#[processor(db: DatabaseConnection)]
impl Processor<Book, DiscountInput, DiscountOutput> for ApplyBookDiscountProcessor {
    async fn process(
        &self,
        input: DiscountInput,
        ctx: &ProcessContext<Book>,
    ) -> Result<Option<DiscountOutput>, ApiError> {
        if input.percent == 0 || input.percent > 90 {
            return Err(ApiError::bad_request(
                "Discount `percent` must be between 1 and 90.",
            ));
        }
        let prev = ctx
            .previous_data()
            .ok_or_else(|| ApiError::not_found("Book was not found."))?;

        let factor = Decimal::from(100 - u32::from(input.percent)) / Decimal::from(100);
        let new_price = (prev.price * factor).round_dp(2);

        entity::ActiveModel {
            id: Set(prev.id),
            price: Set(new_price),
            ..Default::default()
        }
        .update(&self.db)
        .await
        .into_api_error()?;

        Ok(Some(DiscountOutput {
            book: format!("/books/{}", prev.id),
            original_price: prev.price.normalize(),
            discounted_price: new_price.normalize(),
            percent: input.percent,
        }))
    }
}
