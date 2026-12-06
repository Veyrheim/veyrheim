//! Project discovery, Cargo manifest inspection, safe `.env` loading, and toolchain detection.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

/// Detected host Rust toolchain and platform information.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolchainInfo {
    /// Output of `rustc --version` (or `"unknown"` if unavailable).
    pub rustc_version: String,
    /// Output of `cargo --version` (or `"unknown"` if unavailable).
    pub cargo_version: String,
    /// Target operating system (`std::env::consts::OS`).
    pub os: String,
    /// Target CPU architecture (`std::env::consts::ARCH`).
    pub arch: String,
}

impl ToolchainInfo {
    /// Detects the active `rustc` and `cargo` versions along with OS/arch metadata.
    pub fn detect() -> Self {
        Self {
            rustc_version: run_version_cmd("rustc"),
            cargo_version: run_version_cmd("cargo"),
            os: std::env::consts::OS.to_owned(),
            arch: std::env::consts::ARCH.to_owned(),
        }
    }
}

fn run_version_cmd(program: &str) -> String {
    Command::new(program)
        .arg("--version")
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map_or_else(|| "unknown".to_owned(), |s| s.trim().to_owned())
}

/// Discovered Veyrheim project or Cargo workspace context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectContext {
    /// Root directory of the selected package (or workspace root if virtual).
    pub root: PathBuf,
    /// Path to the selected `Cargo.toml`.
    pub manifest_path: PathBuf,
    /// Workspace root directory if this package belongs to a Cargo workspace.
    pub workspace_root: Option<PathBuf>,
    /// `[package].name` from `Cargo.toml`, if present.
    pub package_name: Option<String>,
    /// `[package].version` from `Cargo.toml`, if present.
    pub package_version: Option<String>,
    /// Primary binary target name, if declared or inferred.
    pub bin_name: Option<String>,
    /// Whether the selected manifest defines a `[workspace]` section.
    pub is_workspace: bool,
    /// Declared `veyrheim` dependency version, if found.
    pub veyrheim_version: Option<String>,
    /// Declared `veyrheim` dependency feature flags.
    pub veyrheim_features: Vec<String>,
    /// Whether ORM support (`orm` feature or `veyrheim-orm` / `sea-orm` dependency) is enabled.
    pub has_orm: bool,
    /// Source directory (`<root>/src`).
    pub src_dir: PathBuf,
    /// Migrations directory (`<root>/migrations`).
    pub migrations_dir: PathBuf,
    /// `.env` / `.env.local` files parsed into [`Self::env_vars`].
    pub env_files_loaded: Vec<PathBuf>,
    /// Environment variables parsed from `.env` and `.env.local` without mutating process env.
    pub env_vars: BTreeMap<String, String>,
    /// Resolved `DATABASE_URL` from process environment or `.env` files, if present.
    pub database_url: Option<String>,
    /// Inferred relational database backend (`sqlite`, `postgres`, or `mysql`), if detectable.
    pub db_backend: Option<crate::db::DbBackendKind>,
}

impl ProjectContext {
    /// Discovers the nearest Cargo project starting from `start_dir` (or current directory).
    ///
    /// When `package` is `Some(name)` and the discovered manifest is a Cargo workspace (or
    /// belongs to one), this resolves to that workspace member's directory.
    ///
    /// # Errors
    ///
    /// Returns an error if no `Cargo.toml` is found, if `Cargo.toml` cannot be parsed, or if a
    /// requested workspace `package` cannot be located.
    pub fn discover(start_dir: Option<&Path>, package: Option<&str>) -> Result<Self> {
        Self::discover_with_env(start_dir, package, |key| std::env::var(key).ok())
    }

