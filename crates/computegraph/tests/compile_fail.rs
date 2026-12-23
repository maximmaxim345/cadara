//! The errors the `node` macro reports, with the place they point at.
//!
//! `TRYBUILD=overwrite cargo test -p computegraph --test compile_fail` records them again.

#[test]
fn the_macro_names_what_is_wrong() {
    trybuild::TestCases::new().compile_fail("tests/compile_fail/*.rs");
}
