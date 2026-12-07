//! Security primitives: compile-time [`SecurityExpr`] AST, typed Rust guards, [`SecurityVoter`],
//! [`Authenticator`], and [`SecurityEvaluator`].
//!
//! See ADR 0005 for architectural rationale.

use std::any::{Any, type_name};
use std::fmt;
use std::future::Future;
use std::sync::Arc;

use crate::core::{ApiError, BoxFuture, OperationMetadata, Principal, ResourceMetadata};

/// Compile-time security expression tree parsed from `#[api(security = "...")]` attributes.
///
/// Evaluated without runtime string parsing or reflection.
///
/// # Examples
///
/// ```
/// use veyrheim::core::SecurityExpr;
///
/// const ADMIN_ONLY: SecurityExpr = SecurityExpr::IsGranted("ROLE_ADMIN");
/// assert_eq!(ADMIN_ONLY, SecurityExpr::IsGranted("ROLE_ADMIN"));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecurityExpr {
    /// Always permits access.
    AllowAll,
    /// Always denies access.
    DenyAll,
    /// Requires an authenticated [`Principal`] (`user.is_some()`).
    IsAuthenticated,
    /// Grants access when a [`SecurityVoter`] approves `attribute` or the [`Principal`] holds
    /// `attribute` as a role.
    IsGranted(&'static str),
    /// Logical conjunction (`left && right`).
    And(&'static Self, &'static Self),
    /// Logical disjunction (`left || right`).
    Or(&'static Self, &'static Self),
    /// Logical negation (`!inner`).
    Not(&'static Self),
}

impl SecurityExpr {
    /// Returns `true` when this expression requires an authenticated caller or authorization check
    /// (everything except `AllowAll`).
    pub const fn requires_auth(&self) -> bool {
        !matches!(self, Self::AllowAll)
    }
}

impl fmt::Display for SecurityExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AllowAll => f.write_str("true"),
            Self::DenyAll => f.write_str("false"),
            Self::IsAuthenticated => f.write_str("is_authenticated()"),
            Self::IsGranted(attr) => write!(f, "is_granted('{attr}')"),
            Self::And(l, r) => write!(f, "({l} && {r})"),
            Self::Or(l, r) => write!(f, "({l} || {r})"),
            Self::Not(inner) => write!(f, "!{inner}"),
        }
    }
}

/// Typed context passed to Rust guard functions (`security_fn` / `security_post_denormalize_fn`).
#[derive(Debug)]
pub struct SecurityCheckContext<'a, R> {
    /// Authenticated caller, if any.
    pub user: Option<&'a Principal>,
    /// Loaded or newly deserialized resource instance, when available.
    pub object: Option<&'a R>,
    /// Previously persisted resource instance (`PUT` / `PATCH` / `DELETE`), when available.
    pub previous_data: Option<&'a R>,
    /// Static metadata for the active operation.
    pub operation: &'static OperationMetadata,
}

/// Function pointer signature for compile-time type-checked resource authorization guards.
pub type TypedSecurityGuard<R> = fn(&SecurityCheckContext<'_, R>) -> bool;

/// Decision returned by a [`SecurityVoter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vote {
    /// Explicitly approves access.
    Granted,
    /// Explicitly rejects access (takes precedence over `Granted`).
    Denied,
    /// Defers to other voters or default role checks.
    Abstain,
}

/// Custom authorization voter consulted by [`SecurityEvaluator`] for `is_granted('ATTR')` rules.
///
/// Implementors can write plain `async fn vote(...)`.
pub trait SecurityVoter: Send + Sync + 'static {
    /// Returns `true` if this voter participates in decisions for `(attribute, resource_type)`.
    fn supports(&self, attribute: &str, resource_type: &'static str) -> bool;

    /// Evaluates whether `user` is granted `attribute` on the optional `subject` / `previous_data`.
    fn vote(
        &self,
        attribute: &str,
        subject: Option<&(dyn Any + Send + Sync)>,
        previous_data: Option<&(dyn Any + Send + Sync)>,
        user: Option<&Principal>,
    ) -> impl Future<Output = Vote> + Send;
}

