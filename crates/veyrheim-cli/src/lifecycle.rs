//! Project lifecycle commands (`serve`, `build`, `start`).

use std::fmt::Write as _;
use std::fs;
use std::io::IsTerminal;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use notify::{RecursiveMode, Watcher};
use tokio::net::TcpStream;
use tokio::process::{Child, Command};
use tokio::sync::mpsc;

use crate::console::{Console, Spinner};
use crate::inspect::{InspectOptions, inspect_project};
use crate::output::format_bytes;
use crate::project::ProjectContext;
use crate::theme::{ColorMode, Theme};

/// Options for `veyrheim serve`.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServeOptions {
    /// Optional interface address override (overrides `BIND_ADDR`; defaults to `"127.0.0.1"`).
    pub host: Option<String>,
    /// Optional TCP port override (overrides `BIND_ADDR`; defaults to `3000`).
    pub port: Option<u16>,
    /// Watch source files and rebuild/restart on changes (defaults to `true`).
    pub watch: bool,
    /// Open the interactive documentation URL in the default browser once ready.
    pub open: bool,
    /// Path appended to `http://{host}:{port}` when `--open` is enabled (defaults to `"/docs"`).
    pub open_path: String,
    /// Optional Cargo workspace package name override.
    pub package: Option<String>,
    /// Optional Cargo binary target name override.
    pub bin: Option<String>,
    /// Build and run using the `--release` profile.
    pub release: bool,
    /// Additional filesystem paths to watch for hot-reload triggers.
    pub watch_paths: Vec<PathBuf>,
    /// Debounce window in milliseconds before triggering a rebuild (defaults to `300`).
    pub debounce_ms: u64,
}

impl Default for ServeOptions {
    fn default() -> Self {
        Self {
            host: None,
            port: None,
            watch: true,
            open: false,
            open_path: "/docs".to_owned(),
            package: None,
            bin: None,
            release: false,
            watch_paths: Vec::new(),
            debounce_ms: 300,
        }
    }
}

/// Options for `veyrheim build`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildOptions {
    /// Build with `--release` (defaults to `true`).
    pub release: bool,
    /// Optional Cargo workspace package name override.
    pub package: Option<String>,
    /// Optional Cargo binary target name override.
    pub bin: Option<String>,
    /// Optional Rust target triple (`--target`).
    pub target: Option<String>,
    /// Optional comma-separated Cargo feature list (`--features`).
    pub features: Option<String>,
    /// Enable all Cargo features (`--all-features`).
    pub all_features: bool,
    /// Optional output path where the OpenAPI 3.1 JSON document will be written after building.
    pub dump_openapi: Option<PathBuf>,
}

impl Default for BuildOptions {
    fn default() -> Self {
        Self {
            release: true,
            package: None,
            bin: None,
            target: None,
            features: None,
            all_features: false,
            dump_openapi: None,
        }
    }
}

/// Options for `veyrheim start`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct StartOptions {
    /// Optional host override for `BIND_ADDR`.
    pub host: Option<String>,
    /// Optional port override for `BIND_ADDR`.
    pub port: Option<u16>,
    /// Optional Cargo workspace package name override.
    pub package: Option<String>,
    /// Optional Cargo binary target name override.
    pub bin: Option<String>,
    /// Run the `debug` profile binary instead of `release`.
    pub debug: bool,
    /// Automatically invoke `veyrheim build` if the target binary does not exist yet.
    pub build_if_missing: bool,
}

/// Returns `true` when a filesystem change at `path` should trigger a hot-reload rebuild.
///
/// Triggers on `.rs`, `Cargo.toml`, `Cargo.lock`, `.env`, `.env.local`, `.sql`, and `.html`
/// files while ignoring `target/`, `.git/`, SQLite databases (`*.sqlite*`, `*.db*`), editor
/// swap/backup files (`*.swp`, `*~`), and `.DS_Store`.
#[must_use]
pub fn should_trigger_reload(path: &Path) -> bool {
    for component in path.components() {
        if let Component::Normal(seg) = component
            && let Some(name) = seg.to_str()
            && matches!(name, "target" | ".git")
        {
            return false;
        }
    }

    let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };

    if file_name == ".DS_Store"
        || file_name.ends_with('~')
        || Path::new(file_name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("swp"))
        || file_name.contains(".sqlite")
        || file_name.contains(".db")
    {
        return false;
    }

    if matches!(
        file_name,
        "Cargo.toml" | "Cargo.lock" | ".env" | ".env.local"
    ) {
        return true;
    }

    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("rs" | "sql" | "html")
    )
}

