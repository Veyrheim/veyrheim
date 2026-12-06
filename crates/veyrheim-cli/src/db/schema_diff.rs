//! `syn`-based `SeaORM` entity scanner, live database schema introspection, SQL diff
//! generation (`migrations:diff`), and schema validation (`db:schema:validate`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use sea_orm::{ConnectionTrait, Database, FromQueryResult, JsonValue, Statement};
use serde::Serialize;
use syn::{Attribute, Expr, Fields, GenericArgument, Item, Lit, PathArguments, Type};

use crate::console::Console;
use crate::db::migrations::generate_migration;
use crate::db::{DbBackendKind, parse_database_url, quote_ident, redact_database_url};
use crate::output::{OutputFormat, Table};
use crate::project::ProjectContext;
use crate::theme::Theme;

/// Column specification extracted from a `SeaORM` `DeriveEntityModel` struct field.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EntityColumnSpec {
    /// Database column name.
    pub name: String,
    /// Normalized Rust field type string (e.g. `Uuid`, `Option<String>`).
    pub rust_type: String,
    /// Dialect-specific SQL type string (e.g. `TEXT`, `UUID`, `INTEGER`).
    pub sql_type: String,
    /// Whether the column is part of the primary key.
    pub primary_key: bool,
    /// Whether the column uses auto-increment (defaults to `true` for integer PKs unless disabled).
    pub auto_increment: bool,
    /// Whether the column allows `NULL` values.
    pub nullable: bool,
    /// Whether the column has a `UNIQUE` constraint.
    pub unique: bool,
}

/// Table specification extracted from a `SeaORM` `DeriveEntityModel` struct.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EntityTableSpec {
    /// Database table name from `#[sea_orm(table_name = "...")]`.
    pub table_name: String,
    /// Rust struct name (typically `Model`).
    pub struct_name: String,
    /// Source file where the entity struct was defined.
    pub source_file: PathBuf,
    /// Columns declared on the entity struct in declaration order.
    pub columns: Vec<EntityColumnSpec>,
}

/// Scans all `.rs` files under `src_dir` for `SeaORM` `DeriveEntityModel` structs.
///
/// Maps Rust field types and `#[sea_orm(...)]` attributes into dialect-accurate SQL column
/// definitions for `backend`.
///
/// # Errors
///
/// Returns an error if a `.rs` file cannot be read or parsed with `syn`.
pub fn scan_sea_orm_entities(
    src_dir: &Path,
    backend: DbBackendKind,
) -> Result<Vec<EntityTableSpec>> {
    if !src_dir.is_dir() {
        return Ok(Vec::new());
    }

    let mut rust_files = Vec::new();
    collect_rs_files(src_dir, &mut rust_files);
    rust_files.sort();

    let mut tables = Vec::new();
    for file in rust_files {
        let content = fs::read_to_string(&file)
            .with_context(|| format!("failed to read `{}`", file.display()))?;
        let parsed = syn::parse_file(&content)
            .with_context(|| format!("failed to parse Rust file `{}`", file.display()))?;
        extract_entities_from_items(&parsed.items, &file, backend, &mut tables);
    }

    tables.sort_by(|a, b| a.table_name.cmp(&b.table_name));
    Ok(tables)
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

fn extract_entities_from_items(
    items: &[Item],
    source_file: &Path,
    backend: DbBackendKind,
    out: &mut Vec<EntityTableSpec>,
) {
    for item in items {
        match item {
            Item::Struct(item_struct) => {
                if !crate::project_index::has_derive(&item_struct.attrs, "DeriveEntityModel") {
                    continue;
                }
                let Some(table_name) = extract_table_name(&item_struct.attrs) else {
                    continue;
                };
                let Fields::Named(named) = &item_struct.fields else {
                    continue;
                };

                let mut columns = Vec::new();
                for field in &named.named {
                    let Some(ident) = &field.ident else {
                        continue;
                    };
                    let field_attrs = parse_field_sea_orm_attrs(&field.attrs);
                    let col_name = field_attrs.column_name.unwrap_or_else(|| ident.to_string());
                    let (inner_type, is_option) = unwrap_option_type(&field.ty);
                    let rust_type = format_type_string(&field.ty);
                    let mut sql_type = field_attrs
                        .column_type
                        .as_deref()
                        .and_then(|ct| map_column_type_to_sql(ct, backend))
                        .unwrap_or_else(|| map_rust_type_to_sql(inner_type, backend));
                    if backend == DbBackendKind::Mysql
                        && (field_attrs.unique || field_attrs.primary_key)
                        && sql_type == "TEXT"
                    {
                        "VARCHAR(255)".clone_into(&mut sql_type);
                    }
                    let nullable = is_option || field_attrs.nullable;
                    let is_int = is_integer_type(inner_type);
                    let auto_increment = field_attrs
                        .auto_increment
                        .unwrap_or(field_attrs.primary_key && is_int);

                    columns.push(EntityColumnSpec {
                        name: col_name,
                        rust_type,
                        sql_type,
                        primary_key: field_attrs.primary_key,
                        auto_increment,
                        nullable,
                        unique: field_attrs.unique,
                    });
                }

                out.push(EntityTableSpec {
                    table_name,
                    struct_name: item_struct.ident.to_string(),
                    source_file: source_file.to_path_buf(),
                    columns,
                });
            }
            Item::Mod(item_mod) => {
                if let Some((_, mod_items)) = &item_mod.content {
                    extract_entities_from_items(mod_items, source_file, backend, out);
                }
            }
            _ => {}
        }
    }
}

fn extract_table_name(attrs: &[Attribute]) -> Option<String> {
    for attr in attrs {
        if !attr.path().is_ident("sea_orm") {
            continue;
        }
        let mut table_name = None;
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("table_name")
                && let Ok(val) = meta.value()
                && let Ok(Expr::Lit(expr_lit)) = val.parse::<Expr>()
                && let Lit::Str(lit_str) = expr_lit.lit
            {
                table_name = Some(lit_str.value());
            }
            Ok(())
        });
        if table_name.is_some() {
            return table_name;
        }
    }
    None
}