/// Object-safe erased bridge over [`SecurityVoter`].
pub trait ErasedSecurityVoter: Send + Sync + 'static {
    /// Returns `true` if this voter supports `(attribute, resource_type)`.
    fn supports_erased(&self, attribute: &str, resource_type: &'static str) -> bool;

    /// Invokes [`SecurityVoter::vote`] through dynamic dispatch.
    fn vote_erased<'a>(
        &'a self,
        attribute: &'a str,
        subject: Option<&'a (dyn Any + Send + Sync)>,
        previous_data: Option<&'a (dyn Any + Send + Sync)>,
        user: Option<&'a Principal>,
    ) -> BoxFuture<'a, Vote>;
}

impl<V: SecurityVoter> ErasedSecurityVoter for V {
    fn supports_erased(&self, attribute: &str, resource_type: &'static str) -> bool {
        self.supports(attribute, resource_type)
    }

    fn vote_erased<'a>(
        &'a self,
        attribute: &'a str,
        subject: Option<&'a (dyn Any + Send + Sync)>,
        previous_data: Option<&'a (dyn Any + Send + Sync)>,
        user: Option<&'a Principal>,
    ) -> BoxFuture<'a, Vote> {
        Box::pin(self.vote(attribute, subject, previous_data, user))
    }
}

/// Transport-agnostic request header view passed to [`Authenticator::authenticate`].
#[derive(Debug, Clone, Default)]
pub struct AuthRequest {
    headers: Vec<(String, String)>,
}

impl AuthRequest {
    /// Builds an [`AuthRequest`] from lowercase header `(name, value)` pairs.
    pub fn new(headers: Vec<(String, String)>) -> Self {
        Self { headers }
    }

    /// Returns the first header value matching `name` (ASCII case-insensitive).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Returns the `Authorization` header value, if present.
    pub fn authorization(&self) -> Option<&str> {
        self.header("authorization")
    }

    /// Extracts the token from an `Authorization: Bearer <token>` header, if present.
    ///
    /// # Examples
    ///
    /// ```
    /// use veyrheim::core::AuthRequest;
    ///
    /// let req = AuthRequest::new(vec![("authorization".into(), "Bearer secret-jwt".into())]);
    /// assert_eq!(req.bearer_token(), Some("secret-jwt"));
    /// ```
    pub fn bearer_token(&self) -> Option<&str> {
        let auth = self.authorization()?.trim();
        let (scheme, token) = auth.split_once(' ')?;
        if scheme.eq_ignore_ascii_case("bearer") {
            let trimmed = token.trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
        None
    }
}

/// Pluggable authentication strategy extracting an optional [`Principal`] from request headers.
///
/// Returning `Ok(None)` allows the request to proceed anonymously (subsequent security rules will
/// reject with `401 Unauthorized` if authentication is required). Returning `Err(ApiError)` aborts
/// immediately (for example on a malformed or expired JWT).
pub trait Authenticator: Send + Sync + 'static {
    /// Authenticates the incoming request headers.
    fn authenticate(
        &self,
        request: &AuthRequest,
    ) -> impl Future<Output = Result<Option<Principal>, ApiError>> + Send;
}

/// Object-safe erased bridge over [`Authenticator`].
pub trait ErasedAuthenticator: Send + Sync + 'static {
    /// Invokes [`Authenticator::authenticate`] through dynamic dispatch.
    fn authenticate_erased<'a>(
        &'a self,
        request: &'a AuthRequest,
    ) -> BoxFuture<'a, Result<Option<Principal>, ApiError>>;
}

impl<A: Authenticator> ErasedAuthenticator for A {
    fn authenticate_erased<'a>(
        &'a self,
        request: &'a AuthRequest,
    ) -> BoxFuture<'a, Result<Option<Principal>, ApiError>> {
        Box::pin(self.authenticate(request))
    }
}

/// Runtime evaluator executing [`SecurityExpr`] rules, [`SecurityVoter`]s, and property-level
/// security filters.
#[derive(Clone, Default)]
pub struct SecurityEvaluator {
    voters: Vec<Arc<dyn ErasedSecurityVoter>>,
    voter_type_names: Vec<&'static str>,
}

impl SecurityEvaluator {
    /// Creates an evaluator with no registered custom voters (roles and authentication checks still
    /// apply).
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers an additional [`SecurityVoter`].
    pub fn add_voter<V: SecurityVoter>(&mut self, voter: V) {
        self.add_erased_voter(Arc::new(voter), type_name::<V>());
    }

