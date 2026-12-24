//! Where the selection fields of a dialog put their chips.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;

#[test]
fn the_chips_of_a_dialog_start_on_one_line_whatever_their_labels() {
    let mut part = WorkspaceHarness::part();
    for (dialog, chips) in [
        ("add:revolve", ["Pick regions", "Pick a line, edge or face"]),
        (
            "add:combine",
            ["Pick a face or body row", "Pick faces or body rows"],
        ),
    ] {
        part.msg(dialog);

        let [first, second] = chips.map(|chip| {
            part.ui_text(chip)
                .unwrap_or_else(|| panic!("{dialog} shows \u{201c}{chip}\u{201d}"))
                .x
        });

        assert!(
            (first - second).abs() < 0.5,
            "{dialog} starts its chips at {first} and {second}"
        );
        part.msg("cancel");
    }
}
