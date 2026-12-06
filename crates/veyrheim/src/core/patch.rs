//! Typed RFC 7396 JSON Merge Patch field wrapper.

use serde::{Deserialize, Deserializer};

use crate::core::ApiError;

/// Three-state wrapper used in generated `{Resource}Patch` DTOs for RFC 7396
/// `application/merge-patch+json` semantics.
///
/// Pair with `#[serde(default)]` on struct fields so Serde distinguishes all three states:
/// - Omitted key → [`PatchField::Absent`] (keep existing value)
/// - Explicit `"field": null` → [`PatchField::Null`] (clear `Option<T>`, or reject non-nullable `T`)
/// - Explicit `"field": value` → [`PatchField::Value`] (replace existing value)
///
/// # Examples
///
/// ```
/// use serde::Deserialize;
/// use veyrheim::core::PatchField;
///
/// #[derive(Deserialize)]
/// struct BookPatch {
///     #[serde(default)]
///     title: PatchField<String>,
///     #[serde(default)]
///     summary: PatchField<String>,
/// }
///
/// let patch: BookPatch = serde_json::from_str(r#"{"summary": null}"#).unwrap();
/// assert_eq!(patch.title, PatchField::Absent);
/// assert_eq!(patch.summary, PatchField::Null);
/// ```
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum PatchField<T> {
    /// The field was omitted from the merge-patch payload.
    #[default]
    Absent,
    /// The field was explicitly set to JSON `null`.
    Null,
    /// The field was explicitly set to a concrete value.
    Value(T),
}

impl<T> PatchField<T> {
    /// Applies this patch field onto a non-nullable resource property.
    ///
    /// - [`PatchField::Absent`] leaves `target` unchanged.
    /// - [`PatchField::Value`] replaces `target`.
    /// - [`PatchField::Null`] returns a `400 Bad Request` error naming `field_name`.
    ///
    /// # Errors
    ///
    /// Returns [`ApiError`] (`400 Bad Request`) if the merge patch attempts to set a non-nullable
    /// field to `null`.
    pub fn apply_to(self, target: &mut T, field_name: &str) -> Result<(), ApiError> {
        match self {
            Self::Absent => Ok(()),
            Self::Null => Err(ApiError::bad_request(format!(
                "Field `{field_name}` is not nullable and cannot be set to null."
            ))),
            Self::Value(value) => {
                *target = value;
                Ok(())
            }
        }
    }

    /// Applies this patch field onto a nullable (`Option<T>`) resource property.
    ///
    /// - [`PatchField::Absent`] leaves `target` unchanged.
    /// - [`PatchField::Null`] sets `target` to `None`.
    /// - [`PatchField::Value`] sets `target` to `Some(value)`.
    pub fn apply_to_option(self, target: &mut Option<T>) {
        match self {
            Self::Absent => {}
            Self::Null => *target = None,
            Self::Value(value) => *target = Some(value),
        }
    }
}

impl<'de, T> Deserialize<'de> for PatchField<T>
where
    T: Deserialize<'de>,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        Option::<T>::deserialize(deserializer).map(|opt| match opt {
            Some(value) => Self::Value(value),
            None => Self::Null,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::StatusCode;

    #[derive(Deserialize)]
    struct SamplePatch {
        #[serde(default)]
        title: PatchField<String>,
        #[serde(default)]
        subtitle: PatchField<String>,
    }

    #[test]
    fn distinguishes_absent_null_and_value() {
        let patch: SamplePatch = serde_json::from_str(r#"{"subtitle": null}"#).expect("valid json");
        assert_eq!(patch.title, PatchField::Absent);
        assert_eq!(patch.subtitle, PatchField::Null);

        let mut title = "Dune".to_owned();
        let mut subtitle = Some("Original".to_owned());

        patch.title.apply_to(&mut title, "title").expect("absent");
        patch.subtitle.apply_to_option(&mut subtitle);

        assert_eq!(title, "Dune");
        assert_eq!(subtitle, None);
    }

    #[test]
    fn rejects_null_on_non_nullable_field() {
        let patch: SamplePatch = serde_json::from_str(r#"{"title": null}"#).expect("valid json");
        let mut title = "Dune".to_owned();
        let err = patch
            .title
            .apply_to(&mut title, "title")
            .expect_err("non-nullable null must fail");
        assert_eq!(err.status(), StatusCode::BAD_REQUEST);
        assert_eq!(title, "Dune");
    }
}
