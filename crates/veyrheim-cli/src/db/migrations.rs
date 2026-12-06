//! SQL-first migration engine (`migrations:*`).
//!
//! Tracks applied versions in `_veyrheim_migrations` and supports both single-file
//! (`-- migrate:up` / `-- migrate:down`) and paired (`.up.sql` / `.down.sql`) migrations.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use chrono::Utc;
use sea_orm::{
    ConnectionTrait, Database, DatabaseConnection, FromQueryResult, JsonValue, Statement,
    TransactionTrait,
};
use serde::Serialize;

use crate::console::Console;
use crate::db::{
    DbBackendKind, parse_database_url, quote_ident, redact_database_url, run_seeds,
    split_sql_statements,
};
use crate::naming::to_snake_case;
use crate::output::{OutputFormat, Table};
use crate::theme::Theme;

const TRACKING_TABLE: &str = "_veyrheim_migrations";

/// A parsed SQL migration file discovered on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationFile {
    /// Sortable version prefix (e.g. `20260101120000` or `0001`).
    pub version: String,
    /// Human-readable migration name in `snake_case`.
    pub name: String,
    /// Path to the primary migration file.
    pub path: PathBuf,
    /// SQL executed when applying the migration.
    pub up_sql: String,
    /// Optional SQL executed when rolling back the migration.
    pub down_sql: Option<String>,
    /// Deterministic checksum of [`Self::up_sql`].
    pub checksum: String,
}

/// Computes a deterministic 64-bit FNV-1a hexadecimal digest of `content`.
#[must_use]
pub fn compute_checksum(content: &str) -> String {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;

    let mut hash = OFFSET_BASIS;
    for byte in content.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(PRIME);
    }
    format!("{hash:016x}")
}

/// Loads and sorts all SQL migration files in `dir` by version.
///
/// Supports:
/// - `<version>_<snake_name>.sql` with optional `-- migrate:up` / `-- migrate:down` markers
/// - Paired `<version>_<snake_name>.up.sql` and optional `<version>_<snake_name>.down.sql`
///
/// Returns an empty list if `dir` does not exist.
///
/// # Errors
///
/// Returns an error if `dir` cannot be read, a file cannot be parsed, or duplicate migration
/// versions are found.
pub fn load_migrations(dir: &Path) -> Result<Vec<MigrationFile>> {
    if !dir.exists() {
        return Ok(Vec::new());
    }

    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)
        .with_context(|| format!("failed to read migrations directory `{}`", dir.display()))?
    {
        let path = entry?.path();
        if path.is_file() {
            entries.push(path);
        }
    }
    entries.sort();

    let mut migrations: BTreeMap<String, MigrationFile> = BTreeMap::new();

    for path in entries {
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !Path::new(file_name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("sql"))
            || file_name.ends_with(".down.sql")
        {
            continue;
        }

        let (stem, is_paired_up) = if let Some(s) = file_name.strip_suffix(".up.sql") {
            (s, true)
        } else if let Some(s) = file_name.strip_suffix(".sql") {
            (s, false)
        } else {
            continue;
        };

        let Some((version, name)) = parse_migration_stem(stem) else {
            continue;
        };

        let raw_content = fs::read_to_string(&path)
            .with_context(|| format!("failed to read migration `{}`", path.display()))?;

        let (up_sql, down_sql) = if is_paired_up {
            let down_path = path.with_file_name(format!("{stem}.down.sql"));
            let down = if down_path.is_file() {
                let down_content = fs::read_to_string(&down_path).with_context(|| {
                    format!("failed to read down migration `{}`", down_path.display())
                })?;
                let trimmed = down_content.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_owned())
                }
            } else {
                None
            };
            (raw_content.trim().to_owned(), down)
        } else {
            parse_single_file_sections(&raw_content)
        };

        if migrations.contains_key(&version) {
            bail!(
                "duplicate migration version `{version}` found at `{}`",
                path.display()
            );
        }

        let checksum = compute_checksum(&up_sql);
        migrations.insert(
            version.clone(),
            MigrationFile {
                version,
                name,
                path,
                up_sql,
                down_sql,
                checksum,
            },
        );
    }

    Ok(migrations.into_values().collect())
}