/// Resolves the compiled binary path under `<workspace_or_project_root>/target/`.
///
/// # Errors
///
/// Returns an error if no binary name can be determined from `bin` or `project`.
pub fn resolve_binary_path(
    project: &ProjectContext,
    bin: Option<&str>,
    target: Option<&str>,
    release: bool,
) -> Result<PathBuf> {
    let bin_name = bin
        .or(project.bin_name.as_deref())
        .or(project.package_name.as_deref())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "unable to determine binary name for `{}`; pass `--bin <name>`",
                project.root.display()
            )
        })?;

    let target_root = project
        .workspace_root
        .as_deref()
        .unwrap_or(&project.root)
        .join("target");
    let profile = if release { "release" } else { "debug" };
    let exe_name = if cfg!(windows) {
        format!("{bin_name}.exe")
    } else {
        bin_name.to_owned()
    };

    let mut path = target_root;
    if let Some(triple) = target.map(str::trim).filter(|s| !s.is_empty()) {
        path = path.join(triple);
    }
    Ok(path.join(profile).join(exe_name))
}

/// Formats the developer startup banner displayed by `veyrheim serve`, styled with `theme`.
#[must_use]
pub fn format_serve_banner_styled(
    project: &ProjectContext,
    addr: &str,
    watch: bool,
    release: bool,
    theme: Theme,
) -> String {
    let name = project
        .package_name
        .as_deref()
        .or(project.bin_name.as_deref())
        .unwrap_or("veyrheim-app");
    let profile = if release { "release" } else { "debug" };
    let watch_label = if watch {
        "enabled (hot reload)"
    } else {
        "disabled"
    };

    let mut out = String::new();
    if theme.is_enabled() {
        let _ = writeln!(
            out,
            "{} {} {} {}",
            theme.accent("◆"),
            theme.heading("Veyrheim dev server"),
            theme.muted("—"),
            theme.bold(&format!("{name} ({profile})"))
        );
        let _ = writeln!(
            out,
            "  {}  {}",
            theme.muted("URL:  "),
            theme.path(&format!("http://{addr}"))
        );
        let styled_watch = if watch {
            theme.success(watch_label)
        } else {
            theme.muted(watch_label)
        };
        let _ = writeln!(out, "  {}  {styled_watch}", theme.muted("Watch:"));
    } else {
        let _ = writeln!(out, "Veyrheim dev server — {name} ({profile})");
        let _ = writeln!(out, "  URL:    http://{addr}");
        let _ = writeln!(out, "  Watch:  {watch_label}");
    }

    if !project.env_files_loaded.is_empty() {
        let env_list: Vec<String> = project
            .env_files_loaded
            .iter()
            .map(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map_or_else(|| p.display().to_string(), ToOwned::to_owned)
            })
            .collect();
        if theme.is_enabled() {
            let _ = writeln!(
                out,
                "  {}  {}",
                theme.muted("Env:  "),
                theme.muted(&env_list.join(", "))
            );
        } else {
            let _ = writeln!(out, "  Env:    {}", env_list.join(", "));
        }
    }
    out
}

/// Parses a `host:port` bind address string into `(host, port)`.
///
/// Supports IPv4 (`127.0.0.1:4000`), hostnames (`localhost:4000`), and bracketed IPv6
/// (`[::1]:4000`).
#[must_use]
pub fn parse_bind_addr(raw: &str) -> Option<(String, u16)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('[') {
        let (host, after_bracket) = rest.split_once(']')?;
        let port_str = after_bracket.strip_prefix(':')?;
        let port = port_str.parse::<u16>().ok()?;
        if host.is_empty() {
            return None;
        }
        return Some((host.to_owned(), port));
    }
    let (host, port_str) = trimmed.rsplit_once(':')?;
    if host.is_empty() || host.contains(':') {
        return None;
    }
    let port = port_str.parse::<u16>().ok()?;
    Some((host.to_owned(), port))
}