    fn discover_with_env(
        start_dir: Option<&Path>,
        package: Option<&str>,
        process_env: impl Fn(&str) -> Option<String>,
    ) -> Result<Self> {
        let base = match start_dir {
            Some(dir) => dir.to_path_buf(),
            None => std::env::current_dir().context("failed to determine current directory")?,
        };

        let initial_manifest = find_nearest_manifest(&base).ok_or_else(|| {
            anyhow::anyhow!(
                "could not find `Cargo.toml` in `{}` or any parent directory",
                base.display()
            )
        })?;
        let initial_root = initial_manifest
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        let initial_toml = parse_toml_file(&initial_manifest)?;

        let mut workspace_root = if initial_toml.get("workspace").is_some() {
            Some(initial_root.clone())
        } else {
            find_enclosing_workspace(&initial_root)
        };

        let (root, manifest_path, manifest_toml) = if let Some(pkg_name) = package {
            let ws_root = workspace_root
                .clone()
                .unwrap_or_else(|| initial_root.clone());
            let ws_manifest = ws_root.join("Cargo.toml");
            let ws_toml = parse_toml_file(&ws_manifest)?;

            if table_str(&initial_toml, &["package", "name"]) == Some(pkg_name) {
                (initial_root, initial_manifest, initial_toml)
            } else if let Some((member_dir, member_manifest, member_toml)) =
                find_workspace_member(&ws_root, &ws_toml, pkg_name)?
            {
                workspace_root = Some(ws_root);
                (member_dir, member_manifest, member_toml)
            } else {
                bail!(
                    "workspace package `{pkg_name}` was not found under `{}`",
                    ws_root.display()
                );
            }
        } else {
            (initial_root, initial_manifest, initial_toml)
        };

        let is_workspace = manifest_toml.get("workspace").is_some();
        let package_name = table_str(&manifest_toml, &["package", "name"]).map(ToOwned::to_owned);
        let package_version = resolve_package_version(&manifest_toml, workspace_root.as_deref());
        let bin_name = detect_bin_name(&root, &manifest_toml, package_name.as_deref());
        let (veyrheim_version, veyrheim_features, has_orm) =
            extract_veyrheim_dependency(&manifest_toml);

        let mut env_files_loaded = Vec::new();
        let mut env_vars = BTreeMap::new();

        // Load workspace-level .env first (if distinct), then package-level .env and .env.local.
        if let Some(ws) = workspace_root.as_deref()
            && ws != root
        {
            load_env_files_in_dir(ws, &mut env_files_loaded, &mut env_vars);
        }
        load_env_files_in_dir(&root, &mut env_files_loaded, &mut env_vars);

        let src_dir = root.join("src");
        let migrations_dir = root.join("migrations");

        let mut ctx = Self {
            root,
            manifest_path,
            workspace_root,
            package_name,
            package_version,
            bin_name,
            is_workspace,
            veyrheim_version,
            veyrheim_features,
            has_orm,
            src_dir,
            migrations_dir,
            env_files_loaded,
            env_vars,
            database_url: None,
            db_backend: None,
        };
        ctx.database_url = process_env("DATABASE_URL")
            .filter(|v| !v.is_empty())
            .or_else(|| ctx.env_vars.get("DATABASE_URL").cloned());
        ctx.db_backend = ctx
            .database_url
            .as_deref()
            .and_then(|u| crate::db::DbBackendKind::from_url(u).ok())
            .or_else(|| {
                infer_db_backend_from_manifest(&manifest_toml, ctx.workspace_root.as_deref())
            });
        Ok(ctx)
    }

    /// Reads an environment variable, preferring the current process environment over `.env` files.
    pub fn env_var(&self, key: &str) -> Option<String> {
        std::env::var(key)
            .ok()
            .filter(|v| !v.is_empty())
            .or_else(|| self.env_vars.get(key).cloned())
    }

    /// Resolves the database URL from an explicit CLI flag, process env, or `.env` files.
    ///
    /// # Errors
    ///
    /// Returns an error if no database URL is configured.
    pub fn resolve_database_url(&self, explicit: Option<&str>) -> Result<String> {
        if let Some(url) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
            return Ok(url.to_owned());
        }
        if let Some(url) = self.env_var("DATABASE_URL") {
            return Ok(url);
        }
        bail!(
            "DATABASE_URL is not set. Pass `--database-url`, export `DATABASE_URL`, or define it in `.env`."
        )
    }

    /// Applies `.env` variables to a `tokio::process::Command` without overriding variables
    /// already set in the current process environment.
    pub fn apply_env_to_tokio_command(&self, cmd: &mut tokio::process::Command) {
        for (key, value) in &self.env_vars {
            if std::env::var_os(key).is_none() {
                cmd.env(key, value);
            }
        }
    }

    /// Returns a deterministic sorted list of all `.rs` source files under [`Self::src_dir`].
    pub fn find_rust_files(&self) -> Vec<PathBuf> {
        let mut files = Vec::new();
        if self.src_dir.is_dir() {
            collect_rust_files(&self.src_dir, &mut files);
        }
        files.sort();
        files
    }
}