fn parse_migration_stem(stem: &str) -> Option<(String, String)> {
    let (version, name) = stem.split_once('_')?;
    if version.is_empty() || !version.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let clean_name = name.trim();
    if clean_name.is_empty() {
        return None;
    }
    Some((version.to_owned(), clean_name.to_owned()))
}

fn parse_single_file_sections(content: &str) -> (String, Option<String>) {
    let mut has_up_marker = false;
    let mut in_down = false;
    let mut up_lines = Vec::new();
    let mut down_lines = Vec::new();

    for line in content.lines() {
        let normalized = line.trim().to_ascii_lowercase();
        if normalized == "-- migrate:up" {
            has_up_marker = true;
            in_down = false;
            continue;
        }
        if normalized == "-- migrate:down" {
            in_down = true;
            continue;
        }
        if in_down {
            down_lines.push(line);
        } else if has_up_marker || !in_down {
            up_lines.push(line);
        }
    }

    let up_sql = up_lines.join("\n").trim().to_owned();
    let down_joined = down_lines.join("\n");
    let down_trimmed = down_joined.trim();
    let down_sql = if down_trimmed.is_empty() {
        None
    } else {
        Some(down_trimmed.to_owned())
    };

    (up_sql, down_sql)
}

fn collect_existing_versions(dir: &Path) -> BTreeSet<String> {
    let mut versions = BTreeSet::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return versions;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let stem = file_name
            .strip_suffix(".up.sql")
            .or_else(|| file_name.strip_suffix(".down.sql"))
            .or_else(|| file_name.strip_suffix(".sql"));
        if let Some((version, _)) = stem.and_then(parse_migration_stem) {
            versions.insert(version);
        }
    }
    versions
}

/// Renders a timestamped `<YYYYMMDDHHMMSS>_<snake_name>.sql` migration path and SQL contents
/// without writing to disk.
///
/// Checks `dir` for existing migration version prefixes and bumps the numeric version when needed.
///
/// # Errors
///
/// Returns an error if `name` is empty after sanitization.
pub fn render_migration_file(
    dir: &Path,
    name: &str,
    up_sql: Option<&str>,
    down_sql: Option<&str>,
) -> Result<(PathBuf, String)> {
    let snake = to_snake_case(name.trim());
    let clean_name: String = snake
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    if clean_name.is_empty() {
        bail!("migration name `{name}` must contain at least one alphanumeric character");
    }

    let existing_versions = collect_existing_versions(dir);
    let mut version = Utc::now().format("%Y%m%d%H%M%S").to_string();
    let mut path = dir.join(format!("{version}_{clean_name}.sql"));
    while existing_versions.contains(&version) || path.exists() {
        if let Ok(num) = version.parse::<u64>() {
            version = format!("{:014}", num + 1);
        } else {
            version.push('1');
        }
        path = dir.join(format!("{version}_{clean_name}.sql"));
    }

    let up_body = up_sql
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("-- Write your upward migration SQL here.");
    let down_body = down_sql
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("-- Write your downward rollback SQL here.");

    let content = format!(
        "-- Migration: {version}_{clean_name}\n\
         -- Generated by veyrheim-cli\n\n\
         -- migrate:up\n\
         {up_body}\n\n\
         -- migrate:down\n\
         {down_body}\n"
    );

    Ok((path, content))
}

/// Generates a new timestamped `<YYYYMMDDHHMMSS>_<snake_name>.sql` migration file in `dir`.
///
/// # Errors
///
/// Returns an error if `name` is empty after sanitization or if the file cannot be written.
pub fn generate_migration(
    dir: &Path,
    name: &str,
    up_sql: Option<&str>,
    down_sql: Option<&str>,
) -> Result<PathBuf> {
    let (path, content) = render_migration_file(dir, name, up_sql, down_sql)?;

    fs::create_dir_all(dir)
        .with_context(|| format!("failed to create migrations directory `{}`", dir.display()))?;

    fs::write(&path, content)
        .with_context(|| format!("failed to write migration file `{}`", path.display()))?;

    Ok(path)
}

/// State of a migration relative to the live database tracking table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum MigrationState {
    /// Applied in `_veyrheim_migrations` with a matching checksum.
    Applied,
    /// Present on disk but not yet applied.
    Pending,
    /// Applied in `_veyrheim_migrations`, but the file on disk has changed.
    ChecksumMismatch {
        /// Checksum recorded in `_veyrheim_migrations`.
        recorded: String,
        /// Current checksum computed from disk.
        actual: String,
    },
    /// Recorded in `_veyrheim_migrations`, but the corresponding file is missing from disk.
    MissingFile,
}

