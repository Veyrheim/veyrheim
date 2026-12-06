//! Generator and DB-aware interactive wizard for `veyrheim make:entity`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::db::DbBackendKind;
use crate::makers::field_wizard::{infer_default_field_type, infer_relation_match};
use crate::makers::plan::FileEditPlan;
use crate::makers::updater::{add_entity_changes_to_source, parse_existing_struct_fields};
use crate::makers::{MakerOutput, format_maker_summary};
use crate::naming::{is_valid_rust_ident, pluralize, to_pascal_case, to_snake_case};
use crate::output::Table;
use crate::project_index::ProjectIndex;
use crate::prompt::{Prompter, SelectItem, TextPrompt};
use crate::scaffold_resource::{FieldSpec, GeneratedFile, write_generated_files};
use crate::theme::Theme;
use crate::wiring::{WireItem, apply_wiring_to_source};

/// Strongly-typed column kind for a `SeaORM` entity model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntityColumnKind {
    /// Variable-length string (`VARCHAR(N)` on Postgres/MySQL, `TEXT` on SQLite).
    String {
        /// Optional maximum character length (`Some(n)` emits `String(StringLen::N(n))`).
        length: Option<u32>,
    },
    /// Unlimited UTF-8 text (`#[sea_orm(column_type = "Text")]`).
    Text,
    /// Signed 16-bit integer (`i16`).
    SmallInt,
    /// Signed 32-bit integer (`i32`).
    Integer,
    /// Signed 64-bit integer (`i64`).
    BigInt,
    /// Unsigned 32-bit integer (`u32`, MySQL only).
    UnsignedInt,
    /// Unsigned 64-bit integer (`u64`, MySQL only).
    UnsignedBigInt,
    /// 64-bit IEEE floating-point number (`f64`).
    Float,
    /// Fixed-point exact decimal (`rust_decimal::Decimal`).
    Decimal {
        /// Total number of digits (`1..=65`).
        precision: u32,
        /// Number of digits after the decimal point (`0..=precision`).
        scale: u32,
    },
    /// Boolean flag (`bool`).
    Boolean,
    /// UTC timestamp (`chrono::DateTime<chrono::Utc>`).
    DateTime,
    /// Calendar date (`chrono::NaiveDate`).
    Date,
    /// Wall-clock time (`chrono::NaiveTime`).
    Time,
    /// Universally unique identifier (`uuid::Uuid`).
    Uuid,
    /// JSON document (`sea_orm::entity::prelude::Json`).
    Json,
    /// Binary JSON document (`JSONB`, Postgres only).
    JsonBinary,
    /// Array of UTF-8 strings (`Vec<String>`, Postgres only).
    Array,
    /// Binary large object (`Vec<u8>`).
    Blob,
    /// Custom user-supplied Rust type expression.
    Custom(String),
}

/// Column definition on a `SeaORM` entity model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityColumn {
    /// Rust `snake_case` column identifier.
    pub name: String,
    /// Semantic column type and SQL sizing metadata.
    pub kind: EntityColumnKind,
    /// Whether the column allows SQL `NULL` (emits `Option<T>`).
    pub nullable: bool,
    /// Whether the column carries a `UNIQUE` constraint (`#[sea_orm(unique)]`).
    pub unique: bool,
}

impl EntityColumn {
    /// Converts a legacy [`FieldSpec`] (`--fields` CLI flag or resource updater) into an
    /// [`EntityColumn`], preserving backwards-compatible column names and `Decimal(19, 4)`.
    #[must_use]
    pub fn from_field_spec(field: &FieldSpec) -> Self {
        let name = field.orm_column_name();
        let orm_ty = field.orm_column_type();
        let nullable = orm_ty.starts_with("Option<") && orm_ty.ends_with('>');
        let inner = orm_ty
            .strip_prefix("Option<")
            .and_then(|rest| rest.strip_suffix('>'))
            .map_or(orm_ty, str::trim);

        let kind = match inner {
            "String" => EntityColumnKind::String { length: None },
            "i16" => EntityColumnKind::SmallInt,
            "i32" => EntityColumnKind::Integer,
            "i64" => EntityColumnKind::BigInt,
            "u32" => EntityColumnKind::UnsignedInt,
            "u64" => EntityColumnKind::UnsignedBigInt,
            "f64" => EntityColumnKind::Float,
            "Decimal" | "rust_decimal::Decimal" => EntityColumnKind::Decimal {
                precision: 19,
                scale: 4,
            },
            "bool" => EntityColumnKind::Boolean,
            "DateTime<Utc>" | "chrono::DateTime<chrono::Utc>" => EntityColumnKind::DateTime,
            "NaiveDate" | "chrono::NaiveDate" => EntityColumnKind::Date,
            "NaiveTime" | "chrono::NaiveTime" => EntityColumnKind::Time,
            "Uuid" | "uuid::Uuid" => EntityColumnKind::Uuid,
            "Json" | "serde_json::Value" => EntityColumnKind::Json,
            "Vec<String>" => EntityColumnKind::Array,
            "Vec<u8>" => EntityColumnKind::Blob,
            other => EntityColumnKind::Custom(other.to_owned()),
        };

        Self {
            name,
            kind,
            nullable,
            unique: false,
        }
    }

    /// Returns the Rust field type emitted on `pub struct Model`.
    #[must_use]
    pub fn rust_type(&self) -> String {
        let base = match &self.kind {
            EntityColumnKind::String { .. } | EntityColumnKind::Text => "String",
            EntityColumnKind::SmallInt => "i16",
            EntityColumnKind::Integer => "i32",
            EntityColumnKind::BigInt => "i64",
            EntityColumnKind::UnsignedInt => "u32",
            EntityColumnKind::UnsignedBigInt => "u64",
            EntityColumnKind::Float => "f64",
            EntityColumnKind::Decimal { .. } => "Decimal",
            EntityColumnKind::Boolean => "bool",
            EntityColumnKind::DateTime => "DateTime<Utc>",
            EntityColumnKind::Date => "NaiveDate",
            EntityColumnKind::Time => "NaiveTime",
            EntityColumnKind::Uuid => "Uuid",
            EntityColumnKind::Json | EntityColumnKind::JsonBinary => "Json",
            EntityColumnKind::Array => "Vec<String>",
            EntityColumnKind::Blob => "Vec<u8>",
            EntityColumnKind::Custom(raw) => raw.as_str(),
        };
        if self.nullable && !base.starts_with("Option<") {
            format!("Option<{base}>")
        } else {
            base.to_owned()
        }
    }

    /// Returns the combined `#[sea_orm(...)]` column attribute, if any is required for `backend`.
    #[must_use]
    pub fn sea_orm_attr(&self, backend: DbBackendKind) -> Option<String> {
        let mut parts = Vec::new();
        match &self.kind {
            EntityColumnKind::String { length: Some(n) } => {
                parts.push(format!("column_type = \"String(StringLen::N({n}))\""));
            }
            EntityColumnKind::Text => {
                parts.push("column_type = \"Text\"".to_owned());
            }
            EntityColumnKind::Decimal { precision, scale } => {
                parts.push(format!(
                    "column_type = \"Decimal(Some(({precision}, {scale})))\""
                ));
            }
            EntityColumnKind::Json if backend == DbBackendKind::Postgres => {
                parts.push("column_type = \"Json\"".to_owned());
            }
            EntityColumnKind::JsonBinary => {
                parts.push("column_type = \"JsonBinary\"".to_owned());
            }
            _ => {}
        }
        if self.unique {
            parts.push("unique".to_owned());
        }
        if parts.is_empty() {
            None
        } else {
            Some(format!("#[sea_orm({})]", parts.join(", ")))
        }
    }

    /// Returns `true` if this column uses a floating-point Rust type (`f64` or `f32`), which
    /// requires omitting `Eq` from `#[derive(... DeriveEntityModel)]`.
    #[must_use]
    pub fn is_float(&self) -> bool {
        match &self.kind {
            EntityColumnKind::Float => true,
            EntityColumnKind::Custom(raw) => {
                let inner = raw
                    .strip_prefix("Option<")
                    .and_then(|r| r.strip_suffix('>'))
                    .map_or(raw.as_str(), str::trim);
                matches!(inner, "f32" | "f64")
            }
            _ => false,
        }
    }

    /// Returns `true` if this column requires `chrono::{DateTime, Utc}`.
    #[must_use]
    pub fn needs_chrono_datetime(&self) -> bool {
        matches!(self.kind, EntityColumnKind::DateTime)
    }

    /// Returns `true` if this column requires `chrono::NaiveDate`.
    #[must_use]
    pub fn needs_chrono_naive_date(&self) -> bool {
        matches!(self.kind, EntityColumnKind::Date)
    }

    /// Returns `true` if this column requires `chrono::NaiveTime`.
    #[must_use]
    pub fn needs_chrono_naive_time(&self) -> bool {
        matches!(self.kind, EntityColumnKind::Time)
    }

    /// Returns `true` if this column requires `rust_decimal::Decimal`.
    #[must_use]
    pub fn needs_decimal(&self) -> bool {
        matches!(self.kind, EntityColumnKind::Decimal { .. })
    }
}

/// Cardinality of a relation between two `SeaORM` entities.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelationKind {
    /// Owning side holds a foreign key (`belongs_to`); inverse side holds `has_many`.
    ManyToOne,
    /// Owning side holds `has_many`; inverse target entity holds the foreign key (`belongs_to`).
    OneToMany,
    /// Owning side holds a unique foreign key (`belongs_to`); inverse side holds `has_one`.
    OneToOne,
    /// Both entities link through a generated composite-PK pivot entity (`to()` + `via()`).
    ManyToMany,
}

impl RelationKind {
    /// Returns the human-readable label for this relation cardinality.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ManyToOne => "ManyToOne",
            Self::OneToMany => "OneToMany",
            Self::OneToOne => "OneToOne",
            Self::ManyToMany => "ManyToMany",
        }
    }
}

/// Declarative specification of a relation added to a `SeaORM` entity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityRelationSpec {
    /// Logical property name entered on the current entity (e.g. `author`, `books`, `tags`).
    pub property_name: String,
    /// Target entity name in `PascalCase` (e.g. `Author`).
    pub target_entity: String,
    /// Relation cardinality.
    pub kind: RelationKind,
    /// Whether the foreign-key column is nullable.
    pub nullable: bool,
    /// Optional inverse property name on the target entity (always `Some` for `OneToMany`).
    pub inverse_property: Option<String>,
}

/// A single `SeaORM` `enum Relation` variant to emit or append.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeaOrmRelationVariant {
    /// `#[sea_orm(belongs_to = "...", from = "Column::...", to = "...::Column::...")]`.
    BelongsTo {
        /// Variant identifier in `PascalCase`.
        variant: String,
        /// Path to target entity (`crate::<snake>::entity::Entity`).
        target_entity_path: String,
        /// Local FK column variant name (`Column::<from_column_variant>`).
        from_column_variant: String,
        /// Remote PK column variant name (`Column::<to_column_variant>`).
        to_column_variant: String,
        /// Optional `on_delete` action (e.g. `"Cascade"`).
        on_delete: Option<String>,
    },
    /// `#[sea_orm(has_many = "...")]`.
    HasMany {
        /// Variant identifier in `PascalCase`.
        variant: String,
        /// Path to target entity (`crate::<snake>::entity::Entity`).
        target_entity_path: String,
    },
    /// `#[sea_orm(has_one = "...")]`.
    HasOne {
        /// Variant identifier in `PascalCase`.
        variant: String,
        /// Path to target entity (`crate::<snake>::entity::Entity`).
        target_entity_path: String,
    },
}