fn find_nearest_manifest(start: &Path) -> Option<PathBuf> {
    let mut current = if start.is_file() {
        start.parent()?.to_path_buf()
    } else {
        start.to_path_buf()
    };

    loop {
        let candidate = current.join("Cargo.toml");
        if candidate.is_file() {
            return Some(candidate);
        }
        if !current.pop() {
            return None;
        }
    }
}

fn find_enclosing_workspace(start: &Path) -> Option<PathBuf> {
    let mut current = start.parent()?.to_path_buf();
    loop {
        let candidate = current.join("Cargo.toml");
        if candidate.is_file()
            && let Ok(parsed) = parse_toml_file(&candidate)
            && parsed.get("workspace").is_some()
        {
            return Some(current);
        }
        if !current.pop() {
            return None;
        }
    }
}

fn parse_toml_file(path: &Path) -> Result<toml::Value> {
    let content =
        fs::read_to_string(path).with_context(|| format!("failed to read `{}`", path.display()))?;
    toml::from_str(&content).with_context(|| format!("failed to parse `{}`", path.display()))
}

fn find_workspace_member(
    ws_root: &Path,
    ws_toml: &toml::Value,
    package_name: &str,
) -> Result<Option<(PathBuf, PathBuf, toml::Value)>> {
    let Some(members) = ws_toml
        .get("workspace")
        .and_then(|w| w.get("members"))
        .and_then(toml::Value::as_array)
    else {
        return Ok(None);
    };

    for member in members.iter().filter_map(toml::Value::as_str) {
        for candidate_dir in expand_member_pattern(ws_root, member) {
            let manifest = candidate_dir.join("Cargo.toml");
            if !manifest.is_file() {
                continue;
            }
            let parsed = parse_toml_file(&manifest)?;
            if table_str(&parsed, &["package", "name"]) == Some(package_name) {
                return Ok(Some((candidate_dir, manifest, parsed)));
            }
        }
    }
    Ok(None)
}

fn expand_member_pattern(ws_root: &Path, pattern: &str) -> Vec<PathBuf> {
    if let Some(prefix) = pattern.strip_suffix("/*") {
        let parent = ws_root.join(prefix);
        let mut dirs = Vec::new();
        if let Ok(entries) = fs::read_dir(&parent) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                }
            }
        }
        dirs.sort();
        dirs
    } else {
        vec![ws_root.join(pattern)]
    }
}

fn table_str<'a>(root: &'a toml::Value, path: &[&str]) -> Option<&'a str> {
    let mut current = root;
    for key in path {
        current = current.get(*key)?;
    }
    current.as_str()
}

fn resolve_package_version(
    manifest: &toml::Value,
    workspace_root: Option<&Path>,
) -> Option<String> {
    if let Some(v) = table_str(manifest, &["package", "version"]) {
        return Some(v.to_owned());
    }
    let uses_workspace = manifest
        .get("package")
        .and_then(|p| p.get("version"))
        .and_then(|v| v.get("workspace"))
        .and_then(toml::Value::as_bool)
        .unwrap_or(false);
    if uses_workspace
        && let Some(ws_root) = workspace_root
        && let Ok(ws_toml) = parse_toml_file(&ws_root.join("Cargo.toml"))
    {
        return table_str(&ws_toml, &["workspace", "package", "version"]).map(ToOwned::to_owned);
    }
    None
}

fn detect_bin_name(
    root: &Path,
    manifest: &toml::Value,
    package_name: Option<&str>,
) -> Option<String> {
    if let Some(bins) = manifest.get("bin").and_then(toml::Value::as_array)
        && let Some(first_name) = bins
            .first()
            .and_then(|b| b.get("name"))
            .and_then(toml::Value::as_str)
    {
        return Some(first_name.to_owned());
    }
    if root.join("src/main.rs").is_file() {
        return package_name.map(ToOwned::to_owned);
    }
    None
}

