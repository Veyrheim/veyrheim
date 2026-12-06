//! Post-denormalization validation trait, validation groups, and `garde` integration (ADR 0003).

use crate::core::{ConstraintViolation, DtoSchemaMetadata, ResourceMetadata};

/// Lifetime-free validation context passed into [`ValidateResource`] and `garde` validators
/// (`#[garde(context(ValidationContext))]`).
///
/// Carries the active operation's validation groups (defaults to `&["Default"]`).
///
/// # Examples
///
/// ```
/// use veyrheim::core::ValidationContext;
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
/// the state [`crate::core::Processor`].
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

fn remap_path_with<'a>(raw_path: &'a str, lookup: impl FnOnce(&'a str) -> &'a str) -> String {
    if raw_path.is_empty() {
        return String::new();
    }
    if let Some((head, rest)) = raw_path.split_once('.') {
        format!("{}.{rest}", lookup(head))
    } else if let Some((head, rest)) = raw_path.split_once('[') {
        format!("{}[{rest}", lookup(head))
    } else {
        lookup(raw_path).to_owned()
    }
}

fn report_to_violations_with(
    report: &garde::Report,
    lookup: impl Fn(&str) -> &str,
) -> Vec<ConstraintViolation> {
    report
        .iter()
        .map(|(path, error)| {
            let raw_path = path.to_string();
            let mapped_path = remap_path_with(&raw_path, |head| lookup(head));
            ConstraintViolation::new(mapped_path, error.message().to_owned())
        })
        .collect()
}

/// Converts a [`garde::Report`] into Hydra [`ConstraintViolation`] entries, remapping top-level
/// Rust field names to their serialized API property names (e.g. `camelCase`).
pub fn report_to_violations(
    report: &garde::Report,
    metadata: &ResourceMetadata,
) -> Vec<ConstraintViolation> {
    report_to_violations_with(report, |head| metadata.serialized_name_for(head))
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
        report_to_violations_with(&report, |head| schema.serialized_name_for(head))
    })
}

/// Composable `garde` custom validator helper that runs `rule` only when `group` is active in
/// [`ValidationContext`].
///
/// # Examples
///
/// ```
/// use garde::Validate;
/// use veyrheim::core::ValidationContext;
/// use veyrheim::core::validation::when_group;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{
        PaginationConfig, PropertyMetadata, PropertyType, RelationKind, SchemaFieldMetadata,
    };

    #[test]
    fn validation_context_and_default_validate_resource() {
        struct Plain;
        impl ValidateResource for Plain {}

        let def = ValidationContext::default();
        assert_eq!(def.groups(), &["Default"]);
        assert!(def.has_group("Default"));
        assert!(!def.has_group("create"));
        assert!(Plain.validate_resource(&def).is_ok());
    }

    #[test]
    fn remap_path_handles_plain_nested_indexed_and_empty_paths() {
        fn lookup(head: &str) -> &str {
            match head {
                "first_name" => "firstName",
                "line_items" => "lineItems",
                other => other,
            }
        }
        assert_eq!(remap_path_with("", lookup), "");
        assert_eq!(remap_path_with("first_name", lookup), "firstName");
        assert_eq!(remap_path_with("first_name.sub", lookup), "firstName.sub");
        assert_eq!(remap_path_with("line_items[0]", lookup), "lineItems[0]");
        assert_eq!(remap_path_with("other", lookup), "other");
    }

    #[test]
    fn garde_unit_context_and_dto_helpers_remap_field_names() {
        #[derive(garde::Validate)]
        struct UnitRes {
            #[garde(length(min = 3))]
            first_name: String,
        }

        #[derive(garde::Validate)]
        #[garde(context(ValidationContext))]
        struct CtxRes {
            #[garde(custom(when_group("publish", |s: &str| {
                if s.is_empty() {
                    Err(garde::Error::new("required on publish"))
                } else {
                    Ok(())
                }
            })))]
            first_name: String,
        }

        static DTO_FIELDS: &[SchemaFieldMetadata] = &[SchemaFieldMetadata {
            name: "first_name",
            serialized_name: "firstName",
            property_type: PropertyType::String,
            required: true,
            nullable: false,
            description: None,
            example: None,
            target_schema: None,
        }];
        static PROPS: &[PropertyMetadata] = &[PropertyMetadata {
            name: "first_name",
            serialized_name: "firstName",
            rust_type: "String",
            property_type: PropertyType::String,
            iri: None,
            readable: true,
            writable: true,
            identifier: false,
            required: true,
            nullable: false,
            sortable: false,
            relation: RelationKind::None,
            read_groups: &[],
            write_groups: &[],
            security: None,
            description: None,
            example: None,
        }];

        let meta = ResourceMetadata {
            short_name: "User",
            rust_type_name: "User",
            base_path: "/users",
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

        let bad_unit = UnitRes {
            first_name: "a".into(),
        };
        let violations = validate_with_garde_unit(&bad_unit, &meta).unwrap_err();
        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].property_path, "firstName");

        let bad_ctx = CtxRes {
            first_name: String::new(),
        };
        assert!(
            validate_with_garde_context(&bad_ctx, &ValidationContext::new(&["draft"]), &meta)
                .is_ok()
        );
        let ctx_violations =
            validate_with_garde_context(&bad_ctx, &ValidationContext::new(&["publish"]), &meta)
                .unwrap_err();
        assert_eq!(ctx_violations[0].property_path, "firstName");
        assert_eq!(ctx_violations[0].message, "required on publish");

        let dto_schema = DtoSchemaMetadata {
            name: "UnitRes",
            description: None,
            fields: DTO_FIELDS,
        };
        let dto_violations = validate_dto_with_garde_unit(&bad_unit, &dto_schema).unwrap_err();
        assert_eq!(dto_violations[0].property_path, "firstName");
    }
}
