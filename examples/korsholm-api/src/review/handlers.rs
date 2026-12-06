//! Subresource provider and verified-purchase create processor for [`Review`].

use chrono::Utc;
use sea_orm::ActiveValue::Set;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use serde::Deserialize;
use uuid::Uuid;
use veyrheim::orm::{OrmQueryExt, OrmResultExt, ensure_iri_exists, paginate};
use veyrheim::{
    ApiDto, ApiError, CollectionContext, CollectionProvider, ConstraintViolation, Iri, Page,
    ProcessContext, Processor, processor, provider,
};

use crate::jwt_authenticator::require_user_id;
use crate::product::Product;
use crate::{order, order_item, product, product_variant, user};

use super::mapper::{review_column, to_review};
use super::{Review, ReviewProductReviewsUriVariables, entity};

/// Request payload for `POST /api/reviews`.
#[derive(Debug, Clone, Deserialize, garde::Validate, ApiDto)]
#[garde(allow_unvalidated)]
pub struct CreateReviewInput {
    /// IRI of the garment being reviewed.
    #[api(example = "/api/products/019501a0-0000-7000-8000-000000000010")]
    pub product: Iri<Product>,

    /// Star rating from 1 to 5.
    #[api(example = "5")]
    #[garde(range(min = 1, max = 5))]
    pub rating: i32,

    /// Fit guidance (`runs_small`, `true_to_size`, or `runs_large`).
    #[api(example = "true_to_size")]
    #[garde(length(min = 3, max = 32))]
    pub fit_feedback: String,

    /// Concise review headline.
    #[api(example = "Heavyweight wool, tailored drape")]
    #[garde(length(min = 1, max = 160))]
    pub title: String,

    /// Optional detailed review notes.
    #[api(example = "True to size across the shoulders with room for knitwear underneath.")]
    pub comment: Option<String>,
}

/// Lists reviews for a specific garment (`GET /api/products/{product_id}/reviews`).
#[provider(db: DatabaseConnection)]
impl CollectionProvider<Review, ReviewProductReviewsUriVariables> for ProductReviewsProvider {
    async fn provide(
        &self,
        ctx: &CollectionContext<Review, ReviewProductReviewsUriVariables>,
    ) -> Result<Page<Review>, ApiError> {
        let product_id = ctx.uri_variables().product_id;
        if product::entity::Entity::find_by_id(product_id)
            .one(&self.db)
            .await
            .into_api_error()?
            .is_none()
        {
            return Err(ApiError::not_found(format!(
                "Product `{product_id}` was not found."
            )));
        }

        let query = entity::Entity::find()
            .filter(entity::Column::ProductId.eq(product_id))
            .apply_filters(ctx.filters(), review_column)
            .apply_order(ctx.order(), review_column);
        paginate(query, ctx.pagination(), &self.db, to_review).await
    }
}

/// Creates a garment review bound to the authenticated caller and verifies purchase history.
#[processor(db: DatabaseConnection)]
impl Processor<Review, CreateReviewInput, Review> for CreateReviewProcessor {
    async fn process(
        &self,
        input: CreateReviewInput,
        ctx: &ProcessContext<Review>,
    ) -> Result<Option<Review>, ApiError> {
        if !matches!(
            input.fit_feedback.as_str(),
            "runs_small" | "true_to_size" | "runs_large"
        ) {
            return Err(ApiError::validation(vec![ConstraintViolation::new(
                "fit_feedback",
                "Expected one of `runs_small`, `true_to_size`, or `runs_large`.",
            )]));
        }

        let user_id = require_user_id(ctx.user())?;
        let product_model = ensure_iri_exists::<product::entity::Entity, Product, _>(
            &input.product,
            &self.db,
            "product",
        )
        .await?;
        let user_model = user::entity::Entity::find_by_id(user_id)
            .one(&self.db)
            .await
            .into_api_error()?
            .ok_or_else(|| ApiError::unauthorized("Authenticated user was not found."))?;

        let verified = has_purchased_product(&self.db, user_id, product_model.id).await?;

        let saved = entity::ActiveModel {
            id: Set(Uuid::now_v7()),
            product_id: Set(product_model.id),
            user_id: Set(user_id),
            author_name: Set(user_model.full_name),
            rating: Set(input.rating),
            fit_feedback: Set(input.fit_feedback),
            title: Set(input.title),
            comment: Set(input.comment),
            verified_purchase: Set(verified),
            created_at: Set(Utc::now()),
        }
        .insert(&self.db)
        .await
        .into_api_error()?;

        Ok(Some(to_review(saved)))
    }
}

async fn has_purchased_product(
    db: &DatabaseConnection,
    user_id: Uuid,
    product_id: Uuid,
) -> Result<bool, ApiError> {
    let variant_ids: Vec<Uuid> = product_variant::entity::Entity::find()
        .filter(product_variant::entity::Column::ProductId.eq(product_id))
        .all(db)
        .await
        .into_api_error()?
        .into_iter()
        .map(|v| v.id)
        .collect();
    if variant_ids.is_empty() {
        return Ok(false);
    }

    let order_ids: Vec<Uuid> = order::entity::Entity::find()
        .filter(order::entity::Column::UserId.eq(user_id))
        .filter(order::entity::Column::Status.ne("cancelled"))
        .all(db)
        .await
        .into_api_error()?
        .into_iter()
        .map(|o| o.id)
        .collect();
    if order_ids.is_empty() {
        return Ok(false);
    }

    let found = order_item::entity::Entity::find()
        .filter(order_item::entity::Column::OrderId.is_in(order_ids))
        .filter(order_item::entity::Column::VariantId.is_in(variant_ids))
        .one(db)
        .await
        .into_api_error()?;
    Ok(found.is_some())
}
