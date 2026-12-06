//! Post-denormalization validation trait, validation groups, and `garde` integration (ADR 0003).

use crate::{ConstraintViolation, DtoSchemaMetadata, ResourceMetadata};

/// Lifetime-free validation context passed into [`ValidateResource`] and `garde` validators
/// (`#[garde(context(ValidationContext))]`).
///
/// Carries the active operation's validation groups (defaults to `&["Default"]`).
///
/// # Examples
///
/// ```
/// use veyrheim_core::ValidationContext;
///
/// let ctx = ValidationContext::new(&["Default", "create"]);
/// assert!(ctx.has_group("create"));
/// assert!(!ctx.has_group("admin"));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValidationContext {
    groups: &'static [&'static str],
}

impl ValidationContext {
    /// Default validation context with the `"Default"` group.
    pub const DEFAULT: Self = Self {
        groups: &["Default"],
    };

    /// Creates a [`ValidationContext`] with explicit active validation groups.
    pub const fn new(groups: &'static [&'static str]) -> Self {
        Self { groups }
    }

    /// Returns all active validation group names.
    pub const fn groups(&self) -> &'static [&'static str] {
        self.groups
    }

    /// Returns `true` if `group` is active in this validation context.
    pub fn has_group(&self, group: &str) -> bool {
        self.groups.contains(&group)
    }
}

impl Default for ValidationContext {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Validates a resource after denormalization (and merge-patch application) and before invoking
/// the state [`crate::Processor`].
///
/// `#[derive(ApiResource)]` generates an implementation automatically:
/// - If the struct uses `#[garde(...)]` / `#[api(validate)]`, it delegates to `garde::Validate`
///   and converts violations into [`ConstraintViolation`] entries using the resource's serialized
///   property names.
/// - Otherwise, it emits a no-op implementation returning `Ok(())`.
pub trait ValidateResource {
    /// Validates `self` under the active `ctx`.
    ///
    /// # Errors
    ///
    /// Returns a non-empty list of [`ConstraintViolation`]s when validation fails.
    fn validate_resource(&self, ctx: &ValidationContext) -> Result<(), Vec<ConstraintViolation>> {
        let _ = ctx;
        Ok(())
    }
}

/// Converts a [`garde::Report`] into Hydra [`ConstraintViolation`] entries, remapping top-level
/// Rust field names to their serialized API property names (e.g. `camelCase`).
pub fn report_to_violations(
    report: &garde::Report,
    metadata: &ResourceMetadata,
) -> Vec<ConstraintViolation> {
    report
        .iter()
        .map(|(path, error)| {
            let raw_path = path.to_string();
            let mapped_path = remap_property_path(&raw_path, metadata);
            ConstraintViolation::new(mapped_path, error.message().to_owned())
        })
        .collect()
}

fn remap_property_path(raw_path: &str, metadata: &ResourceMetadata) -> String {
    if raw_path.is_empty() {
        return String::new();
    }
    if let Some((head, rest)) = raw_path.split_once('.') {
        let mapped_head = metadata.serialized_name_for(head);
        format!("{mapped_head}.{rest}")
    } else if let Some((head, rest)) = raw_path.split_once('[') {
        let mapped_head = metadata.serialized_name_for(head);
        format!("{mapped_head}[{rest}")
    } else {
        metadata.serialized_name_for(raw_path).to_owned()
    }
}

/// Helper invoked by `#[derive(ApiResource)]` for resources deriving `garde::Validate` with
/// default `Context = ()`.
///
/// # Errors
///
/// Returns converted [`ConstraintViolation`]s when `garde::Validate::validate` fails.
pub fn validate_with_garde_unit<T>(
    resource: &T,
    metadata: &ResourceMetadata,
) -> Result<(), Vec<ConstraintViolation>>
where
    T: garde::Validate<Context = ()>,
{
    resource
        .validate()
        .map_err(|report| report_to_violations(&report, metadata))
}

/// Helper invoked by `#[derive(ApiResource)]` for resources deriving `garde::Validate` with
/// `#[garde(context(ValidationContext))]`.
///
/// # Errors
///
/// Returns converted [`ConstraintViolation`]s when `garde::Validate::validate_with` fails.
pub fn validate_with_garde_context<T>(
    resource: &T,
    ctx: &ValidationContext,
    metadata: &ResourceMetadata,
) -> Result<(), Vec<ConstraintViolation>>
where
    T: garde::Validate<Context = ValidationContext>,
{
    resource
        .validate_with(ctx)
        .map_err(|report| report_to_violations(&report, metadata))
}

/// Helper invoked by `#[derive(ApiDto)]` for custom input DTOs deriving `garde::Validate` with
/// default `Context = ()`.
///
/// # Errors
///
/// Returns converted [`ConstraintViolation`]s when `garde::Validate::validate` fails.
pub fn validate_dto_with_garde_unit<T>(
    dto: &T,
    schema: &DtoSchemaMetadata,
) -> Result<(), Vec<ConstraintViolation>>
where
    T: garde::Validate<Context = ()>,
{
    dto.validate().map_err(|report| {
        report
            .iter()
            .map(|(path, error)| {
                let raw_path = path.to_string();
                let mapped_path = if let Some((head, rest)) = raw_path.split_once('.') {
                    format!("{}.{rest}", schema.serialized_name_for(head))
                } else if let Some((head, rest)) = raw_path.split_once('[') {
                    format!("{}[{rest}", schema.serialized_name_for(head))
                } else if raw_path.is_empty() {
                    String::new()
                } else {
                    schema.serialized_name_for(&raw_path).to_owned()
                };
                ConstraintViolation::new(mapped_path, error.message().to_owned())
            })
            .collect()
    })
}

/// Composable `garde` custom validator helper that runs `rule` only when `group` is active in
/// [`ValidationContext`].
///
/// # Examples
///
/// ```
/// use garde::Validate;
/// use veyrheim_core::ValidationContext;
/// use veyrheim_core::validation::when_group;
///
/// fn not_empty(value: &str) -> garde::Result {
///     if value.trim().is_empty() {
///         return Err(garde::Error::new("must not be blank"));
///     }
///     Ok(())
/// }
///
/// #[derive(Validate)]
/// #[garde(context(ValidationContext))]
/// struct Draft {
///     #[garde(custom(when_group("publish", not_empty)))]
///     title: String,
/// }
///
/// let draft = Draft { title: String::new() };
/// assert!(draft.validate_with(&ValidationContext::new(&["draft"])).is_ok());
/// assert!(draft.validate_with(&ValidationContext::new(&["publish"])).is_err());
/// ```
pub fn when_group<'a, T: ?Sized, F>(
    group: &'static str,
    rule: F,
) -> impl FnOnce(&T, &ValidationContext) -> garde::Result + 'a
where
    F: FnOnce(&T) -> garde::Result + 'a,
{
    move |value, ctx| {
        if ctx.has_group(group) {
            rule(value)
        } else {
            Ok(())
        }
    }
}