/// Single row in a [`MigrationStatusReport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MigrationStatusEntry {
    /// Migration version string.
    pub version: String,
    /// Migration name.
    pub name: String,
    /// Computed state of this migration.
    pub state: MigrationState,
    /// UTC timestamp when the migration was applied, if applied.
    pub applied_at: Option<String>,
}

/// Aggregated status of all disk and database-tracked migrations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MigrationStatusReport {
    /// Ordered status entries.
    pub entries: Vec<MigrationStatusEntry>,
    /// Number of migrations currently applied (including mismatches/missing files).
    pub applied_count: usize,
    /// Number of migrations pending execution.
    pub pending_count: usize,
}

#[derive(Debug, Clone)]
struct AppliedRecord {
    version: String,
    name: String,
    checksum: String,
    applied_at: String,
}

async fn ensure_tracking_table(db: &DatabaseConnection, backend: DbBackendKind) -> Result<()> {
    let version_col = match backend {
        DbBackendKind::Mysql => "VARCHAR(255) PRIMARY KEY",
        DbBackendKind::Sqlite | DbBackendKind::Postgres => "TEXT PRIMARY KEY",
    };
    let sql = format!(
        "CREATE TABLE IF NOT EXISTS {TRACKING_TABLE} (\
         version {version_col}, \
         name TEXT NOT NULL, \
         checksum TEXT NOT NULL, \
         applied_at TEXT NOT NULL)"
    );
    db.execute_unprepared(&sql)
        .await
        .context("failed to ensure `_veyrheim_migrations` tracking table")?;
    Ok(())
}

async fn fetch_applied_records(
    db: &DatabaseConnection,
    backend: DbBackendKind,
) -> Result<Vec<AppliedRecord>> {
    let stmt = Statement::from_string(
        backend.to_sea_orm(),
        format!(
            "SELECT version, name, checksum, applied_at FROM {TRACKING_TABLE} ORDER BY version ASC"
        ),
    );
    let rows = db
        .query_all_raw(stmt)
        .await
        .context("failed to query `_veyrheim_migrations`")?;

    let mut records = Vec::with_capacity(rows.len());
    for qr in &rows {
        let val = JsonValue::from_query_result(qr, "")
            .context("failed to decode migration tracking row")?;
        let version = val
            .get("version")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let name = val
            .get("name")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let checksum = val
            .get("checksum")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let applied_at = val
            .get("applied_at")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned();
        records.push(AppliedRecord {
            version,
            name,
            checksum,
            applied_at,
        });
    }
    Ok(records)
}

/// Inspects migration status by comparing `migrations_dir` against `_veyrheim_migrations`.
///
/// # Errors
///
/// Returns an error if migrations cannot be loaded or the database cannot be queried.
pub async fn migration_status(
    database_url: &str,
    migrations_dir: &Path,
) -> Result<MigrationStatusReport> {
    let backend = parse_database_url(database_url)?.backend;
    let files = load_migrations(migrations_dir)?;
    let db = Database::connect(database_url).await.with_context(|| {
        format!(
            "failed to connect to database `{}`",
            redact_database_url(database_url)
        )
    })?;

    ensure_tracking_table(&db, backend).await?;
    let applied = fetch_applied_records(&db, backend).await?;
    let _ = db.close().await;

    Ok(build_status_report(&files, &applied))
}