#[derive(Default)]
struct FieldSeaOrmAttrs {
    primary_key: bool,
    auto_increment: Option<bool>,
    column_name: Option<String>,
    column_type: Option<String>,
    unique: bool,
    nullable: bool,
}

fn parse_field_sea_orm_attrs(attrs: &[Attribute]) -> FieldSeaOrmAttrs {
    let mut parsed = FieldSeaOrmAttrs::default();
    for attr in attrs {
        if !attr.path().is_ident("sea_orm") {
            continue;
        }
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("primary_key") {
                parsed.primary_key = true;
            } else if meta.path.is_ident("unique") {
                parsed.unique = true;
            } else if meta.path.is_ident("nullable") {
                parsed.nullable = true;
            } else if meta.path.is_ident("auto_increment") {
                if let Ok(val) = meta.value()
                    && let Ok(Expr::Lit(expr_lit)) = val.parse::<Expr>()
                    && let Lit::Bool(lit_bool) = expr_lit.lit
                {
                    parsed.auto_increment = Some(lit_bool.value());
                }
            } else if meta.path.is_ident("column_name") {
                if let Ok(val) = meta.value()
                    && let Ok(Expr::Lit(expr_lit)) = val.parse::<Expr>()
                    && let Lit::Str(lit_str) = expr_lit.lit
                {
                    parsed.column_name = Some(lit_str.value());
                }
            } else if meta.path.is_ident("column_type") {
                if let Ok(val) = meta.value()
                    && let Ok(Expr::Lit(expr_lit)) = val.parse::<Expr>()
                    && let Lit::Str(lit_str) = expr_lit.lit
                {
                    parsed.column_type = Some(lit_str.value());
                }
            } else if meta.input.peek(syn::Token![=]) {
                let _ = meta
                    .value()
                    .and_then(syn::parse::ParseBuffer::parse::<Expr>);
            }
            Ok(())
        });
    }
    parsed
}

fn unwrap_option_type(ty: &Type) -> (&Type, bool) {
    if let Type::Path(type_path) = ty
        && let Some(last) = type_path.path.segments.last()
        && last.ident == "Option"
        && let PathArguments::AngleBracketed(args) = &last.arguments
        && let Some(GenericArgument::Type(inner)) = args.args.first()
    {
        return (inner, true);
    }
    (ty, false)
}

fn format_type_string(ty: &Type) -> String {
    let Type::Path(type_path) = ty else {
        return "Unknown".to_owned();
    };
    let Some(last) = type_path.path.segments.last() else {
        return "Unknown".to_owned();
    };
    let name = last.ident.to_string();
    match &last.arguments {
        PathArguments::AngleBracketed(args) => {
            let inner: Vec<String> = args
                .args
                .iter()
                .filter_map(|arg| match arg {
                    GenericArgument::Type(t) => Some(format_type_string(t)),
                    _ => None,
                })
                .collect();
            if inner.is_empty() {
                name
            } else {
                format!("{name}<{}>", inner.join(", "))
            }
        }
        _ => name,
    }
}

fn is_integer_type(ty: &Type) -> bool {
    matches!(
        format_type_string(ty).as_str(),
        "i16" | "i32" | "i64" | "u16" | "u32" | "u64"
    )
}

fn is_ascii_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn map_column_type_to_sql(column_type: &str, backend: DbBackendKind) -> Option<String> {
    let normalized: String = column_type.chars().filter(|c| !c.is_whitespace()).collect();

    if let Some(n) = normalized
        .strip_prefix("String(StringLen::N(")
        .and_then(|s| s.strip_suffix("))"))
        .filter(|s| is_ascii_digits(s))
    {
        return Some(match backend {
            DbBackendKind::Sqlite => "TEXT".to_owned(),
            DbBackendKind::Postgres | DbBackendKind::Mysql => format!("VARCHAR({n})"),
        });
    }

    if let Some(n) = normalized
        .strip_prefix("Char(Some(")
        .and_then(|s| s.strip_suffix("))"))
        .filter(|s| is_ascii_digits(s))
    {
        return Some(match backend {
            DbBackendKind::Sqlite => "TEXT".to_owned(),
            DbBackendKind::Postgres | DbBackendKind::Mysql => format!("CHAR({n})"),
        });
    }

    if let Some((p, s)) = normalized
        .strip_prefix("Decimal(Some((")
        .and_then(|s| s.strip_suffix(")))"))
        .and_then(|inner| inner.split_once(','))
        .filter(|(p, s)| is_ascii_digits(p) && is_ascii_digits(s))
    {
        return Some(match backend {
            DbBackendKind::Sqlite => "REAL".to_owned(),
            DbBackendKind::Postgres | DbBackendKind::Mysql => format!("DECIMAL({p}, {s})"),
        });
    }

    if let Some(n) = normalized
        .strip_prefix("Binary(")
        .and_then(|s| s.strip_suffix(')'))
        .or_else(|| {
            normalized
                .strip_prefix("VarBinary(StringLen::N(")
                .and_then(|s| s.strip_suffix("))"))
        })
        .filter(|s| is_ascii_digits(s))
    {
        return Some(match backend {
            DbBackendKind::Sqlite => "BLOB".to_owned(),
            DbBackendKind::Postgres => "BYTEA".to_owned(),
            DbBackendKind::Mysql => format!("VARBINARY({n})"),
        });
    }

    match normalized.as_str() {
        "String(StringLen::None)" | "String(StringLen::Max)" | "Text" => Some("TEXT".to_owned()),
        "Decimal(None)" => Some(match backend {
            DbBackendKind::Sqlite => "REAL".to_owned(),
            DbBackendKind::Postgres | DbBackendKind::Mysql => "DECIMAL".to_owned(),
        }),
        "JsonBinary" => Some(match backend {
            DbBackendKind::Sqlite => "TEXT".to_owned(),
            DbBackendKind::Postgres => "JSONB".to_owned(),
            DbBackendKind::Mysql => "JSON".to_owned(),
        }),
        "Json" => Some(match backend {
            DbBackendKind::Sqlite => "TEXT".to_owned(),
            DbBackendKind::Postgres | DbBackendKind::Mysql => "JSON".to_owned(),
        }),
        _ => None,
    }
}

