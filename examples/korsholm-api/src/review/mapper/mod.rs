//! Explicit mapping between ORM models/columns and [`Review`].

use chrono::Utc;
use sea_orm::ActiveValue::Set;
use uuid::Uuid;
use veyrheim::orm::{OrmMutableResource, OrmResource};
use veyrheim::{ApiError, Iri};

use super::{Review, ReviewFilterable, entity};

/// Maps an ORM [`entity::Model`] into a [`Review`] API resource.
pub fn to_review(model: entity::Model) -> Review {
    Review {
        id: model.id,
        product: Iri::from_id(model.product_id),
        user: Iri::from_id(model.user_id),
        author_name: model.author_name,
        rating: model.rating,
        fit_feedback: model.fit_feedback,
        title: model.title,
        comment: model.comment,
        verified_purchase: model.verified_purchase,
        created_at: model.created_at,
    }
}

/// Exhaustive compile-time mapping from [`ReviewFilterable`] to ORM columns.
pub const fn review_column(prop: ReviewFilterable) -> entity::Column {
    match prop {
        ReviewFilterable::Product => entity::Column::ProductId,
        ReviewFilterable::User => entity::Column::UserId,
        ReviewFilterable::Rating => entity::Column::Rating,
        ReviewFilterable::FitFeedback => entity::Column::FitFeedback,
        ReviewFilterable::Title => entity::Column::Title,
        ReviewFilterable::Comment => entity::Column::Comment,
        ReviewFilterable::VerifiedPurchase => entity::Column::VerifiedPurchase,
        ReviewFilterable::CreatedAt => entity::Column::CreatedAt,
    }
}

impl OrmResource for Review {
    type Entity = entity::Entity;
    type FilterColumn = entity::Column;

    fn column(prop: ReviewFilterable) -> entity::Column {
        review_column(prop)
    }

    fn from_model(model: entity::Model) -> Self {
        to_review(model)
    }
}

impl OrmMutableResource for Review {
    fn into_create_model(self) -> Result<entity::ActiveModel, ApiError> {
        Ok(entity::ActiveModel {
            id: Set(Uuid::now_v7()),
            product_id: Set(self.product.into_id()),
            user_id: Set(self.user.into_id()),
            author_name: Set(self.author_name),
            rating: Set(self.rating),
            fit_feedback: Set(self.fit_feedback),
            title: Set(self.title),
            comment: Set(self.comment),
            verified_purchase: Set(self.verified_purchase),
            created_at: Set(Utc::now()),
        })
    }

    fn into_update_model(self, id: Uuid) -> Result<entity::ActiveModel, ApiError> {
        Ok(entity::ActiveModel {
            id: Set(id),
            product_id: Set(self.product.into_id()),
            user_id: Set(self.user.into_id()),
            author_name: Set(self.author_name),
            rating: Set(self.rating),
            fit_feedback: Set(self.fit_feedback),
            title: Set(self.title),
            comment: Set(self.comment),
            verified_purchase: Set(self.verified_purchase),
            created_at: Set(self.created_at),
        })
    }
}
