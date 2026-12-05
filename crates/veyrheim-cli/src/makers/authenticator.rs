//! Generator for `veyrheim make:authenticator`.

use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::makers::{MakerOutput, format_maker_summary, maybe_wire};
use crate::naming::{is_valid_rust_ident, to_pascal_case, to_snake_case};
use crate::prompt::{Prompter, SelectItem, TextPrompt};
use crate::scaffold_resource::{GeneratedFile, write_generated_files};
use crate::wiring::WireItem;

/// Authentication scheme template for `make:authenticator`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AuthenticatorKind {
    /// HS256 JWT Bearer token authenticator.
    #[default]
    Jwt,
    /// Static / header `X-API-Key` authenticator.
    ApiKey,
    /// Opaque `Authorization: Bearer <token>` authenticator.
    Bearer,
}

impl AuthenticatorKind {
    /// Parses an authenticator kind string (`jwt`, `api-key`, or `bearer`).
    ///
    /// # Errors
    ///
    /// Returns an error if `raw` is not recognized.
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "jwt" => Ok(Self::Jwt),
            "api-key" | "apikey" | "api_key" => Ok(Self::ApiKey),
            "bearer" | "token" => Ok(Self::Bearer),
            other => {
                bail!(
                    "unknown authenticator kind `{other}`; expected `jwt`, `api-key`, or `bearer`"
                )
            }
        }
    }
}

/// Options for `veyrheim make:authenticator`.
#[derive(Debug, Clone)]
pub struct MakeAuthenticatorOptions {
    /// Authenticator struct name in `PascalCase` (e.g. `JwtAuthenticator`).
    pub name: String,
    /// Authentication scheme template.
    pub kind: AuthenticatorKind,
    /// Parent source directory (defaults to `src`).
    pub dir: PathBuf,
    /// Skip automatic `src/lib.rs` wiring.
    pub no_wire: bool,
    /// Overwrite existing files if present.
    pub force: bool,
}

/// Resolves [`MakeAuthenticatorOptions`] interactively when flags are omitted.
///
/// # Errors
///
/// Returns an error if required values are missing or invalid.
pub fn resolve_authenticator_interactive(
    prompter: &mut dyn Prompter,
    name: Option<String>,
    kind: Option<String>,
    dir: PathBuf,
    no_wire: bool,
    force: bool,
) -> Result<MakeAuthenticatorOptions> {
    let resolved_name = match name {
        Some(n) => n,
        None => prompter.text("Authenticator name (PascalCase)", Some("AppAuthenticator"))?,
    };
    let resolved_kind = match kind {
        Some(raw) => AuthenticatorKind::parse(&raw)?,
        None if prompter.is_interactive() => {
            let idx = prompter.select("Authentication scheme", &["jwt", "api-key", "bearer"], 0)?;
            match idx {
                1 => AuthenticatorKind::ApiKey,
                2 => AuthenticatorKind::Bearer,
                _ => AuthenticatorKind::Jwt,
            }
        }
        None => AuthenticatorKind::Jwt,
    };

    Ok(MakeAuthenticatorOptions {
        name: resolved_name,
        kind: resolved_kind,
        dir,
        no_wire,
        force,
    })
}

/// Rich interactive wizard for `veyrheim make:authenticator` using descriptive [`SelectItem`]
/// choices for authentication schemes.
///
/// # Errors
///
/// Returns an error if required values are missing or invalid.
pub fn resolve_authenticator_wizard(
    prompter: &mut dyn Prompter,
    name: Option<String>,
    kind: Option<String>,
    dir: PathBuf,
    no_wire: bool,
    force: bool,
) -> Result<MakeAuthenticatorOptions> {
    let resolved_name = if let Some(n) = name {
        n
    } else {
        let validator = |raw: &str| {
            let pascal = to_pascal_case(raw.trim());
            if is_valid_rust_ident(&pascal) {
                Ok(())
            } else {
                Err(format!("`{raw}` is not a valid authenticator identifier"))
            }
        };
        prompter.text_with_options(
            TextPrompt::new("Authenticator name (PascalCase)")
                .default("AppAuthenticator")
                .placeholder("JwtAuthenticator")
                .validator(&validator),
        )?
    };

    let resolved_kind = match kind {
        Some(raw) => AuthenticatorKind::parse(&raw)?,
        None if prompter.is_interactive() => {
            let items = [
                SelectItem::new("jwt", "Verify `Authorization: Bearer <jwt>` signed tokens"),
                SelectItem::new("api-key", "Verify static or stored `X-API-Key` headers"),
                SelectItem::new(
                    "bearer",
                    "Look up opaque `Authorization: Bearer <token>` sessions",
                ),
            ];
            let idx = prompter.select_items("Authentication scheme", &items, 0)?;
            match idx {
                1 => AuthenticatorKind::ApiKey,
                2 => AuthenticatorKind::Bearer,
                _ => AuthenticatorKind::Jwt,
            }
        }
        None => AuthenticatorKind::Jwt,
    };

    Ok(MakeAuthenticatorOptions {
        name: resolved_name,
        kind: resolved_kind,
        dir,
        no_wire,
        force,
    })
}