fn map_rust_type_to_sql(ty: &Type, backend: DbBackendKind) -> String {
    let name = format_type_string(ty);
    match name.as_str() {
        "Uuid" => match backend {
            DbBackendKind::Sqlite => "TEXT",
            DbBackendKind::Postgres => "UUID",
            DbBackendKind::Mysql => "BINARY(16)",
        },
        "i16" => match backend {
            DbBackendKind::Sqlite => "INTEGER",
            DbBackendKind::Postgres | DbBackendKind::Mysql => "SMALLINT",
        },
        "i32" => match backend {
            DbBackendKind::Sqlite | DbBackendKind::Postgres => "INTEGER",
            DbBackendKind::Mysql => "INT",
        },
        "u16" => match backend {
            DbBackendKind::Sqlite | DbBackendKind::Postgres => "INTEGER",
            DbBackendKind::Mysql => "SMALLINT UNSIGNED",
        },
        "u32" => match backend {
            DbBackendKind::Sqlite => "INTEGER",
            DbBackendKind::Postgres => "BIGINT",
            DbBackendKind::Mysql => "INT UNSIGNED",
        },
        "i64" => match backend {
            DbBackendKind::Sqlite => "INTEGER",
            DbBackendKind::Postgres | DbBackendKind::Mysql => "BIGINT",
        },
        "u64" => match backend {
            DbBackendKind::Sqlite => "INTEGER",
            DbBackendKind::Postgres => "BIGINT",
            DbBackendKind::Mysql => "BIGINT UNSIGNED",
        },
        "f32" => match backend {
            DbBackendKind::Sqlite | DbBackendKind::Postgres => "REAL",
            DbBackendKind::Mysql => "FLOAT",
        },
        "f64" => match backend {
            DbBackendKind::Sqlite => "REAL",
            DbBackendKind::Postgres => "DOUBLE PRECISION",
            DbBackendKind::Mysql => "DOUBLE",
        },
        "bool" => match backend {
            DbBackendKind::Sqlite => "INTEGER",
            DbBackendKind::Postgres | DbBackendKind::Mysql => "BOOLEAN",
        },
        "Decimal" => match backend {
            DbBackendKind::Sqlite => "REAL",
            DbBackendKind::Postgres | DbBackendKind::Mysql => "DECIMAL(19, 4)",
        },
        "DateTime<Utc>" | "DateTimeWithTimeZone" | "DateTimeUtc" => match backend {
            DbBackendKind::Sqlite => "TEXT",
            DbBackendKind::Postgres => "TIMESTAMPTZ",
            DbBackendKind::Mysql => "DATETIME(6)",
        },
        "NaiveDate" | "Date" => match backend {
            DbBackendKind::Sqlite => "TEXT",
            DbBackendKind::Postgres | DbBackendKind::Mysql => "DATE",
        },
        "NaiveTime" | "Time" => match backend {
            DbBackendKind::Sqlite => "TEXT",
            DbBackendKind::Postgres | DbBackendKind::Mysql => "TIME",
        },
        "NaiveDateTime" | "DateTime" => match backend {
            DbBackendKind::Sqlite => "TEXT",
            DbBackendKind::Postgres => "TIMESTAMP",
            DbBackendKind::Mysql => "DATETIME",
        },
        "Json" | "Value" => match backend {
            DbBackendKind::Sqlite => "TEXT",
            DbBackendKind::Postgres => "JSONB",
            DbBackendKind::Mysql => "JSON",
        },
        "Vec<u8>" => match backend {
            DbBackendKind::Sqlite | DbBackendKind::Mysql => "BLOB",
            DbBackendKind::Postgres => "BYTEA",
        },
        "Vec<String>" => match backend {
            DbBackendKind::Postgres => "TEXT[]",
            DbBackendKind::Sqlite | DbBackendKind::Mysql => "TEXT",
        },
        _ => "TEXT",
    }
    .to_owned()
}

/// Column metadata introspected from a live database table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DbColumnInfo {
    /// Column name.
    pub name: String,
    /// Raw SQL data type reported by the database.
    pub data_type: String,
    /// Whether the column accepts `NULL`.
    pub nullable: bool,
    /// Whether the column is part of the primary key.
    pub primary_key: bool,
}

/// Table metadata introspected from a live database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DbTableInfo {
    /// Table name.
    pub name: String,
    /// Columns in the table.
    pub columns: Vec<DbColumnInfo>,
}

/// Introspects all user tables and columns from the live database at `database_url`.
///
/// Excludes internal tables (`sqlite_*`, `_veyrheim_migrations`).
///
/// # Errors
///
/// Returns an error if connecting to the database or querying schema metadata fails.
pub async fn introspect_database_schema(database_url: &str) -> Result<Vec<DbTableInfo>> {
    let backend = parse_database_url(database_url)?.backend;
    let db = Database::connect(database_url).await.with_context(|| {
        format!(
            "failed to connect to database `{}`",
            redact_database_url(database_url)
        )
    })?;

    let tables = match backend {
        DbBackendKind::Sqlite => introspect_sqlite(&db).await?,
        DbBackendKind::Postgres => introspect_postgres(&db).await?,
        DbBackendKind::Mysql => introspect_mysql(&db).await?,
    };

    let _ = db.close().await;
    Ok(tables)
}

