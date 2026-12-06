//! Generator for `veyrheim make:seeder`.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Result, bail};

use crate::db::DbBackendKind;
use crate::naming::{is_valid_rust_ident, pluralize, to_pascal_case, to_snake_case};
use crate::project_index::ProjectIndex;
use crate::prompt::{Prompter, SelectItem, TextPrompt};
use crate::scaffold_resource::{FieldSpec, GeneratedFile};

/// Format of seeder to generate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SeederFormat {
    /// SQL seed script under `seeds/<timestamp>_<snake>.sql`.
    #[default]
    Sql,
    /// Rust idempotent seeder module under `src/seeders/<snake>.rs`.
    Rust,
    /// Both SQL and Rust seeder files.
    Both,
}

impl SeederFormat {
    /// Parses a seeder format string (`sql`, `rust`, or `both`).
    ///
    /// # Errors
    ///
    /// Returns an error if `raw` is not recognized.
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "sql" => Ok(Self::Sql),
            "rust" | "rs" => Ok(Self::Rust),
            "both" | "all" => Ok(Self::Both),
            other => bail!("unknown seeder format `{other}`; expected `sql`, `rust`, or `both`"),
        }
    }
}

/// Options for `veyrheim make:seeder`.
#[derive(Debug, Clone)]
pub struct MakeSeederOptions {
    /// Seeder name (e.g. `Books` or `InitialCatalog`).
    pub name: String,
    /// Optional explicit SQL table name (defaults to pluralized snake-case seeder name).
    pub table: Option<String>,
    /// Output format (`sql`, `rust`, or `both`).
    pub format: SeederFormat,
    /// Project root directory (where `seeds/` and `src/` live).
    pub project_dir: PathBuf,
    /// Optional explicit timestamp prefix for SQL seed filenames (defaults to Unix epoch seconds).
    pub timestamp: Option<String>,
    /// Optional non-identifier resource fields used to generate column-accurate SQL inserts.
    pub fields: Vec<FieldSpec>,
    /// Optional database backend dialect for SQL literal formatting (defaults to SQLite).
    pub db_backend: Option<DbBackendKind>,
    /// Overwrite existing files if present.
    pub force: bool,
}

/// Resolves [`MakeSeederOptions`] interactively with entity/resource autocomplete, format
/// selection, and automatic table-name inference from `index`.
///
/// # Errors
///
/// Returns an error if required values are missing or invalid.
#[allow(clippy::too_many_arguments)]
pub fn resolve_seeder_interactive(
    prompter: &mut dyn Prompter,
    index: &ProjectIndex,
    name: Option<String>,
    sql: bool,
    rust: bool,
    table: Option<String>,
    project_dir: PathBuf,
    force: bool,
) -> Result<MakeSeederOptions> {
    let mut suggestions = index.entity_names();
    for res in index.resource_names() {
        if !suggestions.contains(&res) {
            suggestions.push(res);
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
                Err(format!("`{raw}` is not a valid seeder identifier"))
            }
        };
        prompter.text_with_options(
            TextPrompt::new("Seeder name (PascalCase, e.g. Books)")
                .placeholder("Books")
                .suggestions(&suggestions)
                .validator(&validator),
        )?
    };

    let resolved_format = match (sql, rust) {
        (true, true) => SeederFormat::Both,
        (false, true) => SeederFormat::Rust,
        (false, false) if prompter.is_interactive() => {
            let items = [
                SelectItem::new("sql", "SQL seed script under `seeds/<ts>_<name>.sql`"),
                SelectItem::new("rust", "Rust `SeaORM` seeder under `src/seeders/<name>.rs`"),
                SelectItem::new("both", "Generate both SQL and Rust seeder files"),
            ];
            let idx = prompter.select_items("Seeder format", &items, 0)?;
            match idx {
                1 => SeederFormat::Rust,
                2 => SeederFormat::Both,
                _ => SeederFormat::Sql,
            }
        }
        (true | false, false) => SeederFormat::Sql,
    };

    let resolved_table = table.or_else(|| {
        index
            .find_entity(&resolved_name)
            .map(|e| e.table_name.clone())
    });

    Ok(MakeSeederOptions {
        name: resolved_name,
        table: resolved_table,
        format: resolved_format,
        project_dir,
        timestamp: None,
        fields: Vec::new(),
        db_backend: None,
        force,
    })
}

fn sample_uuid_sql(uuid: &str, backend: DbBackendKind) -> String {
    match backend {
        DbBackendKind::Mysql => format!("UUID_TO_BIN('{uuid}')"),
        DbBackendKind::Sqlite | DbBackendKind::Postgres => format!("'{uuid}'"),
    }
}

