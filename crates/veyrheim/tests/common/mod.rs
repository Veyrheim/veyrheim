use std::future::Future;
use std::path::{Path, PathBuf};

use sea_orm::{ConnectionTrait, Database, DatabaseConnection};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestBackend {
    Sqlite,
    Postgres,
    Mysql,
}

pub async fn run_with_isolated_db<F, Fut>(backend: TestBackend, test_fn: F)
where
    F: FnOnce(DatabaseConnection) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    match backend {
        TestBackend::Sqlite => run_sqlite(test_fn).await,
        TestBackend::Postgres => run_postgres(test_fn).await,
        TestBackend::Mysql => run_mysql(test_fn).await,
    }
}

struct SqliteFileGuard {
    path: PathBuf,
}

impl Drop for SqliteFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_file(append_suffix(&self.path, "-wal"));
        let _ = std::fs::remove_file(append_suffix(&self.path, "-shm"));
    }
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

fn temp_db_name() -> String {
    format!("vh_orm_{}", Uuid::now_v7().simple())
}

fn replace_url_database(url: &str, new_db: &str) -> String {
    let (before_query, query_part) = match url.find('?') {
        Some(idx) => (&url[..idx], &url[idx..]),
        None => (url, ""),
    };

    let scheme_end = before_query.find("://").map_or(0, |idx| idx + "://".len());
    let base = match before_query[scheme_end..].find('/') {
        Some(rel_slash) => &before_query[..scheme_end + rel_slash],
        None => before_query,
    };

    format!("{base}/{new_db}{query_part}")
}

fn resume_if_failed(outcome: Result<(), tokio::task::JoinError>) {
    if let Err(err) = outcome {
        if err.is_panic() {
            std::panic::resume_unwind(err.into_panic());
        }
        panic!("isolated database test task failed: {err}");
    }
}

async fn run_sqlite<F, Fut>(test_fn: F)
where
    F: FnOnce(DatabaseConnection) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let path = std::env::temp_dir().join(format!("{}.sqlite", temp_db_name()));
    let guard = SqliteFileGuard { path: path.clone() };
    let url = format!("sqlite://{}?mode=rwc", path.display());

    let db = Database::connect(&url)
        .await
        .expect("connect file-backed sqlite");
    db.execute_unprepared("PRAGMA foreign_keys = ON;")
        .await
        .expect("enable sqlite foreign keys");

    let outcome = tokio::spawn(test_fn(db.clone())).await;
    let _ = db.close().await;
    drop(guard);

    resume_if_failed(outcome);
}

async fn run_postgres<F, Fut>(test_fn: F)
where
    F: FnOnce(DatabaseConnection) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let base_url = std::env::var("TEST_POSTGRES_URL")
        .expect("TEST_POSTGRES_URL must be set to run PostgreSQL integration tests");
    let db_name = temp_db_name();
    let admin_url = replace_url_database(&base_url, "postgres");
    let isolated_url = replace_url_database(&base_url, &db_name);

    let admin_db = Database::connect(&admin_url)
        .await
        .expect("connect postgres maintenance database");
    admin_db
        .execute_unprepared(&format!("CREATE DATABASE \"{db_name}\""))
        .await
        .expect("create isolated postgres database");

    let outcome = match Database::connect(&isolated_url).await {
        Ok(db) => {
            let res = tokio::spawn(test_fn(db.clone())).await;
            let _ = db.close().await;
            Ok(res)
        }
        Err(err) => Err(err),
    };

    let _ = admin_db
        .execute_unprepared(&format!(
            "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = '{db_name}' AND pid <> pg_backend_pid()"
        ))
        .await;
    admin_db
        .execute_unprepared(&format!("DROP DATABASE IF EXISTS \"{db_name}\""))
        .await
        .expect("drop isolated postgres database");
    let _ = admin_db.close().await;

    match outcome {
        Ok(join_res) => resume_if_failed(join_res),
        Err(err) => panic!("connect isolated postgres database: {err}"),
    }
}

async fn run_mysql<F, Fut>(test_fn: F)
where
    F: FnOnce(DatabaseConnection) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let base_url = std::env::var("TEST_MYSQL_URL")
        .expect("TEST_MYSQL_URL must be set to run MySQL integration tests");
    let db_name = temp_db_name();
    let admin_url = replace_url_database(&base_url, "");
    let isolated_url = replace_url_database(&base_url, &db_name);

    let admin_db = Database::connect(&admin_url)
        .await
        .expect("connect mysql maintenance server");
    admin_db
        .execute_unprepared(&format!("CREATE DATABASE `{db_name}`"))
        .await
        .expect("create isolated mysql database");

    let outcome = match Database::connect(&isolated_url).await {
        Ok(db) => {
            let res = tokio::spawn(test_fn(db.clone())).await;
            let _ = db.close().await;
            Ok(res)
        }
        Err(err) => Err(err),
    };

    admin_db
        .execute_unprepared(&format!("DROP DATABASE IF EXISTS `{db_name}`"))
        .await
        .expect("drop isolated mysql database");
    let _ = admin_db.close().await;

    match outcome {
        Ok(join_res) => resume_if_failed(join_res),
        Err(err) => panic!("connect isolated mysql database: {err}"),
    }
}
