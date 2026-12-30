//! Compile-time behaviour of `#[derive(Entity)]`.
#[test]
fn diagnostics() {
    let t = trybuild::TestCases::new();
    t.pass("tests/ui/pass.rs");
    t.compile_fail("tests/ui/fail_*.rs");
}
