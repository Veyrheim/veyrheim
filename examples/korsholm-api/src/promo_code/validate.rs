//! Pure promotional discount evaluation and `POST /api/promo-codes/validate` processor.

use chrono::Utc;
use rust_decimal::Decimal;
use sea_orm::{ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter};
use serde::{Deserialize, Serialize};
use veyrheim::orm::OrmResultExt;
use veyrheim::{ApiDto, ApiError, ProcessContext, Processor, processor};

use super::{PromoCode, entity};

/// Request payload for `POST /api/promo-codes/validate`.
#[derive(Debug, Clone, Deserialize, garde::Validate, ApiDto)]
#[garde(allow_unvalidated)]
pub struct ValidatePromoInput {
    /// Promotional code entered by the customer (case-insensitive).
    #[api(example = "WELCOME15")]
    #[garde(length(min = 2, max = 40))]
    pub code: String,

    /// Current cart subtotal before discounts.
    #[api(example = "420.00")]
    #[garde(range(min = Decimal::ZERO, max = Decimal::from(1_000_000)))]
    pub subtotal: Decimal,
}

/// Validation result returned by `POST /api/promo-codes/validate`.
#[derive(Debug, Clone, Serialize, ApiDto)]
pub struct PromoValidationOutput {
    /// Normalized uppercase promo code.
    #[api(example = "WELCOME15")]
    pub code: String,

    /// Whether the promo code can be applied to the supplied subtotal.
    #[api(example = "true")]
    pub valid: bool,

    /// Computed discount amount rounded to 2 decimal places (`0.00` when invalid).
    #[api(example = "63.00")]
    pub discount_amount: Decimal,

    /// Customer-facing explanation or confirmation message.
    #[api(example = "15% off your first order over 100 EUR")]
    pub message: String,
}

/// Pure domain evaluator validating a promo code model against `subtotal` and computing the exact
/// discount amount rounded to 2 decimal places.
///
/// # Errors
///
/// Returns a customer-facing reason string when the promo code is inactive, expired, exhausted,
/// or below its minimum subtotal threshold.
pub fn evaluate_promo(model: &entity::Model, subtotal: Decimal) -> Result<Decimal, String> {
    if !model.is_active {
        return Err(format!("Promo code `{}` is no longer active.", model.code));
    }
    if let Some(exp) = model.expires_at
        && Utc::now() > exp
    {
        return Err(format!("Promo code `{}` has expired.", model.code));
    }
    if let Some(cap) = model.max_uses
        && model.used_count >= cap
    {
        return Err(format!(
            "Promo code `{}` has reached its redemption limit.",
            model.code
        ));
    }
    if subtotal < model.min_order_amount {
        return Err(format!(
            "Promo code `{}` requires a minimum order subtotal of {:.2}.",
            model.code, model.min_order_amount
        ));
    }

    let raw_discount = match model.discount_type.as_str() {
        "percentage" => (subtotal * model.discount_value / Decimal::from(100)).round_dp(2),
        "fixed" => model.discount_value.round_dp(2),
        other => {
            return Err(format!("Unsupported promo discount type `{other}`."));
        }
    };

    Ok(crate::cart::summary::money(
        raw_discount.min(subtotal).max(Decimal::ZERO),
    ))
}

/// Looks up a promo code case-insensitively and evaluates it against `subtotal`.
///
/// # Errors
///
/// Returns an [`ApiError`] if the database query fails.
pub async fn lookup_and_evaluate_promo<C: ConnectionTrait>(
    db: &C,
    raw_code: &str,
    subtotal: Decimal,
) -> Result<(Option<entity::Model>, Result<Decimal, String>), ApiError> {
    let normalized = raw_code.trim().to_ascii_uppercase();
    let Some(model) = entity::Entity::find()
        .filter(entity::Column::Code.eq(&normalized))
        .one(db)
        .await
        .into_api_error()?
    else {
        return Ok((
            None,
            Err(format!("Promo code `{normalized}` was not found.")),
        ));
    };

    let eval = evaluate_promo(&model, subtotal);
    Ok((Some(model), eval))
}

/// Validates a promo code against a cart subtotal without mutating usage counters.
#[processor(db: DatabaseConnection)]
impl Processor<PromoCode, ValidatePromoInput, PromoValidationOutput> for ValidatePromoProcessor {
    async fn process(
        &self,
        input: ValidatePromoInput,
        _ctx: &ProcessContext<PromoCode>,
    ) -> Result<Option<PromoValidationOutput>, ApiError> {
        let code = input.code.trim().to_ascii_uppercase();
        let (model_opt, outcome) =
            lookup_and_evaluate_promo(&self.db, &code, input.subtotal).await?;
        let output = match outcome {
            Ok(discount_amount) => PromoValidationOutput {
                code,
                valid: true,
                discount_amount,
                message: model_opt
                    .map_or_else(|| "Promo code applied.".to_owned(), |m| m.description),
            },
            Err(reason) => PromoValidationOutput {
                code,
                valid: false,
                discount_amount: crate::cart::summary::money(Decimal::ZERO),
                message: reason,
            },
        };
        Ok(Some(output))
    }
}