fn build_status_report(
    files: &[MigrationFile],
    applied: &[AppliedRecord],
) -> MigrationStatusReport {
    let applied_map: BTreeMap<&str, &AppliedRecord> =
        applied.iter().map(|r| (r.version.as_str(), r)).collect();
    let file_versions: BTreeSet<&str> = files.iter().map(|f| f.version.as_str()).collect();

    let mut entries = Vec::new();
    let mut applied_count = 0usize;
    let mut pending_count = 0usize;

    for file in files {
        if let Some(rec) = applied_map.get(file.version.as_str()) {
            applied_count += 1;
            let state = if rec.checksum == file.checksum {
                MigrationState::Applied
            } else {
                MigrationState::ChecksumMismatch {
                    recorded: rec.checksum.clone(),
                    actual: file.checksum.clone(),
                }
            };
            entries.push(MigrationStatusEntry {
                version: file.version.clone(),
                name: file.name.clone(),
                state,
                applied_at: Some(rec.applied_at.clone()),
            });
        } else {
            pending_count += 1;
            entries.push(MigrationStatusEntry {
                version: file.version.clone(),
                name: file.name.clone(),
                state: MigrationState::Pending,
                applied_at: None,
            });
        }
    }

    for rec in applied {
        if !file_versions.contains(rec.version.as_str()) {
            applied_count += 1;
            entries.push(MigrationStatusEntry {
                version: rec.version.clone(),
                name: rec.name.clone(),
                state: MigrationState::MissingFile,
                applied_at: Some(rec.applied_at.clone()),
            });
        }
    }

    entries.sort_by(|a, b| a.version.cmp(&b.version));

    MigrationStatusReport {
        entries,
        applied_count,
        pending_count,
    }
}

/// Renders a [`MigrationStatusReport`] styled with `theme` (JSON output is never styled).
///
/// # Errors
///
/// Returns an error if JSON serialization fails.
pub fn render_migration_status_styled(
    report: &MigrationStatusReport,
    format: OutputFormat,
    theme: Theme,
) -> Result<String> {
    match format {
        OutputFormat::Json => serde_json::to_string_pretty(report)
            .context("failed to serialize migration status as JSON"),
        OutputFormat::Table => {
            if report.entries.is_empty() {
                if theme.is_enabled() {
                    return Ok(Console::new(theme, false).render_note("No migrations found."));
                }
                return Ok("No migrations found.".to_owned());
            }
            let mut table = Table::new(["Version", "Name", "Status", "Applied At"]);
            for entry in &report.entries {
                let status_label = match &entry.state {
                    MigrationState::Applied => theme.status_badge("applied"),
                    MigrationState::Pending => theme.status_badge("pending"),
                    MigrationState::ChecksumMismatch { recorded, actual } => {
                        if theme.is_enabled() {
                            format!(
                                "{} {}",
                                theme.status_badge("mismatch"),
                                theme.muted(&format!("(db={recorded}, file={actual})"))
                            )
                        } else {
                            format!("mismatch (db={recorded}, file={actual})")
                        }
                    }
                    MigrationState::MissingFile => {
                        if theme.is_enabled() {
                            theme.status_badge("missing")
                        } else {
                            "missing_file".to_owned()
                        }
                    }
                };
                table.add_row([
                    entry.version.as_str(),
                    entry.name.as_str(),
                    status_label.as_str(),
                    entry.applied_at.as_deref().unwrap_or("-"),
                ]);
            }
            let mut out = table.render_styled(theme);
            let summary = format!(
                "Summary: {} applied, {} pending.",
                report.applied_count, report.pending_count
            );
            if theme.is_enabled() {
                let console = Console::new(theme, false);
                out.push('\n');
                if report.pending_count > 0 {
                    out.push_str(&console.render_note(&summary));
                } else {
                    out.push_str(&console.render_success(&summary));
                }
            } else {
                let _ = writeln!(out, "\n{summary}");
            }
            Ok(out)
        }
    }
}

/// Outcome of a `migrate_up` or `migrate_down` run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationRunReport {
    /// Identifiers (`<version>_<name>`) of executed (or previewed) migrations.
    pub executed: Vec<String>,
    /// Whether this run was a dry run (no database mutations performed).
    pub dry_run: bool,
    /// `(label, sql)` preview entries populated when `dry_run == true`.
    pub preview_sql: Vec<(String, String)>,
}

