//! JWT (`HS256`) [`Authenticator`] and request audit [`LifecycleHook`] for the bookstore
//! example.

use std::future::Future;

use chrono::{Duration, Utc};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};
use veyrheim::{ApiError, AuthRequest, Authenticator, HookEvent, LifecycleHook, Principal};

/// Default HS256 signing secret used by the example app (override via `JWT_SECRET` in production).
pub const DEFAULT_JWT_SECRET: &str = "veyrheim-bookstore-dev-secret-change-in-prod";

/// JWT claims payload signed and verified by [`JwtAuthenticator`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookstoreClaims {
    /// Subject identifier (user ID / username).
    pub sub: String,
    /// Granted roles (for example `["ROLE_ADMIN", "ROLE_USER"]`).
    pub roles: Vec<String>,
    /// Expiration timestamp (Unix epoch seconds).
    pub exp: usize,
}

/// Issues a signed HS256 JWT carrying `subject` and `roles`, valid for 1 hour.
///
/// # Errors
///
/// Returns an error if key initialization or JWT encoding fails.
pub fn issue_token(
    secret: &str,
    subject: impl Into<String>,
    roles: Vec<String>,
) -> Result<String, jsonwebtoken::errors::Error> {
    let exp = usize::try_from((Utc::now() + Duration::hours(1)).timestamp()).unwrap_or(usize::MAX);
    let claims = BookstoreClaims {
        sub: subject.into(),
        roles,
        exp,
    };
    let key = EncodingKey::from_secret(secret.as_bytes())?;
    encode(&Header::default(), &claims, &key)
}

/// Pluggable JWT Bearer authenticator verifying `Authorization: Bearer <token>` headers using
/// `HS256`.
///
/// Requests without an `Authorization` header proceed anonymously (`Ok(None)`). Invalid or expired
/// tokens are rejected immediately with `401 Unauthorized`.
#[derive(Clone)]
pub struct JwtAuthenticator {
    secret: String,
}

impl JwtAuthenticator {
    /// Creates a new [`JwtAuthenticator`] using the given HS256 shared secret.
    pub fn new(secret: impl Into<String>) -> Self {
        Self {
            secret: secret.into(),
        }
    }
}

impl Authenticator for JwtAuthenticator {
    fn authenticate(
        &self,
        request: &AuthRequest,
    ) -> impl Future<Output = Result<Option<Principal>, ApiError>> + Send {
        let result = match request.bearer_token() {
            None => Ok(None),
            Some(token) => match DecodingKey::from_secret(self.secret.as_bytes()) {
                Ok(key) => {
                    let validation = Validation::new(Algorithm::HS256);
                    match decode::<BookstoreClaims>(token, &key, &validation) {
                        Ok(data) => Ok(Some(Principal::new(data.claims.sub, data.claims.roles))),
                        Err(err) => Err(ApiError::unauthorized(format!("Invalid JWT: {err}"))),
                    }
                }
                Err(err) => Err(ApiError::internal(format!(
                    "JWT key configuration error: {err}"
                ))),
            },
        };
        std::future::ready(result)
    }
}

/// Lightweight tracing lifecycle hook logging pipeline stages for observability.
#[derive(Debug, Default, Clone, Copy)]
pub struct TracingLifecycleHook;

impl LifecycleHook for TracingLifecycleHook {
    fn on_event(&self, event: &HookEvent<'_>) -> impl Future<Output = Result<(), ApiError>> + Send {
        tracing::debug!(
            stage = ?event.stage,
            resource = event.resource.short_name,
            operation = event.operation.name,
            user = event.user.map(Principal::subject),
            "veyrheim lifecycle stage"
        );
        std::future::ready(Ok(()))
    }
}