impl SeaOrmRelationVariant {
    /// Returns the Rust enum variant identifier.
    #[must_use]
    pub fn variant_name(&self) -> &str {
        match self {
            Self::BelongsTo { variant, .. }
            | Self::HasMany { variant, .. }
            | Self::HasOne { variant, .. } => variant,
        }
    }

    /// Renders this relation variant as indented Rust lines suitable for `pub enum Relation`.
    #[must_use]
    pub fn render_lines(&self) -> Vec<String> {
        match self {
            Self::BelongsTo {
                variant,
                target_entity_path,
                from_column_variant,
                to_column_variant,
                on_delete,
            } => {
                let to_path = format!(
                    "{}::Column::{to_column_variant}",
                    target_entity_path.trim_end_matches("::Entity")
                );
                let on_delete_part = on_delete
                    .as_deref()
                    .map_or_else(String::new, |act| format!(", on_delete = \"{act}\""));
                vec![
                    format!("    /// Belongs-to relation to `{variant}`."),
                    format!(
                        "    #[sea_orm(belongs_to = \"{target_entity_path}\", from = \"Column::{from_column_variant}\", to = \"{to_path}\"{on_delete_part})]"
                    ),
                    format!("    {variant},"),
                ]
            }
            Self::HasMany {
                variant,
                target_entity_path,
            } => vec![
                format!("    /// Has-many relation to `{variant}`."),
                format!("    #[sea_orm(has_many = \"{target_entity_path}\")]"),
                format!("    {variant},"),
            ],
            Self::HasOne {
                variant,
                target_entity_path,
            } => vec![
                format!("    /// Has-one relation to `{variant}`."),
                format!("    #[sea_orm(has_one = \"{target_entity_path}\")]"),
                format!("    {variant},"),
            ],
        }
    }
}

/// A `SeaORM` `impl Related<...> for Entity` block to emit or append.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelatedImplSpec {
    /// Direct relation (`to()` only).
    Direct {
        /// Target entity path (e.g. `crate::author::entity::Entity`).
        target_entity_path: String,
        /// Variant on local `Relation` enum.
        relation_variant: String,
    },
    /// Many-to-many relation through a pivot entity (`to()` + `via()`).
    Via {
        /// Target entity path (e.g. `crate::tag::entity::Entity`).
        target_entity_path: String,
        /// Pivot relation path for `to()` (e.g. `crate::book_tag::entity::Relation::Tag`).
        to_relation_path: String,
        /// Pivot relation path for `via()` (e.g. `crate::book_tag::entity::Relation::Book`).
        via_relation_path: String,
    },
}

impl RelatedImplSpec {
    /// Returns the target entity path implemented by `Related<...>`.
    #[must_use]
    pub fn target_entity_path(&self) -> &str {
        match self {
            Self::Direct {
                target_entity_path, ..
            }
            | Self::Via {
                target_entity_path, ..
            } => target_entity_path,
        }
    }

    /// Renders this `impl Related<...> for Entity` block.
    #[must_use]
    pub fn render_block(&self) -> String {
        match self {
            Self::Direct {
                target_entity_path,
                relation_variant,
            } => format!(
                "impl Related<{target_entity_path}> for Entity {{\n    fn to() -> RelationDef {{\n        Relation::{relation_variant}.def()\n    }}\n}}"
            ),
            Self::Via {
                target_entity_path,
                to_relation_path,
                via_relation_path,
            } => format!(
                "impl Related<{target_entity_path}> for Entity {{\n    fn to() -> RelationDef {{\n        {to_relation_path}.def()\n    }}\n\n    fn via() -> Option<RelationDef> {{\n        Some({via_relation_path}.def().rev())\n    }}\n}}"
            ),
        }
    }
}

/// Metadata describing an entity column type in [`ENTITY_TYPE_CATALOG`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityTypeInfo {
    /// Canonical lowercase alias offered by `make:entity` (unique across the catalog).
    pub alias: &'static str,
    /// Rust type emitted on `pub struct Model`.
    pub rust_type: &'static str,
    /// SQL type on SQLite (`None` if unsupported on SQLite).
    pub sqlite_sql: Option<&'static str>,
    /// SQL type on PostgreSQL (`None` if unsupported on PostgreSQL).
    pub postgres_sql: Option<&'static str>,
    /// SQL type on MySQL (`None` if unsupported on MySQL).
    pub mysql_sql: Option<&'static str>,
    /// Grouping label shown in the `?` help table.
    pub category: &'static str,
    /// Short description shown in the `?` help table.
    pub description: &'static str,
}

impl EntityTypeInfo {
    /// Returns the SQL type string for `backend`, or `None` if this type is unsupported on
    /// `backend`.
    #[must_use]
    pub const fn sql_for(self, backend: DbBackendKind) -> Option<&'static str> {
        match backend {
            DbBackendKind::Sqlite => self.sqlite_sql,
            DbBackendKind::Postgres => self.postgres_sql,
            DbBackendKind::Mysql => self.mysql_sql,
        }
    }
}

/// Canonical, deduplicated database-aware entity column type catalog.
pub const ENTITY_TYPE_CATALOG: &[EntityTypeInfo] = &[
    EntityTypeInfo {
        alias: "string",
        rust_type: "String",
        sqlite_sql: Some("TEXT"),
        postgres_sql: Some("VARCHAR(N)"),
        mysql_sql: Some("VARCHAR(N)"),
        category: "Text",
        description: "Short UTF-8 string (prompts length on Postgres/MySQL)",
    },
    EntityTypeInfo {
        alias: "text",
        rust_type: "String",
        sqlite_sql: Some("TEXT"),
        postgres_sql: Some("TEXT"),
        mysql_sql: Some("TEXT"),
        category: "Text",
        description: "Unlimited-length UTF-8 text column",
    },
    EntityTypeInfo {
        alias: "smallint",
        rust_type: "i16",
        sqlite_sql: None,
        postgres_sql: Some("SMALLINT"),
        mysql_sql: Some("SMALLINT"),
        category: "Numeric",
        description: "Signed 16-bit integer (`i16`)",
    },
    EntityTypeInfo {
        alias: "integer",
        rust_type: "i32",
        sqlite_sql: Some("INTEGER"),
        postgres_sql: Some("INTEGER"),
        mysql_sql: Some("INT"),
        category: "Numeric",
        description: "Signed 32-bit integer (`i32`)",
    },
    EntityTypeInfo {
        alias: "bigint",
        rust_type: "i64",
        sqlite_sql: Some("INTEGER"),
        postgres_sql: Some("BIGINT"),
        mysql_sql: Some("BIGINT"),
        category: "Numeric",
        description: "Signed 64-bit integer (`i64`)",
    },
    EntityTypeInfo {
        alias: "unsigned_int",
        rust_type: "u32",
        sqlite_sql: None,
        postgres_sql: None,
        mysql_sql: Some("INT UNSIGNED"),
        category: "Numeric",
        description: "Unsigned 32-bit integer (`u32`, MySQL only)",
    },
    EntityTypeInfo {
        alias: "unsigned_bigint",
        rust_type: "u64",
        sqlite_sql: None,
        postgres_sql: None,
        mysql_sql: Some("BIGINT UNSIGNED"),
        category: "Numeric",
        description: "Unsigned 64-bit integer (`u64`, MySQL only)",
    },
    EntityTypeInfo {
        alias: "float",
        rust_type: "f64",
        sqlite_sql: Some("REAL"),
        postgres_sql: Some("DOUBLE PRECISION"),
        mysql_sql: Some("DOUBLE"),
        category: "Numeric",
        description: "64-bit IEEE floating-point number (`f64`)",
    },
    EntityTypeInfo {
        alias: "decimal",
        rust_type: "Decimal",
        sqlite_sql: Some("TEXT"),
        postgres_sql: Some("DECIMAL(p, s)"),
        mysql_sql: Some("DECIMAL(p, s)"),
        category: "Numeric",
        description: "Exact fixed-point decimal with precision and scale",
    },
    EntityTypeInfo {
        alias: "boolean",
        rust_type: "bool",
        sqlite_sql: Some("INTEGER"),
        postgres_sql: Some("BOOLEAN"),
        mysql_sql: Some("BOOLEAN"),
        category: "Boolean",
        description: "Boolean flag (`bool`)",
    },
    EntityTypeInfo {
        alias: "datetime",
        rust_type: "DateTime<Utc>",
        sqlite_sql: Some("TEXT"),
        postgres_sql: Some("TIMESTAMPTZ"),
        mysql_sql: Some("DATETIME(6)"),
        category: "Temporal",
        description: "UTC timestamp (`chrono::DateTime<Utc>`)",
    },
    EntityTypeInfo {
        alias: "date",
        rust_type: "NaiveDate",
        sqlite_sql: Some("TEXT"),
        postgres_sql: Some("DATE"),
        mysql_sql: Some("DATE"),
        category: "Temporal",
        description: "Calendar date without timezone (`chrono::NaiveDate`)",
    },
    EntityTypeInfo {
        alias: "time",
        rust_type: "NaiveTime",
        sqlite_sql: Some("TEXT"),
        postgres_sql: Some("TIME"),
        mysql_sql: Some("TIME"),
        category: "Temporal",
        description: "Wall-clock time without timezone (`chrono::NaiveTime`)",
    },
    EntityTypeInfo {
        alias: "uuid",
        rust_type: "Uuid",
        sqlite_sql: Some("TEXT"),
        postgres_sql: Some("UUID"),
        mysql_sql: Some("BINARY(16)"),
        category: "Identifier",
        description: "Universally unique identifier (`uuid::Uuid`)",
    },
    EntityTypeInfo {
        alias: "json",
        rust_type: "Json",
        sqlite_sql: Some("TEXT"),
        postgres_sql: Some("JSON"),
        mysql_sql: Some("JSON"),
        category: "Structured",
        description: "JSON document (`sea_orm::entity::prelude::Json`)",
    },
    EntityTypeInfo {
        alias: "jsonb",
        rust_type: "Json",
        sqlite_sql: None,
        postgres_sql: Some("JSONB"),
        mysql_sql: None,
        category: "Structured",
        description: "Indexed binary JSON document (PostgreSQL only)",
    },
    EntityTypeInfo {
        alias: "array",
        rust_type: "Vec<String>",
        sqlite_sql: None,
        postgres_sql: Some("TEXT[]"),
        mysql_sql: None,
        category: "Structured",
        description: "Array of UTF-8 strings (PostgreSQL only)",
    },
    EntityTypeInfo {
        alias: "blob",
        rust_type: "Vec<u8>",
        sqlite_sql: Some("BLOB"),
        postgres_sql: Some("BYTEA"),
        mysql_sql: Some("BLOB"),
        category: "Binary",
        description: "Raw binary byte array (`Vec<u8>`)",
    },
    EntityTypeInfo {
        alias: "relation",
        rust_type: "Relation",
        sqlite_sql: Some("FK / Join"),
        postgres_sql: Some("FK / Join"),
        mysql_sql: Some("FK / Join"),
        category: "Relation",
        description: "ManyToOne, OneToMany, OneToOne, or ManyToMany relation",
    },
];

/// Returns all [`EntityTypeInfo`] entries supported by `backend`.
#[must_use]
pub fn entity_types_for_backend(backend: DbBackendKind) -> Vec<&'static EntityTypeInfo> {
    ENTITY_TYPE_CATALOG
        .iter()
        .filter(|info| info.sql_for(backend).is_some())
        .collect()
}