fn extract_veyrheim_dependency(manifest: &toml::Value) -> (Option<String>, Vec<String>, bool) {
    let Some(deps) = manifest.get("dependencies").and_then(toml::Value::as_table) else {
        return (None, Vec::new(), false);
    };

    let mut version = None;
    let mut features = Vec::new();
    let mut has_orm = deps.contains_key("veyrheim-orm") || deps.contains_key("sea-orm");

    if let Some(veyrheim) = deps.get("veyrheim") {
        match veyrheim {
            toml::Value::String(v) => version = Some(v.clone()),
            toml::Value::Table(tbl) => {
                if let Some(v) = tbl.get("version").and_then(toml::Value::as_str) {
                    version = Some(v.to_owned());
                } else if tbl.get("workspace").and_then(toml::Value::as_bool) == Some(true) {
                    version = Some("workspace".to_owned());
                } else if let Some(path) = tbl.get("path").and_then(toml::Value::as_str) {
                    version = Some(format!("path:{path}"));
                } else if let Some(git) = tbl.get("git").and_then(toml::Value::as_str) {
                    version = Some(format!("git:{git}"));
                }
                if let Some(arr) = tbl.get("features").and_then(toml::Value::as_array) {
                    for feat in arr.iter().filter_map(toml::Value::as_str) {
                        if feat == "orm" {
                            has_orm = true;
                        }
                        features.push(feat.to_owned());
                    }
                }
            }
            _ => {}
        }
    }

    (version, features, has_orm)
}

fn infer_db_backend_from_manifest(
    manifest: &toml::Value,
    workspace_root: Option<&Path>,
) -> Option<crate::db::DbBackendKind> {
    let sea_orm = manifest
        .get("dependencies")
        .and_then(|d| d.get("sea-orm"))?;

    let mut features = extract_dep_features(sea_orm);

    let uses_workspace = sea_orm
        .get("workspace")
        .and_then(toml::Value::as_bool)
        .unwrap_or(false);
    if uses_workspace
        && let Some(ws_root) = workspace_root
        && let Ok(ws_toml) = parse_toml_file(&ws_root.join("Cargo.toml"))
        && let Some(ws_sea_orm) = ws_toml
            .get("workspace")
            .and_then(|w| w.get("dependencies"))
            .and_then(|d| d.get("sea-orm"))
    {
        features.extend(extract_dep_features(ws_sea_orm));
    }

    if features.iter().any(|f| f == "sqlx-all") {
        return None;
    }

    let has_sqlite = features.iter().any(|f| f == "sqlx-sqlite");
    let has_postgres = features.iter().any(|f| f == "sqlx-postgres");
    let has_mysql = features.iter().any(|f| f == "sqlx-mysql");

    match (has_sqlite, has_postgres, has_mysql) {
        (true, false, false) => Some(crate::db::DbBackendKind::Sqlite),
        (false, true, false) => Some(crate::db::DbBackendKind::Postgres),
        (false, false, true) => Some(crate::db::DbBackendKind::Mysql),
        _ => None,
    }
}

