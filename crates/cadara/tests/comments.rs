//! Comments pinned to the faces and edges of a Part (`docs/specs/comments.md`), through the
//! tool, the card, the panel and the pins.
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// On the top face of [`block`].
const TOP: [f64; 3] = [30.0, 15.0, 10.0];

/// A block of 40 x 25 x 10 mm from the origin.
fn block() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part.msg("escape");
    part.show_side_panels();
    part
}

fn comment_on(part: &mut WorkspaceHarness, at: [f64; 3], text: &str) {
    part.msg("escape");
    part.click_world(at);
    part.msg("comment");
    part.msg(&format!("commenttext:{text}"));
    part.msg("commentpost");
}

fn line(part: &WorkspaceHarness, start: &str) -> String {
    let dump = part.dump();
    dump.iter()
        .find(|line| line.starts_with(&format!("debug dump {start}")))
        .cloned()
        .unwrap_or_else(|| panic!("no line {start}: {dump:#?}"))
}

#[track_caller]
fn assert_has(line: &str, text: &str) {
    assert!(line.contains(text), "no {text:?} in {line}");
}

#[test]
fn a_picked_face_takes_a_comment_typed_with_the_keyboard() {
    let _serial = serial();
    let mut part = block();
    part.click_world(TOP);
    assert_has(&line(&part, "suggestions"), "Comment");
    part.ui_msg("comment");
    assert_has(&line(&part, "comments"), "card=Some(\"new\")");
    assert!(part.ui_text("Face of Extrude 1").is_some());
    part.ui_type("too thin");
    part.ui_key("Enter");
    part.ui_type("for M6");
    assert_has(&line(&part, "comments"), r#"text=Some("too thin\nfor M6")"#);
    assert!(part.ui_text("Comments (1)").is_none());
    let post = part.ui_text("Post").expect("the card has a Post button");
    part.ui_click(post.center());

    assert_has(&line(&part, "comments"), "threads=1 card=None");
    let pinned = line(&part, "comment 1");
    assert_has(&pinned, "\"Face of Extrude 1\" state=Found");
    assert_has(&pinned, "first=\"too thin\"");
    assert_has(&pinned, "screen=Some((");
    assert!(part.ui_text("Comments (1)").is_some());
}

#[test]
fn a_press_on_the_pin_opens_the_thread_to_answer_resolve_and_reopen() {
    let _serial = serial();
    let mut part = block();
    comment_on(&mut part, TOP, "Too thin");
    let pin = part.on_screen(TOP) + iced::Vector::new(8.0, -8.0);
    part.ui_click(pin);
    assert_has(&line(&part, "comments"), "card=Some(\"1\")");
    assert!(part.ui_text("Too thin").is_some());
    assert_has(&line(&part, "comments"), "text=Some(\"\")");
    let resolve = part.ui_text("Resolve").expect("below the answer field");
    part.ui_click(resolve.center() - iced::Vector::new(0.0, 30.0));
    part.ui_type("8 mm now");
    assert_has(&line(&part, "comments"), "text=Some(\"8 mm now\")");
    part.msg("commentpost");
    assert_has(&line(&part, "comment 1"), "comments=2");
    assert_has(&line(&part, "comments"), "card=Some(\"1\")");
    let resolve = part
        .ui_text("Resolve")
        .expect("the card has a Resolve button");
    part.ui_click(resolve.center());
    assert_has(&line(&part, "comment 1"), "resolved=true");
    assert_has(&line(&part, "comments"), "card=None");
    assert!(part.ui_text("Resolved (1)").is_some());
    part.ui_click(pin);
    assert_has(&line(&part, "comments"), "card=None");
    part.msg("commentopen:1");
    part.msg("commentreopen");
    assert_has(&line(&part, "comment 1"), "resolved=false");
}

#[test]
fn a_second_post_right_after_the_first_writes_nothing() {
    let _serial = serial();
    let mut part = block();
    comment_on(&mut part, TOP, "Too thin");
    part.msg("commentpost");
    part.msg("commentopen:1");
    part.msg("commenttext:8 mm now");
    part.msg("commentpost");
    part.msg("commentpost");
    assert_has(&line(&part, "comments"), "threads=1");
    assert_has(&line(&part, "comment 1"), "comments=2");
}

#[test]
fn resolve_posts_a_typed_answer_first_and_says_so() {
    let _serial = serial();
    let mut part = block();
    comment_on(&mut part, TOP, "Too thin");
    part.msg("commentopen:1");
    assert!(part.ui_text("Post and resolve").is_none());
    part.msg("commenttext:8 mm now");
    let button = part
        .ui_text("Post and resolve")
        .expect("the button says what it does");
    part.ui_click(button.center());
    assert_has(&line(&part, "comments"), "card=None");
    assert_has(&line(&part, "comment 1"), "resolved=true comments=2");
}

#[test]
fn pins_on_one_spot_become_one_that_opens_them_in_turn() {
    let _serial = serial();
    let mut part = block();
    comment_on(&mut part, TOP, "Too thin");
    // Clears the selection and keeps the next click from being a double click.
    part.msg("escape");
    part.wait(1000);
    comment_on(&mut part, TOP, "Too wide");
    assert!(part.ui_text("\u{d7}2").is_some());
    let pin = part.on_screen(TOP) + iced::Vector::new(8.0, -8.0);
    for open in ["1", "2", "1"] {
        part.ui_click(pin);
        assert_has(&line(&part, "comments"), &format!("card=Some(\"{open}\")"));
    }
}

#[test]
fn comments_are_signed_with_the_name_their_writer_gave() {
    let _serial = serial();
    let part = block();
    let reg = modules::registry();
    let folder = std::env::temp_dir().join(format!("cadara-comments-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).expect("a writable folder");
    part.save(&folder);
    let log = storage::layout::log_path(&folder);
    let mut project =
        storage::files::deserialize_project(&std::fs::read(&log).expect("saved"), &reg)
            .expect("a project");
    let view = project.create_view(&reg).expect("a view");
    let document = view.owner_of(part.data()).expect("the part");
    let hides = "Ana\u{202e}\n(you)";
    for (name, text) in [
        (Some("Ana"), "Too thin"),
        (None, "Too wide"),
        (Some(hides), "Too long"),
    ] {
        let user = project::UserId::new();
        project.set_user(user, name.map(String::from));
        let change = annotations::AnnotationsChange::AddThread {
            thread: uuid::Uuid::new_v4(),
            pin: annotations::Pin {
                data: part.data(),
                on: annotations::Target::Whole,
            },
            comment: annotations::Comment::new(user, 1_766_500_000_000, text.into()),
        };
        annotations::write_change(&mut project, &reg, document, change).expect("written");
    }
    storage::files::write_project(&log, &project, &reg).expect("saved");

    let mut part = WorkspaceHarness::load(&folder, part.data());
    std::fs::remove_dir_all(&folder).expect("made above");
    for (number, signed) in [("1", "Ana"), ("2", "Someone"), ("3", "Someone")] {
        part.msg(&format!("commentopen:{number}"));
        assert!(part.ui_text(signed).is_some(), "not signed {signed}");
        assert!(part.ui_text("You").is_none());
    }
    part.msg("commenttext:Agreed");
    part.msg("commentpost");
    assert!(part.ui_text("You").is_some());
}

/// `part` as another person opens it.
fn opened_by_someone_else(part: &WorkspaceHarness) -> WorkspaceHarness {
    let folder = std::env::temp_dir().join(format!("cadara-comments-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).expect("a writable folder");
    part.save(&folder);
    let mut opened = WorkspaceHarness::load(&folder, part.data());
    std::fs::remove_dir_all(&folder).expect("made above");
    opened.show_side_panels();
    opened
}

#[test]
fn mine_lists_the_threads_the_user_wrote_in_and_hides_the_other_pins() {
    let _serial = serial();
    let mut part = block();
    comment_on(&mut part, TOP, "Too thin");
    comment_on(&mut part, [40.0, 12.0, 5.0], "Too long");
    assert!(part.ui_text("Mine").is_none(), "nobody else wrote here");

    let mut part = opened_by_someone_else(&part);
    let pin = part.on_screen(TOP) + iced::Vector::new(8.0, -8.0);
    let mine = part.ui_text("Mine").expect("someone else wrote here");
    part.ui_click(mine.center());
    assert_has(&line(&part, "comments"), "mine=true");
    assert!(part.ui_text("Comments (0 of 2)").is_some());
    assert!(part
        .ui_text("You wrote none of the comments here")
        .is_some());
    assert!(part.ui_text("1").is_none(), "no row and no pin");
    part.ui_click(pin);
    assert_has(&line(&part, "comments"), "card=None");

    comment_on(&mut part, [0.0, 12.0, 5.0], "Too short");
    assert!(part.ui_text("Comments (1 of 3)").is_some());
    assert!(part.ui_text("3").is_some());
    part.msg("commentopen:1");
    part.msg("commenttext:8 mm now");
    part.msg("commentpost");
    part.msg("commentclose");
    assert!(part.ui_text("Comments (2 of 3)").is_some());
    assert!(part.ui_text("1").is_some());
    assert!(part.ui_text("2").is_none());
    part.ui_click(pin);
    assert_has(&line(&part, "comments"), "card=Some(\"1\")");
    part.msg("commentresolve");
    assert!(part.ui_text("Comments (1 of 2)").is_some());
    assert!(part.ui_text("Resolved (1)").is_some());

    let all = part.ui_text("All").expect("beside Mine");
    part.ui_click(all.center());
    assert!(part.ui_text("Comments (2)").is_some());
    assert!(part.ui_text("2").is_some());
}

#[test]
fn a_comment_leaves_undo_and_redo_of_the_design_alone() {
    let _serial = serial();
    let mut part = block();
    part.msg("suppress:1");
    part.msg("undo");
    let (undo, redo) = part.history_names();
    assert!(redo.is_some());
    comment_on(&mut part, TOP, "Too thin");
    assert_eq!(part.history_names(), (undo, redo));
    part.msg("redo");
    part.msg("undo");
    assert_has(&line(&part, "comment 1"), "state=Found");
    for _ in 0..12 {
        part.msg("undo");
    }
    assert_has(&line(&part, "comments"), "threads=1");
}

#[test]
fn writing_moving_and_resolving_a_comment_builds_and_draws_no_model() {
    let _serial = serial();
    let mut part = block();
    let model = |part: &WorkspaceHarness| part.view_state().view.model.clone().expect("a model").0;
    let before = model(&part);
    let built = part.built();
    comment_on(&mut part, TOP, "Too thin");
    part.msg("commentopen:1");
    part.msg("commentrepick");
    part.click_world([20.0, 0.0, 5.0]);
    assert_has(&line(&part, "comment 1"), "state=Found { at: [20");
    part.msg("commentresolve");
    assert_has(&line(&part, "comment 1"), "resolved=true");
    assert!(
        Arc::ptr_eq(&before, &model(&part)),
        "the view shows another model"
    );
    assert!(
        Arc::ptr_eq(&built, &part.built()),
        "the part was built again"
    );
}

#[test]
fn without_a_pick_the_tool_waits_for_one_or_takes_the_whole_document() {
    let _serial = serial();
    let mut part = block();
    part.msg("comment");
    assert_has(&line(&part, "comments"), "waiting=Some(New)");
    let bar = line(&part, "suggestions");
    assert_has(&bar, "Click a face or an edge");
    assert_has(&bar, "Whole document");
    part.msg("escape");
    assert_has(&line(&part, "comments"), "waiting=None");
    part.msg("comment");
    part.click_world([20.0, 0.0, 10.0]);
    assert_has(&line(&part, "comments"), "card=Some(\"new\") waiting=None");
    assert!(part.ui_text("Edge of Extrude 1").is_some());
    part.msg("escape");
    part.msg("escape");
    part.msg("comment");
    part.msg("commentwhole");
    part.msg("commenttext:Print it in PETG");
    part.msg("commentpost");
    assert_has(
        &line(&part, "comment 1"),
        "\"Whole document\" state=Document screen=None",
    );
    part.msg("commentopen:1");
    assert!(part.ui_text("1  Whole document").is_some());
}

#[test]
fn a_step_a_sketch_section_and_measure_end_the_wait_for_a_pick() {
    let _serial = serial();
    for start in ["add:fillet", "add:sketch", "section", "measure"] {
        let mut part = block();
        part.msg("comment");
        assert_has(&line(&part, "comments"), "waiting=Some(New)");
        part.msg(start);
        assert_has(&line(&part, "comments"), "waiting=None");
    }
}

#[test]
fn pick_again_is_off_while_something_else_takes_the_picks() {
    let _serial = serial();
    for start in ["add:fillet", "section", "measure"] {
        let mut part = block();
        comment_on(&mut part, TOP, "Too thin");
        part.msg(start);
        part.msg("commentopen:1");
        part.msg("commentmenu:1");
        let button = part.ui_text("Pick again").expect("in the menu");
        part.ui_click(button.center());
        part.msg("commentrepick");
        assert_has(&line(&part, "comments"), "card=Some(\"1\") waiting=None");
    }
}

#[test]
fn an_unsure_pin_is_amber_until_somebody_says_it_looks_right() {
    let _serial = serial();
    let mut part = block();
    // The side at x = 40, whose line is drawn again.
    comment_on(&mut part, [40.0, 12.0, 5.0], "Too thin");
    part.msg("escape");
    part.msg("edit:0");
    part.click_sketch(40.0, 12.0);
    assert_has(&line(&part, "sketch"), "selection=[Entity(");
    part.ui_key("Delete");
    assert_has(&line(&part, "sketch"), "selection=[]");
    part.msg("tool:line");
    part.click_sketch(40.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    assert_has(&line(&part, "comment 1"), "state=Unsure");
    assert!(part.ui_text("May be on another face").is_some());
    part.msg("commentopen:1");
    assert!(part.ui_text("This may be another face now.").is_some());
    let right = part.ui_text("Looks right").expect("beside the line");
    part.ui_click(right.center());
    assert_has(&line(&part, "comment 1"), "state=Found");
    assert!(part.ui_text("Needs a look").is_none());
}

#[test]
fn escape_closes_the_card_and_keeps_what_was_typed() {
    let _serial = serial();
    let mut part = block();
    part.click_world(TOP);
    part.ui_msg("comment");
    part.ui_type("thin");
    part.ui_key("Escape");
    assert_has(&line(&part, "comments"), "card=None");
    part.msg("comment");
    assert_has(&line(&part, "comments"), "text=Some(\"thin\")");
}

#[test]
fn a_new_comment_reports_a_missing_face_before_posting_and_follows_undo() {
    let _serial = serial();
    let mut part = block();
    part.click_world(TOP);
    part.msg("comment");
    part.msg("commenttext:Too thin");
    part.msg("suppress:1");
    assert!(part.ui_text("Its face is gone.").is_some());
    assert_has(&line(&part, "comments"), r#"text=Some("Too thin")"#);
    part.msg("undo");
    assert!(part.ui_text("Its face is gone.").is_none());
    assert!(part.ui_text("Face of Extrude 1").is_some());
    part.msg("commentpost");
    assert_has(&line(&part, "comment 1"), "state=Found");
    assert_has(&line(&part, "comment 1"), "screen=Some((");
    assert_has(&line(&part, "comment 1"), r#"first="Too thin""#);
}

#[test]
fn a_pin_follows_its_face_and_says_when_the_face_is_gone() {
    let _serial = serial();
    let mut part = block();
    comment_on(&mut part, TOP, "Too thin");
    part.msg("edit:1");
    assert_has(&line(&part, "comment 1"), "state=Found");
    part.msg("value:18");
    part.msg("accept");
    assert_has(&line(&part, "comment 1"), "18");
    part.msg("suppress:1");
    assert_has(&line(&part, "comment 1"), "state=Gone screen=None");
    assert!(part.ui_text("Needs a look").is_some());
    assert!(part.ui_text("Its face is gone").is_some());
    part.msg("commentopen:1");
    assert!(part.ui_text("Its face is gone.").is_some());
    part.msg("undo");
    assert_has(&line(&part, "comment 1"), "state=Found");
    assert!(part.ui_text("Needs a look").is_none());
}

#[test]
fn a_comment_on_a_hole_stays_on_it_when_another_hole_is_removed() {
    let _serial = serial();
    let mut part = block();
    part.click_world(TOP);
    part.msg("add:sketch");
    part.msg("tool:point");
    part.click_sketch(10.0, 12.0);
    part.click_sketch(30.0, 12.0);
    part.msg("finish");
    part.msg("add:hole");
    part.click_world([10.0, 12.0, 10.0]);
    part.click_world([30.0, 12.0, 10.0]);
    part.msg("accept");
    comment_on(&mut part, [32.5, 12.0, 10.0], "For the pin");
    comment_on(&mut part, [12.5, 12.0, 10.0], "Not needed");
    let before = line(&part, "comment 1");
    assert_has(&before, "Edge of Hole 1");
    part.msg("edit:3");
    part.msg("field:centers");
    part.click_world([10.0, 12.0, 10.0]);
    part.msg("accept");
    assert_eq!(line(&part, "comment 1"), before);
    assert_has(&line(&part, "comment 2"), "state=Gone");
}

#[test]
fn a_pin_takes_no_press_while_a_dialog_picks() {
    let _serial = serial();
    let mut part = block();
    let edge = [20.0, 0.0, 10.0];
    comment_on(&mut part, edge, "Round this");
    part.msg("escape");
    part.msg("add:fillet");
    assert_has(&line(&part, "comments"), "card=None");
    let picks = |part: &WorkspaceHarness| part.view_state().view.selected.len();
    assert_eq!(picks(&part), 0);
    part.ui_click(part.on_screen(edge) + iced::Vector::new(1.0, -1.0));
    assert_eq!(picks(&part), 1, "the edge under the pin is picked");
    assert_has(&line(&part, "comments"), "card=None");
    part.msg("commentopen:1");
    assert_has(&line(&part, "comments"), "card=Some(\"1\")");
    assert_eq!(picks(&part), 1);
}

#[test]
fn an_own_comment_is_edited_and_deleted() {
    let _serial = serial();
    let mut part = block();
    comment_on(&mut part, TOP, "Too thin");
    part.msg("commentopen:1");
    part.msg("commentedit:1");
    assert_has(&line(&part, "comments"), "text=Some(\"Too thin\")");
    part.msg("commenttext: here");
    part.msg("commentpost");
    assert_has(&line(&part, "comment 1"), "first=\"Too thin here\"");
    part.msg("commenttext:Agreed");
    part.msg("commentpost");
    part.msg("commentdelete:1");
    let question = "Delete this comment? Its text stays in the history of the project.";
    assert!(part.ui_text(question).is_some());
    part.msg("commentdeletenow");
    assert!(part.ui_text("Comment deleted").is_some());
    assert_has(&line(&part, "comment 1"), "first=\"Agreed\"");
    part.msg("commentmenu:2");
    assert!(part.ui_text("Pick again").is_some());
    part.msg("commentdelete:2");
    part.msg("commentdeletenow");
    assert_has(&line(&part, "comments"), "threads=0 card=None");
}

#[test]
fn history_shows_comments_and_writes_none() {
    let _serial = serial();
    let mut part = block();
    comment_on(&mut part, TOP, "Too thin");
    part.read_only();
    part.msg("commentopen:1");
    assert!(part.ui_text("Resolve").is_none());
    assert!(part.ui_text("Look at").is_some());
    part.take_notices();
    part.msg("commentresolve");
    assert_eq!(
        part.take_notices(),
        ["Leave History to edit this document."]
    );
    assert_has(&line(&part, "comment 1"), "resolved=false");
}

/// A Part with a datum in the shell.
fn shell() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Comments test");
    shell.msg("newdoc");
    for name in ["add:datum", "plane:xy", "accept"] {
        shell.workspace_msg(name);
    }
    shell
}

#[test]
fn an_earlier_point_of_history_shows_the_comments_as_they_were_then() {
    let _serial = serial();
    let mut shell = shell();
    let comment = |shell: &mut ShellHarness, text: &str| {
        for name in ["comment", "commentwhole"] {
            shell.workspace_msg(name);
        }
        shell.workspace_msg(&format!("commenttext:{text}"));
        shell.workspace_msg("commentpost");
    };
    comment(&mut shell, "Too thin");
    for name in ["add:datum", "plane:xy", "accept"] {
        shell.workspace_msg(name);
    }
    comment(&mut shell, "Too long");
    for name in ["commentopen:1", "commentresolve"] {
        shell.workspace_msg(name);
    }
    assert!(shell.shows_text("Resolved (1)"), "{:?}", shell.texts());
    let threads = |shell: &ShellHarness| -> Vec<String> {
        let mut lines = shell.dump();
        lines.retain(|line| line.starts_with("debug dump comment "));
        lines
    };
    assert_eq!(threads(&shell).len(), 2);

    shell.msg("history");
    shell.msg("drawer");
    shell.msg("historyprev");
    shell.settle();
    assert!(shell.shows_text("Comments (1)"), "{:?}", shell.texts());
    assert!(!shell.shows_text("Resolved (1)"));
    let then = threads(&shell);
    assert_eq!(then.len(), 1);
    assert_has(&then[0], "resolved=false comments=1 first=\"Too thin\"");
    shell.workspace_msg("commentopen:1");
    assert!(shell
        .dump()
        .iter()
        .any(|line| line.contains("card=Some(\"1\")")));
    assert!(!shell.shows_text("Resolve"));

    shell.msg("present");
    assert!(shell.shows_text("Resolved (1)"));
    assert_eq!(threads(&shell).len(), 2);
}

#[test]
fn a_comment_leaves_the_thumbnail_alone() {
    let _serial = serial();
    let mut shell = shell();
    shell.msg("home");
    shell.msg("tab:1");
    assert!(!shell.thumbnail_outdated());
    for name in [
        "comment",
        "commentwhole",
        "commenttext:Print it",
        "commentpost",
    ] {
        shell.workspace_msg(name);
    }
    assert!(shell.shows_text("Comments (1)"));
    assert!(!shell.thumbnail_outdated());
    shell.workspace_msg("add:datum");
    shell.workspace_msg("plane:xy");
    shell.workspace_msg("accept");
    assert!(shell.thumbnail_outdated());
}

#[test]
fn on_a_phone_the_thread_is_a_sheet_and_waits_behind_a_step_dialog() {
    let _serial = serial();
    let mut shell = shell();
    shell.resize(390.0, 844.0);
    for name in ["comment", "commentwhole"] {
        shell.workspace_msg(name);
    }
    assert!(shell.shows_text("New comment"), "{:?}", shell.texts());
    for name in ["commenttext:Print it", "commentpost", "commentopen:1"] {
        shell.workspace_msg(name);
    }
    assert!(shell.shows_text("Comment 1"));
    shell.workspace_msg("add:datum");
    assert!(!shell.shows_text("Comment 1"), "the step dialog goes first");
    shell.key("Escape");
    shell.workspace_msg("cancel");
    assert!(shell.shows_text("Comment 1"));
}

#[test]
fn a_comment_being_edited_or_deleted_cancels_with_view_only_access() {
    let _serial = serial();
    for (opens, asks) in [("commentedit:1", "Save"), ("commentdelete:1", "Delete")] {
        let mut part = block();
        comment_on(&mut part, TOP, "too thin");
        part.msg("commentopen:1");
        part.msg(opens);
        assert!(part.ui_text(asks).is_some(), "{opens}");
        part.set_access(project::Access::View);
        part.take_notices();
        let cancel = part.ui_text("Cancel").unwrap().center();
        part.ui_click(cancel);
        assert_eq!(part.take_notices(), [""; 0], "{opens}");
        assert!(part.ui_text(asks).is_none(), "{opens}");
        assert_has(&line(&part, "comments"), "threads=1");
    }
}

#[test]
fn the_page_of_a_project_opens_its_comments_with_view_only_access() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.workspace_msg("commentwhole");
    shell.workspace_msg("commenttext:too thin");
    shell.workspace_msg("commentpost");
    shell.msg("save");
    shell.quit();
    let folder = shell.projects_dir().join("New project");
    let log = std::fs::read(storage::layout::log_path(&folder)).unwrap();
    let reg = modules::registry();
    let mut project = storage::files::deserialize_project(&log, &reg).unwrap();
    project.set_access(project::Access::View);
    storage::beside::write(&folder, &project, &reg).unwrap();
    shell.restart();
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.settle();
    assert_eq!(shell.shown_document(), None);

    shell.click_text("1");
    shell.settle();
    assert_eq!(shell.file_banner(), None);
    assert!(shell.shown_document().is_some(), "{:?}", shell.texts());
    assert!(shell.shows_text("too thin"), "{:?}", shell.texts());
}

#[test]
fn an_answer_on_another_branch_shows_where_it_stands_and_opens_it() {
    let _serial = serial();
    let mut shell = shell();
    for name in [
        "comment",
        "commentwhole",
        "commenttext:Too thin",
        "commentpost",
    ] {
        shell.workspace_msg(name);
    }
    shell.msg("branch:new:Tall");
    for name in ["commentopen:1", "commenttext:8 mm now", "commentpost"] {
        shell.workspace_msg(name);
    }
    let line = "Answered on the branch Tall";
    assert!(shell.shows_text("8 mm now"));
    assert!(!shell.shows_text(line));

    shell.msg("branch:switch:Main");
    shell.settle();
    shell.workspace_msg("commentclose");
    assert!(shell.shows_text(line), "{:?}", shell.texts());
    assert!(!shell.shows_text("8 mm now"));
    shell.workspace_msg("commentopen:1");
    assert!(shell.shows_text("8 mm now"), "{:?}", shell.texts());
    // Only the comment here has its menu, though the user wrote both.
    let menus = |shell: &ShellHarness| shell.texts().iter().filter(|t| *t == "...").count();
    assert_eq!(menus(&shell), 1);
    // It asks what History asks before a switch, and the project waits for the answer.
    shell.click_text("Open branch");
    shell.settle();
    let effect = "All tabs in this project switch to the latest version of Tall.";
    assert!(shell.shows_text(effect), "{:?}", shell.texts());
    assert_eq!(shell.open_branch(), "Main");
    shell.click_text("Cancel");
    shell.settle();
    assert!(!shell.shows_text(effect), "{:?}", shell.texts());
    assert_eq!(shell.open_branch(), "Main");
    shell.click_text("Open branch");
    shell.settle();
    shell.click_text("Switch branch");
    shell.settle();
    assert_eq!(shell.open_branch(), "Tall");
    shell.workspace_msg("commentopen:1");
    assert!(shell.shows_text("8 mm now"), "{:?}", shell.texts());
    assert_eq!(menus(&shell), 2);

    // A merge brings the answer to Main and the line goes.
    shell.msg("branch:switch:Main");
    shell.msg("branch:merge:Tall");
    shell.settle();
    shell.workspace_msg("commentopen:1");
    assert!(shell.shows_text("8 mm now"), "{:?}", shell.texts());
    assert!(!shell.shows_text(line));
}

/// Answers of somebody new on a branch of their own show in the open card as they arrive, though
/// the open branch stays as it is.
#[test]
fn answers_of_others_on_their_branch_show_in_the_open_card_in_order() {
    let _serial = serial();
    let mut shell = shell();
    for name in [
        "comment",
        "commentwhole",
        "commenttext:Too thin",
        "commentpost",
        "commentopen:1",
    ] {
        shell.workspace_msg(name);
    }
    let reg = modules::registry();
    let view = shell.project_view().expect("a project is on screen");
    let document = view.documents().next().expect("it has a document").id;
    let comments = annotations::annotations(&view, document).expect("it has a comment");
    let thread = comments.threads().next().expect("it has a comment").1.id;
    let mut codex = shell.project().fork_replica(project::UserId::new());
    codex.set_user(codex.user(), Some("Codex".into()));
    let mut held = codex.log_len();
    codex
        .create_branch(project::BranchId::new(), "Thicker", &reg)
        .expect("the name is free");
    let mut answer = |shell: &mut ShellHarness, text: &str| {
        let comment = annotations::Comment::new(codex.user(), 1_766_500_000_000, text.into());
        let change = annotations::AnnotationsChange::Answer { thread, comment };
        annotations::write_change(&mut codex, &reg, document, change).expect("it is written");
        shell.entries_arrive(&codex.log()[held..]);
        held = codex.log_len();
        shell.settle();
    };
    answer(&mut shell, "8 mm now");
    answer(&mut shell, "It weighs 40 g");
    let written = shell.project().log_len();
    for name in ["commenttext:Thanks", "commentpost"] {
        shell.workspace_msg(name);
    }
    assert_eq!(shell.open_branch(), "Main");
    let texts = shell.texts();
    assert!(texts.iter().any(|text| text == "Codex"), "{texts:?}");
    let card = ["Too thin", "8 mm now", "It weighs 40 g", "Thanks"];
    let at = card.map(|text| texts.iter().rposition(|t| t == text));
    assert!(at.iter().all(Option::is_some), "{texts:?}");
    assert!(at.is_sorted(), "{at:?} {texts:?}");
    let lines = texts.iter().filter(|t| *t == "Open branch").count();
    assert_eq!(lines, 1, "one line names the branch of both: {texts:?}");
    let added = shell.project().log_len() - written;
    assert!(added <= 2, "only the answer is saved here, not {added}");
}
