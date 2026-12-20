//! A mouse press held in place before its release clicks however long it was held.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;

#[test]
fn a_slow_click_on_a_region_picks_its_curves_for_mirror() {
    for (hold_ms, jitter) in [(500, 0.0), (1500, 3.0)] {
        let mut part = WorkspaceHarness::part();
        part.msg("add:sketch");
        part.msg("plane:xy");
        part.msg("tool:rect");
        part.click_sketch(0.0, 0.0);
        part.click_sketch(40.0, 25.0);
        part.msg("tool:select");
        part.msg("spattern:mirror");
        let at = part.sketch_on_screen(20.0, 12.0);
        part.move_to(at);
        part.press();
        for _ in 0..hold_ms / 50 {
            part.wait(50);
            part.move_to(iced::Point::new(at.x + jitter, at.y + jitter / 3.0));
        }
        part.release();
        let patterns = part
            .dump()
            .into_iter()
            .find(|line| line.starts_with("debug dump patterns:"))
            .expect("dump lists the patterns");
        assert!(
            patterns.contains("sources=4 "),
            "held {hold_ms} ms: {patterns}"
        );
        assert_eq!(part.notice(), None);
    }
}