fn sample_sql_value(field: &FieldSpec, backend: DbBackendKind) -> String {
    if field.is_option() {
        return "NULL".to_owned();
    }
    if field.iri_target().is_some() {
        return sample_uuid_sql("01950000-0000-7000-8000-000000000002", backend);
    }
    if field.is_embedded() || field.is_json_value() {
        return "'{}'".to_owned();
    }
    if field.is_datetime() {
        return match backend {
            DbBackendKind::Mysql => "'2026-01-01 00:00:00'".to_owned(),
            DbBackendKind::Sqlite | DbBackendKind::Postgres => "'2026-01-01T00:00:00Z'".to_owned(),
        };
    }
    if field.is_naive_date() {
        return "'2026-01-01'".to_owned();
    }
    if field.is_decimal() {
        return "10.00".to_owned();
    }
    if field.is_bool() {
        return match backend {
            DbBackendKind::Sqlite => "1".to_owned(),
            DbBackendKind::Postgres | DbBackendKind::Mysql => "TRUE".to_owned(),
        };
    }
    match field.rust_type.as_str() {
        "Uuid" | "uuid::Uuid" => sample_uuid_sql("01950000-0000-7000-8000-000000000002", backend),
        "i16" | "i32" | "i64" | "u16" | "u32" | "u64" => "1".to_owned(),
        "f32" | "f64" => "1.0".to_owned(),
        "NaiveTime" | "chrono::NaiveTime" => "'00:00:00'".to_owned(),
        "NaiveDateTime" | "chrono::NaiveDateTime" => "'2026-01-01 00:00:00'".to_owned(),
        "Vec<String>" => match backend {
            DbBackendKind::Postgres => "ARRAY['sample']".to_owned(),
            DbBackendKind::Sqlite | DbBackendKind::Mysql => "'[]'".to_owned(),
        },
        _ => {
            let escaped = field.name.replace('\'', "''");
            format!("'Sample {escaped}'")
        }
    }
}

fn build_seed_insert_sql(table: &str, pascal: &str, opts: &MakeSeederOptions) -> String {
    const SAMPLE_ID: &str = "01950000-0000-7000-8000-000000000001";
    if opts.fields.is_empty() {
        return format!(
            "INSERT INTO {table} (id, name)\n\
             SELECT '{SAMPLE_ID}', 'Sample {pascal}'\n\
             WHERE NOT EXISTS (\n\
                 SELECT 1 FROM {table} WHERE id = '{SAMPLE_ID}'\n\
             );"
        );
    }

    let backend = opts.db_backend.unwrap_or(DbBackendKind::Sqlite);
    let sample_id = sample_uuid_sql(SAMPLE_ID, backend);
    let mut columns = vec!["id".to_owned()];
    let mut values = vec![sample_id.clone()];
    for field in &opts.fields {
        columns.push(field.orm_column_name());
        values.push(sample_sql_value(field, backend));
    }

    format!(
        "INSERT INTO {table} ({})\n\
         SELECT {}\n\
         WHERE NOT EXISTS (\n\
             SELECT 1 FROM {table} WHERE id = {sample_id}\n\
         );",
        columns.join(", "),
        values.join(", "),
    )
}