/// Builds deduplicated lowercase autocomplete suggestions for `make:entity` on `backend`.
#[must_use]
pub fn build_entity_type_suggestions(backend: DbBackendKind) -> Vec<String> {
    entity_types_for_backend(backend)
        .into_iter()
        .map(|info| info.alias.to_owned())
        .collect()
}

/// Renders the `?` help table containing ONLY the types supported for `backend`.
#[must_use]
pub fn render_entity_types_table(backend: DbBackendKind, theme: Theme) -> String {
    let mut table = Table::new(["Type", "Rust Type", "SQL Type", "Category", "Description"]);
    for info in entity_types_for_backend(backend) {
        let sql = info.sql_for(backend).unwrap_or("-");
        table.add_row([
            info.alias,
            info.rust_type,
            sql,
            info.category,
            info.description,
        ]);
    }
    table.render_styled(theme)
}

/// Resolves an alias, Rust type, or synonym to a canonical [`EntityTypeInfo`] entry (regardless of
/// whether the active backend supports it, so callers can report backend-specific errors).
#[must_use]
pub fn resolve_entity_type_alias(raw: &str) -> Option<&'static EntityTypeInfo> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(found) = ENTITY_TYPE_CATALOG
        .iter()
        .find(|info| info.alias.eq_ignore_ascii_case(trimmed))
    {
        return Some(found);
    }

    let canonical = match trimmed.to_ascii_lowercase().as_str() {
        "str" | "varchar" => "string",
        "i16" | "int2" => "smallint",
        "int" | "i32" | "int4" => "integer",
        "i64" | "int8" => "bigint",
        "u32" => "unsigned_int",
        "u64" => "unsigned_bigint",
        "f64" | "f32" | "double" | "real" => "float",
        "numeric" | "money" | "rust_decimal::decimal" => "decimal",
        "bool" => "boolean",
        "timestamp" | "timestamptz" | "datetime<utc>" | "chrono::datetime<chrono::utc>" => {
            "datetime"
        }
        "naivedate" | "chrono::naivedate" => "date",
        "naivetime" | "chrono::naivetime" => "time",
        "guid" | "uuid::uuid" => "uuid",
        "serde_json::value" => "json",
        "json_binary" => "jsonb",
        "vec<string>" | "list" | "text[]" => "array",
        "bytes" | "binary" | "bytea" | "vec<u8>" => "blob",
        _ => return None,
    };

    ENTITY_TYPE_CATALOG
        .iter()
        .find(|info| info.alias == canonical)
}

fn parse_direct_relation_kind(raw: &str) -> Option<RelationKind> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "manytoone" | "many_to_one" | "many-to-one" => Some(RelationKind::ManyToOne),
        "onetomany" | "one_to_many" | "one-to-many" => Some(RelationKind::OneToMany),
        "onetoone" | "one_to_one" | "one-to-one" => Some(RelationKind::OneToOne),
        "manytomany" | "many_to_many" | "many-to-many" => Some(RelationKind::ManyToMany),
        _ => None,
    }
}

/// Options for `veyrheim make:entity`.
#[derive(Debug, Clone)]
pub struct MakeEntityOptions {
    /// Resource / entity name in `PascalCase` (e.g. `Article`).
    pub name: String,
    /// Optional explicit SQL table name (defaults to plural `snake_case`).
    pub table_name: Option<String>,
    /// Parent source directory (defaults to `src`).
    pub dir: PathBuf,
    /// Active database backend for column type attributes.
    pub db_backend: DbBackendKind,
    /// Columns to include in the `SeaORM` model.
    pub columns: Vec<EntityColumn>,
    /// Relations declared on this entity (and optional inverse / pivot definitions).
    pub relations: Vec<EntityRelationSpec>,
    /// Overwrite existing files if present.
    pub force: bool,
}

/// Outcome of [`resolve_entity_wizard`]: either scaffold a new `SeaORM` entity or add columns
/// and relations to an existing entity in place.
#[derive(Debug, Clone)]
pub enum EntityResolution {
    /// Scaffold a brand-new `SeaORM` entity file (plus any inverse updates or pivot entities).
    Create(MakeEntityOptions),
    /// Append new columns and/or relations to an existing entity (plus inverse updates or pivot
    /// entities).
    Update {
        /// Existing entity name in `PascalCase`.
        name: String,
        /// Parent source directory containing `<snake>/entity/mod.rs`.
        dir: PathBuf,
        /// Active database backend for column type attributes.
        db_backend: DbBackendKind,
        /// Newly requested columns.
        new_columns: Vec<EntityColumn>,
        /// Newly requested relations.
        new_relations: Vec<EntityRelationSpec>,
    },
}

/// Converts legacy `--fields` [`FieldSpec`] entries and `--belongs-to` targets into typed
/// [`EntityColumn`] and [`EntityRelationSpec`] lists.
#[must_use]
pub fn lower_cli_fields_and_belongs_to(
    fields: &[FieldSpec],
    belongs_to: &[String],
) -> (Vec<EntityColumn>, Vec<EntityRelationSpec>) {
    let mut columns = Vec::new();
    let mut relations = Vec::new();
    let mut seen_targets = BTreeSet::new();

    for field in fields {
        columns.push(EntityColumn::from_field_spec(field));
        if let Some(target) = field.any_iri_target() {
            let target_pascal = to_pascal_case(target);
            if !target_pascal.is_empty() && seen_targets.insert(target_pascal.clone()) {
                relations.push(EntityRelationSpec {
                    property_name: field.name.clone(),
                    target_entity: target_pascal,
                    kind: RelationKind::ManyToOne,
                    nullable: field.is_option_iri(),
                    inverse_property: None,
                });
            }
        }
    }

    for target in belongs_to {
        let target_pascal = to_pascal_case(target);
        if target_pascal.is_empty() || !seen_targets.insert(target_pascal.clone()) {
            continue;
        }
        relations.push(EntityRelationSpec {
            property_name: to_snake_case(&target_pascal),
            target_entity: target_pascal,
            kind: RelationKind::ManyToOne,
            nullable: false,
            inverse_property: None,
        });
    }

    (columns, relations)
}

/// Project-aware, DB-aware interactive wizard for `veyrheim make:entity`.
///
/// Detects existing `<dir>/<snake>/entity/mod.rs` when `!force` and enters Update mode.
/// Guides through column options (`length`, `precision`/`scale`, `nullable`, `unique`) and
/// bidirectional relations (`ManyToOne`, `OneToMany`, `OneToOne`, `ManyToMany`).
///
/// # Errors
///
/// Returns an error if required values are missing, validation fails, or an existing entity
/// file cannot be read.
#[allow(clippy::too_many_arguments)]
pub fn resolve_entity_wizard(
    prompter: &mut dyn Prompter,
    index: &ProjectIndex,
    db_backend: DbBackendKind,
    theme: Theme,
    name: Option<String>,
    table_name: Option<String>,
    dir: PathBuf,
    fields: Option<String>,
    belongs_to: &[String],
    force: bool,
) -> Result<EntityResolution> {
    if prompter.is_interactive() {
        prompter.print_note(&format!("Database backend: {}", db_backend.as_str()));
    }

    let mut name_suggestions = index.entity_names();
    for res in index.resource_names() {
        if !name_suggestions.contains(&res) {
            name_suggestions.push(res);
        }
    }

    let resolved_name = if let Some(n) = name {
        n
    } else {
        let validator = |raw: &str| {
            let pascal = to_pascal_case(raw.trim());
            if is_valid_rust_ident(&pascal) {
                Ok(())
            } else {
                Err(format!("`{raw}` is not a valid entity identifier"))
            }
        };
        prompter.text_with_options(
            TextPrompt::new("Entity name (PascalCase, e.g. Article)")
                .placeholder("Article")
                .suggestions(&name_suggestions)
                .validator(&validator),
        )?
    };

    let pascal = to_pascal_case(&resolved_name);
    if !is_valid_rust_ident(&pascal) {
        bail!("invalid entity name `{resolved_name}`");
    }
    let snake = to_snake_case(&pascal);
    let existing_entity = dir.join(&snake).join("entity/mod.rs");

    if !force && existing_entity.exists() {
        prompter.print_note(&format!(
            "Entity `{pascal}` already exists! Let's add new columns."
        ));
        let source = fs::read_to_string(&existing_entity)
            .with_context(|| format!("failed to read `{}`", existing_entity.display()))?;
        let existing_cols = parse_existing_struct_fields(&source, "DeriveEntityModel")
            .unwrap_or_else(|_| vec!["id".to_owned()]);

        let (new_columns, new_relations) = if fields.is_some() || !belongs_to.is_empty() {
            let parsed_fields = match fields {
                Some(csv) => FieldSpec::parse_csv(&csv)?,
                None => Vec::new(),
            };
            lower_cli_fields_and_belongs_to(&parsed_fields, belongs_to)
        } else {
            prompt_entity_columns_and_relations(
                prompter,
                index,
                &pascal,
                &existing_cols,
                db_backend,
                theme,
            )?
        };

        return Ok(EntityResolution::Update {
            name: pascal,
            dir,
            db_backend,
            new_columns,
            new_relations,
        });
    }

    let (columns, relations) = if fields.is_some() || !belongs_to.is_empty() {
        let parsed_fields = match fields {
            Some(csv) => FieldSpec::parse_csv(&csv)?,
            None => Vec::new(),
        };
        lower_cli_fields_and_belongs_to(&parsed_fields, belongs_to)
    } else {
        prompt_entity_columns_and_relations(
            prompter,
            index,
            &pascal,
            &["id".to_owned()],
            db_backend,
            theme,
        )?
    };

    Ok(EntityResolution::Create(MakeEntityOptions {
        name: pascal,
        table_name,
        dir,
        db_backend,
        columns,
        relations,
        force,
    }))
}