    /// Registers an already-erased [`ErasedSecurityVoter`] (used by startup auto-discovery).
    pub fn add_erased_voter(
        &mut self,
        voter: Arc<dyn ErasedSecurityVoter>,
        voter_type_name: &'static str,
    ) {
        self.voters.push(voter);
        self.voter_type_names.push(voter_type_name);
    }

    /// Returns the Rust type names of all registered [`SecurityVoter`]s in registration order.
    pub fn voter_type_names(&self) -> &[&'static str] {
        &self.voter_type_names
    }

    /// Evaluates `expr` against the active caller, optional subject, and registered voters.
    pub fn is_granted<'a>(
        &'a self,
        expr: &'a SecurityExpr,
        resource_type: &'static str,
        subject: Option<&'a (dyn Any + Send + Sync)>,
        previous_data: Option<&'a (dyn Any + Send + Sync)>,
        user: Option<&'a Principal>,
    ) -> BoxFuture<'a, bool> {
        Box::pin(async move {
            match expr {
                SecurityExpr::AllowAll => true,
                SecurityExpr::DenyAll => false,
                SecurityExpr::IsAuthenticated => user.is_some(),
                SecurityExpr::IsGranted(attr) => {
                    self.eval_is_granted(attr, resource_type, subject, previous_data, user)
                        .await
                }
                SecurityExpr::And(lhs, rhs) => {
                    self.is_granted(lhs, resource_type, subject, previous_data, user)
                        .await
                        && self
                            .is_granted(rhs, resource_type, subject, previous_data, user)
                            .await
                }
                SecurityExpr::Or(lhs, rhs) => {
                    self.is_granted(lhs, resource_type, subject, previous_data, user)
                        .await
                        || self
                            .is_granted(rhs, resource_type, subject, previous_data, user)
                            .await
                }
                SecurityExpr::Not(inner) => {
                    !self
                        .is_granted(inner, resource_type, subject, previous_data, user)
                        .await
                }
            }
        })
    }

    async fn eval_is_granted(
        &self,
        attr: &str,
        resource_type: &'static str,
        subject: Option<&(dyn Any + Send + Sync)>,
        previous_data: Option<&(dyn Any + Send + Sync)>,
        user: Option<&Principal>,
    ) -> bool {
        let mut any_granted = false;
        for voter in &self.voters {
            if voter.supports_erased(attr, resource_type) {
                match voter.vote_erased(attr, subject, previous_data, user).await {
                    Vote::Denied => return false,
                    Vote::Granted => any_granted = true,
                    Vote::Abstain => {}
                }
            }
        }
        if any_granted {
            return true;
        }
        user.is_some_and(|p| p.has_role(attr))
    }

    /// Enforces an optional [`SecurityExpr`], returning `401 Unauthorized` when unauthenticated or
    /// `403 Forbidden` when authenticated without permission.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError`] (`401` or `403`) if the rule evaluates to `false`.
    pub async fn enforce(
        &self,
        expr: Option<&SecurityExpr>,
        resource_type: &'static str,
        subject: Option<&(dyn Any + Send + Sync)>,
        previous_data: Option<&(dyn Any + Send + Sync)>,
        user: Option<&Principal>,
        message: Option<&str>,
    ) -> Result<(), ApiError> {
        let Some(expr) = expr else {
            return Ok(());
        };
        if self
            .is_granted(expr, resource_type, subject, previous_data, user)
            .await
        {
            Ok(())
        } else {
            Err(access_denied_error(user, message))
        }
    }

    /// Enforces an optional typed Rust guard function (`security_fn` /
    /// `security_post_denormalize_fn`).
    ///
    /// # Errors
    ///
    /// Returns [`ApiError`] (`401` or `403`) if the guard returns `false`.
    pub fn enforce_guard<R>(
        guard: Option<TypedSecurityGuard<R>>,
        ctx: &SecurityCheckContext<'_, R>,
        message: Option<&str>,
    ) -> Result<(), ApiError> {
        let Some(guard) = guard else {
            return Ok(());
        };
        if guard(ctx) {
            Ok(())
        } else {
            Err(access_denied_error(ctx.user, message))
        }
    }

    /// Evaluates property-level security rules on `metadata` and returns the serialized property
    /// names that must be hidden from `user`.
    pub async fn hidden_properties(
        &self,
        metadata: &ResourceMetadata,
        subject: Option<&(dyn Any + Send + Sync)>,
        user: Option<&Principal>,
    ) -> Vec<&'static str> {
        let mut hidden = Vec::new();
        for prop in metadata.properties {
            if let Some(expr) = prop.security
                && !self
                    .is_granted(expr, metadata.short_name, subject, None, user)
                    .await
            {
                hidden.push(prop.serialized_name);
            }
        }
        hidden
    }
}