async fn introspect_sqlite(db: &sea_orm::DatabaseConnection) -> Result<Vec<DbTableInfo>> {
    let table_rows = db
        .query_all_raw(Statement::from_string(
            sea_orm::DatabaseBackend::Sqlite,
            "SELECT name FROM sqlite_master \
             WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name != '_veyrheim_migrations' \
             ORDER BY name ASC",
        ))
        .await
        .context("failed to query SQLite tables")?;

    let mut tables = Vec::new();
    for qr in &table_rows {
        let val = JsonValue::from_query_result(qr, "")?;
        let Some(table_name) = val.get("name").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let pragma_sql = format!(
            "PRAGMA table_info({})",
            quote_ident(table_name, DbBackendKind::Sqlite)
        );
        let col_rows = db
            .query_all_raw(Statement::from_string(
                sea_orm::DatabaseBackend::Sqlite,
                pragma_sql,
            ))
            .await
            .with_context(|| format!("failed to inspect SQLite table `{table_name}`"))?;

        let mut columns = Vec::new();
        for cqr in &col_rows {
            let cval = JsonValue::from_query_result(cqr, "")?;
            let name = cval
                .get("name")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let data_type = cval
                .get("type")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let notnull = cval
                .get("notnull")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0);
            let pk = cval
                .get("pk")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0);
            columns.push(DbColumnInfo {
                name,
                data_type,
                nullable: notnull == 0 && pk == 0,
                primary_key: pk > 0,
            });
        }

        tables.push(DbTableInfo {
            name: table_name.to_owned(),
            columns,
        });
    }

    Ok(tables)
}

async fn introspect_postgres(db: &sea_orm::DatabaseConnection) -> Result<Vec<DbTableInfo>> {
    let rows = db
        .query_all_raw(Statement::from_string(
            sea_orm::DatabaseBackend::Postgres,
            "SELECT table_name, column_name, data_type, is_nullable \
             FROM information_schema.columns \
             WHERE table_schema = 'public' AND table_name != '_veyrheim_migrations' \
             ORDER BY table_name ASC, ordinal_position ASC",
        ))
        .await
        .context("failed to query PostgreSQL `information_schema.columns`")?;

    group_info_schema_rows(&rows)
}

async fn introspect_mysql(db: &sea_orm::DatabaseConnection) -> Result<Vec<DbTableInfo>> {
    let rows = db
        .query_all_raw(Statement::from_string(
            sea_orm::DatabaseBackend::MySql,
            "SELECT table_name, column_name, data_type, is_nullable, column_key \
             FROM information_schema.columns \
             WHERE table_schema = DATABASE() AND table_name != '_veyrheim_migrations' \
             ORDER BY table_name ASC, ordinal_position ASC",
        ))
        .await
        .context("failed to query MySQL `information_schema.columns`")?;

    group_info_schema_rows(&rows)
}

fn group_info_schema_rows(rows: &[sea_orm::QueryResult]) -> Result<Vec<DbTableInfo>> {
    let mut by_table: BTreeMap<String, Vec<DbColumnInfo>> = BTreeMap::new();
    for qr in rows {
        let val = JsonValue::from_query_result(qr, "")?;
        let table_name = get_ci_str(&val, "table_name").unwrap_or_default();
        let col_name = get_ci_str(&val, "column_name").unwrap_or_default();
        let data_type = get_ci_str(&val, "data_type").unwrap_or_default();
        let is_nullable = get_ci_str(&val, "is_nullable").unwrap_or_default();
        let col_key = get_ci_str(&val, "column_key").unwrap_or_default();

        if table_name.is_empty() || col_name.is_empty() {
            continue;
        }

        by_table.entry(table_name).or_default().push(DbColumnInfo {
            name: col_name,
            data_type,
            nullable: is_nullable.eq_ignore_ascii_case("YES"),
            primary_key: col_key.eq_ignore_ascii_case("PRI"),
        });
    }

    Ok(by_table
        .into_iter()
        .map(|(name, columns)| DbTableInfo { name, columns })
        .collect())
}

fn get_ci_str(val: &serde_json::Value, key: &str) -> Option<String> {
    val.get(key)
        .or_else(|| val.get(key.to_ascii_uppercase()))
        .and_then(serde_json::Value::as_str)
        .map(ToOwned::to_owned)
}

/// Difference between `SeaORM` entities in source code and the live database schema.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SchemaDiff {
    /// Entity tables missing from the live database.
    pub tables_to_create: Vec<EntityTableSpec>,
    /// `(table_name, column)` pairs present on entities but missing from the live database.
    pub columns_to_add: Vec<(String, EntityColumnSpec)>,
    /// Tables present in the live database that have no matching entity.
    pub extra_db_tables: Vec<String>,
    /// `(table_name, column_name)` pairs present in the live database but absent from entities.
    pub extra_db_columns: Vec<(String, String)>,
}

impl SchemaDiff {
    /// Returns `true` when entities and the live database schema have no differences.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tables_to_create.is_empty()
            && self.columns_to_add.is_empty()
            && self.extra_db_tables.is_empty()
            && self.extra_db_columns.is_empty()
    }
}