/// Renders the `veyrheim::Authenticator` source file without touching disk.
///
/// # Errors
///
/// Returns an error if `opts.name` is not a valid Rust identifier.
pub fn generate_authenticator_files(opts: &MakeAuthenticatorOptions) -> Result<Vec<GeneratedFile>> {
    let pascal = to_pascal_case(&opts.name);
    if !is_valid_rust_ident(&pascal) {
        bail!("invalid authenticator name `{}`", opts.name);
    }
    let snake = to_snake_case(&pascal);

    let contents = match opts.kind {
        AuthenticatorKind::Jwt => format!(
            r#"//! JWT Bearer [`Authenticator`] implementation [`{pascal}`].

use std::future::Future;

use veyrheim::{{ApiError, AuthRequest, Authenticator, Principal}};

/// Verifies `Authorization: Bearer <jwt>` headers and produces a [`Principal`].
#[derive(Debug, Default, Clone, Copy)]
pub struct {pascal};

impl Authenticator for {pascal} {{
    fn authenticate(
        &self,
        request: &AuthRequest,
    ) -> impl Future<Output = Result<Option<Principal>, ApiError>> + Send {{
        let result = match request.bearer_token() {{
            None => Ok(None),
            Some(token) if token.is_empty() => {{
                Err(ApiError::unauthorized("Empty JWT bearer token."))
            }}
            Some(_token) => {{
                // Replace with `jsonwebtoken::decode` using your signing key / JWKS.
                Ok(Some(Principal::new("jwt-user", vec!["ROLE_USER".to_owned()])))
            }}
        }};
        std::future::ready(result)
    }}
}}
"#
        ),
        AuthenticatorKind::ApiKey => format!(
            r#"//! `X-API-Key` [`Authenticator`] implementation [`{pascal}`].

use std::future::Future;

use veyrheim::{{ApiError, AuthRequest, Authenticator, Principal}};

/// Authenticates requests carrying an `X-API-Key` header.
#[derive(Debug, Default, Clone, Copy)]
pub struct {pascal};

impl Authenticator for {pascal} {{
    fn authenticate(
        &self,
        request: &AuthRequest,
    ) -> impl Future<Output = Result<Option<Principal>, ApiError>> + Send {{
        let result = match request.header("x-api-key") {{
            None => Ok(None),
            Some(key) if key.is_empty() => Err(ApiError::unauthorized("Empty API key.")),
            Some(_key) => {{
                // Validate key against your secret store or database.
                Ok(Some(Principal::new("api-key-client", vec!["ROLE_API".to_owned()])))
            }}
        }};
        std::future::ready(result)
    }}
}}
"#
        ),
        AuthenticatorKind::Bearer => format!(
            r#"//! Opaque Bearer token [`Authenticator`] implementation [`{pascal}`].

use std::future::Future;

use veyrheim::{{ApiError, AuthRequest, Authenticator, Principal}};

/// Authenticates requests carrying an `Authorization: Bearer <token>` header.
#[derive(Debug, Default, Clone, Copy)]
pub struct {pascal};

impl Authenticator for {pascal} {{
    fn authenticate(
        &self,
        request: &AuthRequest,
    ) -> impl Future<Output = Result<Option<Principal>, ApiError>> + Send {{
        let result = match request.bearer_token() {{
            None => Ok(None),
            Some(token) if token.is_empty() => Err(ApiError::unauthorized("Empty bearer token.")),
            Some(_token) => {{
                // Look up the opaque token in your session or token store.
                Ok(Some(Principal::new("bearer-user", vec!["ROLE_USER".to_owned()])))
            }}
        }};
        std::future::ready(result)
    }}
}}
"#
        ),
    };

    Ok(vec![GeneratedFile {
        relative_path: PathBuf::from(format!("{snake}.rs")),
        contents,
    }])
}

/// Writes the generated authenticator file to `opts.dir` and optionally wires it into `src/lib.rs`.
///
/// # Errors
///
/// Returns an error if validation, writing, or wiring fails.
pub fn create_authenticator(opts: &MakeAuthenticatorOptions) -> Result<MakerOutput> {
    let pascal = to_pascal_case(&opts.name);
    let snake = to_snake_case(&pascal);
    let files = generate_authenticator_files(opts)?;
    let written = write_generated_files(&opts.dir, &files, opts.force)?;
    let wire_report = maybe_wire(
        &opts.dir,
        WireItem::Authenticator {
            mod_name: snake,
            struct_name: pascal,
        },
        opts.no_wire,
    )?;

    let mut output = MakerOutput {
        written,
        wire_report,
        summary: String::new(),
    };
    output.summary = format_maker_summary(
        &output,
        &["Replace the placeholder token validation with your production verifier.".to_owned()],
    );
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_jwt_api_key_and_bearer_authenticators() {
        for kind in [
            AuthenticatorKind::Jwt,
            AuthenticatorKind::ApiKey,
            AuthenticatorKind::Bearer,
        ] {
            let files = generate_authenticator_files(&MakeAuthenticatorOptions {
                name: "DemoAuth".to_owned(),
                kind,
                dir: PathBuf::from("src"),
                no_wire: true,
                force: false,
            })
            .unwrap();
            assert!(
                files[0]
                    .contents
                    .contains("impl Authenticator for DemoAuth")
            );
        }
    }
}