fn format_bind_addr(host: &str, port: u16) -> String {
    let trimmed = host.trim();
    if trimmed.contains(':') && !(trimmed.starts_with('[') && trimmed.ends_with(']')) {
        format!("[{trimmed}]:{port}")
    } else {
        format!("{trimmed}:{port}")
    }
}

/// Resolves the effective `host:port` bind address using precedence:
/// explicit CLI override > `project.env_var("BIND_ADDR")` > `(default_host, 3000)`.
#[must_use]
pub fn resolve_bind_addr(
    project: &ProjectContext,
    host_override: Option<&str>,
    port_override: Option<u16>,
    default_host: &str,
) -> String {
    let env_parsed = project
        .env_var("BIND_ADDR")
        .as_deref()
        .and_then(parse_bind_addr);
    let host = host_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| env_parsed.as_ref().map(|(h, _)| h.clone()))
        .unwrap_or_else(|| default_host.to_owned());
    let port = port_override
        .or_else(|| env_parsed.map(|(_, p)| p))
        .unwrap_or(3000);
    format_bind_addr(&host, port)
}

/// Builds and runs the Veyrheim application in development mode with styled console output.
///
/// # Errors
///
/// Returns an error if the initial build fails, the binary cannot be spawned, or watching fails.
pub async fn run_serve_styled(
    project: &ProjectContext,
    opts: &ServeOptions,
    theme: Theme,
) -> Result<String> {
    let addr = resolve_bind_addr(project, opts.host.as_deref(), opts.port, "127.0.0.1");
    let banner = format_serve_banner_styled(project, &addr, opts.watch, opts.release, theme);
    eprint!("{banner}");

    cargo_build(
        project,
        opts.package.as_deref(),
        opts.bin.as_deref(),
        None,
        None,
        false,
        opts.release,
    )
    .await?;

    let binary_path = resolve_binary_path(project, opts.bin.as_deref(), None, opts.release)?;
    let explicit_bind =
        opts.host.is_some() || opts.port.is_some() || project.env_var("BIND_ADDR").is_some();
    let mut child = spawn_server_binary(
        project,
        &binary_path,
        explicit_bind.then_some(addr.as_str()),
        "info",
    )?;

    if opts.open {
        let open_addr = addr.clone();
        let open_url = format!(
            "http://{}{}",
            addr,
            if opts.open_path.starts_with('/') {
                opts.open_path.clone()
            } else {
                format!("/{}", opts.open_path)
            }
        );
        tokio::spawn(async move {
            if wait_for_tcp(&open_addr, Duration::from_secs(30)).await {
                let _ = open_in_browser(&open_url);
            }
        });
    }

    if !opts.watch {
        let exit_msg = tokio::select! {
            status = child.wait() => {
                let status = status.context("failed waiting for server process")?;
                format!("Server exited with {status}.")
            }
            _ = tokio::signal::ctrl_c() => {
                terminate_child(&mut child).await;
                "Server stopped.".to_owned()
            }
        };
        return Ok(exit_msg);
    }

    run_serve_watch_loop(project, opts, &binary_path, &addr, &mut child, theme).await
}

