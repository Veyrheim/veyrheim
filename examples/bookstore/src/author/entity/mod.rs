//! SeaORM entity for the `authors` table.

use sea_orm::entity::prelude::*;

/// Database row model for an author with a UUID v7 primary key.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "authors")]
pub struct Model {
    /// Time-ordered UUID v7 primary key.
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    /// Author full name.
    pub name: String,
    /// Optional biography.
    pub bio: Option<String>,
}

/// Relations for `authors`.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    /// One author has many books.
    #[sea_orm(has_many = "crate::book::entity::Entity")]
    Books,
}

impl Related<crate::book::entity::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Books.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