/// Renders SQL and/or Rust seeder files without touching disk.
///
/// # Errors
///
/// Returns an error if `opts.name` is not a valid Rust identifier.
pub fn generate_seeder_files(opts: &MakeSeederOptions) -> Result<Vec<GeneratedFile>> {
    let pascal = to_pascal_case(&opts.name);
    if !is_valid_rust_ident(&pascal) {
        bail!("invalid seeder name `{}`", opts.name);
    }
    let snake = to_snake_case(&pascal);
    let table = opts.table.clone().unwrap_or_else(|| pluralize(&snake));
    let ts = opts.timestamp.clone().unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
            .to_string()
    });
    let insert_sql = build_seed_insert_sql(&table, &pascal, opts);

    let mut files = Vec::new();

    if matches!(opts.format, SeederFormat::Sql | SeederFormat::Both) {
        let sql = format!("-- Idempotent seed data for `{table}`.\n{insert_sql}\n");
        files.push(GeneratedFile {
            relative_path: PathBuf::from(format!("seeds/{ts}_{snake}.sql")),
            contents: sql,
        });
    }

    if matches!(opts.format, SeederFormat::Rust | SeederFormat::Both) {
        let inline_sql = insert_sql
            .lines()
            .map(str::trim)
            .collect::<Vec<_>>()
            .join(" ")
            .trim_end_matches(';')
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        let rs = format!(
            r#"//! Idempotent Rust database seeder for `{pascal}`.

use sea_orm::{{ConnectionTrait, DatabaseConnection, DbErr, Statement}};

/// Runs the `{snake}` seeder idempotently.
///
/// # Errors
///
/// Returns an error if the database query fails.
pub async fn seed_{snake}(db: &DatabaseConnection) -> Result<(), DbErr> {{
    let backend = db.get_database_backend();
    let stmt = Statement::from_string(
        backend,
        "{inline_sql}".to_owned(),
    );
    db.execute_raw(stmt).await?;
    Ok(())
}}
"#
        );
        files.push(GeneratedFile {
            relative_path: PathBuf::from(format!("src/seeders/{snake}.rs")),
            contents: rs,
        });
    }

    Ok(files)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn generates_sql_and_rust_seeders() {
        let files = generate_seeder_files(&MakeSeederOptions {
            name: "Book".to_owned(),
            table: None,
            format: SeederFormat::Both,
            project_dir: PathBuf::from("."),
            timestamp: Some("20260101".to_owned()),
            fields: Vec::new(),
            db_backend: None,
            force: false,
        })
        .unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].relative_path, Path::new("seeds/20260101_book.sql"));
        assert!(files[0].contents.contains("WHERE NOT EXISTS"));
        assert_eq!(files[1].relative_path, Path::new("src/seeders/book.rs"));
        assert!(files[1].contents.contains("pub async fn seed_book"));
        assert!(files[1].contents.contains("db.execute_raw(stmt).await?"));
    }

    #[test]
    fn generates_field_aware_dialect_sql_seeders() {
        let fields = FieldSpec::parse_csv(
            "title:String,price:Decimal,in_stock:bool,notes:Option<String>,author:Iri<Author>",
        )
        .unwrap();

        let sqlite = generate_seeder_files(&MakeSeederOptions {
            name: "Product".to_owned(),
            table: Some("products".to_owned()),
            format: SeederFormat::Sql,
            project_dir: PathBuf::from("."),
            timestamp: Some("20260103".to_owned()),
            fields: fields.clone(),
            db_backend: Some(DbBackendKind::Sqlite),
            force: false,
        })
        .unwrap();
        assert!(
            sqlite[0]
                .contents
                .contains("INSERT INTO products (id, title, price, in_stock, notes, author_id)")
        );
        assert!(
            sqlite[0]
                .contents
                .contains("'Sample title', 10.00, 1, NULL")
        );

        let mysql = generate_seeder_files(&MakeSeederOptions {
            name: "Product".to_owned(),
            table: Some("products".to_owned()),
            format: SeederFormat::Sql,
            project_dir: PathBuf::from("."),
            timestamp: Some("20260103".to_owned()),
            fields,
            db_backend: Some(DbBackendKind::Mysql),
            force: false,
        })
        .unwrap();
        assert!(
            mysql[0]
                .contents
                .contains("UUID_TO_BIN('01950000-0000-7000-8000-000000000001')")
        );
        assert!(mysql[0].contents.contains("TRUE, NULL"));
    }

    #[test]
    fn seeder_parses_formats_generates_single_formats_and_rejects_invalid_inputs() {
        assert_eq!(SeederFormat::parse("sql").unwrap(), SeederFormat::Sql);
        assert_eq!(SeederFormat::parse("rs").unwrap(), SeederFormat::Rust);
        assert_eq!(SeederFormat::parse("all").unwrap(), SeederFormat::Both);
        assert!(SeederFormat::parse("yaml").is_err());

        let sql_only = generate_seeder_files(&MakeSeederOptions {
            name: "Author".to_owned(),
            table: Some("writers".to_owned()),
            format: SeederFormat::Sql,
            project_dir: PathBuf::from("."),
            timestamp: Some("20260102".to_owned()),
            fields: Vec::new(),
            db_backend: None,
            force: false,
        })
        .unwrap();
        assert_eq!(sql_only.len(), 1);
        assert!(sql_only[0].contents.contains("INSERT INTO writers"));

        let rust_only = generate_seeder_files(&MakeSeederOptions {
            name: "Author".to_owned(),
            table: None,
            format: SeederFormat::Rust,
            project_dir: PathBuf::from("."),
            timestamp: None,
            fields: Vec::new(),
            db_backend: None,
            force: false,
        })
        .unwrap();
        assert_eq!(rust_only.len(), 1);
        assert_eq!(
            rust_only[0].relative_path,
            Path::new("src/seeders/author.rs")
        );

        assert!(
            generate_seeder_files(&MakeSeederOptions {
                name: "123Invalid".to_owned(),
                table: None,
                format: SeederFormat::Sql,
                project_dir: PathBuf::from("."),
                timestamp: None,
                fields: Vec::new(),
                db_backend: None,
                force: false,
            })
            .is_err()
        );

        let mut prompter = crate::prompt::NonInteractivePrompter;
        let index = ProjectIndex::default();
        assert!(
            resolve_seeder_interactive(
                &mut prompter,
                &index,
                None,
                false,
                false,
                None,
                PathBuf::from("."),
                false,
            )
            .is_err()
        );
    }
}