#[allow(clippy::too_many_lines)]
fn prompt_entity_columns_and_relations(
    prompter: &mut dyn Prompter,
    index: &ProjectIndex,
    self_pascal: &str,
    existing_col_names: &[String],
    db_backend: DbBackendKind,
    theme: Theme,
) -> Result<(Vec<EntityColumn>, Vec<EntityRelationSpec>)> {
    if !prompter.is_interactive() {
        return Ok((Vec::new(), Vec::new()));
    }

    let suggestions = build_entity_type_suggestions(db_backend);
    let available_aliases: Vec<&str> = entity_types_for_backend(db_backend)
        .into_iter()
        .map(|info| info.alias)
        .collect();
    let known_entities = index.entity_names();

    let mut columns: Vec<EntityColumn> = Vec::new();
    let mut relations: Vec<EntityRelationSpec> = Vec::new();
    let mut taken_names: Vec<String> = existing_col_names.to_vec();

    loop {
        let taken_snapshot = taken_names.clone();
        let name_validator = move |raw: &str| {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(());
            }
            let snake = to_snake_case(trimmed);
            if snake == "id" {
                return Err("field `id` is generated automatically".to_owned());
            }
            if !is_valid_rust_ident(&snake) {
                return Err(format!("`{trimmed}` is not a valid Rust field identifier"));
            }
            if taken_snapshot.iter().any(|existing| existing == &snake) {
                return Err(format!("field `{snake}` already exists"));
            }
            Ok(())
        };

        let raw_name = prompter.text_with_options(
            TextPrompt::new("New field name (press <Enter> to stop adding fields)")
                .default("")
                .placeholder("e.g. title, price, author")
                .validator(&name_validator),
        )?;

        let trimmed_name = raw_name.trim();
        if trimmed_name.is_empty() {
            break;
        }
        let field_name = to_snake_case(trimmed_name);

        let default_type = infer_default_field_type(
            &field_name,
            &available_aliases,
            &known_entities,
            Some(self_pascal),
            db_backend == DbBackendKind::Postgres,
        );

        let type_label = format!("Field type for `{field_name}` (enter ? to see all types)");
        loop {
            let raw_type = prompter.text_with_options(
                TextPrompt::new(&type_label)
                    .default(default_type)
                    .suggestions(&suggestions),
            )?;
            let trimmed_type = raw_type.trim();
            if trimmed_type == "?" {
                prompter.print_block(&render_entity_types_table(db_backend, theme));
                continue;
            }

            if let Some(direct_kind) = parse_direct_relation_kind(trimmed_type) {
                let rel = prompt_relation_spec(
                    prompter,
                    self_pascal,
                    &field_name,
                    &known_entities,
                    Some(direct_kind),
                )?;
                record_relation(prompter, &field_name, rel, &mut taken_names, &mut relations);
                break;
            }

            if let Some(info) = resolve_entity_type_alias(trimmed_type) {
                if info.sql_for(db_backend).is_none() {
                    prompter.print_note(&format!(
                        "Type `{}` is not supported on `{}` (enter `?` to see supported types).",
                        info.alias,
                        db_backend.as_str()
                    ));
                    continue;
                }

                if info.alias == "relation" {
                    let rel = prompt_relation_spec(
                        prompter,
                        self_pascal,
                        &field_name,
                        &known_entities,
                        None,
                    )?;
                    record_relation(prompter, &field_name, rel, &mut taken_names, &mut relations);
                    break;
                }

                let col = prompt_column_options(prompter, &field_name, info.alias, db_backend)?;
                prompter.print_note(&format_column_note(&col, db_backend));
                taken_names.push(col.name.clone());
                columns.push(col);
                break;
            }

            if syn::parse_str::<syn::Type>(trimmed_type).is_ok() {
                let nullable = if trimmed_type.starts_with("Option<") {
                    false
                } else {
                    prompter.confirm(
                        &format!("Can `{field_name}` be null in the database (nullable)?"),
                        false,
                    )?
                };
                let unique = prompter.confirm(&format!("Is `{field_name}` unique?"), false)?;
                let col = EntityColumn {
                    name: field_name.clone(),
                    kind: EntityColumnKind::Custom(trimmed_type.to_owned()),
                    nullable,
                    unique,
                };
                prompter.print_note(&format_column_note(&col, db_backend));
                taken_names.push(col.name.clone());
                columns.push(col);
                break;
            }

            prompter.print_note(&format!(
                "Invalid field type `{trimmed_type}` (enter `?` to see supported types)"
            ));
        }
    }

    Ok((columns, relations))
}

fn record_relation(
    prompter: &mut dyn Prompter,
    field_name: &str,
    rel: EntityRelationSpec,
    taken_names: &mut Vec<String>,
    relations: &mut Vec<EntityRelationSpec>,
) {
    taken_names.push(field_name.to_owned());
    if matches!(rel.kind, RelationKind::ManyToOne | RelationKind::OneToOne) {
        let fk = fk_column_name(&rel.property_name);
        if !taken_names.contains(&fk) {
            taken_names.push(fk);
        }
    }
    prompter.print_note(&format!(
        "+ relation `{}`: {} -> `{}`",
        rel.property_name,
        rel.kind.as_str(),
        rel.target_entity
    ));
    relations.push(rel);
}

#[allow(clippy::too_many_lines)]
fn prompt_column_options(
    prompter: &mut dyn Prompter,
    field_name: &str,
    alias: &str,
    db_backend: DbBackendKind,
) -> Result<EntityColumn> {
    let kind = match alias {
        "string" => {
            let length = match db_backend {
                DbBackendKind::Sqlite => None,
                DbBackendKind::Postgres | DbBackendKind::Mysql => {
                    let max_len: u32 = match db_backend {
                        DbBackendKind::Mysql => 65_535,
                        DbBackendKind::Postgres => 10_485_760,
                        DbBackendKind::Sqlite => unreachable!(),
                    };
                    let validator = move |raw: &str| {
                        let parsed = raw
                            .trim()
                            .parse::<u32>()
                            .map_err(|_| "enter a positive integer".to_owned())?;
                        if parsed < 1 || parsed > max_len {
                            return Err(format!("length must be between 1 and {max_len}"));
                        }
                        Ok(())
                    };
                    let raw = prompter.text_with_options(
                        TextPrompt::new("Field length")
                            .default("255")
                            .validator(&validator),
                    )?;
                    let parsed = raw.trim().parse::<u32>().unwrap_or(255);
                    Some(parsed)
                }
            };
            EntityColumnKind::String { length }
        }
        "text" => EntityColumnKind::Text,
        "smallint" => EntityColumnKind::SmallInt,
        "integer" => EntityColumnKind::Integer,
        "bigint" => EntityColumnKind::BigInt,
        "unsigned_int" => EntityColumnKind::UnsignedInt,
        "unsigned_bigint" => EntityColumnKind::UnsignedBigInt,
        "float" => EntityColumnKind::Float,
        "decimal" => {
            let precision_validator = |raw: &str| {
                let parsed = raw
                    .trim()
                    .parse::<u32>()
                    .map_err(|_| "enter an integer between 1 and 65".to_owned())?;
                if !(1..=65).contains(&parsed) {
                    return Err("precision must be between 1 and 65".to_owned());
                }
                Ok(())
            };
            let raw_precision = prompter.text_with_options(
                TextPrompt::new("Precision (total digits)")
                    .default("10")
                    .validator(&precision_validator),
            )?;
            let precision = raw_precision.trim().parse::<u32>().unwrap_or(10);

            let scale_validator = move |raw: &str| {
                let parsed = raw
                    .trim()
                    .parse::<u32>()
                    .map_err(|_| format!("enter an integer between 0 and {precision}"))?;
                if parsed > precision {
                    return Err(format!("scale must be between 0 and {precision}"));
                }
                Ok(())
            };
            let default_scale = precision.min(2).to_string();
            let raw_scale = prompter.text_with_options(
                TextPrompt::new("Scale (decimal places)")
                    .default(&default_scale)
                    .validator(&scale_validator),
            )?;
            let scale = raw_scale.trim().parse::<u32>().unwrap_or(2).min(precision);
            EntityColumnKind::Decimal { precision, scale }
        }
        "boolean" => EntityColumnKind::Boolean,
        "datetime" => EntityColumnKind::DateTime,
        "date" => EntityColumnKind::Date,
        "time" => EntityColumnKind::Time,
        "uuid" => EntityColumnKind::Uuid,
        "json" => EntityColumnKind::Json,
        "jsonb" => EntityColumnKind::JsonBinary,
        "array" => EntityColumnKind::Array,
        "blob" => EntityColumnKind::Blob,
        other => EntityColumnKind::Custom(other.to_owned()),
    };

    let nullable = prompter.confirm(
        &format!("Can `{field_name}` be null in the database (nullable)?"),
        false,
    )?;

    let skip_unique = matches!(
        kind,
        EntityColumnKind::Boolean
            | EntityColumnKind::Json
            | EntityColumnKind::JsonBinary
            | EntityColumnKind::Array
            | EntityColumnKind::Blob
    );
    let unique = if skip_unique {
        false
    } else {
        prompter.confirm(&format!("Is `{field_name}` unique?"), false)?
    };

    Ok(EntityColumn {
        name: field_name.to_owned(),
        kind,
        nullable,
        unique,
    })
}

fn format_column_note(col: &EntityColumn, backend: DbBackendKind) -> String {
    let mut note = format!("+ {}: {}", col.name, col.rust_type());
    if let Some(attr) = col.sea_orm_attr(backend) {
        let _ = write!(note, " {attr}");
    }
    note
}

#[allow(clippy::too_many_lines)]
fn prompt_relation_spec(
    prompter: &mut dyn Prompter,
    self_pascal: &str,
    field_name: &str,
    known_entities: &[String],
    preselected_kind: Option<RelationKind>,
) -> Result<EntityRelationSpec> {
    let matched = infer_relation_match(field_name, known_entities, Some(self_pascal));
    let default_target = matched.as_ref().map(|(target, _)| target.as_str());
    let is_plural_match = matched.as_ref().is_some_and(|(_, is_plural)| *is_plural);

    let target_validator = |raw: &str| {
        let pascal = to_pascal_case(raw.trim());
        if is_valid_rust_ident(&pascal) {
            Ok(())
        } else {
            Err(format!("`{raw}` is not a valid entity identifier"))
        }
    };

    let mut target_prompt = TextPrompt::new("What entity should this entity be related to?")
        .placeholder("e.g. Author")
        .suggestions(known_entities)
        .validator(&target_validator);
    if let Some(default) = default_target {
        target_prompt = target_prompt.default(default);
    }
    let raw_target = prompter.text_with_options(target_prompt)?;
    let target_pascal = to_pascal_case(raw_target.trim());

    let kind = if let Some(k) = preselected_kind {
        k
    } else {
        let items = [
            SelectItem::new(
                "ManyToOne",
                format!(
                    "Each {self_pascal} relates to (has) one {target_pascal}. Each {target_pascal} can relate to (have) many {self_pascal} objects."
                ),
            ),
            SelectItem::new(
                "OneToMany",
                format!(
                    "Each {self_pascal} can relate to (have) many {target_pascal} objects. Each {target_pascal} relates to (has) one {self_pascal}."
                ),
            ),
            SelectItem::new(
                "OneToOne",
                format!(
                    "Each {self_pascal} relates to (has) exactly one {target_pascal}. Each {target_pascal} also relates to (has) exactly one {self_pascal}."
                ),
            ),
            SelectItem::new(
                "ManyToMany",
                format!(
                    "Each {self_pascal} can relate to (have) many {target_pascal} objects. Each {target_pascal} can also relate to (have) many {self_pascal} objects."
                ),
            ),
        ];
        let default_idx = usize::from(is_plural_match);
        let picked =
            prompter.select_items("What type of relationship is this?", &items, default_idx)?;
        match picked {
            0 => RelationKind::ManyToOne,
            1 => RelationKind::OneToMany,
            2 => RelationKind::OneToOne,
            _ => RelationKind::ManyToMany,
        }
    };

    let current_snake = to_snake_case(self_pascal);
    let is_self = self_pascal.eq_ignore_ascii_case(&target_pascal);

    let (nullable, inverse_property) = match kind {
        RelationKind::ManyToOne => {
            let nullable = prompter.confirm(
                &format!(
                    "Is the `{self_pascal}.{field_name}` property allowed to be null (nullable)?"
                ),
                false,
            )?;
            let inverse = if is_self {
                None
            } else {
                let add_inv = prompter.confirm(
                    &format!(
                        "Add inverse property to `{target_pascal}` to access `{self_pascal}` objects?"
                    ),
                    true,
                )?;
                if add_inv {
                    let default_inv = pluralize(&current_snake);
                    let inv_name =
                        prompt_inverse_field_name(prompter, &target_pascal, &default_inv)?;
                    Some(inv_name)
                } else {
                    None
                }
            };
            (nullable, inverse)
        }
        RelationKind::OneToMany => {
            let inv_name = prompt_inverse_field_name(prompter, &target_pascal, &current_snake)?;
            let nullable = prompter.confirm(
                &format!(
                    "Is the `{target_pascal}.{inv_name}` property allowed to be null (nullable)?"
                ),
                false,
            )?;
            (nullable, Some(inv_name))
        }
        RelationKind::OneToOne => {
            let nullable = prompter.confirm(
                &format!(
                    "Is the `{self_pascal}.{field_name}` property allowed to be null (nullable)?"
                ),
                false,
            )?;
            let inverse = if is_self {
                None
            } else {
                let add_inv = prompter.confirm(
                    &format!(
                        "Add inverse property to `{target_pascal}` to access `{self_pascal}`?"
                    ),
                    true,
                )?;
                if add_inv {
                    let inv_name =
                        prompt_inverse_field_name(prompter, &target_pascal, &current_snake)?;
                    Some(inv_name)
                } else {
                    None
                }
            };
            (nullable, inverse)
        }
        RelationKind::ManyToMany => {
            let inverse = if is_self {
                None
            } else {
                let add_inv = prompter.confirm(
                    &format!(
                        "Add inverse property to `{target_pascal}` to access `{self_pascal}` objects?"
                    ),
                    true,
                )?;
                if add_inv {
                    let default_inv = pluralize(&current_snake);
                    let inv_name =
                        prompt_inverse_field_name(prompter, &target_pascal, &default_inv)?;
                    Some(inv_name)
                } else {
                    None
                }
            };
            (false, inverse)
        }
    };

    Ok(EntityRelationSpec {
        property_name: field_name.to_owned(),
        target_entity: target_pascal,
        kind,
        nullable,
        inverse_property,
    })
}

