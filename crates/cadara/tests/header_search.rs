//! The search in the header of the Projects page.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

#[test]
fn typing_goes_on_in_the_search_after_its_scope_is_removed() {
    // Wide, Compact and Phone, which shows the field only while the search is open.
    for (width, height, phone) in [(1440.0, 900.0, false), (390.0, 844.0, true)] {
        let mut shell = ShellHarness::new();
        shell.resize(width, height);
        shell.msg("newproject:Personal");
        shell.msg("newdoc");
        shell.msg("home");
        if phone {
            shell.msg("searchbutton");
        }
        shell.msg("search:Untitled");
        let chip = shell
            .text_bounds("in New project")
            .expect("the search is limited to the project");
        shell.click_at(iced::Point::new(
            chip.x + chip.width + 12.0,
            chip.center_y(),
        ));
        assert!(!shell.shows_text("in New project"), "the chip is gone");
        assert!(shell.focused_search(), "at {width} x {height}");
    }
}