/// Applies pending SQL migrations in ascending version order inside per-migration transactions.
///
/// Rejects execution if any already-applied migration has a checksum mismatch (unless `dry_run`
/// is `true`, in which case pending SQL is still previewed).
///
/// # Errors
///
/// Returns an error if connecting fails, a checksum mismatch is detected during a real run,
/// or any migration SQL statement fails.
pub async fn migrate_up(
    database_url: &str,
    migrations_dir: &Path,
    steps: Option<usize>,
    dry_run: bool,
) -> Result<MigrationRunReport> {
    let backend = parse_database_url(database_url)?.backend;
    let files = load_migrations(migrations_dir)?;
    let db = Database::connect(database_url).await.with_context(|| {
        format!(
            "failed to connect to database `{}`",
            redact_database_url(database_url)
        )
    })?;

    ensure_tracking_table(&db, backend).await?;
    let applied = fetch_applied_records(&db, backend).await?;
    let applied_map: BTreeMap<&str, &AppliedRecord> =
        applied.iter().map(|r| (r.version.as_str(), r)).collect();

    if !dry_run {
        for file in &files {
            if let Some(rec) = applied_map.get(file.version.as_str())
                && rec.checksum != file.checksum
            {
                let _ = db.close().await;
                bail!(
                    "checksum mismatch for already-applied migration `{}_{}` (recorded {}, file {})",
                    file.version,
                    file.name,
                    rec.checksum,
                    file.checksum
                );
            }
        }
    }

    let mut pending: Vec<&MigrationFile> = files
        .iter()
        .filter(|f| !applied_map.contains_key(f.version.as_str()))
        .collect();

    if let Some(limit) = steps {
        pending.truncate(limit);
    }

    let mut executed = Vec::new();
    let mut preview_sql = Vec::new();

    for file in pending {
        let label = format!("{}_{}", file.version, file.name);
        if dry_run {
            executed.push(label.clone());
            preview_sql.push((label, file.up_sql.clone()));
            continue;
        }

        let statements = split_sql_statements(&file.up_sql);
        let txn = db
            .begin()
            .await
            .with_context(|| format!("failed to begin transaction for migration `{label}`"))?;
        for stmt in &statements {
            txn.execute_unprepared(stmt)
                .await
                .with_context(|| format!("failed to execute statement in migration `{label}`"))?;
        }

        let now = Utc::now().to_rfc3339();
        let insert_sql = format!(
            "INSERT INTO {TRACKING_TABLE} (version, name, checksum, applied_at) \
             VALUES ('{}', '{}', '{}', '{}')",
            escape_sql_literal(&file.version),
            escape_sql_literal(&file.name),
            escape_sql_literal(&file.checksum),
            escape_sql_literal(&now),
        );
        txn.execute_unprepared(&insert_sql)
            .await
            .with_context(|| format!("failed to record migration `{label}`"))?;
        txn.commit()
            .await
            .with_context(|| format!("failed to commit migration `{label}`"))?;
        executed.push(label);
    }

    let _ = db.close().await;
    Ok(MigrationRunReport {
        executed,
        dry_run,
        preview_sql,
    })
}

/// Reverts the last `steps` applied migrations in reverse version order.
///
/// Errors cleanly if a migration slated for rollback has no `-- migrate:down` (or `.down.sql`)
/// section.
///
/// # Errors
///
/// Returns an error if connecting fails, a migration lacks rollback SQL, or any SQL statement
/// fails.
pub async fn migrate_down(
    database_url: &str,
    migrations_dir: &Path,
    steps: usize,
    dry_run: bool,
) -> Result<MigrationRunReport> {
    if steps == 0 {
        return Ok(MigrationRunReport {
            executed: Vec::new(),
            dry_run,
            preview_sql: Vec::new(),
        });
    }

    let backend = parse_database_url(database_url)?.backend;
    let files = load_migrations(migrations_dir)?;
    let file_map: BTreeMap<&str, &MigrationFile> =
        files.iter().map(|f| (f.version.as_str(), f)).collect();

    let db = Database::connect(database_url).await.with_context(|| {
        format!(
            "failed to connect to database `{}`",
            redact_database_url(database_url)
        )
    })?;

    ensure_tracking_table(&db, backend).await?;
    let mut applied = fetch_applied_records(&db, backend).await?;
    applied.reverse();
    applied.truncate(steps);

    let mut executed = Vec::new();
    let mut preview_sql = Vec::new();

    for rec in applied {
        let label = format!("{}_{}", rec.version, rec.name);
        let Some(file) = file_map.get(rec.version.as_str()) else {
            let _ = db.close().await;
            bail!(
                "cannot roll back migration `{label}`: migration file is missing from `{}`",
                migrations_dir.display()
            );
        };
        let Some(down_sql) = file.down_sql.as_deref() else {
            let _ = db.close().await;
            bail!(
                "cannot roll back migration `{label}`: no `-- migrate:down` section or `.down.sql` file"
            );
        };

        if dry_run {
            executed.push(label.clone());
            preview_sql.push((label, down_sql.to_owned()));
            continue;
        }

        let statements = split_sql_statements(down_sql);
        let txn = db
            .begin()
            .await
            .with_context(|| format!("failed to begin rollback transaction for `{label}`"))?;
        for stmt in &statements {
            txn.execute_unprepared(stmt)
                .await
                .with_context(|| format!("failed to execute rollback statement in `{label}`"))?;
        }
        let delete_sql = format!(
            "DELETE FROM {TRACKING_TABLE} WHERE version = '{}'",
            escape_sql_literal(&rec.version)
        );
        txn.execute_unprepared(&delete_sql)
            .await
            .with_context(|| format!("failed to remove tracking row for `{label}`"))?;
        txn.commit()
            .await
            .with_context(|| format!("failed to commit rollback for `{label}`"))?;
        executed.push(label);
    }

    let _ = db.close().await;
    Ok(MigrationRunReport {
        executed,
        dry_run,
        preview_sql,
    })
}

