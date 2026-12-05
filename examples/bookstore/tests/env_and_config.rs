//! Tests for `.env` / `.env.example` configuration, `DATABASE_URL` validation, and rejection of
//! in-memory SQLite (`:memory:`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use uuid::Uuid;

fn parse_env_file(path: &Path) -> HashMap<String, String> {
    assert!(path.is_file(), "expected env file at {}", path.display());
    dotenvy::from_path_iter(path)
        .expect("parse env file with dotenvy")
        .map(|entry| entry.expect("valid KEY=VALUE entry"))
        .collect()
}

#[test]
fn env_and_env_example_files_exist_parse_cleanly_and_configure_file_backed_sqlite() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));

    for filename in [".env", ".env.example"] {
        let vars = parse_env_file(&manifest_dir.join(filename));

        for key in ["BIND_ADDR", "RUST_LOG", "JWT_SECRET", "DATABASE_URL"] {
            let value = vars
                .get(key)
                .unwrap_or_else(|| panic!("{filename} must define `{key}`"));
            assert!(
                !value.trim().is_empty(),
                "{filename} must set a non-empty `{key}`"
            );
        }

        let db_url = &vars["DATABASE_URL"];
        assert!(
            !db_url.contains(":memory:"),
            "{filename} must not configure in-memory SQLite"
        );
        let validated = bookstore::validate_database_url(db_url)
            .unwrap_or_else(|err| panic!("{filename} DATABASE_URL failed validation: {err}"));
        assert!(
            validated.starts_with("sqlite://"),
            "{filename} default DATABASE_URL should be a file-backed sqlite:// URL, got {validated}"
        );
    }
}

#[tokio::test]
async fn setup_database_rejects_in_memory_sqlite_and_unsupported_schemes() {
    for invalid in [
        "",
        "   ",
        "sqlite::memory:",
        "sqlite://:memory:",
        "sqlite::memory:?cache=shared",
        "sqlite://:memory:?mode=memory",
        "sqlite://bookstore.sqlite?mode=memory",
        "sqlite:",
        "sqlite://",
        "oracle://host/db",
    ] {
        let err = bookstore::setup_database(invalid)
            .await
            .expect_err(&format!("expected `{invalid}` to be rejected"));
        let message = err.to_string();
        assert!(
            !message.is_empty(),
            "rejection error for `{invalid}` must include a clear message"
        );
    }
}

#[tokio::test]
async fn env_database_url_format_boots_seeds_and_builds_app_end_to_end() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let vars = parse_env_file(&manifest_dir.join(".env"));
    let template_url = &vars["DATABASE_URL"];

    let temp_dir = std::env::temp_dir().join(format!("vh_bs_env_{}", Uuid::now_v7().simple()));
    let relative_sqlite = template_url
        .strip_prefix("sqlite://")
        .expect(".env DATABASE_URL starts with sqlite://");
    let (file_name, query) = relative_sqlite
        .split_once('?')
        .map_or((relative_sqlite, None), |(f, q)| (f, Some(q)));

    let db_file = temp_dir.join(file_name);
    let url = match query {
        Some(q) => format!("sqlite://{}?{q}", db_file.display()),
        None => format!("sqlite://{}", db_file.display()),
    };

    let db = bookstore::setup_database(&url)
        .await
        .expect("setup file-backed sqlite from .env format");
    bookstore::seed_sample_data(&db)
        .await
        .expect("seed sample data");
    bookstore::seed_sample_data(&db)
        .await
        .expect("idempotent re-seed");
    let _app = bookstore::build_app(&db).expect("build app");
    let _ = db.close().await;

    assert!(db_file.is_file(), "expected SQLite file to be created");

    let _ = std::fs::remove_file(&db_file);
    let mut wal = db_file.as_os_str().to_os_string();
    wal.push("-wal");
    let _ = std::fs::remove_file(PathBuf::from(wal));
    let mut shm = db_file.as_os_str().to_os_string();
    shm.push("-shm");
    let _ = std::fs::remove_file(PathBuf::from(shm));
    let _ = std::fs::remove_dir_all(&temp_dir);
}
