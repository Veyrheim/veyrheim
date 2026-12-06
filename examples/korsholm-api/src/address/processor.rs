//! Create processor binding new [`Address`] rows to the authenticated caller.

use sea_orm::ActiveValue::Set;
use sea_orm::sea_query::Expr;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use uuid::Uuid;
use veyrheim::orm::OrmResultExt;
use veyrheim::{ApiError, ProcessContext, Processor, processor};

use crate::jwt_authenticator::require_user_id;

use super::mapper::to_address;
use super::{Address, entity};

/// Persists a new shipping address owned by the authenticated user and clears prior defaults when
/// `is_default = true`.
#[processor(db: DatabaseConnection)]
impl Processor<Address> for CreateAddressProcessor {
    async fn process(
        &self,
        addr: Address,
        ctx: &ProcessContext<Address>,
    ) -> Result<Option<Address>, ApiError> {
        let user_id = require_user_id(ctx.user())?;

        if addr.is_default {
            entity::Entity::update_many()
                .col_expr(entity::Column::IsDefault, Expr::value(false))
                .filter(entity::Column::UserId.eq(user_id))
                .exec(&self.db)
                .await
                .into_api_error()?;
        }

        let saved = entity::ActiveModel {
            id: Set(Uuid::now_v7()),
            user_id: Set(user_id),
            label: Set(addr.label),
            recipient_name: Set(addr.recipient_name),
            line1: Set(addr.line1),
            line2: Set(addr.line2),
            city: Set(addr.city),
            postal_code: Set(addr.postal_code),
            country_code: Set(addr.country_code.to_ascii_uppercase()),
            phone: Set(addr.phone),
            is_default: Set(addr.is_default),
        }
        .insert(&self.db)
        .await
        .into_api_error()?;

        Ok(Some(to_address(saved)))
    }
}