async fn run_serve_watch_loop(
    project: &ProjectContext,
    opts: &ServeOptions,
    binary_path: &Path,
    addr: &str,
    child: &mut Child,
    theme: Theme,
) -> Result<String> {
    let console = Console::new(theme, false);
    let (tx, mut rx) = mpsc::unbounded_channel::<PathBuf>();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(event) = res {
            for path in event.paths {
                let _ = tx.send(path);
            }
        }
    })
    .context("failed to initialize filesystem watcher")?;

    watch_project_paths(&mut watcher, project, &opts.watch_paths)?;

    let debounce = Duration::from_millis(opts.debounce_ms.max(50));
    let mut current_addr = addr.to_owned();
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                terminate_child(child).await;
                return Ok("Server stopped.".to_owned());
            }
            maybe_path = rx.recv() => {
                let Some(first_path) = maybe_path else {
                    terminate_child(child).await;
                    return Ok("File watcher closed; server stopped.".to_owned());
                };
                if !drain_debounced_changes(&mut rx, first_path, debounce).await {
                    continue;
                }

                eprint!("\n{}", console.render_note("Change detected — rebuilding..."));
                match cargo_build(
                    project,
                    opts.package.as_deref(),
                    opts.bin.as_deref(),
                    None,
                    None,
                    false,
                    opts.release,
                )
                .await
                {
                    Ok(()) => {
                        let active_project = ProjectContext::discover(
                            Some(&project.root),
                            opts.package.as_deref(),
                        )
                        .unwrap_or_else(|_| project.clone());
                        let next_addr = resolve_bind_addr(
                            &active_project,
                            opts.host.as_deref(),
                            opts.port,
                            "127.0.0.1",
                        );
                        if next_addr != current_addr {
                            eprint!(
                                "{}",
                                console.render_note(&format!("Updated bind address: http://{next_addr}"))
                            );
                            current_addr = next_addr;
                        }
                        eprint!("{}", console.render_success("Rebuild succeeded — restarting server..."));
                        terminate_child(child).await;
                        let explicit_bind = opts.host.is_some()
                            || opts.port.is_some()
                            || active_project.env_var("BIND_ADDR").is_some();
                        *child = spawn_server_binary(
                            &active_project,
                            binary_path,
                            explicit_bind.then_some(current_addr.as_str()),
                            "info",
                        )?;
                    }
                    Err(err) => {
                        eprint!("{}", console.render_error(&format!(
                            "Rebuild failed ({err}); keeping previous server running."
                        )));
                    }
                }
            }
        }
    }
}

async fn drain_debounced_changes(
    rx: &mut mpsc::UnboundedReceiver<PathBuf>,
    first_path: PathBuf,
    debounce: Duration,
) -> bool {
    let mut changed = should_trigger_reload(&first_path);
    let deadline = tokio::time::Instant::now() + debounce;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match tokio::time::timeout(remaining, rx.recv()).await {
            Ok(Some(p)) => {
                if should_trigger_reload(&p) {
                    changed = true;
                }
            }
            Ok(None) | Err(_) => break,
        }
    }
    changed
}

/// Builds the Veyrheim application binary and optionally exports its OpenAPI 3.1 specification.
///
/// # Errors
///
/// Returns an error if `cargo build` fails or if writing `--dump-openapi` fails.
pub async fn run_build(project: &ProjectContext, opts: &BuildOptions) -> Result<String> {
    run_build_styled(project, opts, Theme::detect_stderr(ColorMode::Auto)).await
}