/// Computes the structural diff between scanned `SeaORM` `entities` and live `db_tables`.
#[must_use]
pub fn compute_schema_diff(entities: &[EntityTableSpec], db_tables: &[DbTableInfo]) -> SchemaDiff {
    let db_map: BTreeMap<&str, &DbTableInfo> =
        db_tables.iter().map(|t| (t.name.as_str(), t)).collect();
    let entity_names: BTreeSet<&str> = entities.iter().map(|e| e.table_name.as_str()).collect();

    let mut tables_to_create = Vec::new();
    let mut columns_to_add = Vec::new();
    let mut extra_db_columns = Vec::new();

    for entity in entities {
        if let Some(db_table) = db_map.get(entity.table_name.as_str()) {
            let db_col_names: BTreeSet<&str> =
                db_table.columns.iter().map(|c| c.name.as_str()).collect();
            let entity_col_names: BTreeSet<&str> =
                entity.columns.iter().map(|c| c.name.as_str()).collect();

            for col in &entity.columns {
                if !db_col_names.contains(col.name.as_str()) {
                    columns_to_add.push((entity.table_name.clone(), col.clone()));
                }
            }
            for db_col in &db_table.columns {
                if !entity_col_names.contains(db_col.name.as_str()) {
                    extra_db_columns.push((entity.table_name.clone(), db_col.name.clone()));
                }
            }
        } else {
            tables_to_create.push(entity.clone());
        }
    }

    let extra_db_tables: Vec<String> = db_tables
        .iter()
        .filter(|t| !entity_names.contains(t.name.as_str()))
        .map(|t| t.name.clone())
        .collect();

    SchemaDiff {
        tables_to_create,
        columns_to_add,
        extra_db_tables,
        extra_db_columns,
    }
}

/// Renders `(up_sql, down_sql)` statements for applying and reverting `diff` on `backend`.
#[must_use]
pub fn render_diff_sql(diff: &SchemaDiff, backend: DbBackendKind) -> (String, String) {
    let mut up = String::new();
    let mut down = String::new();

    for table in &diff.tables_to_create {
        let tbl_ident = quote_ident(&table.table_name, backend);
        let _ = writeln!(up, "CREATE TABLE {tbl_ident} (");

        let pk_cols: Vec<&EntityColumnSpec> =
            table.columns.iter().filter(|c| c.primary_key).collect();
        let composite_pk = pk_cols.len() > 1;

        let mut lines = Vec::new();
        for col in &table.columns {
            lines.push(format!(
                "    {}",
                render_column_def(col, backend, !composite_pk)
            ));
        }
        if composite_pk {
            let pk_list: Vec<String> = pk_cols
                .iter()
                .map(|c| quote_ident(&c.name, backend))
                .collect();
            lines.push(format!("    PRIMARY KEY ({})", pk_list.join(", ")));
        }

        let _ = writeln!(up, "{}\n);\n", lines.join(",\n"));
        let _ = writeln!(down, "DROP TABLE IF EXISTS {tbl_ident};");
    }

    for (table_name, col) in &diff.columns_to_add {
        let tbl_ident = quote_ident(table_name, backend);
        let col_ident = quote_ident(&col.name, backend);
        let col_def = render_column_def(col, backend, false);
        let _ = writeln!(up, "ALTER TABLE {tbl_ident} ADD COLUMN {col_def};");
        let _ = writeln!(down, "ALTER TABLE {tbl_ident} DROP COLUMN {col_ident};");
    }

    (up.trim().to_owned(), down.trim().to_owned())
}

/// Parses a single `SeaORM` entity Rust source string and renders dialect-accurate `(up_sql,
/// down_sql)` `CREATE TABLE` / `DROP TABLE` statements for `backend`.
///
/// # Errors
///
/// Returns an error if `entity_source` cannot be parsed as Rust or contains no
/// `DeriveEntityModel` struct.
pub fn render_create_table_sql_for_entity_source(
    entity_source: &str,
    backend: DbBackendKind,
) -> Result<(String, String)> {
    let parsed = syn::parse_file(entity_source).context("failed to parse entity source as Rust")?;
    let mut tables = Vec::new();
    extract_entities_from_items(
        &parsed.items,
        Path::new("entity/mod.rs"),
        backend,
        &mut tables,
    );
    if tables.is_empty() {
        anyhow::bail!("no `DeriveEntityModel` struct found in entity source");
    }
    let diff = compute_schema_diff(&tables, &[]);
    Ok(render_diff_sql(&diff, backend))
}

fn render_column_def(col: &EntityColumnSpec, backend: DbBackendKind, inline_pk: bool) -> String {
    let ident = quote_ident(&col.name, backend);
    let mut parts = vec![ident, col.sql_type.clone()];

    if inline_pk && col.primary_key {
        parts.push("PRIMARY KEY".to_owned());
        if col.auto_increment && backend == DbBackendKind::Sqlite {
            parts.push("AUTOINCREMENT".to_owned());
        } else if col.auto_increment && backend == DbBackendKind::Mysql {
            parts.push("AUTO_INCREMENT".to_owned());
        }
    }

    if !(col.nullable || inline_pk && col.primary_key) {
        parts.push("NOT NULL".to_owned());
    }

    if col.unique {
        parts.push("UNIQUE".to_owned());
    }

    parts.join(" ")
}

/// Scans `SeaORM` entities in `project`, diffs them against `database_url`, and renders the result
/// styled with `theme` (including SQL syntax highlighting in `--dry-run` mode).
///
/// # Errors
///
/// Returns an error if entity scanning, database introspection, or writing the migration fails.
pub async fn generate_diff_migration_styled(
    project: &ProjectContext,
    database_url: &str,
    name: Option<&str>,
    dry_run: bool,
    theme: Theme,
) -> Result<String> {
    let backend = parse_database_url(database_url)?.backend;
    let entities = scan_sea_orm_entities(&project.src_dir, backend)?;
    let db_tables = introspect_database_schema(database_url).await?;
    let diff = compute_schema_diff(&entities, &db_tables);

    if diff.tables_to_create.is_empty() && diff.columns_to_add.is_empty() {
        let msg = "Schema is already in sync with entities; no migration generated.";
        if theme.is_enabled() {
            return Ok(Console::new(theme, false).render_success(msg));
        }
        return Ok(msg.to_owned());
    }

    let (up_sql, down_sql) = render_diff_sql(&diff, backend);
    if dry_run {
        let raw = format!(
            "-- Dry run: generated migration SQL\n\n-- migrate:up\n{up_sql}\n\n-- migrate:down\n{down_sql}\n"
        );
        return Ok(theme.highlight_sql(&raw));
    }

    let mig_name = name.unwrap_or("schema_diff");
    let path = generate_migration(
        &project.migrations_dir,
        mig_name,
        Some(&up_sql),
        Some(&down_sql),
    )?;
    if theme.is_enabled() {
        Ok(Console::new(theme, false).render_success(&format!(
            "Generated diff migration at {}.",
            theme.path(&path.display().to_string())
        )))
    } else {
        Ok(format!("Generated diff migration at `{}`.", path.display()))
    }
}

