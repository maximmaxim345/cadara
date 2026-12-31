//! Notices that wait for whoever reads them, and a camera that jumps for a user who asked their
//! system for less motion.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use iced::{Event, Point};

fn part() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell
}

fn point(shell: &mut ShellHarness, position: Point) {
    shell.page_event(&Event::Mouse(iced::mouse::Event::CursorMoved { position }));
    shell.redraw();
}

fn point_at(shell: &mut ShellHarness, text: &str) {
    let at = shell.text_bounds(text).expect("the notice shows").center();
    point(shell, at);
}

const AWAY: Point = Point::new(900.0, 420.0);

#[test]
fn a_notice_stays_under_the_pointer_and_a_moment_after_it() {
    let mut shell = part();
    let text = "Nothing to undo";
    shell.show_notice(text);
    point_at(&mut shell, text);
    for _ in 0..3 {
        shell.pass_notice_time();
        assert_eq!(shell.notice().as_deref(), Some(text));
    }
    point(&mut shell, AWAY);
    shell.poll();
    assert!(shell.notice().is_some(), "it stays a moment longer");
    shell.pass_notice_time();
    assert_eq!(shell.notice(), None);

    shell.show_notice(text);
    shell.pass_notice_time();
    assert_eq!(shell.notice(), None, "with nothing on it");
}

#[test]
fn a_notice_gone_from_under_the_pointer_holds_no_later_one() {
    let mut shell = part();
    shell.show_notice("Nothing to undo");
    point_at(&mut shell, "Nothing to undo");
    shell.end_notice();
    shell.poll();
    point(&mut shell, AWAY);
    shell.show_notice("Nothing to redo");
    shell.pass_notice_time();
    assert_eq!(shell.notice(), None);
}

#[test]
fn a_notice_left_behind_with_its_tab_is_not_kept_there() {
    let mut shell = part();
    let text = "Nothing to undo";
    shell.show_notice(text);
    let often = shell.notice_poll().expect("the notice shows");
    point_at(&mut shell, text);
    let seldom = shell.notice_poll().expect("the notice shows");
    assert!(seldom > often, "{seldom:?} while the pointer keeps it");

    shell.msg("tab:0");
    assert_eq!(shell.notice_poll(), None, "nothing on this page goes");
    shell.pass_notice_time();
    shell.msg("tab:1");
    assert!(!shell.shows_text(text), "{:?}", shell.texts());
}

#[test]
fn a_finger_that_let_go_holds_no_notice() {
    let mut shell = part();
    let text = "Nothing to undo";
    shell.show_notice(text);
    let at = shell.text_bounds(text).expect("the notice shows").center();
    shell.page_tap(at);
    shell.redraw();
    shell.pass_notice_time();
    assert_eq!(shell.notice(), None);
}

#[test]
fn a_notice_stays_while_the_ring_is_on_its_button() {
    let mut shell = part();
    shell.msg("tab:0");
    shell.msg("deldoc:0");
    shell.msg("confirmdel");
    let said = shell.shown_notice().expect("the page says what it deleted");
    let reached = (0..60).any(|_| {
        shell.page_key("Tab");
        shell.ui_ring().as_deref() == Some("Undo")
    });
    assert!(reached, "Tab reaches the button of the notice");
    shell.redraw();
    shell.pass_notice_time();
    assert_eq!(shell.shown_notice().as_ref(), Some(&said));
    shell.page_key("Tab");
    shell.redraw();
    shell.pass_notice_time();
    assert_eq!(shell.shown_notice(), None);
}

#[test]
fn a_notice_of_the_workspace_stays_under_the_pointer_too() {
    let mut shell = part();
    let text = "Press Cancel to discard the changes";
    shell.workspace_msg("section:xy");
    shell.workspace_msg("value:5");
    shell.driver_msg("escape");
    shell.poll();
    assert!(shell.shows_text(text), "{:?}", shell.texts());
    point_at(&mut shell, text);
    shell.pass_notice_time();
    assert!(shell.shows_text(text));
    point(&mut shell, AWAY);
    shell.poll();
    assert!(shell.shows_text(text), "it stays a moment longer");
    shell.pass_notice_time();
    assert!(!shell.shows_text(text));
}

#[test]
fn the_camera_jumps_for_a_user_who_wants_less_motion() {
    let mut shell = part();
    shell.settle_view();
    let start = shell.camera().expect("the Part shows a view");
    shell.reduce_motion(true);
    shell.driver_msg("view:top");
    assert!(!shell.camera_moves());
    let top = shell.camera().expect("the Part shows a view");
    assert_ne!(top, start);
    shell.reduce_motion(false);
    shell.driver_msg("view:front");
    assert!(shell.camera_moves());
}
