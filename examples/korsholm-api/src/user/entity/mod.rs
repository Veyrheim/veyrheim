//! ORM entity for the `users` table (stores `password_hash`, excluded from API responses).

use chrono::{DateTime, Utc};
use sea_orm::entity::prelude::*;

/// Database row model for [`super::User`].
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "users")]
pub struct Model {
    /// Time-ordered UUID v7 primary key.
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    /// Unique lowercase email address.
    #[sea_orm(unique)]
    pub email: String,
    /// Argon2id PHC password hash (persistence-only; never serialized to JSON-LD).
    pub password_hash: String,
    /// Display full name.
    pub full_name: String,
    /// Primary role (`ROLE_CUSTOMER` or `ROLE_ADMIN`).
    pub role: String,
    /// Active account flag.
    pub is_active: bool,
    /// UTC creation timestamp.
    pub created_at: DateTime<Utc>,
}

/// Relations for `users`.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
