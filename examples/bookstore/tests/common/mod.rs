use std::future::Future;
use std::path::PathBuf;

use axum::Router;
use sea_orm::{ConnectionTrait, Database, DatabaseConnection};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use uuid::Uuid;

#[derive(Clone, Copy, Debug)]
pub enum TestBackend {
    Sqlite,
    Postgres,
    Mysql,
}

pub struct ServerGuard {
    handle: JoinHandle<()>,
}

impl ServerGuard {
    pub fn new(handle: JoinHandle<()>) -> Self {
        Self { handle }
    }
}

impl Drop for ServerGuard {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

pub async fn spawn_router(router: Router) -> (String, ServerGuard) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind ephemeral port");
    let addr = listener.local_addr().expect("local addr");
    let handle = tokio::spawn(async move {
        axum::serve(listener, router).await.expect("serve");
    });
    (format!("http://{addr}"), ServerGuard::new(handle))
}

enum IsolatedTarget {
    Sqlite { path: PathBuf },
    Postgres { admin_url: String, db_name: String },
    Mysql { admin_url: String, db_name: String },
}

struct IsolatedDatabase {
    url: String,
    target: IsolatedTarget,
}

impl IsolatedDatabase {
    async fn create(backend: TestBackend) -> Self {
        let db_name = format!("vh_bs_{}", Uuid::now_v7().simple());
        match backend {
            TestBackend::Sqlite => {
                let path = std::env::temp_dir().join(format!("{db_name}.sqlite"));
                let url = format!("sqlite://{}?mode=rwc", path.display());
                Self {
                    url,
                    target: IsolatedTarget::Sqlite { path },
                }
            }
            TestBackend::Postgres => {
                let base_url = std::env::var("TEST_POSTGRES_URL")
                    .expect("TEST_POSTGRES_URL must be set to run PostgreSQL integration tests");
                let admin_url = replace_database_name(&base_url, "postgres");
                let admin = Database::connect(&admin_url)
                    .await
                    .expect("connect to TEST_POSTGRES_URL maintenance database");
                admin
                    .execute_unprepared(&format!(r#"CREATE DATABASE "{db_name}""#))
                    .await
                    .expect("create isolated postgres database");
                let _ = admin.close().await;

                let url = replace_database_name(&base_url, &db_name);
                Self {
                    url,
                    target: IsolatedTarget::Postgres { admin_url, db_name },
                }
            }
            TestBackend::Mysql => {
                let base_url = std::env::var("TEST_MYSQL_URL")
                    .expect("TEST_MYSQL_URL must be set to run MySQL integration tests");
                let admin_url = replace_database_name(&base_url, "");
                let admin = Database::connect(&admin_url)
                    .await
                    .expect("connect to TEST_MYSQL_URL maintenance server");
                admin
                    .execute_unprepared(&format!("CREATE DATABASE `{db_name}`"))
                    .await
                    .expect("create isolated mysql database");
                let _ = admin.close().await;

                let url = replace_database_name(&base_url, &db_name);
                Self {
                    url,
                    target: IsolatedTarget::Mysql { admin_url, db_name },
                }
            }
        }
    }

    async fn cleanup(self) {
        match self.target {
            IsolatedTarget::Sqlite { path } => {
                let _ = std::fs::remove_file(&path);
                let mut wal = path.as_os_str().to_os_string();
                wal.push("-wal");
                let _ = std::fs::remove_file(PathBuf::from(wal));
                let mut shm = path.as_os_str().to_os_string();
                shm.push("-shm");
                let _ = std::fs::remove_file(PathBuf::from(shm));
            }
            IsolatedTarget::Postgres { admin_url, db_name } => {
                let admin = Database::connect(&admin_url)
                    .await
                    .expect("reconnect to TEST_POSTGRES_URL for cleanup");
                admin
                    .execute_unprepared(&format!(
                        r#"DROP DATABASE IF EXISTS "{db_name}" WITH (FORCE)"#
                    ))
                    .await
                    .expect("drop isolated postgres database");
                let _ = admin.close().await;
            }
            IsolatedTarget::Mysql { admin_url, db_name } => {
                let admin = Database::connect(&admin_url)
                    .await
                    .expect("reconnect to TEST_MYSQL_URL for cleanup");
                admin
                    .execute_unprepared(&format!("DROP DATABASE IF EXISTS `{db_name}`"))
                    .await
                    .expect("drop isolated mysql database");
                let _ = admin.close().await;
            }
        }
    }
}

fn replace_database_name(url: &str, db_name: &str) -> String {
    let (without_query, query) = match url.split_once('?') {
        Some((base, q)) => (base, Some(q)),
        None => (url, None),
    };
    let scheme_end = without_query
        .find("://")
        .expect("database URL must include scheme://")
        + 3;
    let base = match without_query[scheme_end..].find('/') {
        Some(offset) => &without_query[..scheme_end + offset],
        None => without_query,
    };
    match query {
        Some(q) => format!("{base}/{db_name}?{q}"),
        None => format!("{base}/{db_name}"),
    }
}

pub async fn with_isolated_database<F, Fut>(backend: TestBackend, test_fn: F)
where
    F: FnOnce(DatabaseConnection) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let isolated = IsolatedDatabase::create(backend).await;
    let db = bookstore::setup_database(&isolated.url)
        .await
        .expect("setup isolated bookstore database");

    let handle = tokio::spawn(async move {
        test_fn(db.clone()).await;
        let _ = db.close().await;
    });

    let result = handle.await;
    isolated.cleanup().await;

    if let Err(err) = result {
        if err.is_panic() {
            std::panic::resume_unwind(err.into_panic());
        }
        panic!("test task cancelled unexpectedly: {err}");
    }
}
