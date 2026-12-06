//! HS256 JWT [`Authenticator`] and Argon2id password hashing helpers for Korsholm Atelier.

use std::future::Future;

use argon2::Argon2;
use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use chrono::{Duration, Utc};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use veyrheim::{ApiError, AuthRequest, Authenticator, Principal};

/// Minimum length required for `JWT_SECRET` loaded from the environment (32 bytes for HS256).
pub const MIN_JWT_SECRET_LEN: usize = 32;

/// Shared JWT signing configuration injected into auth processors via `App::state(...)`.
#[derive(Clone, Debug)]
pub struct JwtConfig {
    secret: String,
    ttl_hours: i64,
}

impl JwtConfig {
    /// Creates a new [`JwtConfig`] with a 24-hour token lifetime.
    pub fn new(secret: impl Into<String>) -> Self {
        Self {
            secret: secret.into(),
            ttl_hours: 24,
        }
    }

    /// Validates a raw secret string from configuration or the environment.
    ///
    /// # Errors
    ///
    /// Returns an error message when the secret is shorter than [`MIN_JWT_SECRET_LEN`] characters
    /// or matches an `.env.example` placeholder.
    pub fn parse_secret(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.len() < MIN_JWT_SECRET_LEN {
            return Err(format!(
                "JWT_SECRET must be at least {MIN_JWT_SECRET_LEN} characters long."
            ));
        }
        if trimmed.to_ascii_lowercase().starts_with("change-me") {
            return Err(
                "JWT_SECRET uses an `.env.example` placeholder; generate a unique random secret."
                    .to_owned(),
            );
        }
        Ok(Self::new(trimmed.to_owned()))
    }

    /// Reads `JWT_SECRET` from the process environment and refuses to start when unset, too short,
    /// or left as a placeholder.
    ///
    /// # Errors
    ///
    /// Returns a configuration error message when `JWT_SECRET` is invalid.
    pub fn from_env() -> Result<Self, String> {
        let secret = std::env::var("JWT_SECRET").map_err(|_| {
            "JWT_SECRET is not set; configure a strong random secret in `.env` or your environment."
                .to_owned()
        })?;
        Self::parse_secret(&secret)
    }

    /// Returns the token lifetime in seconds.
    pub const fn expires_in_seconds(&self) -> i64 {
        self.ttl_hours * 3600
    }

    /// Issues a signed HS256 JWT carrying `user_id`, `email`, and `roles`.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError`] if JWT encoding fails.
    pub fn issue_token(
        &self,
        user_id: Uuid,
        email: &str,
        roles: Vec<String>,
    ) -> Result<String, ApiError> {
        let exp = usize::try_from((Utc::now() + Duration::hours(self.ttl_hours)).timestamp())
            .unwrap_or(usize::MAX);
        let claims = AuthClaims {
            sub: user_id.to_string(),
            email: email.to_owned(),
            roles,
            exp,
        };
        let key = EncodingKey::from_secret(self.secret.as_bytes())
            .map_err(|err| ApiError::internal(format!("JWT key configuration error: {err}")))?;
        encode(&Header::default(), &claims, &key)
            .map_err(|err| ApiError::internal(format!("Failed to sign JWT: {err}")))
    }
}

/// JWT claims payload signed and verified by [`JwtAuthenticator`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthClaims {
    /// Canonical user UUID.
    pub sub: String,
    /// Account email address.
    pub email: String,
    /// Granted roles (for example `["ROLE_CUSTOMER"]` or `["ROLE_ADMIN", "ROLE_CUSTOMER"]`).
    pub roles: Vec<String>,
    /// Expiration timestamp (Unix epoch seconds).
    pub exp: usize,
}

/// Verifies `Authorization: Bearer <jwt>` headers using HS256 and attaches a [`Principal`].
#[derive(Clone)]
pub struct JwtAuthenticator {
    secret: String,
}

impl JwtAuthenticator {
    /// Creates a [`JwtAuthenticator`] using `secret`.
    pub fn new(secret: impl Into<String>) -> Self {
        Self {
            secret: secret.into(),
        }
    }

    /// Creates a [`JwtAuthenticator`] matching `config`.
    pub fn from_config(config: &JwtConfig) -> Self {
        Self::new(config.secret.clone())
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
                    match decode::<AuthClaims>(token, &key, &validation) {
                        Ok(data) => Ok(Some(
                            Principal::new(data.claims.sub, data.claims.roles)
                                .with_claim("email", serde_json::Value::String(data.claims.email)),
                        )),
                        Err(err) => Err(ApiError::unauthorized(format!(
                            "Invalid or expired bearer token: {err}"
                        ))),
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

/// Hashes a plaintext password using Argon2id with a fresh random salt.
///
/// # Errors
///
/// Returns [`ApiError`] if hashing fails.
pub fn hash_password(password: &str) -> Result<String, ApiError> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|err| ApiError::internal(format!("Failed to hash password: {err}")))
}

/// Verifies a plaintext password against a stored Argon2id PHC hash string.
pub fn verify_password(password: &str, phc_hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(phc_hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

/// Extracts the authenticated caller's [`Uuid`] from `principal`, returning `401` if absent or
/// malformed.
///
/// # Errors
///
/// Returns `401 Unauthorized` when unauthenticated or when `sub` is not a valid UUID.
pub fn require_user_id(principal: Option<&Principal>) -> Result<Uuid, ApiError> {
    let p = principal
        .ok_or_else(|| ApiError::unauthorized("Authentication is required for this endpoint."))?;
    Uuid::parse_str(p.subject())
        .map_err(|_| ApiError::unauthorized("Authenticated subject is not a valid user UUID."))
}

/// Returns `true` when `principal` holds `ROLE_ADMIN`.
pub fn is_admin(principal: Option<&Principal>) -> bool {
    principal.is_some_and(|p| p.has_role("ROLE_ADMIN"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_and_verifies_argon2id_passwords_and_jwt_tokens() {
        let hash = hash_password("KorsholmCustomer2026!").expect("hash");
        assert!(hash.starts_with("$argon2id$"));
        assert!(verify_password("KorsholmCustomer2026!", &hash));
        assert!(!verify_password("wrong-password", &hash));

        let jwt = JwtConfig::new("test-secret-key");
        let uid = Uuid::now_v7();
        let token = jwt
            .issue_token(uid, "claire@example.com", vec!["ROLE_CUSTOMER".to_owned()])
            .expect("issue jwt");
        assert_ne!(token, "");
    }

    #[test]
    fn parse_secret_rejects_short_and_placeholder_values() {
        assert!(JwtConfig::parse_secret("").is_err());
        assert!(JwtConfig::parse_secret("too-short-secret").is_err());
        assert!(JwtConfig::parse_secret("change-me-to-a-long-random-secret").is_err());
        assert!(JwtConfig::parse_secret("CHANGE-ME-with-uppercase-placeholder-12345").is_err());
        assert!(JwtConfig::parse_secret("a-strong-unique-32-byte-secret-value!").is_ok());
    }
}