/// Compares `SeaORM` entities in `project` against the live database at `database_url` and renders
/// the report styled with `theme` (JSON output is never styled).
///
/// Returns `(rendered_output, is_valid)` where `is_valid` is `true` iff [`SchemaDiff::is_empty`].
///
/// # Errors
///
/// Returns an error if entity scanning, database introspection, or JSON serialization fails.
pub async fn validate_schema_styled(
    project: &ProjectContext,
    database_url: &str,
    format: OutputFormat,
    theme: Theme,
) -> Result<(String, bool)> {
    let backend = parse_database_url(database_url)?.backend;
    let entities = scan_sea_orm_entities(&project.src_dir, backend)?;
    let db_tables = introspect_database_schema(database_url).await?;
    let diff = compute_schema_diff(&entities, &db_tables);
    let is_valid = diff.is_empty();

    let rendered = match format {
        OutputFormat::Json => serde_json::to_string_pretty(&serde_json::json!({
            "valid": is_valid,
            "entities_scanned": entities.len(),
            "db_tables_inspected": db_tables.len(),
            "diff": diff,
        }))
        .context("failed to serialize schema validation report as JSON")?,
        OutputFormat::Table => {
            if is_valid {
                let msg = format!(
                    "Schema is valid ({} entity table(s) match the live database).",
                    entities.len()
                );
                if theme.is_enabled() {
                    Console::new(theme, false).render_success(&msg)
                } else {
                    msg
                }
            } else {
                let mut table = Table::new(["Issue", "Table", "Detail"]);
                for tbl in &diff.tables_to_create {
                    table.add_row([
                        theme.error_bold("missing_table"),
                        tbl.table_name.clone(),
                        "defined in entity, missing in database".to_owned(),
                    ]);
                }
                for (tbl, col) in &diff.columns_to_add {
                    table.add_row([
                        theme.error_bold("missing_column"),
                        tbl.clone(),
                        format!(
                            "column `{}` ({}) missing in database",
                            col.name, col.sql_type
                        ),
                    ]);
                }
                for tbl in &diff.extra_db_tables {
                    table.add_row([
                        theme.warning_bold("extra_table"),
                        tbl.clone(),
                        "present in database, no matching entity".to_owned(),
                    ]);
                }
                for (tbl, col) in &diff.extra_db_columns {
                    table.add_row([
                        theme.warning_bold("extra_column"),
                        tbl.clone(),
                        format!("column `{col}` present in database, absent from entity"),
                    ]);
                }
                if theme.is_enabled() {
                    let mut out = Console::new(theme, false)
                        .render_error("Schema validation failed — database drift detected.");
                    out.push_str(&table.render_styled(theme));
                    out
                } else {
                    table.render()
                }
            }
        }
    };

    Ok((rendered, is_valid))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{create_database, migrations};

    #[test]
    fn scans_korsholm_api_sea_orm_entities() {
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let example_src = workspace_root.join("examples/korsholm-api/src");
        let entities = scan_sea_orm_entities(&example_src, DbBackendKind::Sqlite).unwrap();

        let names: Vec<&str> = entities.iter().map(|e| e.table_name.as_str()).collect();
        assert!(names.contains(&"categories"));
        assert!(names.contains(&"products"));
        assert!(names.contains(&"orders"));
        assert!(names.contains(&"users"));

        let categories = entities
            .iter()
            .find(|e| e.table_name == "categories")
            .expect("categories entity");
        let cat_cols: Vec<&str> = categories.columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            cat_cols,
            vec![
                "id",
                "name",
                "slug",
                "description",
                "sort_order",
                "parent_id"
            ]
        );
        assert!(categories.columns[0].primary_key);
        assert!(!categories.columns[0].auto_increment);
        assert!(categories.columns[3].nullable);

        let products = entities
            .iter()
            .find(|e| e.table_name == "products")
            .expect("products entity");
        let product_cols: Vec<&str> = products.columns.iter().map(|c| c.name.as_str()).collect();
        assert!(product_cols.contains(&"base_price"));
        assert!(product_cols.contains(&"category_id"));
        assert!(product_cols.contains(&"created_at"));

        let mysql_entities = scan_sea_orm_entities(&example_src, DbBackendKind::Mysql).unwrap();
        let mysql_diff = compute_schema_diff(&mysql_entities, &[]);
        let (mysql_up, _) = render_diff_sql(&mysql_diff, DbBackendKind::Mysql);
        assert!(
            mysql_up.contains("`slug` VARCHAR(255) NOT NULL UNIQUE"),
            "MySQL UNIQUE String columns must map to VARCHAR(255):\n{mysql_up}"
        );
        assert!(
            !mysql_up.contains("TEXT NOT NULL UNIQUE")
                && !mysql_up.contains("TEXT PRIMARY KEY")
                && !mysql_up.contains("TEXT UNIQUE"),
            "MySQL must never emit unindexed TEXT keys:\n{mysql_up}"
        );
    }

    #[tokio::test]
    async fn diff_and_validate_against_real_sqlite_db() {
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let mut project =
            ProjectContext::discover(Some(workspace_root), Some("korsholm-api")).unwrap();

        let temp_root = std::env::temp_dir().join(format!(
            "veyrheim_cli_diff_{}_{}",
            std::process::id(),
            uuid::Uuid::now_v7()
        ));
        let mig_dir = temp_root.join("migrations");
        fs::create_dir_all(&mig_dir).unwrap();
        project.migrations_dir = mig_dir.clone();

        let db_path = temp_root.join("korsholm.db");
        let url = format!("sqlite://{}?mode=rwc", db_path.display());
        create_database(&url, false).await.unwrap();

        let (report_before, valid_before) =
            validate_schema_styled(&project, &url, OutputFormat::Table, Theme::plain())
                .await
                .unwrap();
        assert!(!valid_before);
        assert!(report_before.contains("missing_table"));
        assert!(report_before.contains("products"));
        assert!(!report_before.contains('\x1b'));

        let (styled_before, _) =
            validate_schema_styled(&project, &url, OutputFormat::Table, Theme::colored())
                .await
                .unwrap();
        assert!(styled_before.contains('\x1b'));
        assert!(styled_before.contains("missing_table"));

        let (styled_json, _) =
            validate_schema_styled(&project, &url, OutputFormat::Json, Theme::colored())
                .await
                .unwrap();
        assert!(!styled_json.contains('\x1b'));

        let dry_run_styled =
            generate_diff_migration_styled(&project, &url, None, true, Theme::colored())
                .await
                .unwrap();
        assert!(dry_run_styled.contains('\x1b'));
        assert!(dry_run_styled.contains("CREATE"));

        let gen_msg = generate_diff_migration_styled(
            &project,
            &url,
            Some("init_korsholm"),
            false,
            Theme::plain(),
        )
        .await
        .unwrap();
        assert!(gen_msg.contains("Generated diff migration"));

        let run = migrations::migrate_up(&url, &mig_dir, None, false)
            .await
            .unwrap();
        assert_eq!(run.executed.len(), 1);

        let (report_after, valid_after) =
            validate_schema_styled(&project, &url, OutputFormat::Table, Theme::plain())
                .await
                .unwrap();
        assert!(valid_after, "expected valid schema, got:\n{report_after}");
        assert!(report_after.contains("Schema is valid"));

        let (styled_after, valid_after_styled) =
            validate_schema_styled(&project, &url, OutputFormat::Table, Theme::colored())
                .await
                .unwrap();
        assert!(valid_after_styled);
        assert!(styled_after.contains('\x1b'));
        assert!(styled_after.contains("Schema is valid"));

        let sync_msg = generate_diff_migration_styled(&project, &url, None, false, Theme::plain())
            .await
            .unwrap();
        assert!(sync_msg.contains("already in sync"));

        let _ = fs::remove_dir_all(&temp_root);
    }

    fn scan_snippet(source: &str, backend: DbBackendKind) -> Vec<EntityTableSpec> {
        let parsed = syn::parse_file(source).unwrap();
        let mut tables = Vec::new();
        extract_entities_from_items(&parsed.items, Path::new("entity.rs"), backend, &mut tables);
        tables
    }

    #[test]
    fn maps_column_type_attributes_and_rust_types_across_backends() {
        let source = r#"
            use sea_orm::entity::prelude::*;

            #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
            #[sea_orm(table_name = "articles")]
            pub struct Model {
                #[sea_orm(primary_key, auto_increment = false)]
                pub id: Uuid,
                #[sea_orm(column_type = "String(StringLen::N(180))", unique)]
                pub slug: String,
                #[sea_orm(column_type = "Text")]
                pub body: String,
                #[sea_orm(column_type = "Decimal(Some((10, 2)))")]
                pub price: Decimal,
                #[sea_orm(column_type = "JsonBinary")]
                pub metadata: Json,
                #[sea_orm(column_type = "Json")]
                pub settings: Option<Json>,
                pub publish_time: NaiveTime,
                pub tags: Vec<String>,
                pub rating: i16,
                pub views: u32,
                pub impressions: u64,
            }
        "#;

        for (backend, expected_up, expected_down) in [
            (
                DbBackendKind::Postgres,
                vec![
                    r#""slug" VARCHAR(180) NOT NULL UNIQUE"#,
                    r#""body" TEXT NOT NULL"#,
                    r#""price" DECIMAL(10, 2) NOT NULL"#,
                    r#""metadata" JSONB NOT NULL"#,
                    r#""settings" JSON"#,
                    r#""publish_time" TIME NOT NULL"#,
                    r#""tags" TEXT[] NOT NULL"#,
                    r#""rating" SMALLINT NOT NULL"#,
                    r#""views" BIGINT NOT NULL"#,
                    r#""impressions" BIGINT NOT NULL"#,
                ],
                r#"DROP TABLE IF EXISTS "articles";"#,
            ),
            (
                DbBackendKind::Mysql,
                vec![
                    "`slug` VARCHAR(180) NOT NULL UNIQUE",
                    "`body` TEXT NOT NULL",
                    "`price` DECIMAL(10, 2) NOT NULL",
                    "`metadata` JSON NOT NULL",
                    "`settings` JSON",
                    "`publish_time` TIME NOT NULL",
                    "`tags` TEXT NOT NULL",
                    "`rating` SMALLINT NOT NULL",
                    "`views` INT UNSIGNED NOT NULL",
                    "`impressions` BIGINT UNSIGNED NOT NULL",
                ],
                "DROP TABLE IF EXISTS `articles`;",
            ),
            (
                DbBackendKind::Sqlite,
                vec![
                    r#""slug" TEXT NOT NULL UNIQUE"#,
                    r#""body" TEXT NOT NULL"#,
                    r#""price" REAL NOT NULL"#,
                    r#""metadata" TEXT NOT NULL"#,
                    r#""settings" TEXT"#,
                    r#""publish_time" TEXT NOT NULL"#,
                    r#""tags" TEXT NOT NULL"#,
                    r#""rating" INTEGER NOT NULL"#,
                    r#""views" INTEGER NOT NULL"#,
                    r#""impressions" INTEGER NOT NULL"#,
                ],
                r#"DROP TABLE IF EXISTS "articles";"#,
            ),
        ] {
            let tables = scan_snippet(source, backend);
            assert_eq!(tables.len(), 1);
            let diff = compute_schema_diff(&tables, &[]);
            let (up, down) = render_diff_sql(&diff, backend);
            for needle in expected_up {
                assert!(
                    up.contains(needle),
                    "{backend:?}: missing `{needle}` in:\n{up}"
                );
            }
            assert!(!up.contains("settings\" JSON NOT NULL"), "{up}");
            assert_eq!(down, expected_down);
        }
    }

    #[test]
    fn maps_additional_column_type_patterns_and_unrecognized_fallback() {
        assert_eq!(
            map_column_type_to_sql("String(StringLen::None)", DbBackendKind::Postgres).as_deref(),
            Some("TEXT")
        );
        assert_eq!(
            map_column_type_to_sql("String(StringLen::Max)", DbBackendKind::Mysql).as_deref(),
            Some("TEXT")
        );
        assert_eq!(
            map_column_type_to_sql("Char(Some( 4 ))", DbBackendKind::Postgres).as_deref(),
            Some("CHAR(4)")
        );
        assert_eq!(
            map_column_type_to_sql("Char(Some(4))", DbBackendKind::Sqlite).as_deref(),
            Some("TEXT")
        );
        assert_eq!(
            map_column_type_to_sql("Decimal(None)", DbBackendKind::Mysql).as_deref(),
            Some("DECIMAL")
        );
        assert_eq!(
            map_column_type_to_sql("Binary(16)", DbBackendKind::Postgres).as_deref(),
            Some("BYTEA")
        );
        assert_eq!(
            map_column_type_to_sql("VarBinary(StringLen::N(32))", DbBackendKind::Mysql).as_deref(),
            Some("VARBINARY(32)")
        );
        assert_eq!(
            map_column_type_to_sql("Binary(16)", DbBackendKind::Sqlite).as_deref(),
            Some("BLOB")
        );
        assert_eq!(
            map_column_type_to_sql("Custom(\"citext\")", DbBackendKind::Postgres),
            None
        );
    }

    #[test]
    fn renders_composite_primary_key_pivot_entity_across_backends() {
        let source = r#"
            use sea_orm::entity::prelude::*;

            #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
            #[sea_orm(table_name = "book_tags")]
            pub struct Model {
                #[sea_orm(primary_key, auto_increment = false)]
                pub book_id: Uuid,
                #[sea_orm(primary_key, auto_increment = false)]
                pub tag_id: Uuid,
            }
        "#;

        for (backend, expected_col_type, expected_pk) in [
            (
                DbBackendKind::Sqlite,
                r#""book_id" TEXT NOT NULL"#,
                r#"PRIMARY KEY ("book_id", "tag_id")"#,
            ),
            (
                DbBackendKind::Postgres,
                r#""book_id" UUID NOT NULL"#,
                r#"PRIMARY KEY ("book_id", "tag_id")"#,
            ),
            (
                DbBackendKind::Mysql,
                "`book_id` BINARY(16) NOT NULL",
                "PRIMARY KEY (`book_id`, `tag_id`)",
            ),
        ] {
            let tables = scan_snippet(source, backend);
            assert_eq!(tables.len(), 1);
            assert!(tables[0].columns[0].primary_key);
            assert!(tables[0].columns[1].primary_key);

            let diff = compute_schema_diff(&tables, &[]);
            let (up, _) = render_diff_sql(&diff, backend);
            assert!(up.contains(expected_col_type), "{backend:?}: {up}");
            assert!(up.contains(expected_pk), "{backend:?}: {up}");
        }
    }

    #[tokio::test]
    async fn group_info_schema_rows_groups_tables_nullability_and_primary_keys() {
        let temp_root = std::env::temp_dir().join(format!(
            "veyrheim_cli_info_schema_{}_{}",
            std::process::id(),
            uuid::Uuid::now_v7()
        ));
        fs::create_dir_all(&temp_root).unwrap();
        let db_path = temp_root.join("info.db");
        let url = format!("sqlite://{}?mode=rwc", db_path.display());
        create_database(&url, false).await.unwrap();

        let db = sea_orm::Database::connect(&url).await.unwrap();
        let rows = db
            .query_all_raw(Statement::from_string(
                sea_orm::DatabaseBackend::Sqlite,
                "SELECT 'books' AS table_name, 'id' AS column_name, 'uuid' AS data_type, 'NO' AS is_nullable, 'PRI' AS column_key \
                 UNION ALL \
                 SELECT 'books', 'subtitle', 'text', 'YES', '' \
                 UNION ALL \
                 SELECT '', 'ignored', 'text', 'YES', ''",
            ))
            .await
            .unwrap();
        let grouped = group_info_schema_rows(&rows).unwrap();
        assert_eq!(grouped.len(), 1);
        assert_eq!(grouped[0].name, "books");
        assert_eq!(grouped[0].columns.len(), 2);
        assert!(grouped[0].columns[0].primary_key);
        assert!(!grouped[0].columns[0].nullable);
        assert!(!grouped[0].columns[1].primary_key);
        assert!(grouped[0].columns[1].nullable);

        let _ = db.close().await;
        let _ = fs::remove_dir_all(&temp_root);
    }
}