/// Builds the Veyrheim application binary and optionally exports its OpenAPI 3.1 specification
/// with styled callouts and an interactive stderr spinner.
///
/// # Errors
///
/// Returns an error if `cargo build` fails or if writing `--dump-openapi` fails.
pub async fn run_build_styled(
    project: &ProjectContext,
    opts: &BuildOptions,
    theme: Theme,
) -> Result<String> {
    let profile = if opts.release { "release" } else { "debug" };
    let started = Instant::now();
    let spinner = Spinner::start(
        &format!("Building {profile} binary..."),
        std::io::stderr().is_terminal(),
    );
    let build_res = cargo_build(
        project,
        opts.package.as_deref(),
        opts.bin.as_deref(),
        opts.target.as_deref(),
        opts.features.as_deref(),
        opts.all_features,
        opts.release,
    )
    .await;
    spinner.finish_and_clear();
    build_res?;
    let elapsed = started.elapsed();

    let binary_path = resolve_binary_path(
        project,
        opts.bin.as_deref(),
        opts.target.as_deref(),
        opts.release,
    )?;
    let size_label = fs::metadata(&binary_path)
        .map_or_else(|_| "unknown size".to_owned(), |m| format_bytes(m.len()));

    let mut summary = String::new();
    let built_line = format!("Built {profile} binary in {:.2}s", elapsed.as_secs_f64());
    if theme.is_enabled() {
        summary.push_str(&Console::new(theme, false).render_success(&built_line));
        let _ = writeln!(
            summary,
            "  {} {} {}",
            theme.muted("Binary:"),
            theme.path(&binary_path.display().to_string()),
            theme.muted(&format!("({size_label})"))
        );
    } else {
        let _ = writeln!(summary, "{built_line}");
        let _ = writeln!(
            summary,
            "  Binary: {} ({size_label})",
            binary_path.display()
        );
    }

    if let Some(openapi_path) = opts.dump_openapi.as_deref() {
        let inspect_res = inspect_project(
            project,
            &InspectOptions {
                url: None,
                package: opts.package.clone(),
                bin: opts.bin.clone(),
                static_only: false,
                no_build: true,
            },
        )
        .await?;
        let Some(openapi) = inspect_res.manifest.openapi else {
            bail!(
                "OpenAPI specification is not enabled on this application; cannot write `{}`",
                openapi_path.display()
            );
        };
        if let Some(parent) = openapi_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed to create `{}`", parent.display()))?;
        }
        let json = serde_json::to_string_pretty(&openapi)
            .context("failed to serialize OpenAPI document")?;
        fs::write(openapi_path, format!("{json}\n"))
            .with_context(|| format!("failed to write `{}`", openapi_path.display()))?;
        if theme.is_enabled() {
            let _ = writeln!(
                summary,
                "  {} {}",
                theme.muted("OpenAPI:"),
                theme.path(&openapi_path.display().to_string())
            );
        } else {
            let _ = writeln!(summary, "  OpenAPI: {}", openapi_path.display());
        }
    }

    Ok(summary)
}

/// Runs a prebuilt Veyrheim binary in production-like mode (`veyrheim start`).
///
/// # Errors
///
/// Returns an error if the binary is missing (and `build_if_missing` is `false`), if building
/// fails, or if the binary exits with a non-zero status code.
pub async fn run_start(project: &ProjectContext, opts: &StartOptions) -> Result<String> {
    let release = !opts.debug;
    let binary_path = resolve_binary_path(project, opts.bin.as_deref(), None, release)?;

    if !binary_path.is_file() {
        if opts.build_if_missing {
            let _ = run_build(
                project,
                &BuildOptions {
                    release,
                    package: opts.package.clone(),
                    bin: opts.bin.clone(),
                    target: None,
                    features: None,
                    all_features: false,
                    dump_openapi: None,
                },
            )
            .await?;
        } else {
            bail!(
                "binary `{}` does not exist. Run `veyrheim build` first or pass `--build`.",
                binary_path.display()
            );
        }
    }

    let bind_addr = if opts.host.is_some() || opts.port.is_some() {
        Some(resolve_bind_addr(
            project,
            opts.host.as_deref(),
            opts.port,
            "0.0.0.0",
        ))
    } else {
        None
    };

    let mut child = spawn_server_binary(project, &binary_path, bind_addr.as_deref(), "info")?;

    tokio::select! {
        status = child.wait() => {
            let status = status.context("failed waiting for application process")?;
            if !status.success() {
                bail!("application exited with {status}");
            }
            Ok("Application exited cleanly.".to_owned())
        }
        _ = tokio::signal::ctrl_c() => {
            terminate_child(&mut child).await;
            Ok("Application stopped.".to_owned())
        }
    }
}

