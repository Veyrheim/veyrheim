//! Compile-time UI tests verifying `#[derive(ApiResource)]` expansion and spanned error quality.

#![cfg(feature = "macros")]

#[test]
fn api_resource_macro_ui() {
    let t = trybuild::TestCases::new();
    t.pass("tests/ui/pass_basic.rs");
    t.pass("tests/ui/pass_data_layer.rs");
    t.pass("tests/ui/pass_operation_overrides.rs");
    t.pass("tests/ui/pass_provider_processor_macros.rs");
    t.pass("tests/ui/pass_extensibility.rs");
    t.pass("tests/ui/pass_cache.rs");
    t.compile_fail("tests/ui/fail_get_missing_provider.rs");
    t.compile_fail("tests/ui/fail_get_collection_missing_provider.rs");
    t.compile_fail("tests/ui/fail_post_with_provider.rs");
    t.compile_fail("tests/ui/fail_post_missing_processor.rs");
    t.compile_fail("tests/ui/fail_get_with_processor.rs");
    t.compile_fail("tests/ui/fail_put_missing_provider.rs");
    t.compile_fail("tests/ui/fail_patch_missing_provider.rs");
    t.compile_fail("tests/ui/fail_patch_missing_processor.rs");
    t.compile_fail("tests/ui/fail_delete_missing_provider.rs");
    #[cfg(not(any(feature = "test-utils", feature = "orm")))]
    t.compile_fail("tests/ui/fail_wrong_provider_trait.rs");
    #[cfg(all(feature = "orm", not(feature = "test-utils")))]
    t.compile_fail("tests/ui/fail_wrong_provider_trait_orm.rs");
    #[cfg(all(feature = "test-utils", feature = "orm"))]
    t.compile_fail("tests/ui/fail_wrong_provider_trait_all_features.rs");
    t.compile_fail("tests/ui/fail_wrong_resource_provider.rs");
    t.compile_fail("tests/ui/fail_unknown_struct_attr.rs");
    t.compile_fail("tests/ui/fail_unknown_field_attr.rs");
    t.compile_fail("tests/ui/fail_missing_identifier.rs");
    t.compile_fail("tests/ui/fail_order_not_sortable.rs");
    t.compile_fail("tests/ui/fail_subresource_missing_uri_var.rs");
    t.compile_fail("tests/ui/fail_invalid_status_code.rs");
    t.compile_fail("tests/ui/fail_provider_on_processor_trait.rs");
    t.compile_fail("tests/ui/fail_invalid_security_expr.rs");
}
