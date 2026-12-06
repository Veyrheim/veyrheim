//! `User` resource slice: customer and staff accounts plus JWT authentication endpoints.

pub mod auth;
pub mod entity;
pub mod mapper;

use chrono::{DateTime, Utc};
use uuid::Uuid;
use veyrheim::ApiResource;
use veyrheim::orm::OrmProvider;

use self::auth::{
    AuthSession, CurrentUserProcessor, LoginInput, LoginProcessor, RegisterInput,
    RegisterProcessor, UpdateUserProcessor,
};

/// A registered Korsholm Atelier customer or staff member (never exposes `password_hash`).
#[derive(ApiResource, garde::Validate, Default, Clone, Debug)]
#[garde(allow_unvalidated)]
#[api(
    short_name = "User",
    path = "/api/users",
    types = ["https://schema.org/Person"],
    tag = "Customer Account",
    provider = OrmProvider<User>,
    pagination(items_per_page = 30, max_items_per_page = 100, client_items_per_page = true),
    order(created_at = "desc"),
    validate,
    operations(
        get(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to view user directory records.",
            summary = "Retrieve a user account (admin)",
        ),
        get_collection(
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to list user accounts.",
            summary = "List registered user accounts (admin)",
        ),
        patch(
            processor = UpdateUserProcessor,
            security = "is_granted('ROLE_ADMIN')",
            security_message = "Administrator role required to update user roles or status.",
            summary = "Update user role or active status (admin)",
        ),
        custom(
            name = "register",
            method = "POST",
            path = "/api/auth/register",
            processor = RegisterProcessor,
            input = RegisterInput,
            output = AuthSession,
            tag = "Authentication",
            summary = "Register a new customer account",
            description = "Creates a new `ROLE_CUSTOMER` account with an Argon2id password hash and returns a signed HS256 JWT bearer session.",
            status = 201,
        ),
        custom(
            name = "login",
            method = "POST",
            path = "/api/auth/login",
            processor = LoginProcessor,
            input = LoginInput,
            output = AuthSession,
            tag = "Authentication",
            summary = "Authenticate with email and password",
            description = "Verifies customer or staff credentials against Argon2id hashes and returns a signed HS256 JWT bearer session.",
            status = 200,
        ),
        custom(
            name = "current_user",
            method = "GET",
            path = "/api/auth/me",
            processor = CurrentUserProcessor,
            security = "is_authenticated()",
            security_message = "Sign in via POST /api/auth/login to inspect your profile.",
            tag = "Authentication",
            summary = "Retrieve the currently authenticated user profile",
            status = 200,
        ),
    ),
)]
pub struct User {
    /// Canonical UUID v7 user identifier.
    #[api(read, identifier)]
    pub id: Uuid,

    /// Unique lowercase email address.
    #[api(
        read,
        filter(search = "partial", case_insensitive),
        sortable,
        iri = "https://schema.org/email",
        example = "claire.lindqvist@example.com"
    )]
    pub email: String,

    /// Customer or staff display name.
    #[api(
        read,
        write,
        filter(search = "partial", case_insensitive),
        sortable,
        iri = "https://schema.org/name",
        example = "Claire Lindqvist"
    )]
    #[garde(length(min = 1, max = 160))]
    pub full_name: String,

    /// Assigned authorization role (`ROLE_CUSTOMER` or `ROLE_ADMIN`).
    #[api(read, write, filter(exact), sortable, example = "ROLE_CUSTOMER")]
    #[garde(length(min = 5, max = 40))]
    pub role: String,

    /// Whether the account is permitted to sign in.
    #[api(read, write, filter(boolean), example = "true")]
    pub is_active: bool,

    /// Account creation timestamp.
    #[api(read, filter(date), sortable)]
    pub created_at: DateTime<Utc>,
}
