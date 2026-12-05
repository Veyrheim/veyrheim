//! Compile-time UI tests verifying `#[derive(ApiResource)]` expansion and spanned error quality.

#[test]
fn api_resource_macro_ui() {
    let t = trybuild::TestCases::new();
    t.pass("tests/ui/pass_basic.rs");
    t.compile_fail("tests/ui/fail_get_missing_provider.rs");
    t.compile_fail("tests/ui/fail_get_collection_missing_provider.rs");
    t.compile_fail("tests/ui/fail_post_with_provider.rs");
    t.compile_fail("tests/ui/fail_post_missing_processor.rs");
    t.compile_fail("tests/ui/fail_get_with_processor.rs");
    t.compile_fail("tests/ui/fail_patch_missing_provider.rs");
    t.compile_fail("tests/ui/fail_patch_missing_processor.rs");
    t.compile_fail("tests/ui/fail_delete_missing_provider.rs");
    t.compile_fail("tests/ui/fail_wrong_provider_trait.rs");
    t.compile_fail("tests/ui/fail_wrong_resource_provider.rs");
    t.compile_fail("tests/ui/fail_unknown_struct_attr.rs");
    t.compile_fail("tests/ui/fail_unknown_field_attr.rs");
    t.compile_fail("tests/ui/fail_missing_identifier.rs");
}