fn prompt_inverse_field_name(
    prompter: &mut dyn Prompter,
    target_pascal: &str,
    default_name: &str,
) -> Result<String> {
    let validator = |raw: &str| {
        let snake = to_snake_case(raw.trim());
        if snake == "id" {
            return Err("field `id` is generated automatically".to_owned());
        }
        if is_valid_rust_ident(&snake) {
            Ok(())
        } else {
            Err(format!("`{raw}` is not a valid Rust field identifier"))
        }
    };
    let label = format!("New field name inside `{target_pascal}`");
    let raw = prompter.text_with_options(
        TextPrompt::new(&label)
            .default(default_name)
            .validator(&validator),
    )?;
    Ok(to_snake_case(raw.trim()))
}

pub(crate) fn fk_column_name(property_name: &str) -> String {
    let snake = to_snake_case(property_name);
    if snake.ends_with("_id") {
        snake
    } else {
        format!("{snake}_id")
    }
}

fn fk_variant_name(fk_col: &str) -> String {
    let stem = fk_col.strip_suffix("_id").unwrap_or(fk_col);
    to_pascal_case(stem)
}

#[derive(Debug, Default)]
pub(crate) struct InverseEntityPatch {
    pub target_pascal: String,
    pub columns: Vec<EntityColumn>,
    pub relations: Vec<SeaOrmRelationVariant>,
    pub related_impls: Vec<RelatedImplSpec>,
}

#[derive(Debug)]
pub(crate) struct PivotEntitySpec {
    pub mod_name: String,
    pub table_name: String,
    pub left_col: String,
    pub left_variant: String,
    pub left_entity_path: String,
    pub right_col: String,
    pub right_variant: String,
    pub right_entity_path: String,
}

#[derive(Debug, Default)]
pub(crate) struct LoweredEntityRelations {
    pub primary_columns: Vec<EntityColumn>,
    pub primary_relations: Vec<SeaOrmRelationVariant>,
    pub primary_related_impls: Vec<RelatedImplSpec>,
    pub inverse_patches: BTreeMap<PathBuf, InverseEntityPatch>,
    pub pivots: Vec<PivotEntitySpec>,
}

#[allow(clippy::too_many_lines)]
pub(crate) fn lower_entity_relations(
    dir: &Path,
    current_pascal: &str,
    relations: &[EntityRelationSpec],
) -> LoweredEntityRelations {
    let current_snake = to_snake_case(current_pascal);
    let current_entity_path = format!("crate::{current_snake}::entity::Entity");
    let mut out = LoweredEntityRelations::default();
    let mut seen_pivots = BTreeSet::new();

    for rel in relations {
        let target_pascal = to_pascal_case(&rel.target_entity);
        let target_snake = to_snake_case(&target_pascal);
        let target_entity_path = format!("crate::{target_snake}::entity::Entity");
        let target_file = dir.join(&target_snake).join("entity/mod.rs");
        let is_self = current_pascal.eq_ignore_ascii_case(&target_pascal);

        match rel.kind {
            RelationKind::ManyToOne => {
                let fk_col = fk_column_name(&rel.property_name);
                let variant = fk_variant_name(&fk_col);
                out.primary_columns.push(EntityColumn {
                    name: fk_col.clone(),
                    kind: EntityColumnKind::Uuid,
                    nullable: rel.nullable,
                    unique: false,
                });
                out.primary_relations
                    .push(SeaOrmRelationVariant::BelongsTo {
                        variant: variant.clone(),
                        target_entity_path: target_entity_path.clone(),
                        from_column_variant: to_pascal_case(&fk_col),
                        to_column_variant: "Id".to_owned(),
                        on_delete: None,
                    });
                out.primary_related_impls.push(RelatedImplSpec::Direct {
                    target_entity_path,
                    relation_variant: variant,
                });

                if !is_self && let Some(inv_prop) = &rel.inverse_property {
                    let inv_variant = to_pascal_case(inv_prop);
                    let patch = out.inverse_patches.entry(target_file).or_insert_with(|| {
                        InverseEntityPatch {
                            target_pascal: target_pascal.clone(),
                            ..InverseEntityPatch::default()
                        }
                    });
                    patch.relations.push(SeaOrmRelationVariant::HasMany {
                        variant: inv_variant.clone(),
                        target_entity_path: current_entity_path.clone(),
                    });
                    patch.related_impls.push(RelatedImplSpec::Direct {
                        target_entity_path: current_entity_path.clone(),
                        relation_variant: inv_variant,
                    });
                }
            }
            RelationKind::OneToMany => {
                let variant = to_pascal_case(&rel.property_name);
                out.primary_relations.push(SeaOrmRelationVariant::HasMany {
                    variant: variant.clone(),
                    target_entity_path: target_entity_path.clone(),
                });
                out.primary_related_impls.push(RelatedImplSpec::Direct {
                    target_entity_path,
                    relation_variant: variant,
                });

                let inv_prop = rel.inverse_property.as_deref().unwrap_or(&current_snake);
                let inv_fk = fk_column_name(inv_prop);
                let inv_variant = fk_variant_name(&inv_fk);
                let inv_col = EntityColumn {
                    name: inv_fk.clone(),
                    kind: EntityColumnKind::Uuid,
                    nullable: rel.nullable,
                    unique: false,
                };
                let inv_rel = SeaOrmRelationVariant::BelongsTo {
                    variant: inv_variant.clone(),
                    target_entity_path: current_entity_path.clone(),
                    from_column_variant: to_pascal_case(&inv_fk),
                    to_column_variant: "Id".to_owned(),
                    on_delete: None,
                };
                if is_self {
                    out.primary_columns.push(inv_col);
                    out.primary_relations.push(inv_rel);
                } else {
                    let patch = out.inverse_patches.entry(target_file).or_insert_with(|| {
                        InverseEntityPatch {
                            target_pascal: target_pascal.clone(),
                            ..InverseEntityPatch::default()
                        }
                    });
                    patch.columns.push(inv_col);
                    patch.relations.push(inv_rel);
                    patch.related_impls.push(RelatedImplSpec::Direct {
                        target_entity_path: current_entity_path.clone(),
                        relation_variant: inv_variant,
                    });
                }
            }
            RelationKind::OneToOne => {
                let fk_col = fk_column_name(&rel.property_name);
                let variant = fk_variant_name(&fk_col);
                out.primary_columns.push(EntityColumn {
                    name: fk_col.clone(),
                    kind: EntityColumnKind::Uuid,
                    nullable: rel.nullable,
                    unique: true,
                });
                out.primary_relations
                    .push(SeaOrmRelationVariant::BelongsTo {
                        variant: variant.clone(),
                        target_entity_path: target_entity_path.clone(),
                        from_column_variant: to_pascal_case(&fk_col),
                        to_column_variant: "Id".to_owned(),
                        on_delete: None,
                    });
                out.primary_related_impls.push(RelatedImplSpec::Direct {
                    target_entity_path,
                    relation_variant: variant,
                });

                if !is_self && let Some(inv_prop) = &rel.inverse_property {
                    let inv_variant = to_pascal_case(inv_prop);
                    let patch = out.inverse_patches.entry(target_file).or_insert_with(|| {
                        InverseEntityPatch {
                            target_pascal: target_pascal.clone(),
                            ..InverseEntityPatch::default()
                        }
                    });
                    patch.relations.push(SeaOrmRelationVariant::HasOne {
                        variant: inv_variant.clone(),
                        target_entity_path: current_entity_path.clone(),
                    });
                    patch.related_impls.push(RelatedImplSpec::Direct {
                        target_entity_path: current_entity_path.clone(),
                        relation_variant: inv_variant,
                    });
                }
            }
            RelationKind::ManyToMany => {
                let pivot_snake = format!("{current_snake}_{target_snake}");
                let table_name = format!("{current_snake}_{}", pluralize(&target_snake));
                let (left_col, left_variant, right_col, right_variant) = if is_self {
                    (
                        format!("source_{current_snake}_id"),
                        format!("Source{current_pascal}"),
                        format!("target_{current_snake}_id"),
                        format!("Target{current_pascal}"),
                    )
                } else {
                    (
                        format!("{current_snake}_id"),
                        current_pascal.to_owned(),
                        format!("{target_snake}_id"),
                        target_pascal.clone(),
                    )
                };

                if seen_pivots.insert(pivot_snake.clone()) {
                    out.pivots.push(PivotEntitySpec {
                        mod_name: pivot_snake.clone(),
                        table_name,
                        left_col,
                        left_variant: left_variant.clone(),
                        left_entity_path: current_entity_path.clone(),
                        right_col,
                        right_variant: right_variant.clone(),
                        right_entity_path: target_entity_path.clone(),
                    });
                }

                out.primary_related_impls.push(RelatedImplSpec::Via {
                    target_entity_path,
                    to_relation_path: format!(
                        "crate::{pivot_snake}::entity::Relation::{right_variant}"
                    ),
                    via_relation_path: format!(
                        "crate::{pivot_snake}::entity::Relation::{left_variant}"
                    ),
                });

                if !is_self && rel.inverse_property.is_some() {
                    let patch = out.inverse_patches.entry(target_file).or_insert_with(|| {
                        InverseEntityPatch {
                            target_pascal: target_pascal.clone(),
                            ..InverseEntityPatch::default()
                        }
                    });
                    patch.related_impls.push(RelatedImplSpec::Via {
                        target_entity_path: current_entity_path.clone(),
                        to_relation_path: format!(
                            "crate::{pivot_snake}::entity::Relation::{left_variant}"
                        ),
                        via_relation_path: format!(
                            "crate::{pivot_snake}::entity::Relation::{right_variant}"
                        ),
                    });
                }
            }
        }
    }

    out
}