async fn cargo_build(
    project: &ProjectContext,
    package: Option<&str>,
    bin: Option<&str>,
    target: Option<&str>,
    features: Option<&str>,
    all_features: bool,
    release: bool,
) -> Result<()> {
    let mut cmd = Command::new("cargo");
    cmd.arg("build");

    let manifest_path = project
        .workspace_root
        .as_ref()
        .map_or_else(|| project.manifest_path.clone(), |ws| ws.join("Cargo.toml"));
    cmd.arg("--manifest-path").arg(manifest_path);

    if let Some(pkg) = package.or(project.package_name.as_deref()) {
        cmd.arg("--package").arg(pkg);
    }
    if let Some(bin_name) = bin.or(project.bin_name.as_deref()) {
        cmd.arg("--bin").arg(bin_name);
    }
    if let Some(triple) = target.map(str::trim).filter(|s| !s.is_empty()) {
        cmd.arg("--target").arg(triple);
    }
    if all_features {
        cmd.arg("--all-features");
    } else if let Some(feats) = features.map(str::trim).filter(|s| !s.is_empty()) {
        cmd.arg("--features").arg(feats);
    }
    if release {
        cmd.arg("--release");
    }

    cmd.stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());

    let status = cmd
        .status()
        .await
        .context("failed to execute `cargo build`")?;
    if !status.success() {
        bail!("`cargo build` exited with {status}");
    }
    Ok(())
}

fn spawn_server_binary(
    project: &ProjectContext,
    binary_path: &Path,
    bind_addr: Option<&str>,
    default_rust_log: &str,
) -> Result<Child> {
    let mut cmd = Command::new(binary_path);
    cmd.current_dir(&project.root);
    project.apply_env_to_tokio_command(&mut cmd);

    if let Some(addr) = bind_addr {
        cmd.env("BIND_ADDR", addr);
    }
    if std::env::var_os("RUST_LOG").is_none() && !project.env_vars.contains_key("RUST_LOG") {
        cmd.env("RUST_LOG", default_rust_log);
    }

    cmd.stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());

    cmd.spawn()
        .with_context(|| format!("failed to spawn `{}`", binary_path.display()))
}

async fn terminate_child(child: &mut Child) {
    let _ = child.start_kill();
    let _ = child.wait().await;
}

fn watch_project_paths(
    watcher: &mut notify::RecommendedWatcher,
    project: &ProjectContext,
    extra_paths: &[PathBuf],
) -> Result<()> {
    if project.src_dir.exists() {
        watcher
            .watch(&project.src_dir, RecursiveMode::Recursive)
            .with_context(|| format!("failed to watch `{}`", project.src_dir.display()))?;
    }
    if project.manifest_path.exists() {
        watcher
            .watch(&project.manifest_path, RecursiveMode::NonRecursive)
            .with_context(|| format!("failed to watch `{}`", project.manifest_path.display()))?;
    }
    for env_name in [".env", ".env.local"] {
        let env_path = project.root.join(env_name);
        if env_path.exists() {
            let _ = watcher.watch(&env_path, RecursiveMode::NonRecursive);
        }
    }
    for path in extra_paths {
        if path.exists() {
            let mode = if path.is_dir() {
                RecursiveMode::Recursive
            } else {
                RecursiveMode::NonRecursive
            };
            watcher
                .watch(path, mode)
                .with_context(|| format!("failed to watch `{}`", path.display()))?;
        }
    }
    Ok(())
}

