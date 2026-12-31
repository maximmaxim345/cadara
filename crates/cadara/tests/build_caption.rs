//! The line at the bottom of the Projects page that names the build.
use cadara_lib::build_caption;

#[test]
fn only_a_release_shows_a_version() {
    assert_eq!(
        build_caption("0.2.0 (b587a80fc, 2026-12-12)"),
        "Hinagata 0.2.0 (b587a80fc, 2026-12-12)"
    );
    assert_eq!(
        build_caption("0.0.0-dev (b587a80fc-dirty, 2026-12-12)"),
        "Hinagata development build (b587a80fc-dirty, 2026-12-12)"
    );
}

#[test]
fn a_build_outside_a_checkout_names_no_commit() {
    assert_eq!(build_caption("0.2.0"), "Hinagata 0.2.0");
    assert_eq!(build_caption("0.0.0-dev"), "Hinagata development build");
}