/// Drops all user tables in the target database, re-applies all migrations from scratch, and
/// optionally executes seed files from `seed_dir`.
///
/// Refuses to run unless `force == true`.
///
/// # Errors
///
/// Returns an error if `force` is `false`, dropping tables fails, migrating fails, or seeding
/// fails.
pub async fn migrate_fresh(
    database_url: &str,
    migrations_dir: &Path,
    force: bool,
    seed_dir: Option<&Path>,
) -> Result<String> {
    if !force {
        bail!(
            "refusing to wipe database without confirmation: pass --force to run migrations:fresh"
        );
    }

    let backend = parse_database_url(database_url)?.backend;
    let db = Database::connect(database_url).await.with_context(|| {
        format!(
            "failed to connect to database `{}`",
            redact_database_url(database_url)
        )
    })?;

    drop_all_tables(&db, backend).await?;
    let _ = db.close().await;

    let run = migrate_up(database_url, migrations_dir, None, false).await?;
    let mut summary = format!(
        "Reset database and applied {} migration(s).",
        run.executed.len()
    );
    if !run.executed.is_empty() {
        summary = format!(
            "Reset database. Applied {} migration(s): {}",
            run.executed.len(),
            run.executed.join(", ")
        );
    }

    if let Some(dir) = seed_dir {
        let seed_summary = run_seeds(database_url, dir, None).await?;
        let _ = write!(summary, "\n{seed_summary}");
    }

    Ok(summary)
}

async fn drop_all_tables(db: &DatabaseConnection, backend: DbBackendKind) -> Result<()> {
    match backend {
        DbBackendKind::Sqlite => {
            db.execute_unprepared("PRAGMA foreign_keys = OFF;")
                .await
                .context("failed to disable SQLite foreign keys")?;
            let rows = db
                .query_all_raw(Statement::from_string(
                    backend.to_sea_orm(),
                    "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
                ))
                .await
                .context("failed to list SQLite tables")?;
            for qr in &rows {
                let val = JsonValue::from_query_result(qr, "")?;
                if let Some(name) = val.get("name").and_then(serde_json::Value::as_str) {
                    let quoted = quote_ident(name, DbBackendKind::Sqlite);
                    db.execute_unprepared(&format!("DROP TABLE IF EXISTS {quoted};"))
                        .await
                        .with_context(|| format!("failed to drop SQLite table `{name}`"))?;
                }
            }
            db.execute_unprepared("PRAGMA foreign_keys = ON;")
                .await
                .context("failed to re-enable SQLite foreign keys")?;
        }
        DbBackendKind::Postgres => {
            db.execute_unprepared("DROP SCHEMA public CASCADE;")
                .await
                .context("failed to drop PostgreSQL `public` schema")?;
            db.execute_unprepared("CREATE SCHEMA public;")
                .await
                .context("failed to recreate PostgreSQL `public` schema")?;
        }
        DbBackendKind::Mysql => {
            db.execute_unprepared("SET FOREIGN_KEY_CHECKS = 0;")
                .await
                .context("failed to disable MySQL foreign key checks")?;
            let rows = db
                .query_all_raw(Statement::from_string(
                    backend.to_sea_orm(),
                    "SELECT table_name FROM information_schema.tables WHERE table_schema = DATABASE()",
                ))
                .await
                .context("failed to list MySQL tables")?;
            for qr in &rows {
                let val = JsonValue::from_query_result(qr, "")?;
                let name = val
                    .get("table_name")
                    .or_else(|| val.get("TABLE_NAME"))
                    .and_then(serde_json::Value::as_str);
                if let Some(table) = name {
                    let quoted = quote_ident(table, DbBackendKind::Mysql);
                    db.execute_unprepared(&format!("DROP TABLE IF EXISTS {quoted};"))
                        .await
                        .with_context(|| format!("failed to drop MySQL table `{table}`"))?;
                }
            }
            db.execute_unprepared("SET FOREIGN_KEY_CHECKS = 1;")
                .await
                .context("failed to re-enable MySQL foreign key checks")?;
        }
    }
    Ok(())
}