fn extract_dep_features(dep: &toml::Value) -> Vec<String> {
    dep.get("features")
        .and_then(toml::Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(toml::Value::as_str)
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn load_env_files_in_dir(
    dir: &Path,
    loaded: &mut Vec<PathBuf>,
    vars: &mut BTreeMap<String, String>,
) {
    for filename in [".env", ".env.local"] {
        let path = dir.join(filename);
        if !path.is_file() {
            continue;
        }
        if let Ok(iter) = dotenvy::from_path_iter(&path) {
            loaded.push(path);
            for item in iter.flatten() {
                vars.insert(item.0, item.1);
            }
        }
    }
}

pub(crate) fn collect_rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rust_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "veyrheim_cli_project_{label}_{}_{}",
            std::process::id(),
            uuid::Uuid::now_v7()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn discovers_single_crate_and_env_precedence() {
        let dir = temp_dir("single");
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            r#"[package]
name = "demo-api"
version = "0.2.0"
edition = "2024"

[dependencies]
veyrheim = { version = "0.1.0", features = ["orm", "swagger-ui"] }
"#,
        )
        .unwrap();
        fs::write(
            dir.join(".env"),
            "DATABASE_URL=sqlite://base.db\nAPP_ENV=dev\n",
        )
        .unwrap();
        fs::write(dir.join(".env.local"), "DATABASE_URL=sqlite://local.db\n").unwrap();

        let ctx = ProjectContext::discover(Some(&dir), None).unwrap();
        assert_eq!(ctx.package_name.as_deref(), Some("demo-api"));
        assert_eq!(ctx.package_version.as_deref(), Some("0.2.0"));
        assert_eq!(ctx.bin_name.as_deref(), Some("demo-api"));
        assert_eq!(ctx.veyrheim_version.as_deref(), Some("0.1.0"));
        assert!(ctx.has_orm);
        assert_eq!(ctx.env_files_loaded.len(), 2);
        assert_eq!(
            ctx.env_vars.get("DATABASE_URL").map(String::as_str),
            Some("sqlite://local.db")
        );
        assert_eq!(ctx.env_vars.get("APP_ENV").map(String::as_str), Some("dev"));
        assert_eq!(
            ctx.resolve_database_url(Some("postgres://explicit"))
                .unwrap(),
            "postgres://explicit"
        );
        assert_eq!(ctx.find_rust_files().len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn discovers_workspace_member_korsholm_api() {
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let ctx = ProjectContext::discover(Some(workspace_root), Some("korsholm-api")).unwrap();
        assert_eq!(ctx.package_name.as_deref(), Some("korsholm-api"));
        assert_eq!(ctx.workspace_root.as_deref(), Some(workspace_root));
        assert!(ctx.has_orm);
        assert_ne!(ctx.find_rust_files(), Vec::<PathBuf>::new());
    }

    #[test]
    fn detects_db_backend_from_database_url_and_cargo_features() {
        use crate::db::DbBackendKind;

        let pg_dir = temp_dir("backend_url");
        fs::write(
            pg_dir.join("Cargo.toml"),
            "[package]\nname = \"pg-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nsea-orm = { version = \"1\", features = [\"sqlx-sqlite\"] }\n",
        )
        .unwrap();
        fs::write(
            pg_dir.join(".env"),
            "DATABASE_URL=postgres://postgres:postgres@127.0.0.1:5432/pg_app\n",
        )
        .unwrap();
        let pg_ctx = ProjectContext::discover_with_env(Some(&pg_dir), None, |_| None).unwrap();
        assert_eq!(pg_ctx.db_backend, Some(DbBackendKind::Postgres));

        let env_override_ctx = ProjectContext::discover_with_env(Some(&pg_dir), None, |key| {
            (key == "DATABASE_URL").then(|| "mysql://root:pw@127.0.0.1:3306/app".to_owned())
        })
        .unwrap();
        assert_eq!(env_override_ctx.db_backend, Some(DbBackendKind::Mysql));
        let _ = fs::remove_dir_all(&pg_dir);

        let mysql_dir = temp_dir("backend_mysql_feat");
        fs::write(
            mysql_dir.join("Cargo.toml"),
            "[package]\nname = \"my-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nsea-orm = { version = \"1\", features = [\"sqlx-mysql\", \"runtime-tokio-rustls\"] }\n",
        )
        .unwrap();
        let mysql_ctx =
            ProjectContext::discover_with_env(Some(&mysql_dir), None, |_| None).unwrap();
        assert_eq!(mysql_ctx.db_backend, Some(DbBackendKind::Mysql));
        let _ = fs::remove_dir_all(&mysql_dir);

        let ws_dir = temp_dir("backend_ws");
        let member_dir = ws_dir.join("crates/api");
        fs::create_dir_all(&member_dir).unwrap();
        fs::write(
            ws_dir.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/*\"]\n\n[workspace.dependencies]\nsea-orm = { version = \"1\", features = [\"sqlx-postgres\"] }\n",
        )
        .unwrap();
        fs::write(
            member_dir.join("Cargo.toml"),
            "[package]\nname = \"api\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nsea-orm = { workspace = true, features = [\"with-chrono\"] }\n",
        )
        .unwrap();
        let ws_ctx = ProjectContext::discover_with_env(Some(&member_dir), None, |_| None).unwrap();
        assert_eq!(ws_ctx.db_backend, Some(DbBackendKind::Postgres));
        let _ = fs::remove_dir_all(&ws_dir);

        let ambig_dir = temp_dir("backend_ambig");
        fs::write(
            ambig_dir.join("Cargo.toml"),
            "[package]\nname = \"ambig-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nsea-orm = { version = \"1\", features = [\"sqlx-sqlite\", \"sqlx-postgres\"] }\n",
        )
        .unwrap();
        let ambig_ctx =
            ProjectContext::discover_with_env(Some(&ambig_dir), None, |_| None).unwrap();
        assert_eq!(ambig_ctx.db_backend, None);
        let _ = fs::remove_dir_all(&ambig_dir);

        let all_dir = temp_dir("backend_sqlx_all");
        fs::write(
            all_dir.join("Cargo.toml"),
            "[package]\nname = \"all-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nsea-orm = { version = \"1\", features = [\"sqlx-all\"] }\n",
        )
        .unwrap();
        let all_ctx = ProjectContext::discover_with_env(Some(&all_dir), None, |_| None).unwrap();
        assert_eq!(all_ctx.db_backend, None);
        let _ = fs::remove_dir_all(&all_dir);
    }
}