fn access_denied_error(user: Option<&Principal>, message: Option<&str>) -> ApiError {
    if user.is_none() {
        ApiError::unauthorized(
            message.unwrap_or("Full authentication is required to access this resource."),
        )
    } else {
        ApiError::forbidden(message.unwrap_or("Access Denied."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct OwnerVoter;

    impl SecurityVoter for OwnerVoter {
        fn supports(&self, attribute: &str, resource_type: &'static str) -> bool {
            attribute == "BOOK_EDIT" && resource_type == "Book"
        }

        fn vote(
            &self,
            _attribute: &str,
            subject: Option<&(dyn Any + Send + Sync)>,
            _previous_data: Option<&(dyn Any + Send + Sync)>,
            user: Option<&Principal>,
        ) -> impl Future<Output = Vote> + Send {
            let allowed = match (subject.and_then(|s| s.downcast_ref::<String>()), user) {
                (Some(owner), Some(u)) => owner == u.subject(),
                _ => false,
            };
            std::future::ready(if allowed { Vote::Granted } else { Vote::Denied })
        }
    }

    #[test]
    fn evaluates_boolean_security_expressions_and_voters() {
        const RULE: SecurityExpr = SecurityExpr::Or(
            &SecurityExpr::IsGranted("ROLE_ADMIN"),
            &SecurityExpr::IsGranted("BOOK_EDIT"),
        );

        let mut evaluator = SecurityEvaluator::new();
        evaluator.add_voter(OwnerVoter);

        let admin = Principal::new("admin-1", vec!["ROLE_ADMIN".into()]);
        let owner = Principal::new("user-1", vec!["ROLE_USER".into()]);
        let other = Principal::new("user-2", vec!["ROLE_USER".into()]);
        let doc_owner = "user-1".to_owned();

        let fut = async {
            assert!(
                evaluator
                    .is_granted(&RULE, "Book", Some(&doc_owner), None, Some(&admin))
                    .await
            );
            assert!(
                evaluator
                    .is_granted(&RULE, "Book", Some(&doc_owner), None, Some(&owner))
                    .await
            );
            assert!(
                !evaluator
                    .is_granted(&RULE, "Book", Some(&doc_owner), None, Some(&other))
                    .await
            );
            let anon_err = evaluator
                .enforce(Some(&RULE), "Book", Some(&doc_owner), None, None, None)
                .await
                .unwrap_err();
            assert_eq!(anon_err.status(), crate::core::StatusCode::UNAUTHORIZED);

            let forbidden_err = evaluator
                .enforce(
                    Some(&RULE),
                    "Book",
                    Some(&doc_owner),
                    None,
                    Some(&other),
                    Some("Only the owner or an admin may edit."),
                )
                .await
                .unwrap_err();
            assert_eq!(forbidden_err.status(), crate::core::StatusCode::FORBIDDEN);
            assert_eq!(
                forbidden_err.detail(),
                "Only the owner or an admin may edit."
            );
        };

        // Drive future with a minimal single-poll noop waker (ready futures only).
        let waker = std::task::Waker::noop();
        let mut cx = std::task::Context::from_waker(waker);
        let mut pinned = Box::pin(fut);
        assert!(matches!(
            pinned.as_mut().poll(&mut cx),
            std::task::Poll::Ready(())
        ));
        assert_eq!(evaluator.voter_type_names().len(), 1);
        assert!(evaluator.voter_type_names()[0].ends_with("OwnerVoter"));
    }

    #[test]
    fn formats_security_expressions_for_display() {
        const COMPLEX: SecurityExpr = SecurityExpr::And(
            &SecurityExpr::IsAuthenticated,
            &SecurityExpr::Or(
                &SecurityExpr::IsGranted("ROLE_ADMIN"),
                &SecurityExpr::Not(&SecurityExpr::IsGranted("ROLE_BANNED")),
            ),
        );

        assert_eq!(SecurityExpr::AllowAll.to_string(), "true");
        assert_eq!(SecurityExpr::DenyAll.to_string(), "false");
        assert_eq!(
            SecurityExpr::IsAuthenticated.to_string(),
            "is_authenticated()"
        );
        assert_eq!(
            SecurityExpr::IsGranted("ROLE_ADMIN").to_string(),
            "is_granted('ROLE_ADMIN')"
        );
        assert_eq!(
            COMPLEX.to_string(),
            "(is_authenticated() && (is_granted('ROLE_ADMIN') || !is_granted('ROLE_BANNED')))"
        );
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn auth_request_bearer_token_enforce_guard_and_hidden_properties() {
        use crate::core::{
            PaginationConfig, PropertyMetadata, PropertyType, RelationKind, StatusCode, block_on,
        };

        static OP: OperationMetadata = OperationMetadata {
            name: "book_get",
            kind: crate::core::OperationKind::Get,
            method: crate::core::HttpMethod::Get,
            uri_template: "/books/{id}",
            status_code: StatusCode::OK,
            provider_type: None,
            processor_type: None,
            summary: None,
            description: None,
            deprecated: false,
            deprecation_reason: None,
            sunset: None,
            tag: None,
            normalization_groups: &[],
            denormalization_groups: &[],
            uri_variables: &[],
            is_subresource: false,
            security: None,
            security_post_denormalize: None,
            security_message: None,
            has_security_fn: false,
            validation_groups: &[],
            messenger: false,
            cache_headers: None,
        };
        static ADMIN_EXPR: SecurityExpr = SecurityExpr::IsGranted("ROLE_ADMIN");
        static PROPS: &[PropertyMetadata] = &[PropertyMetadata {
            name: "internal_notes",
            serialized_name: "internalNotes",
            rust_type: "String",
            property_type: PropertyType::String,
            iri: None,
            readable: true,
            writable: true,
            identifier: false,
            required: false,
            nullable: false,
            sortable: false,
            relation: RelationKind::None,
            read_groups: &[],
            write_groups: &[],
            security: Some(&ADMIN_EXPR),
            description: None,
            example: None,
        }];

        let req_ok = AuthRequest::new(vec![("Authorization".into(), "Bearer tok_123".into())]);
        assert_eq!(req_ok.bearer_token(), Some("tok_123"));

        let req_bad_scheme = AuthRequest::new(vec![("authorization".into(), "Basic abc".into())]);
        assert_eq!(req_bad_scheme.bearer_token(), None);

        let req_empty = AuthRequest::new(vec![]);
        assert_eq!(req_empty.bearer_token(), None);

        let user = Principal::new("u1", vec!["ROLE_USER".into()]);
        let ctx_anon = SecurityCheckContext::<String> {
            user: None,
            object: None,
            previous_data: None,
            operation: &OP,
        };
        let ctx_user = SecurityCheckContext::<String> {
            user: Some(&user),
            object: None,
            previous_data: None,
            operation: &OP,
        };
        assert!(SecurityEvaluator::enforce_guard(None, &ctx_anon, None).is_ok());
        assert_eq!(
            SecurityEvaluator::enforce_guard(Some(|_| false), &ctx_anon, None)
                .unwrap_err()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            SecurityEvaluator::enforce_guard(Some(|_| false), &ctx_user, Some("nope"))
                .unwrap_err()
                .status(),
            StatusCode::FORBIDDEN
        );
        assert!(SecurityEvaluator::enforce_guard(Some(|_| true), &ctx_user, None).is_ok());

        let meta = ResourceMetadata {
            short_name: "Book",
            rust_type_name: "Book",
            base_path: "/books",
            jsonld_types: &[],
            description: None,
            tag: None,
            properties: PROPS,
            operations: &[],
            pagination: PaginationConfig::DEFAULT,
            filters: &[],
            default_order: &[],
            property_filter_enabled: false,
            max_depth: None,
            security: None,
            cache_headers: None,
        };

        let eval = SecurityEvaluator::new();
        assert_eq!(
            block_on(eval.hidden_properties(&meta, None, Some(&user))),
            vec!["internalNotes"]
        );
        let admin = Principal::new("a1", vec!["ROLE_ADMIN".into()]);
        assert_eq!(
            block_on(eval.hidden_properties(&meta, None, Some(&admin))),
            Vec::<&str>::new()
        );
    }
}
