//! Authentication DTOs and processors (`register`, `login`, `me`, and admin user updates).

use chrono::Utc;
use sea_orm::ActiveValue::Set;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use veyrheim::orm::OrmResultExt;
use veyrheim::{ApiDto, ApiError, ApiResource, ProcessContext, Processor, processor};

use crate::jwt_authenticator::{JwtConfig, hash_password, require_user_id, verify_password};

use super::mapper::to_user;
use super::{User, entity};

/// Request payload for `POST /api/auth/register`.
#[derive(Debug, Clone, Deserialize, garde::Validate, ApiDto)]
#[garde(allow_unvalidated)]
pub struct RegisterInput {
    /// Customer email address (normalized to lowercase).
    #[api(example = "soren.holm@example.com")]
    #[garde(email)]
    pub email: String,

    /// Account password (minimum 8 characters).
    #[api(example = "NordicWool2026!")]
    #[garde(length(min = 8, max = 128))]
    pub password: String,

    /// Customer full name.
    #[api(example = "Soren Holm")]
    #[garde(length(min = 1, max = 160))]
    pub full_name: String,
}

/// Request payload for `POST /api/auth/login`.
#[derive(Debug, Clone, Deserialize, garde::Validate, ApiDto)]
#[garde(allow_unvalidated)]
pub struct LoginInput {
    /// Registered email address.
    #[api(example = "claire.lindqvist@example.com")]
    #[garde(email)]
    pub email: String,

    /// Account password.
    #[api(example = "YourStrongPassword2026!")]
    #[garde(length(min = 1, max = 128))]
    pub password: String,
}

/// Authenticated bearer session returned by `/api/auth/register` and `/api/auth/login`.
#[derive(Debug, Clone, Serialize, ApiDto)]
pub struct AuthSession {
    /// Signed HS256 JWT bearer token.
    #[api(example = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9...")]
    pub access_token: String,

    /// HTTP Authorization scheme (`Bearer`).
    #[api(example = "Bearer")]
    pub token_type: String,

    /// Token lifetime in seconds.
    #[api(example = "86400")]
    pub expires_in: i64,

    /// Canonical JSON-LD IRI of the authenticated user.
    #[api(example = "/api/users/019501a0-0000-7000-8000-000000000002")]
    pub user: String,

    /// Account email address.
    #[api(example = "claire.lindqvist@example.com")]
    pub email: String,

    /// Display full name.
    #[api(example = "Claire Lindqvist")]
    pub full_name: String,

    /// Granted authorization roles.
    pub roles: Vec<String>,
}

fn roles_for(role: &str) -> Vec<String> {
    if role == "ROLE_ADMIN" {
        vec!["ROLE_ADMIN".to_owned(), "ROLE_CUSTOMER".to_owned()]
    } else {
        vec![role.to_owned()]
    }
}

fn build_session(model: &entity::Model, jwt: &JwtConfig) -> Result<AuthSession, ApiError> {
    let roles = roles_for(&model.role);
    let access_token = jwt.issue_token(model.id, &model.email, roles.clone())?;
    Ok(AuthSession {
        access_token,
        token_type: "Bearer".to_owned(),
        expires_in: jwt.expires_in_seconds(),
        user: User::iri_from_id(&model.id),
        email: model.email.clone(),
        full_name: model.full_name.clone(),
        roles,
    })
}

/// Registers a new `ROLE_CUSTOMER` account and returns a signed JWT session.
#[processor(db: DatabaseConnection, jwt: JwtConfig)]
impl Processor<User, RegisterInput, AuthSession> for RegisterProcessor {
    async fn process(
        &self,
        input: RegisterInput,
        _ctx: &ProcessContext<User>,
    ) -> Result<Option<AuthSession>, ApiError> {
        let email = input.email.trim().to_ascii_lowercase();
        let password_hash = hash_password(&input.password)?;

        let saved = entity::ActiveModel {
            id: Set(Uuid::now_v7()),
            email: Set(email),
            password_hash: Set(password_hash),
            full_name: Set(input.full_name.trim().to_owned()),
            role: Set("ROLE_CUSTOMER".to_owned()),
            is_active: Set(true),
            created_at: Set(Utc::now()),
        }
        .insert(&self.db)
        .await
        .into_api_error()?;

        Ok(Some(build_session(&saved, &self.jwt)?))
    }
}

/// Verifies credentials and issues a signed JWT session.
#[processor(db: DatabaseConnection, jwt: JwtConfig)]
impl Processor<User, LoginInput, AuthSession> for LoginProcessor {
    async fn process(
        &self,
        input: LoginInput,
        _ctx: &ProcessContext<User>,
    ) -> Result<Option<AuthSession>, ApiError> {
        let email = input.email.trim().to_ascii_lowercase();
        let Some(model) = entity::Entity::find()
            .filter(entity::Column::Email.eq(&email))
            .one(&self.db)
            .await
            .into_api_error()?
        else {
            return Err(ApiError::unauthorized("Invalid email or password."));
        };

        if !verify_password(&input.password, &model.password_hash) {
            return Err(ApiError::unauthorized("Invalid email or password."));
        }
        if !model.is_active {
            return Err(ApiError::forbidden("This account has been deactivated."));
        }

        Ok(Some(build_session(&model, &self.jwt)?))
    }
}

/// Loads the currently authenticated caller's [`User`] profile (`GET /api/auth/me`).
#[processor(db: DatabaseConnection)]
impl Processor<User, (), User> for CurrentUserProcessor {
    async fn process(&self, (): (), ctx: &ProcessContext<User>) -> Result<Option<User>, ApiError> {
        let user_id = require_user_id(ctx.user())?;
        let model = entity::Entity::find_by_id(user_id)
            .one(&self.db)
            .await
            .into_api_error()?
            .ok_or_else(|| ApiError::not_found("Authenticated user account was not found."))?;
        Ok(Some(to_user(model)))
    }
}

/// Admin processor updating a user's `full_name`, `role`, or `is_active` without touching
/// `password_hash`.
#[processor(db: DatabaseConnection)]
impl Processor<User> for UpdateUserProcessor {
    async fn process(
        &self,
        user: User,
        ctx: &ProcessContext<User>,
    ) -> Result<Option<User>, ApiError> {
        let id = ctx.previous_data().map_or(user.id, |prev| prev.id);
        let saved = entity::ActiveModel {
            id: Set(id),
            full_name: Set(user.full_name),
            role: Set(user.role),
            is_active: Set(user.is_active),
            ..Default::default()
        }
        .update(&self.db)
        .await
        .into_api_error()?;
        Ok(Some(to_user(saved)))
    }
}