pub(crate) fn stage_inverse_and_pivot_edits(
    plan: &mut FileEditPlan,
    dir: &Path,
    current_pascal: &str,
    lowered: &LoweredEntityRelations,
    db_backend: DbBackendKind,
) -> Result<()> {
    for (target_path, patch) in &lowered.inverse_patches {
        if target_path.exists() {
            let before = fs::read_to_string(target_path)
                .with_context(|| format!("failed to read `{}`", target_path.display()))?;
            let (after, changes) = add_entity_changes_to_source(
                &before,
                &patch.columns,
                &patch.relations,
                &patch.related_impls,
                db_backend,
            )?;
            if after != before {
                plan.add_modify(target_path.clone(), before, after, changes);
            }
        } else {
            plan.add_next_step(format!(
                "Target entity `{}` was not found at `{}`; create it and add its inverse relation to `{current_pascal}`.",
                patch.target_pascal,
                target_path.display()
            ));
        }
    }

    let mut pivot_mods_to_wire = Vec::new();
    for pivot in &lowered.pivots {
        let pivot_entity_path = dir.join(&pivot.mod_name).join("entity/mod.rs");
        if !pivot_entity_path.exists() {
            plan.add_create(pivot_entity_path, render_pivot_entity_source(pivot));
        }
        let pivot_mod_path = dir.join(&pivot.mod_name).join("mod.rs");
        if !pivot_mod_path.exists() {
            plan.add_create(
                pivot_mod_path,
                format!(
                    "//! Join entity module for `{}`.\n\npub mod entity;\n",
                    pivot.table_name
                ),
            );
        }
        pivot_mods_to_wire.push(pivot.mod_name.clone());
    }

    if !pivot_mods_to_wire.is_empty() {
        let lib_rs = dir.join("lib.rs");
        if lib_rs.exists() {
            let before = fs::read_to_string(&lib_rs)
                .with_context(|| format!("failed to read `{}`", lib_rs.display()))?;
            let mut current = before.clone();
            let mut all_changes = Vec::new();
            for mod_name in &pivot_mods_to_wire {
                let (next, changes, _) = apply_wiring_to_source(
                    &current,
                    &WireItem::Module {
                        mod_name: mod_name.clone(),
                    },
                );
                current = next;
                all_changes.extend(changes);
            }
            if current != before {
                plan.add_modify(lib_rs, before, current, all_changes);
            }
        } else {
            for mod_name in &pivot_mods_to_wire {
                plan.add_next_step(format!(
                    "Declare `pub mod {mod_name};` inside `src/lib.rs`."
                ));
            }
        }
    }

    Ok(())
}

fn render_pivot_entity_source(pivot: &PivotEntitySpec) -> String {
    let mut s = format!(
        "//! SeaORM join entity for the `{}` table.\n\n",
        pivot.table_name
    );
    s.push_str("use sea_orm::entity::prelude::*;\n\n");
    let _ = writeln!(s, "/// Join row model for `{}`.", pivot.table_name);
    s.push_str("#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]\n");
    let _ = writeln!(s, "#[sea_orm(table_name = \"{}\")]", pivot.table_name);
    s.push_str("pub struct Model {\n");
    let _ = writeln!(
        s,
        "    /// `{}` foreign key (composite primary key).",
        pivot.left_col
    );
    s.push_str("    #[sea_orm(primary_key, auto_increment = false)]\n");
    let _ = writeln!(s, "    pub {}: Uuid,", pivot.left_col);
    let _ = writeln!(
        s,
        "    /// `{}` foreign key (composite primary key).",
        pivot.right_col
    );
    s.push_str("    #[sea_orm(primary_key, auto_increment = false)]\n");
    let _ = writeln!(s, "    pub {}: Uuid,", pivot.right_col);
    s.push_str("}\n\n");

    let _ = writeln!(s, "/// Relations for `{}`.", pivot.table_name);
    s.push_str("#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]\n");
    s.push_str("pub enum Relation {\n");

    let left_rel = SeaOrmRelationVariant::BelongsTo {
        variant: pivot.left_variant.clone(),
        target_entity_path: pivot.left_entity_path.clone(),
        from_column_variant: to_pascal_case(&pivot.left_col),
        to_column_variant: "Id".to_owned(),
        on_delete: Some("Cascade".to_owned()),
    };
    for line in left_rel.render_lines() {
        let _ = writeln!(s, "{line}");
    }

    let right_rel = SeaOrmRelationVariant::BelongsTo {
        variant: pivot.right_variant.clone(),
        target_entity_path: pivot.right_entity_path.clone(),
        from_column_variant: to_pascal_case(&pivot.right_col),
        to_column_variant: "Id".to_owned(),
        on_delete: Some("Cascade".to_owned()),
    };
    for line in right_rel.render_lines() {
        let _ = writeln!(s, "{line}");
    }

    s.push_str("}\n");

    if pivot.left_entity_path != pivot.right_entity_path {
        let left_related = RelatedImplSpec::Direct {
            target_entity_path: pivot.left_entity_path.clone(),
            relation_variant: pivot.left_variant.clone(),
        };
        let right_related = RelatedImplSpec::Direct {
            target_entity_path: pivot.right_entity_path.clone(),
            relation_variant: pivot.right_variant.clone(),
        };
        s.push('\n');
        s.push_str(&left_related.render_block());
        s.push_str("\n\n");
        s.push_str(&right_related.render_block());
        s.push('\n');
    }

    s.push_str("\nimpl ActiveModelBehavior for ActiveModel {}\n");
    s
}

/// Builds a [`FileEditPlan`] for scaffolding a new `SeaORM` entity, including any inverse entity
/// updates and `ManyToMany` pivot entities in a single plan.
///
/// # Errors
///
/// Returns an error if the entity name is invalid or an existing inverse entity file cannot be
/// read or parsed.
pub fn plan_new_entity(opts: &MakeEntityOptions) -> Result<FileEditPlan> {
    let pascal = to_pascal_case(&opts.name);
    if !is_valid_rust_ident(&pascal) {
        bail!("invalid entity name `{}`", opts.name);
    }
    let snake = to_snake_case(&pascal);
    let lowered = lower_entity_relations(&opts.dir, &pascal, &opts.relations);
    let primary_file = render_entity_file(opts, &lowered)?;

    let mut plan = FileEditPlan::new(format!("Create entity `{pascal}`"));
    plan.add_generated_files(&opts.dir, &[primary_file]);

    stage_inverse_and_pivot_edits(&mut plan, &opts.dir, &pascal, &lowered, opts.db_backend)?;

    if opts
        .columns
        .iter()
        .any(|c| matches!(c.kind, EntityColumnKind::Array))
    {
        plan.add_next_step(
            "Ensure the `postgres-array` feature is enabled on `sea-orm` in `Cargo.toml`.",
        );
    }
    plan.add_next_step(format!(
        "Declare `pub mod entity;` inside `src/{snake}/mod.rs`."
    ));
    plan.add_next_step("Run `veyrheim migrations:diff` to generate a SQL migration.");

    Ok(plan)
}

/// Renders the primary `SeaORM` `DeriveEntityModel` file without touching disk.
///
/// # Errors
///
/// Returns an error if `opts.name` is not a valid Rust identifier.
pub fn generate_entity_files(opts: &MakeEntityOptions) -> Result<Vec<GeneratedFile>> {
    let pascal = to_pascal_case(&opts.name);
    if !is_valid_rust_ident(&pascal) {
        bail!("invalid entity name `{}`", opts.name);
    }
    let lowered = lower_entity_relations(&opts.dir, &pascal, &opts.relations);
    Ok(vec![render_entity_file(opts, &lowered)?])
}

#[allow(clippy::too_many_lines)]
fn render_entity_file(
    opts: &MakeEntityOptions,
    lowered: &LoweredEntityRelations,
) -> Result<GeneratedFile> {
    let pascal = to_pascal_case(&opts.name);
    if !is_valid_rust_ident(&pascal) {
        bail!("invalid entity name `{}`", opts.name);
    }
    let snake = to_snake_case(&pascal);
    let table_name = opts.table_name.clone().unwrap_or_else(|| pluralize(&snake));

    let mut all_columns = Vec::new();
    let mut seen_col_names = BTreeSet::new();
    seen_col_names.insert("id".to_owned());

    for col in &opts.columns {
        if seen_col_names.insert(col.name.clone()) {
            all_columns.push(col.clone());
        }
    }
    for col in &lowered.primary_columns {
        if seen_col_names.insert(col.name.clone()) {
            all_columns.push(col.clone());
        }
    }

    if all_columns.is_empty()
        && lowered.primary_relations.is_empty()
        && lowered.primary_related_impls.is_empty()
    {
        all_columns.push(EntityColumn {
            name: "name".to_owned(),
            kind: EntityColumnKind::String { length: None },
            nullable: false,
            unique: false,
        });
    }

    let mut s = format!("//! SeaORM entity for the `{table_name}` table.\n\n");

    let mut chrono_items = BTreeSet::new();
    if all_columns.iter().any(EntityColumn::needs_chrono_datetime) {
        chrono_items.insert("DateTime");
        chrono_items.insert("Utc");
    }
    if all_columns
        .iter()
        .any(EntityColumn::needs_chrono_naive_date)
    {
        chrono_items.insert("NaiveDate");
    }
    if all_columns
        .iter()
        .any(EntityColumn::needs_chrono_naive_time)
    {
        chrono_items.insert("NaiveTime");
    }
    if !chrono_items.is_empty() {
        let items: Vec<&str> = chrono_items.into_iter().collect();
        if items.len() == 1 {
            let _ = writeln!(s, "use chrono::{};", items[0]);
        } else {
            let _ = writeln!(s, "use chrono::{{{}}};", items.join(", "));
        }
    }

    if all_columns.iter().any(EntityColumn::needs_decimal) {
        s.push_str("use rust_decimal::Decimal;\n");
    }
    s.push_str("use sea_orm::entity::prelude::*;\n\n");

    let has_float = all_columns.iter().any(EntityColumn::is_float);
    let _ = writeln!(s, "/// Database row model for `{pascal}`.");
    if has_float {
        s.push_str("#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]\n");
    } else {
        s.push_str("#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]\n");
    }
    let _ = writeln!(s, "#[sea_orm(table_name = \"{table_name}\")]");
    s.push_str("pub struct Model {\n");
    s.push_str(
        "    /// Time-ordered UUID v7 primary key.\n    #[sea_orm(primary_key, auto_increment = false)]\n    pub id: Uuid,\n",
    );

    for col in &all_columns {
        let col_type = col.rust_type();
        let _ = writeln!(s, "    /// `{}` column.", col.name);
        if let Some(attr) = col.sea_orm_attr(opts.db_backend) {
            let _ = writeln!(s, "    {attr}");
        }
        let _ = writeln!(s, "    pub {}: {col_type},", col.name);
    }
    s.push_str("}\n\n");

    let _ = writeln!(s, "/// Relations for `{table_name}`.");
    s.push_str("#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]\n");
    let mut deduped_relations = Vec::new();
    let mut seen_rel_variants = BTreeSet::new();
    for rel in &lowered.primary_relations {
        if seen_rel_variants.insert(rel.variant_name().to_owned()) {
            deduped_relations.push(rel);
        }
    }
    if deduped_relations.is_empty() {
        s.push_str("pub enum Relation {}\n");
    } else {
        s.push_str("pub enum Relation {\n");
        for rel in deduped_relations {
            for line in rel.render_lines() {
                let _ = writeln!(s, "{line}");
            }
        }
        s.push_str("}\n");
    }

    let mut seen_related_targets = BTreeSet::new();
    for spec in &lowered.primary_related_impls {
        if seen_related_targets.insert(spec.target_entity_path().to_owned()) {
            s.push('\n');
            s.push_str(&spec.render_block());
            s.push('\n');
        }
    }

    s.push_str("\nimpl ActiveModelBehavior for ActiveModel {}\n");

    Ok(GeneratedFile {
        relative_path: PathBuf::from(format!("{snake}/entity/mod.rs")),
        contents: s,
    })
}

