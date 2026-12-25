//! The Joint dialog as the bottom sheet of a phone (`docs/specs/ux-core.md` section 5.2).
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

#[test]
fn the_short_sheet_shows_the_motions_below_both_snaps() {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    for opens in ["joint", "editjoint:0"] {
        let mut shell = ShellHarness::with_projects(&projects);
        shell.resize(390.0, 844.0);
        shell.msg("openproject:0");
        shell.msg("opendoc:1");
        shell.settle();
        shell.workspace_msg(opens);
        // Lays the sheet out, then lets the camera frame beside it.
        shell.comes_to_rest();
        shell.settle();
        assert!(
            shell.shows_text("All inputs"),
            "{opens}: the sheet is short"
        );

        let y = |label: &str| {
            let bounds = shell.text_bounds(label);
            bounds.unwrap_or_else(|| panic!("{opens}: the sheet shows no `{label}`"))
        };
        let (snap, motion, accept) = (y("Snap 1"), y("Revolute"), y("Accept"));
        assert!(snap.y < motion.y, "{opens}: {snap:?} {motion:?}");
        assert!(
            motion.y + motion.height < accept.y - 10.0,
            "{opens}: {motion:?} lies under the footer at {accept:?}"
        );
    }
}