fn escape_sql_literal(value: &str) -> String {
    value.replace('\'', "''")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_is_deterministic() {
        let a = compute_checksum("CREATE TABLE a (id INT);");
        let b = compute_checksum("CREATE TABLE a (id INT);");
        let c = compute_checksum("CREATE TABLE b (id INT);");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(a.len(), 16);
    }

    #[test]
    fn loads_single_and_paired_migration_formats() {
        let dir = std::env::temp_dir().join(format!(
            "veyrheim_cli_mig_formats_{}_{}",
            std::process::id(),
            uuid::Uuid::now_v7()
        ));
        fs::create_dir_all(&dir).unwrap();

        fs::write(
            dir.join("20260101000001_create_a.sql"),
            "-- migrate:up\nCREATE TABLE a (id INT);\n-- migrate:down\nDROP TABLE a;\n",
        )
        .unwrap();
        fs::write(
            dir.join("20260101000002_create_b.up.sql"),
            "CREATE TABLE b (id INT);\n",
        )
        .unwrap();
        fs::write(
            dir.join("20260101000002_create_b.down.sql"),
            "DROP TABLE b;\n",
        )
        .unwrap();
        fs::write(
            dir.join("20260101000003_plain.sql"),
            "CREATE TABLE c (id INT);\n",
        )
        .unwrap();

        let loaded = load_migrations(&dir).unwrap();
        assert_eq!(loaded.len(), 3);
        assert_eq!(loaded[0].version, "20260101000001");
        assert_eq!(loaded[0].down_sql.as_deref(), Some("DROP TABLE a;"));
        assert_eq!(loaded[1].version, "20260101000002");
        assert_eq!(loaded[1].down_sql.as_deref(), Some("DROP TABLE b;"));
        assert_eq!(loaded[2].version, "20260101000003");
        assert_eq!(loaded[2].down_sql, None);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn renders_migration_status_plain_colored_and_json() {
        let report = MigrationStatusReport {
            entries: vec![
                MigrationStatusEntry {
                    version: "20260101000001".to_owned(),
                    name: "create_books".to_owned(),
                    state: MigrationState::Applied,
                    applied_at: Some("2026-01-01T00:00:00Z".to_owned()),
                },
                MigrationStatusEntry {
                    version: "20260101000002".to_owned(),
                    name: "add_reviews".to_owned(),
                    state: MigrationState::Pending,
                    applied_at: None,
                },
                MigrationStatusEntry {
                    version: "20260101000003".to_owned(),
                    name: "drifted".to_owned(),
                    state: MigrationState::ChecksumMismatch {
                        recorded: "aaa".to_owned(),
                        actual: "bbb".to_owned(),
                    },
                    applied_at: Some("2026-01-01T00:00:01Z".to_owned()),
                },
                MigrationStatusEntry {
                    version: "20260101000004".to_owned(),
                    name: "removed".to_owned(),
                    state: MigrationState::MissingFile,
                    applied_at: Some("2026-01-01T00:00:02Z".to_owned()),
                },
            ],
            applied_count: 3,
            pending_count: 1,
        };

        let plain =
            render_migration_status_styled(&report, OutputFormat::Table, Theme::plain()).unwrap();
        assert!(!plain.contains('\x1b'));
        assert!(plain.contains("applied"));
        assert!(plain.contains("pending"));
        assert!(plain.contains("missing_file"));

        let colored =
            render_migration_status_styled(&report, OutputFormat::Table, Theme::colored()).unwrap();
        assert!(colored.contains('\x1b'));
        assert!(colored.contains("create_books"));
        assert!(colored.contains("add_reviews"));

        let json_out =
            render_migration_status_styled(&report, OutputFormat::Json, Theme::colored()).unwrap();
        assert!(!json_out.contains('\x1b'));
        assert!(serde_json::from_str::<serde_json::Value>(&json_out).is_ok());
    }

    #[tokio::test]
    async fn migrations_detect_checksum_mismatch_missing_file_target_version_and_dry_run() {
        let work_dir = std::env::temp_dir().join(format!(
            "veyrheim_cli_mig_edges_{}_{}",
            std::process::id(),
            uuid::Uuid::now_v7()
        ));
        let mig_dir = work_dir.join("migrations");
        fs::create_dir_all(&mig_dir).unwrap();
        let db_path = work_dir.join("mig_edges.sqlite");
        let url = format!("sqlite://{}?mode=rwc", db_path.display());

        let m1 = mig_dir.join("20260101000001_first.sql");
        let m2 = mig_dir.join("20260101000002_second.sql");
        fs::write(
            &m1,
            "-- migrate:up\nCREATE TABLE t1 (id INTEGER PRIMARY KEY);\n-- migrate:down\nDROP TABLE t1;\n",
        )
        .unwrap();
        fs::write(
            &m2,
            "-- migrate:up\nCREATE TABLE t2 (id INTEGER PRIMARY KEY);\n-- migrate:down\nDROP TABLE t2;\n",
        )
        .unwrap();

        let down_empty = migrate_down(&url, &mig_dir, 1, false).await.unwrap();
        assert_eq!(down_empty.executed, Vec::<String>::new());

        let dry_up = migrate_up(&url, &mig_dir, Some(1), true).await.unwrap();
        assert!(dry_up.dry_run);
        assert_eq!(dry_up.executed.len(), 1);
        let status_after_dry = migration_status(&url, &mig_dir).await.unwrap();
        assert_eq!(status_after_dry.applied_count, 0);

        let up_to = migrate_up(&url, &mig_dir, Some(1), false).await.unwrap();
        assert_eq!(up_to.executed.len(), 1);
        let status_partial = migration_status(&url, &mig_dir).await.unwrap();
        assert_eq!(status_partial.applied_count, 1);
        assert_eq!(status_partial.pending_count, 1);

        let dry_down = migrate_down(&url, &mig_dir, 1, true).await.unwrap();
        assert!(dry_down.dry_run);
        assert_eq!(dry_down.executed.len(), 1);
        assert_eq!(dry_down.preview_sql.len(), 1);

        fs::write(
            &m1,
            "-- migrate:up\nCREATE TABLE t1 (id INTEGER PRIMARY KEY, extra TEXT);\n-- migrate:down\nDROP TABLE t1;\n",
        )
        .unwrap();
        let status_mismatch = migration_status(&url, &mig_dir).await.unwrap();
        assert!(matches!(
            status_mismatch.entries[0].state,
            MigrationState::ChecksumMismatch { .. }
        ));

        fs::remove_file(&m1).unwrap();
        let status_missing = migration_status(&url, &mig_dir).await.unwrap();
        assert!(matches!(
            status_missing.entries[0].state,
            MigrationState::MissingFile
        ));

        assert!(migrate_fresh(&url, &mig_dir, false, None).await.is_err());

        let _ = fs::remove_dir_all(&work_dir);
    }

    #[test]
    fn generate_migration_avoids_duplicate_versions_within_same_second() {
        let dir = std::env::temp_dir().join(format!(
            "veyrheim_cli_mig_unique_{}_{}",
            std::process::id(),
            uuid::Uuid::now_v7()
        ));
        fs::create_dir_all(&dir).unwrap();

        let p1 = generate_migration(&dir, "create_books", None, None).unwrap();
        let p2 = generate_migration(&dir, "create_authors", None, None).unwrap();
        let p3 = generate_migration(&dir, "create_reviews", None, None).unwrap();
        assert_ne!(p1, p2);
        assert_ne!(p2, p3);

        let loaded = load_migrations(&dir).unwrap();
        assert_eq!(loaded.len(), 3);
        let versions: BTreeSet<&str> = loaded.iter().map(|m| m.version.as_str()).collect();
        assert_eq!(versions.len(), 3);

        let _ = fs::remove_dir_all(&dir);
    }
}