/// Writes the generated entity file to `opts.dir`.
///
/// # Errors
///
/// Returns an error if validation or writing fails.
pub fn create_entity(opts: &MakeEntityOptions) -> Result<MakerOutput> {
    let files = generate_entity_files(opts)?;
    let written = write_generated_files(&opts.dir, &files, opts.force)?;
    let snake = to_snake_case(&to_pascal_case(&opts.name));
    let mut output = MakerOutput {
        written,
        wire_report: None,
        summary: String::new(),
    };
    output.summary = format_maker_summary(
        &output,
        &[format!(
            "Declare `pub mod entity;` inside `src/{snake}/mod.rs`."
        )],
    );
    Ok(output)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use crate::console::Console;
    use crate::makers::updater::plan_entity_changes;
    use crate::project_index::IndexedEntity;
    use crate::prompt::{IoPrompter, NonInteractivePrompter};

    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "veyrheim_cli_entity_{label}_{}_{}",
            std::process::id(),
            uuid::Uuid::now_v7()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn db_specific_catalogs_and_suggestions_have_no_duplicates() {
        let sqlite = build_entity_type_suggestions(DbBackendKind::Sqlite);
        assert!(sqlite.contains(&"string".to_owned()));
        assert!(!sqlite.contains(&"String".to_owned()));
        assert!(!sqlite.contains(&"jsonb".to_owned()));
        assert!(!sqlite.contains(&"array".to_owned()));
        assert!(!sqlite.contains(&"smallint".to_owned()));
        assert!(!sqlite.contains(&"unsigned_int".to_owned()));

        let pg = build_entity_type_suggestions(DbBackendKind::Postgres);
        assert!(pg.contains(&"jsonb".to_owned()));
        assert!(pg.contains(&"array".to_owned()));
        assert!(pg.contains(&"smallint".to_owned()));
        assert!(!pg.contains(&"unsigned_int".to_owned()));

        let mysql = build_entity_type_suggestions(DbBackendKind::Mysql);
        assert!(mysql.contains(&"unsigned_int".to_owned()));
        assert!(mysql.contains(&"unsigned_bigint".to_owned()));
        assert!(mysql.contains(&"smallint".to_owned()));
        assert!(!mysql.contains(&"jsonb".to_owned()));
        assert!(!mysql.contains(&"array".to_owned()));

        let pg_table = render_entity_types_table(DbBackendKind::Postgres, Theme::plain());
        assert!(pg_table.contains("JSONB"));
        assert!(pg_table.contains("TEXT[]"));
        assert!(!pg_table.contains("INT UNSIGNED"));

        let mysql_table = render_entity_types_table(DbBackendKind::Mysql, Theme::plain());
        assert!(mysql_table.contains("BINARY(16)"));
        assert!(mysql_table.contains("INT UNSIGNED"));
        assert!(!mysql_table.contains("JSONB"));
    }

    #[test]
    fn generates_entity_with_belongs_to_and_rich_fields() {
        let (columns, relations) = lower_cli_fields_and_belongs_to(
            &FieldSpec::parse_csv("title:String,author:Iri<Author>,price:Decimal").unwrap(),
            &["Author".to_owned()],
        );
        let opts = MakeEntityOptions {
            name: "Book".to_owned(),
            table_name: Some("books".to_owned()),
            dir: PathBuf::from("src"),
            db_backend: DbBackendKind::Sqlite,
            columns,
            relations,
            force: false,
        };
        let files = generate_entity_files(&opts).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].relative_path, Path::new("book/entity/mod.rs"));
        let src = &files[0].contents;
        syn::parse_file(src).unwrap();
        assert!(src.contains("#[sea_orm(table_name = \"books\")]"));
        assert!(src.contains("#[sea_orm(primary_key, auto_increment = false)]"));
        assert!(src.contains("pub id: Uuid,"));
        assert!(src.contains("pub author_id: Uuid,"));
        assert!(src.contains(
            "#[sea_orm(column_type = \"Decimal(Some((19, 4)))\")]\n    pub price: Decimal,"
        ));
        assert!(src.contains("belongs_to = \"crate::author::entity::Entity\""));
        assert!(src.contains("impl Related<crate::author::entity::Entity> for Entity"));
    }

    #[test]
    fn generates_column_options_and_omits_eq_for_float() {
        let opts = MakeEntityOptions {
            name: "Product".to_owned(),
            table_name: None,
            dir: PathBuf::from("src"),
            db_backend: DbBackendKind::Postgres,
            columns: vec![
                EntityColumn {
                    name: "sku".to_owned(),
                    kind: EntityColumnKind::String { length: Some(64) },
                    nullable: false,
                    unique: true,
                },
                EntityColumn {
                    name: "description".to_owned(),
                    kind: EntityColumnKind::Text,
                    nullable: true,
                    unique: false,
                },
                EntityColumn {
                    name: "price".to_owned(),
                    kind: EntityColumnKind::Decimal {
                        precision: 10,
                        scale: 2,
                    },
                    nullable: false,
                    unique: false,
                },
                EntityColumn {
                    name: "weight".to_owned(),
                    kind: EntityColumnKind::Float,
                    nullable: false,
                    unique: false,
                },
                EntityColumn {
                    name: "metadata".to_owned(),
                    kind: EntityColumnKind::JsonBinary,
                    nullable: true,
                    unique: false,
                },
                EntityColumn {
                    name: "tags".to_owned(),
                    kind: EntityColumnKind::Array,
                    nullable: false,
                    unique: false,
                },
                EntityColumn {
                    name: "opens_at".to_owned(),
                    kind: EntityColumnKind::Time,
                    nullable: false,
                    unique: false,
                },
            ],
            relations: Vec::new(),
            force: false,
        };

        let plan = plan_new_entity(&opts).unwrap();
        assert!(plan.next_steps.iter().any(|s| s.contains("postgres-array")));

        let files = generate_entity_files(&opts).unwrap();
        let src = &files[0].contents;
        syn::parse_file(src).unwrap();
        assert!(src.contains("#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]"));
        assert!(!src.contains("PartialEq, Eq, DeriveEntityModel"));
        assert!(src.contains("use chrono::NaiveTime;"));
        assert!(src.contains("use rust_decimal::Decimal;"));
        assert!(src.contains("#[sea_orm(column_type = \"String(StringLen::N(64))\", unique)]"));
        assert!(
            src.contains(
                "#[sea_orm(column_type = \"Text\")]\n    pub description: Option<String>,"
            )
        );
        assert!(src.contains(
            "#[sea_orm(column_type = \"Decimal(Some((10, 2)))\")]\n    pub price: Decimal,"
        ));
        assert!(src.contains("pub weight: f64,"));
        assert!(
            src.contains(
                "#[sea_orm(column_type = \"JsonBinary\")]\n    pub metadata: Option<Json>,"
            )
        );
        assert!(src.contains("pub tags: Vec<String>,"));
    }

    struct ScriptedInput(Vec<String>);

    impl ScriptedInput {
        fn new() -> Self {
            Self(Vec::new())
        }

        fn enter(mut self, value: &str) -> Self {
            self.0.push(value.to_owned());
            self
        }

        fn accept_default(mut self) -> Self {
            self.0.push(String::new());
            self
        }

        fn confirm(mut self, yes: bool) -> Self {
            self.0.push(if yes { "y" } else { "n" }.to_owned());
            self
        }

        fn finish_fields(self) -> Self {
            self.accept_default()
        }

        fn into_cursor(self) -> Cursor<String> {
            let mut joined = self.0.join("\n");
            joined.push('\n');
            Cursor::new(joined)
        }
    }

    #[test]
    fn sqlite_skips_length_and_rejects_unsupported_types_in_wizard() {
        let dir = temp_dir("sqlite_wizard");
        let input = ScriptedInput::new()
            .enter("Note")
            .enter("title")
            .accept_default()
            .confirm(false)
            .confirm(false)
            .enter("meta")
            .enter("jsonb")
            .enter("json")
            .confirm(true)
            .finish_fields()
            .into_cursor();
        let mut out = Vec::new();
        let mut prompter = IoPrompter::new(input, &mut out, true);

        let res = resolve_entity_wizard(
            &mut prompter,
            &ProjectIndex::default(),
            DbBackendKind::Sqlite,
            Theme::plain(),
            None,
            None,
            dir.clone(),
            None,
            &[],
            false,
        )
        .unwrap();

        let rendered = String::from_utf8(out).unwrap();
        assert!(rendered.contains("Database backend: sqlite"));
        assert!(!rendered.contains("Field length"));
        assert!(rendered.contains("not supported on `sqlite`"));

        let EntityResolution::Create(opts) = res else {
            panic!("expected Create");
        };
        assert_eq!(opts.columns.len(), 2);
        assert_eq!(
            opts.columns[0],
            EntityColumn {
                name: "title".to_owned(),
                kind: EntityColumnKind::String { length: None },
                nullable: false,
                unique: false,
            }
        );
        assert_eq!(
            opts.columns[1],
            EntityColumn {
                name: "meta".to_owned(),
                kind: EntityColumnKind::Json,
                nullable: true,
                unique: false,
            }
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn postgres_wizard_prompts_length_precision_scale_and_inferred_defaults() {
        let dir = temp_dir("pg_wizard");
        let input = ScriptedInput::new()
            .enter("Product")
            .enter("sku")
            .accept_default()
            .enter("120")
            .confirm(false)
            .confirm(true)
            .enter("price")
            .accept_default()
            .enter("12")
            .enter("4")
            .confirm(false)
            .confirm(false)
            .enter("createdAt")
            .accept_default()
            .confirm(false)
            .confirm(false)
            .enter("isActive")
            .accept_default()
            .confirm(false)
            .enter("metadata")
            .accept_default()
            .confirm(true)
            .finish_fields()
            .into_cursor();
        let mut out = Vec::new();
        let mut prompter = IoPrompter::new(input, &mut out, true);

        let res = resolve_entity_wizard(
            &mut prompter,
            &ProjectIndex::default(),
            DbBackendKind::Postgres,
            Theme::plain(),
            None,
            None,
            dir.clone(),
            None,
            &[],
            false,
        )
        .unwrap();

        let EntityResolution::Create(opts) = res else {
            panic!("expected Create");
        };
        assert_eq!(opts.columns.len(), 5);
        assert_eq!(
            opts.columns[0].kind,
            EntityColumnKind::String { length: Some(120) }
        );
        assert!(opts.columns[0].unique);
        assert_eq!(
            opts.columns[1].kind,
            EntityColumnKind::Decimal {
                precision: 12,
                scale: 4,
            }
        );
        assert_eq!(opts.columns[2].name, "created_at");
        assert_eq!(opts.columns[2].kind, EntityColumnKind::DateTime);
        assert_eq!(opts.columns[3].name, "is_active");
        assert_eq!(opts.columns[3].kind, EntityColumnKind::Boolean);
        assert_eq!(opts.columns[4].kind, EntityColumnKind::JsonBinary);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn all_four_relation_kinds_update_inverses_create_pivot_and_parse_with_syn() {
        let dir = temp_dir("all_relations");
        fs::write(dir.join("lib.rs"), "pub mod author;\npub mod tag;\n").unwrap();

        for name in ["Author", "Profile", "Tag"] {
            create_entity(&MakeEntityOptions {
                name: name.to_owned(),
                table_name: None,
                dir: dir.clone(),
                db_backend: DbBackendKind::Postgres,
                columns: vec![EntityColumn {
                    name: "name".to_owned(),
                    kind: EntityColumnKind::String { length: Some(255) },
                    nullable: false,
                    unique: false,
                }],
                relations: Vec::new(),
                force: false,
            })
            .unwrap();
        }

        let book_opts = MakeEntityOptions {
            name: "Book".to_owned(),
            table_name: None,
            dir: dir.clone(),
            db_backend: DbBackendKind::Postgres,
            columns: vec![EntityColumn {
                name: "title".to_owned(),
                kind: EntityColumnKind::String { length: Some(255) },
                nullable: false,
                unique: false,
            }],
            relations: vec![
                EntityRelationSpec {
                    property_name: "author".to_owned(),
                    target_entity: "Author".to_owned(),
                    kind: RelationKind::ManyToOne,
                    nullable: false,
                    inverse_property: Some("books".to_owned()),
                },
                EntityRelationSpec {
                    property_name: "reviews".to_owned(),
                    target_entity: "Review".to_owned(),
                    kind: RelationKind::OneToMany,
                    nullable: false,
                    inverse_property: Some("book".to_owned()),
                },
                EntityRelationSpec {
                    property_name: "profile".to_owned(),
                    target_entity: "Profile".to_owned(),
                    kind: RelationKind::OneToOne,
                    nullable: true,
                    inverse_property: Some("book".to_owned()),
                },
                EntityRelationSpec {
                    property_name: "tags".to_owned(),
                    target_entity: "Tag".to_owned(),
                    kind: RelationKind::ManyToMany,
                    nullable: false,
                    inverse_property: Some("books".to_owned()),
                },
            ],
            force: false,
        };

        let plan = plan_new_entity(&book_opts).unwrap();
        assert!(
            plan.next_steps
                .iter()
                .any(|s| s.contains("Review") && s.contains("was not found"))
        );

        let mut non_int = NonInteractivePrompter;
        let outcome = plan
            .confirm_and_apply(&mut non_int, &Console::plain(), false, true)
            .unwrap();
        assert!(outcome.applied);

        for path in outcome.created.iter().chain(outcome.modified.iter()) {
            let contents = fs::read_to_string(path).unwrap();
            syn::parse_file(&contents).unwrap_or_else(|e| {
                panic!("{} must parse with syn: {e}\n{contents}", path.display())
            });
        }

        let book_src = fs::read_to_string(dir.join("book/entity/mod.rs")).unwrap();
        assert!(book_src.contains("pub author_id: Uuid,"));
        assert!(book_src.contains("#[sea_orm(unique)]\n    pub profile_id: Option<Uuid>,"));
        assert!(book_src.contains("belongs_to = \"crate::author::entity::Entity\""));
        assert!(book_src.contains("has_many = \"crate::review::entity::Entity\""));
        assert!(book_src.contains("belongs_to = \"crate::profile::entity::Entity\""));
        assert!(book_src.contains("impl Related<crate::author::entity::Entity> for Entity"));
        assert!(book_src.contains("impl Related<crate::review::entity::Entity> for Entity"));
        assert!(book_src.contains("impl Related<crate::profile::entity::Entity> for Entity"));
        assert!(book_src.contains("impl Related<crate::tag::entity::Entity> for Entity"));
        assert!(book_src.contains("crate::book_tag::entity::Relation::Tag.def()"));
        assert!(book_src.contains("Some(crate::book_tag::entity::Relation::Book.def().rev())"));

        let author_src = fs::read_to_string(dir.join("author/entity/mod.rs")).unwrap();
        assert!(author_src.contains("has_many = \"crate::book::entity::Entity\""));
        assert!(author_src.contains("impl Related<crate::book::entity::Entity> for Entity"));

        let profile_src = fs::read_to_string(dir.join("profile/entity/mod.rs")).unwrap();
        assert!(profile_src.contains("has_one = \"crate::book::entity::Entity\""));
        assert!(profile_src.contains("impl Related<crate::book::entity::Entity> for Entity"));

        let tag_src = fs::read_to_string(dir.join("tag/entity/mod.rs")).unwrap();
        assert!(tag_src.contains("impl Related<crate::book::entity::Entity> for Entity"));
        assert!(tag_src.contains("crate::book_tag::entity::Relation::Book.def()"));
        assert!(tag_src.contains("Some(crate::book_tag::entity::Relation::Tag.def().rev())"));

        let pivot_src = fs::read_to_string(dir.join("book_tag/entity/mod.rs")).unwrap();
        assert!(pivot_src.contains("#[sea_orm(table_name = \"book_tags\")]"));
        assert!(pivot_src.contains("pub book_id: Uuid,"));
        assert!(pivot_src.contains("pub tag_id: Uuid,"));
        assert!(pivot_src.contains("on_delete = \"Cascade\""));
        assert!(pivot_src.contains("impl Related<crate::book::entity::Entity> for Entity"));
        assert!(pivot_src.contains("impl Related<crate::tag::entity::Entity> for Entity"));

        let lib_rs = fs::read_to_string(dir.join("lib.rs")).unwrap();
        assert!(lib_rs.contains("pub mod book_tag;"));

        let plan_again = plan_entity_changes(
            &dir,
            "Book",
            DbBackendKind::Postgres,
            &book_opts.columns,
            &book_opts.relations,
        )
        .unwrap();
        assert!(plan_again.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn interactive_relation_wizard_infers_entity_and_cardinality() {
        let dir = temp_dir("wizard_rel");
        let index = ProjectIndex {
            entities: vec![
                IndexedEntity {
                    name: "Author".to_owned(),
                    table_name: "authors".to_owned(),
                    file_path: dir.join("author/entity/mod.rs"),
                    columns: Vec::new(),
                    relations: Vec::new(),
                },
                IndexedEntity {
                    name: "Review".to_owned(),
                    table_name: "reviews".to_owned(),
                    file_path: dir.join("review/entity/mod.rs"),
                    columns: Vec::new(),
                    relations: Vec::new(),
                },
            ],
            ..ProjectIndex::default()
        };

        let input = ScriptedInput::new()
            .enter("Book")
            .enter("author")
            .accept_default()
            .accept_default()
            .accept_default()
            .confirm(false)
            .confirm(true)
            .accept_default()
            .enter("reviews")
            .accept_default()
            .accept_default()
            .accept_default()
            .accept_default()
            .confirm(false)
            .finish_fields()
            .into_cursor();
        let mut out = Vec::new();
        let mut prompter = IoPrompter::new(input, &mut out, true);

        let res = resolve_entity_wizard(
            &mut prompter,
            &index,
            DbBackendKind::Sqlite,
            Theme::plain(),
            None,
            None,
            dir.clone(),
            None,
            &[],
            false,
        )
        .unwrap();

        let EntityResolution::Create(opts) = res else {
            panic!("expected Create");
        };
        assert_eq!(opts.relations.len(), 2);
        assert_eq!(opts.relations[0].target_entity, "Author");
        assert_eq!(opts.relations[0].kind, RelationKind::ManyToOne);
        assert_eq!(opts.relations[0].inverse_property.as_deref(), Some("books"));
        assert_eq!(opts.relations[1].target_entity, "Review");
        assert_eq!(opts.relations[1].kind, RelationKind::OneToMany);
        assert_eq!(opts.relations[1].inverse_property.as_deref(), Some("book"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn consolidates_multiple_inverse_relations_and_handles_self_many_to_many() {
        let dir = temp_dir("consolidate_and_self_m2m");
        create_entity(&MakeEntityOptions {
            name: "User".to_owned(),
            table_name: None,
            dir: dir.clone(),
            db_backend: DbBackendKind::Mysql,
            columns: vec![EntityColumn {
                name: "email".to_owned(),
                kind: EntityColumnKind::String { length: Some(180) },
                nullable: false,
                unique: true,
            }],
            relations: Vec::new(),
            force: false,
        })
        .unwrap();

        let article_opts = MakeEntityOptions {
            name: "Article".to_owned(),
            table_name: None,
            dir: dir.clone(),
            db_backend: DbBackendKind::Mysql,
            columns: vec![EntityColumn {
                name: "title".to_owned(),
                kind: EntityColumnKind::String { length: Some(255) },
                nullable: false,
                unique: false,
            }],
            relations: vec![
                EntityRelationSpec {
                    property_name: "author".to_owned(),
                    target_entity: "User".to_owned(),
                    kind: RelationKind::ManyToOne,
                    nullable: false,
                    inverse_property: Some("authored_articles".to_owned()),
                },
                EntityRelationSpec {
                    property_name: "editor".to_owned(),
                    target_entity: "User".to_owned(),
                    kind: RelationKind::ManyToOne,
                    nullable: true,
                    inverse_property: Some("edited_articles".to_owned()),
                },
                EntityRelationSpec {
                    property_name: "related_articles".to_owned(),
                    target_entity: "Article".to_owned(),
                    kind: RelationKind::ManyToMany,
                    nullable: false,
                    inverse_property: None,
                },
            ],
            force: false,
        };

        let plan = plan_new_entity(&article_opts).unwrap();
        let user_edits: Vec<_> = plan
            .edits
            .iter()
            .filter(|e| e.path() == dir.join("user/entity/mod.rs"))
            .collect();
        assert_eq!(
            user_edits.len(),
            1,
            "multiple relations targeting the same inverse entity must consolidate into one FileEdit::Modify"
        );

        let mut non_int = NonInteractivePrompter;
        let outcome = plan
            .confirm_and_apply(&mut non_int, &Console::plain(), false, true)
            .unwrap();
        assert!(outcome.applied);

        let user_src = fs::read_to_string(dir.join("user/entity/mod.rs")).unwrap();
        syn::parse_file(&user_src).unwrap();
        assert!(user_src.contains("AuthoredArticles,"));
        assert!(user_src.contains("EditedArticles,"));

        let pivot_src = fs::read_to_string(dir.join("article_article/entity/mod.rs")).unwrap();
        syn::parse_file(&pivot_src).unwrap();
        assert!(pivot_src.contains("pub source_article_id: Uuid,"));
        assert!(pivot_src.contains("pub target_article_id: Uuid,"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn self_referencing_one_to_many_keeps_fk_on_same_entity() {
        let dir = temp_dir("self_o2m");
        let tree_opts = MakeEntityOptions {
            name: "Category".to_owned(),
            table_name: None,
            dir: dir.clone(),
            db_backend: DbBackendKind::Postgres,
            columns: vec![EntityColumn {
                name: "name".to_owned(),
                kind: EntityColumnKind::String { length: Some(100) },
                nullable: false,
                unique: false,
            }],
            relations: vec![EntityRelationSpec {
                property_name: "children".to_owned(),
                target_entity: "Category".to_owned(),
                kind: RelationKind::OneToMany,
                nullable: true,
                inverse_property: Some("parent".to_owned()),
            }],
            force: false,
        };
        let tree_plan = plan_new_entity(&tree_opts).unwrap();
        assert!(
            !tree_plan
                .next_steps
                .iter()
                .any(|s| s.contains("was not found")),
            "self-referencing OneToMany must not warn about missing target"
        );
        let mut non_int = NonInteractivePrompter;
        let tree_outcome = tree_plan
            .confirm_and_apply(&mut non_int, &Console::plain(), false, true)
            .unwrap();
        assert_eq!(tree_outcome.created.len(), 1);
        let cat_src = fs::read_to_string(dir.join("category/entity/mod.rs")).unwrap();
        syn::parse_file(&cat_src).unwrap();
        assert!(cat_src.contains("pub parent_id: Option<Uuid>,"));
        assert!(cat_src.contains("has_many = \"crate::category::entity::Entity\""));
        assert!(cat_src.contains("from = \"Column::ParentId\""));

        let _ = fs::remove_dir_all(&dir);
    }
}