async fn wait_for_tcp(addr: &str, timeout: Duration) -> bool {
    let deadline = tokio::time::Instant::now() + timeout;
    while tokio::time::Instant::now() < deadline {
        if TcpStream::connect(addr).await.is_ok() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    false
}

fn open_in_browser(url: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(url);
        c
    };

    #[cfg(target_os = "linux")]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(url);
        c
    };

    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", "", url]);
        c
    };

    let _ = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("failed to open `{url}` in browser"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn sample_project(workspace_root: Option<PathBuf>) -> ProjectContext {
        ProjectContext {
            root: PathBuf::from("/workspace/app"),
            manifest_path: PathBuf::from("/workspace/app/Cargo.toml"),
            workspace_root,
            package_name: Some("bookstore".to_owned()),
            package_version: Some("0.1.0".to_owned()),
            bin_name: Some("bookstore".to_owned()),
            is_workspace: false,
            veyrheim_version: Some("0.1.0".to_owned()),
            veyrheim_features: vec!["orm".to_owned()],
            has_orm: true,
            src_dir: PathBuf::from("/workspace/app/src"),
            migrations_dir: PathBuf::from("/workspace/app/migrations"),
            env_files_loaded: vec![
                PathBuf::from("/workspace/app/.env"),
                PathBuf::from("/workspace/app/.env.local"),
            ],
            env_vars: BTreeMap::new(),
            database_url: None,
            db_backend: None,
        }
    }

    #[test]
    fn reload_filter_accepts_sources_and_ignores_artifacts() {
        assert!(should_trigger_reload(Path::new("src/main.rs")));
        assert!(should_trigger_reload(Path::new("Cargo.toml")));
        assert!(should_trigger_reload(Path::new("Cargo.lock")));
        assert!(should_trigger_reload(Path::new(".env")));
        assert!(should_trigger_reload(Path::new(".env.local")));
        assert!(should_trigger_reload(Path::new("migrations/001.sql")));
        assert!(should_trigger_reload(Path::new("templates/index.html")));

        assert!(!should_trigger_reload(Path::new("target/debug/app.rs")));
        assert!(!should_trigger_reload(Path::new(".git/COMMIT_EDITMSG")));
        assert!(!should_trigger_reload(Path::new("data/dev.sqlite")));
        assert!(!should_trigger_reload(Path::new("data/dev.sqlite-wal")));
        assert!(!should_trigger_reload(Path::new("data/app.db")));
        assert!(!should_trigger_reload(Path::new("src/main.rs.swp")));
        assert!(!should_trigger_reload(Path::new("src/main.rs~")));
        assert!(!should_trigger_reload(Path::new(".DS_Store")));
        assert!(!should_trigger_reload(Path::new("README.md")));
    }

    #[test]
    fn resolves_binary_paths_for_debug_release_and_target_triple() {
        let project = sample_project(Some(PathBuf::from("/workspace")));
        let exe = if cfg!(windows) {
            "bookstore.exe"
        } else {
            "bookstore"
        };

        assert_eq!(
            resolve_binary_path(&project, None, None, false).unwrap(),
            PathBuf::from("/workspace/target/debug").join(exe)
        );
        assert_eq!(
            resolve_binary_path(&project, None, None, true).unwrap(),
            PathBuf::from("/workspace/target/release").join(exe)
        );
        assert_eq!(
            resolve_binary_path(
                &project,
                Some("worker"),
                Some("x86_64-unknown-linux-musl"),
                true
            )
            .unwrap(),
            PathBuf::from("/workspace/target/x86_64-unknown-linux-musl/release").join(
                if cfg!(windows) {
                    "worker.exe"
                } else {
                    "worker"
                }
            )
        );
    }

    #[test]
    fn formats_serve_banner_with_url_env_and_watch_mode() {
        let project = sample_project(None);
        let banner =
            format_serve_banner_styled(&project, "127.0.0.1:3000", true, false, Theme::plain());
        assert!(banner.contains("bookstore"));
        assert!(banner.contains("http://127.0.0.1:3000"));
        assert!(banner.contains("enabled (hot reload)"));
        assert!(banner.contains(".env, .env.local"));
        assert!(!banner.contains('\x1b'));

        let styled =
            format_serve_banner_styled(&project, "127.0.0.1:3000", true, false, Theme::colored());
        assert!(styled.contains('\x1b'));
        assert!(styled.contains("http://127.0.0.1:3000"));
        assert!(styled.contains("enabled (hot reload)"));
        assert!(styled.contains(".env, .env.local"));
    }

    #[test]
    fn resolve_binary_path_errors_without_name_and_uses_project_root_fallback() {
        let mut project = sample_project(None);
        let exe = if cfg!(windows) {
            "bookstore.exe"
        } else {
            "bookstore"
        };
        assert_eq!(
            resolve_binary_path(&project, None, Some("   "), false).unwrap(),
            PathBuf::from("/workspace/app/target/debug").join(exe)
        );

        project.bin_name = None;
        project.package_name = None;
        let err = resolve_binary_path(&project, None, None, false).unwrap_err();
        assert!(err.to_string().contains("unable to determine binary name"));
    }

    #[test]
    fn reload_filter_handles_empty_nested_and_case_insensitive_paths() {
        assert!(!should_trigger_reload(Path::new("")));
        assert!(!should_trigger_reload(Path::new("nested/target/foo.rs")));
        assert!(!should_trigger_reload(Path::new("nested/.git/HEAD")));
        assert!(!should_trigger_reload(Path::new("src/main.rs.SWP")));
        assert!(!should_trigger_reload(Path::new("data/test.sqlite3")));
        assert!(!should_trigger_reload(Path::new("data/test.db-shm")));
        assert!(should_trigger_reload(Path::new("crates/api/src/lib.rs")));
    }

    #[test]
    fn formats_serve_banner_for_release_no_watch_and_no_env_files() {
        let mut project = sample_project(None);
        project.package_name = None;
        project.bin_name = None;
        project.env_files_loaded.clear();

        let plain =
            format_serve_banner_styled(&project, "0.0.0.0:8080", false, true, Theme::plain());
        assert!(plain.contains("veyrheim-app (release)"));
        assert!(plain.contains("http://0.0.0.0:8080"));
        assert!(plain.contains("disabled"));
        assert!(!plain.contains("Env:"));
        assert!(!plain.contains('\x1b'));

        let colored =
            format_serve_banner_styled(&project, "0.0.0.0:8080", false, true, Theme::colored());
        assert!(colored.contains('\x1b'));
        assert!(colored.contains("veyrheim-app (release)"));
        assert!(colored.contains("disabled"));
        assert!(!colored.contains("Env:"));

        let serve_defaults = ServeOptions::default();
        assert_eq!(serve_defaults.host, None);
        assert_eq!(serve_defaults.port, None);
        assert!(serve_defaults.watch);
        assert!(!serve_defaults.release);

        let build_defaults = BuildOptions::default();
        assert!(build_defaults.release);
        assert!(!build_defaults.all_features);

        let start_defaults = StartOptions::default();
        assert!(!start_defaults.debug);
        assert!(!start_defaults.build_if_missing);
    }

    #[test]
    fn parse_and_resolve_bind_addr_respects_env_overrides_ipv6_and_fallback() {
        assert_eq!(
            parse_bind_addr("127.0.0.1:4000"),
            Some(("127.0.0.1".to_owned(), 4000))
        );
        assert_eq!(
            parse_bind_addr("localhost:8080"),
            Some(("localhost".to_owned(), 8080))
        );
        assert_eq!(
            parse_bind_addr("[::1]:4000"),
            Some(("::1".to_owned(), 4000))
        );
        assert_eq!(parse_bind_addr(""), None);
        assert_eq!(parse_bind_addr(":4000"), None);
        assert_eq!(parse_bind_addr("127.0.0.1"), None);
        assert_eq!(parse_bind_addr("::1:4000"), None);

        let mut project = sample_project(None);
        assert_eq!(
            resolve_bind_addr(&project, None, None, "127.0.0.1"),
            "127.0.0.1:3000"
        );

        project
            .env_vars
            .insert("BIND_ADDR".to_owned(), "127.0.0.1:4567".to_owned());
        assert_eq!(
            resolve_bind_addr(&project, None, None, "127.0.0.1"),
            "127.0.0.1:4567"
        );
        assert_eq!(
            resolve_bind_addr(&project, Some("0.0.0.0"), None, "127.0.0.1"),
            "0.0.0.0:4567"
        );
        assert_eq!(
            resolve_bind_addr(&project, None, Some(8080), "127.0.0.1"),
            "127.0.0.1:8080"
        );
        assert_eq!(
            resolve_bind_addr(&project, Some("::1"), None, "127.0.0.1"),
            "[::1]:4567"
        );

        project
            .env_vars
            .insert("BIND_ADDR".to_owned(), "[::1]:9000".to_owned());
        assert_eq!(
            resolve_bind_addr(&project, None, None, "127.0.0.1"),
            "[::1]:9000"
        );
        assert_eq!(
            resolve_bind_addr(&project, None, Some(9090), "127.0.0.1"),
            "[::1]:9090"
        );
    }
}
