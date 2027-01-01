//! The guided lessons, played with real clicks, taps and keys (`docs/specs/lessons.md`).
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

#[path = "common/player.rs"]
mod player;

use cadara_lib::harness::ShellHarness;
use iced::Point;
use player::{at_step, serial, Player, DESKTOP, PHONE};

#[test]
fn the_card_leads_through_the_lesson_with_the_mouse() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(7);
    assert_eq!(player.shell.lesson(), at_step(7));
    assert!(player.shell.saved_lessons().done.contains_key("key-tag"));
    player.press_text("Done");
    assert_eq!(player.shell.lesson(), "none");
    assert!(player.shell.saved_lessons().open.is_empty());
}

#[test]
fn the_card_leads_through_the_lesson_with_taps_on_a_phone() {
    let _serial = serial();
    let mut player = Player::started(PHONE);
    player.plays(7);
    assert_eq!(player.shell.lesson(), at_step(7));
}

#[test]
fn show_me_rings_the_controls_of_each_step_in_turn() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.shows_nothing();
    player.start_sketch();
    player.shows("Rect");
    let empty = player.shell.sketch_point(10.0, 25.0);
    player.press(empty);
    assert_eq!(player.shell.lesson_ring(), None, "a press ends the ring");
    player.outline();
    player.shows("Circle");
    player.hole();
    player.shows("Finish and extrude");
    player.solid();
    player.shows_nothing();
    player.look_around();
    player.shows("View");
    player.shows("Fillet");
    player.shows("View");
    player.press_text("View");
    player.press_text("Home view");
    player.shows("Fillet");
    player.round();
    player.shows("Sketch 1");
    player.open_sketch();
    player.press_text("60 mm");
    player.shell.page_type("80");
    player.enter();
    let finish = player.ring();
    player.press(finish.center());
    assert_eq!(player.shell.lesson(), at_step(7));
}

#[test]
fn show_me_rings_the_button_of_the_menu_with_a_tool_that_left_the_row() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(5);
    player.shell.resize(600.0, 900.0);
    player.shell.settle_page();
    let text = player.shell.lesson_text().expect("a card shows");
    assert!(text.contains("[Fillet]"), "{text}");
    assert_eq!(player.shell.text_bounds("Fillet"), None, "it left the row");
    player.shows("View");
    let ring = player.ring();
    player.press(ring.center());
    player.shell.settle_page();
    assert!(player.shell.text_bounds("Fillet").is_some(), "{ring:?}");
    player.shell.key("Escape");
    player.shell.resize(DESKTOP.0, DESKTOP.1);
    player.shell.settle_page();
    player.shows("View");
    player.shows("Fillet");
    player.shell.driver_msg("lesson:skip");
    player.shell.settle_page();
    assert_eq!(
        player.shell.lesson_ring(),
        None,
        "the next step has no ring"
    );
}

#[test]
fn show_me_points_at_the_row_of_a_selected_step_and_not_at_the_bar() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut player = Player::started(size);
        player.plays(6);
        if player.touch {
            player.shell.msg("drawer");
            player.shell.settle_page();
        }
        player.press_text("Sketch 1");
        if player.touch {
            player.shell.msg("drawer");
            player.shell.msg("lesson:unfold");
            player.shell.settle_page();
            assert!(player.shell.text_bounds("Sketch 1").is_some());
            player.shows_nothing();
        } else {
            let texts = player.shell.texts();
            let named = texts.iter().filter(|text| *text == "Sketch 1").count();
            assert_eq!(named, 2, "the bar names the selection: {texts:?}");
            player.shows("Sketch 1");
        }
    }
}

#[test]
fn show_me_takes_a_tool_before_a_name_the_user_gave() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut player = Player::started(size);
        player.plays(2);
        player.skip();
        player.solid();
        for _ in 0..3 {
            player.skip();
        }
        let text = player.shell.lesson_text().expect("a card shows");
        assert!(text.contains("[Hole]"), "{size:?}: {text}");
        player.shell.msg("lesson:unfold");
        player.shell.settle_page();
        let tool = player.ring();
        player.rename_document("Hole");
        for message in ["partrename:0", "renametext:Hole", "renamecommit"] {
            player.shell.driver_msg(message);
        }
        player.shell.settle_page();
        for _ in 0..2 {
            player.shell.msg("lesson:unfold");
            player.shell.settle_page();
            assert_eq!(player.ring(), tool, "{size:?}");
        }
    }
}

#[test]
fn the_name_on_a_tab_is_no_control() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.shell.msg("drawer");
    player.rename_document("Sketch on it");
    let texts = player.shell.texts();
    assert!(texts.iter().any(|text| text == "Sketch on it"), "{texts:?}");
    player.shows_nothing();
}

#[test]
fn a_lesson_begun_anew_shows_no_control_of_the_last_one() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(1);
    player.shows("Rect");
    player.shell.driver_msg("finish");
    player.shell.settle_page();
    player.shows("Sketch 1");
    player.shell.msg("home");
    player.shell.settle_page();
    player.shell.msg("deldoc:0");
    player.shell.msg("confirmdel");
    player.shell.msg("lesson:open");
    player.shell.settle_page();
    assert_eq!(player.shell.lesson(), at_step(0));
    player.shows_nothing();
}

#[test]
fn another_way_to_the_same_result_ticks_the_same_steps() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    let shell = &mut player.shell;
    shell.driver_msg("add:sketch");
    shell.driver_msg("plane:xy");
    shell.settle_page();
    shell.driver_msg("tool:polygon");
    shell.page_click(shell.sketch_point(0.0, 0.0));
    shell.page_click(shell.sketch_point(20.0, 0.0));
    assert_eq!(shell.lesson(), at_step(2));
    shell.driver_msg("finish");
    shell.driver_msg("add:extrude");
    shell.settle_page();
    shell.driver_msg("accept");
    shell.settle_page();
    let missed = "done start-sketch outline solid";
    assert_eq!(shell.lesson(), format!("key-tag at look-around, {missed}"));
    shell.driver_msg("add:hole");
    shell.settle_page();
    let top = shell.drawn_height().expect("the solid is drawn");
    shell.page_click(shell.world_point([0.0, 0.0, top]));
    shell.driver_msg("accept");
    shell.settle_page();
    shell.driver_msg("add:chamfer");
    shell.settle_page();
    shell.page_click(shell.world_point([20.0, 0.0, top / 2.0]));
    shell.driver_msg("accept");
    shell.settle_page();
    let missed = "done start-sketch outline hole solid round";
    assert_eq!(shell.lesson(), format!("key-tag at look-around, {missed}"));
    shell.driver_msg("view:front");
    shell.settle_page();
    assert_eq!(shell.lesson(), at_step(6));
}

#[test]
fn undoing_the_solid_brings_its_step_back() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(5);
    player.shell.command_key("z");
    player.shell.settle_page();
    let shown = player.shell.lesson();
    assert_eq!(
        shown,
        "key-tag at solid, done start-sketch outline hole look-around"
    );
    player.shell.driver_msg("redo");
    player.shell.settle_page();
    assert_eq!(player.shell.lesson(), at_step(5));
}

#[test]
fn undo_and_redo_of_the_solid_do_not_change_the_width() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(6);
    for _ in 0..2 {
        player.shell.driver_msg("undo");
        player.shell.settle_page();
    }
    assert_eq!(
        player.shell.lesson(),
        "key-tag at solid, done start-sketch outline hole look-around"
    );
    for _ in 0..2 {
        player.shell.driver_msg("redo");
        player.shell.settle_page();
    }
    assert_eq!(player.shell.lesson(), at_step(6));
}

#[test]
fn a_solid_made_again_from_a_larger_sketch_does_not_change_the_width() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    let shell = &mut player.shell;
    let rect = |shell: &mut ShellHarness, x: f64, y: f64| {
        shell.settle_page();
        shell.driver_msg("tool:rect");
        shell.page_click(shell.sketch_point(-x, -y));
        shell.page_click(shell.sketch_point(x, y));
        shell.driver_msg("finish");
        shell.driver_msg("add:extrude");
        shell.settle_page();
        shell.driver_msg("accept");
        shell.settle_page();
    };
    shell.driver_msg("add:sketch");
    shell.driver_msg("plane:xy");
    rect(shell, 10.0, 5.0);
    assert!(shell.lesson().starts_with("key-tag at look-around"));
    shell.driver_msg("undo");
    shell.settle_page();
    assert!(shell.lesson().starts_with("key-tag at hole"));
    shell.driver_msg("edit:0");
    rect(shell, 30.0, 20.0);
    let shown = shell.lesson();
    assert!(shown.starts_with("key-tag at look-around"), "{shown}");
    assert!(!shown.contains("resize"), "{shown}");
}

#[test]
fn a_corner_rounded_in_the_sketch_counts_once_the_part_is_solid() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(2);
    let shell = &mut player.shell;
    for name in [
        "sfillet:fillet",
        "sfcorner:0",
        "sfvalue:radius=4",
        "sfaccept",
    ] {
        shell.driver_msg(name);
    }
    shell.settle_page();
    assert_eq!(shell.lesson(), at_step(2));
    player.hole();
    player.solid();
    let done = "done start-sketch outline hole solid round";
    assert_eq!(
        player.shell.lesson(),
        format!("key-tag at look-around, {done}")
    );
    player.look_around();
    assert_eq!(player.shell.lesson(), at_step(6));
}

#[test]
fn an_outline_without_numbers_is_widened_by_a_drag() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut player = Player::started(size);
        player.start_sketch();
        player.outline_without_numbers();
        player.hole();
        player.solid();
        player.look_around();
        player.round();
        let text = player.shell.lesson_text().expect("a card shows");
        assert!(text.contains("Drag a side"), "{size:?}: {text}");
        player.open_sketch();
        let text = player.shell.lesson_text().expect("a card shows");
        assert!(text.starts_with("Drag a side"), "{size:?}: {text}");
        let side = player.shell.sketch_point(30.0, -4.0);
        let out = player.shell.sketch_point(40.0, -4.0);
        player.drag(side, out);
        player.press_named("Finish");
        assert_eq!(player.shell.lesson(), at_step(7), "{size:?}");
    }
}

#[test]
fn a_solid_without_its_hole_is_drilled() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut player = Player::started(size);
        player.plays(2);
        player.skip();
        player.solid();
        for _ in 0..3 {
            player.skip();
        }
        let again = "key-tag at hole again, done start-sketch outline solid";
        assert_eq!(player.shell.lesson(), again, "{size:?}");
        player.follows(|player| {
            if player.touch {
                player.press_named("More");
            }
            player.press_named("Hole");
            let spot = player.shell.world_point([22.0, 0.0, 4.0]);
            player.press(spot);
            // The number in the view, as the row of the dialog lies below what the sheet shows.
            player.value("5", "6");
            player.accept();
        });
        let done = "done start-sketch outline hole solid";
        let shown = player.shell.lesson();
        assert_eq!(
            shown,
            format!("key-tag at look-around again, {done}"),
            "{size:?}"
        );
    }
}

#[test]
fn a_finished_sketch_is_extruded_from_the_model() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut player = Player::started(size);
        player.plays(3);
        player.press_text("Finish");
        player.follows(|player| {
            let inside = player.shell.world_point([0.0; 3]);
            player.press(inside);
            player.press_named("Extrude");
            player.value("Depth", "4");
            player.accept();
        });
        assert_eq!(player.shell.lesson(), at_step(4), "{size:?}");
    }
}

#[test]
fn the_lines_above_the_text_name_what_is_on_screen() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut player = Player::started(size);
        player.plays(2);
        player.press_text("Finish");
        let text = player.shell.lesson_text().expect("a card shows");
        assert!(text.contains("[Sketch 1]"), "{size:?}: {text}");
        let small = "The button at the bottom left opens the Design list.";
        assert_eq!(text.contains(small), player.touch, "{size:?}: {text}");
        if !player.touch {
            let top = "The button at the top left opens the Design list.";
            assert!(!text.contains(top), "{text}");
            player.shell.msg("drawer");
            player.shell.settle_page();
            let text = player.shell.lesson_text().expect("a card shows");
            assert!(text.contains(top), "{text}");
            player.shell.msg("drawer");
            player.shell.settle_page();
        }
        player.open_sketch();
        assert_eq!(player.shell.lesson(), at_step(2), "{size:?}");
        player.hole();
        player.solid();
        player.look_around();
        player.open_sketch();
        let text = player.shell.lesson_text().expect("a card shows");
        assert!(text.contains("[Finish] first"), "{size:?}: {text}");
        player.press_named("Finish");
    }
}

#[test]
fn the_end_names_the_ways_to_a_file_and_to_a_printer() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        for tool in ["Export", "3D print"] {
            let mut player = Player::started(size);
            player.plays(7);
            if player.touch {
                player.shell.msg("drawer");
                player.shell.settle_page();
                player.press_text("Untitled 1");
            }
            player.press_named(tool);
        }
    }
}

/// Every text below `value`.
fn texts_in(value: &serde_json::Value) -> Vec<&str> {
    match value {
        serde_json::Value::String(text) => vec![text],
        serde_json::Value::Object(of) => of.values().flat_map(texts_in).collect(),
        _ => vec![],
    }
}

#[test]
fn the_end_of_a_part_starts_with_what_needs_no_printer() {
    let lessons = include_str!("../assets/lessons/en.json");
    let lessons: serde_json::Value = serde_json::from_str(lessons).expect("the lessons are JSON");
    let lessons = lessons["lessons"].as_object().expect("lessons by name");
    let ends = lessons.values().flat_map(|lesson| texts_in(&lesson["end"]));
    let ends: Vec<_> = ends.filter(|end| end.contains("[3D print]")).collect();
    assert_eq!(
        ends.len(),
        16,
        "four parts, by mouse and finger, large and small"
    );
    for end in ends {
        let export = end.find("[Export]").expect("Export suits everybody");
        let printer = end.find("If you have a 3D printer, [3D print]");
        assert!(printer.is_some_and(|printer| export < printer), "{end}");
    }
}

#[test]
fn history_shows_no_lesson_and_ticks_nothing() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(4);
    let saved = player.shell.saved_lessons();
    let shell = &mut player.shell;
    shell.msg("history");
    shell.settle_page();
    assert_eq!(shell.lesson(), "none");
    shell.msg("historyprev");
    shell.driver_msg("view:back");
    shell.settle_page();
    assert_eq!(shell.lesson(), "none");
    assert!(shell.lesson_card().is_none());
    shell.msg("present");
    shell.settle_page();
    assert_eq!(shell.lesson(), at_step(4));
    assert_eq!(shell.saved_lessons(), saved);
}

#[test]
fn history_shows_no_offer() {
    let _serial = serial();
    let mut player = Player::new(DESKTOP);
    assert_eq!(player.shell.lesson(), "offer");
    player.shell.msg("history");
    player.shell.settle_page();
    assert_eq!(player.shell.lesson(), "none");
    player.shell.msg("present");
    player.shell.settle_page();
    assert_eq!(player.shell.lesson(), "offer");
}

#[test]
fn a_skipped_step_comes_up_once_more_and_the_lesson_still_ends() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(2);
    player.press_text("Skip");
    assert_eq!(
        player.shell.lesson(),
        "key-tag at solid, done start-sketch outline"
    );
    player.solid();
    player.look_around();
    player.press_text("Skip");
    player.press_text("Skip");
    let again = "again, done start-sketch outline solid look-around";
    for step in ["hole", "round", "resize"] {
        assert_eq!(player.shell.lesson(), format!("key-tag at {step} {again}"));
        player.press_text("Skip");
    }
    assert!(player.shell.lesson().starts_with("key-tag at its end"));
}

#[test]
fn the_lesson_goes_on_where_it_was_after_a_restart() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(5);
    player.shell.quit();
    player.shell.restart();
    let shell = &mut player.shell;
    shell.resize(DESKTOP.0, DESKTOP.1);
    let mine = shell.project_index(&shell.saved_lessons().open[0].path);
    shell.msg(&format!("openproject:{mine}"));
    shell.msg("opendoc:0");
    shell.settle_page();
    assert_eq!(shell.lesson(), at_step(5));
}

#[test]
fn the_lesson_follows_its_renamed_project_and_goes_with_its_document() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(1);
    let shell = &mut player.shell;
    shell.driver_msg("finish");
    shell.settle_page();
    shell.msg("home");
    let mine = shell.project_index(&shell.saved_lessons().open[0].path);
    shell.msg(&format!("renameproject:{mine}"));
    shell.msg("draft:Tags");
    shell.msg("submitdraft");
    let saved = shell.saved_lessons();
    assert!(
        saved.open[0].path.ends_with("Tags"),
        "the lesson lies in {}",
        saved.open[0].path
    );
    shell.msg("deldoc:0");
    shell.msg("confirmdel");
    assert!(shell.saved_lessons().open.is_empty());
}

#[test]
fn a_closed_card_comes_back_with_show_lesson() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.shell.msg("lesson:hide");
    assert_eq!(player.shell.lesson(), "hidden");
    assert!(player.shell.lesson_card().is_none());
    player.shell.msg("lesson:show");
    player.shell.settle_page();
    assert_eq!(player.shell.lesson(), at_step(0));
}

#[test]
fn a_library_from_before_the_lessons_is_offered_none() {
    let _serial = serial();
    // One start made only the example, the other has a project of its own without a sketch.
    for own in [false, true] {
        let mut shell = ShellHarness::new();
        if own {
            shell.msg("newproject:Personal");
            shell.msg("newdoc");
            shell.quit();
        }
        let path = shell.projects_dir().join(".library/state.json");
        let text = std::fs::read_to_string(&path).expect("the library state reads");
        let mut state: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
        let state_keys = state.as_object_mut().expect("the state is an object");
        state_keys.remove("lessons");
        std::fs::write(&path, state.to_string()).expect("the library state is writable");
        shell.launch();
        shell.resize(DESKTOP.0, DESKTOP.1);
        assert!(!shell.saved_lessons().offer);
        shell.msg("newproject:Personal");
        shell.msg("newdoc");
        shell.settle_page();
        assert_eq!(shell.lesson(), "none");
        assert!(shell.lesson_card().is_none());
        assert!(!shell.saved_lessons().offer);
    }
}

#[test]
fn an_offer_nobody_answered_is_there_on_the_next_launch() {
    let _serial = serial();
    let mut shell = ShellHarness::first_launch();
    shell.launch();
    shell.resize(DESKTOP.0, DESKTOP.1);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.settle_page();
    assert_eq!(shell.lesson(), "offer");
}

#[test]
fn tab_reaches_the_lessons_where_they_stand() {
    let _serial = serial();
    let order = |mut shell: ShellHarness| {
        shell.resize(DESKTOP.0, DESKTOP.1);
        let mut names = Vec::new();
        for _ in 0..12 {
            shell.ui_key("Tab");
            names.extend(shell.ui_ring());
        }
        let at = |name: &str| names.iter().position(|shown| shown.contains(name));
        (
            at("Key tag").expect("a lesson"),
            at("Examples").expect("a project"),
        )
    };
    let (lessons, projects) = order(ShellHarness::first_launch());
    assert!(lessons < projects, "offered, the lessons stand on top");
    let (lessons, projects) = order(ShellHarness::new());
    assert!(lessons > projects, "later they stand at the end");
}

#[test]
fn only_a_sketch_of_ones_own_in_the_example_ends_the_offer() {
    let _serial = serial();
    let mut shell = ShellHarness::first_launch();
    shell.resize(DESKTOP.0, DESKTOP.1);
    let example = shell.project_index("Examples");
    shell.msg(&format!("openproject:{example}"));
    shell.msg("opendoc:0");
    shell.settle_page();
    shell.driver_msg("edit:0");
    shell.settle_page();
    assert!(shell.text_bounds("Rect").is_some(), "a sketch is open");
    shell.driver_msg("cancel");
    shell.settle_page();
    assert!(
        shell.saved_lessons().offer,
        "looking at a sketch is not drawing one"
    );
    shell.msg("home");
    shell.msg("newdoc");
    shell.settle_page();
    assert_eq!(shell.lesson(), "offer");
    shell.driver_msg("add:sketch");
    shell.driver_msg("plane:xy");
    shell.settle_page();
    shell.driver_msg("tool:rect");
    shell.page_click(shell.sketch_point(0.0, 0.0));
    shell.page_click(shell.sketch_point(20.0, 10.0));
    shell.driver_msg("finish");
    shell.settle_page();
    assert!(!shell.saved_lessons().offer);
}

#[test]
fn a_declined_offer_never_comes_back() {
    let _serial = serial();
    let mut player = Player::new(DESKTOP);
    player.press_text("No thanks");
    assert_eq!(player.shell.lesson(), "none");
    player.shell.msg("newdoc");
    player.shell.settle_page();
    assert_eq!(player.shell.lesson(), "none");
    assert!(!player.shell.saved_lessons().offer);
}

#[test]
fn finishing_a_sketch_without_the_lesson_ends_the_offer() {
    let _serial = serial();
    let mut player = Player::new(DESKTOP);
    let shell = &mut player.shell;
    shell.driver_msg("add:sketch");
    shell.driver_msg("plane:xy");
    shell.settle_page();
    assert_eq!(shell.lesson(), "none");
    assert!(shell.saved_lessons().offer);
    shell.driver_msg("tool:rect");
    shell.page_click(shell.sketch_point(0.0, 0.0));
    shell.page_click(shell.sketch_point(20.0, 10.0));
    shell.driver_msg("finish");
    shell.settle_page();
    assert!(!shell.saved_lessons().offer);
    shell.msg("newdoc");
    shell.settle_page();
    assert_eq!(shell.lesson(), "none");
}

#[test]
fn somebody_who_has_a_sketch_gets_no_offer() {
    let _serial = serial();
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(DESKTOP.0, DESKTOP.1);
    shell.msg("lesson:offer");
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.settle_page();
    assert_eq!(shell.lesson(), "none");
    assert!(!shell.saved_lessons().offer);
}

#[test]
fn the_card_keeps_clear_of_the_dialog_the_bar_and_the_sheet() {
    let _serial = serial();
    for size in [
        DESKTOP,
        (900.0, 700.0),
        (768.0, 1024.0),
        (1024.0, 768.0),
        PHONE,
    ] {
        let mut player = Player::started(size);
        player.shell.driver_msg("add:sketch");
        player.shell.driver_msg("plane:xy");
        player.shell.settle_page();
        player.shell.msg("lesson:unfold");
        player.shell.driver_msg("tool:rect");
        player.shell.settle_page();
        player.clear(size, "in the sketch");
        player
            .shell
            .page_click(player.shell.sketch_point(-10.0, -5.0));
        player
            .shell
            .page_click(player.shell.sketch_point(10.0, 5.0));
        player.shell.driver_msg("finish");
        player.shell.driver_msg("add:extrude");
        player.shell.settle_page();
        player.shell.msg("lesson:unfold");
        player.shell.settle_page();
        player.clear(size, "beside the Extrude dialog");
        player.shell.driver_msg("accept");
        player.shell.settle_page();
        player.shell.msg("lesson:unfold");
        player.shell.settle_page();
        player.clear(size, "over the part");
        player.shell.driver_msg("edit:0");
        player.shell.settle_page();
        player.shell.msg("lesson:unfold");
        player.shell.settle_page();
        player.clear(size, "in the sketch opened again");
    }
}

/// A phone upright and on its side, and a small one on its side.
const PHONES: [(f32, f32); 3] = [PHONE, (844.0, 390.0), (667.0, 375.0)];

/// A large phone held sideways, which gets the layout with a toolbar.
const LOW: (f32, f32) = (932.0, 430.0);

const PICK_PLANE: &str = "Pick a plane or a flat face in the view.";

#[test]
fn the_prompt_of_a_sketch_shows_beside_the_card_on_a_phone() {
    let _serial = serial();
    for size in PHONES {
        let mut player = Player::started(size);
        player.shell.driver_msg("add:sketch");
        player.shell.settle_page();
        for form in ["fold", "unfold"] {
            player.shell.msg(&format!("lesson:{form}"));
            player.shell.settle_page();
            assert!(player.shell.shows_text(PICK_PLANE), "{form} at {size:?}");
            player.clear(size, form);
        }
        let below_prompt = player.shell.lesson_card().expect("the card shows").y;
        player.shell.driver_msg("plane:xy");
        player.shell.settle_page();
        assert!(!player.shell.shows_text(PICK_PLANE));
        player.shell.msg("lesson:unfold");
        player.shell.settle_page();
        let card = player.shell.lesson_card().expect("the card shows");
        assert!(
            card.y < below_prompt,
            "the card moves up once the plane is picked"
        );
    }
}

#[test]
fn the_card_keeps_off_the_suggestion_bar_of_a_low_window() {
    let _serial = serial();
    for size in [LOW, (900.0, 500.0), (1280.0, 520.0)] {
        let mut player = Player::started(size);
        player.clear(size, "at the start");
        for message in ["add:sketch", "plane:xy"] {
            player.shell.driver_msg(message);
            player.shell.settle_page();
            for form in ["fold", "unfold"] {
                player.shell.msg(&format!("lesson:{form}"));
                player.shell.settle_page();
                player.clear(size, message);
            }
        }
    }
}

#[test]
fn the_card_ends_above_a_notice() {
    let _serial = serial();
    for size in PHONES.into_iter().chain([LOW]) {
        let mut player = Player::started(size);
        player.shell.driver_msg("add:sketch");
        player.shell.settle_page();
        player.shell.msg("lesson:unfold");
        player.shell.show_notice(LONG_NOTICE);
        player.shell.settle_page();
        assert!(player.shell.shows_text(LONG_NOTICE), "{size:?}");
        player.clear(size, "over a notice");
    }
}

/// As long as the longest notices of the app.
const LONG_NOTICE: &str = "The file could not be read as a STEP file, so nothing was \
                           imported. Check that it opens in the app that wrote it.";

/// Where the value box of the open step lies, as the driver's `dump` says.
fn value_box(shell: &ShellHarness) -> iced::Rectangle {
    let lines = shell.dump();
    let at = lines
        .iter()
        .find_map(|line| line.strip_prefix("debug dump value box: at=("))
        .and_then(|rest| rest.split_once(')'))
        .unwrap_or_else(|| panic!("no value box in {lines:#?}"))
        .0;
    let (x, y) = at.split_once(", ").expect("two numbers");
    let center = Point::new(x.parse().expect("a number"), y.parse().expect("a number"));
    // Narrower and lower than any value box.
    iced::Rectangle::new(center - iced::Vector::new(40.0, 12.0), (80.0, 24.0).into())
}

/// Drags the view with the middle button.
fn pan(shell: &mut ShellHarness, from: Point, by: iced::Vector) {
    use iced::mouse::{Button::Middle, Event as Mouse};
    for event in [
        Mouse::CursorMoved { position: from },
        Mouse::ButtonPressed(Middle),
        Mouse::CursorMoved {
            position: from + by * 0.5,
        },
        Mouse::CursorMoved {
            position: from + by,
        },
        Mouse::ButtonReleased(Middle),
    ] {
        shell.page_event(&iced::Event::Mouse(event));
    }
    shell.settle_page();
}

#[test]
fn the_value_box_of_a_handle_keeps_clear_of_the_card() {
    let _serial = serial();
    for size in PHONES {
        let mut player = Player::started(size);
        player.shell.driver_msg("add:sketch");
        player.shell.driver_msg("plane:xy");
        player.shell.settle_page();
        // The open card would take the first corner.
        player.shell.msg("lesson:fold");
        player.shell.settle_page();
        player.outline();
        player.press_text("Finish and extrude");
        let shell = &mut player.shell;
        shell.settle_page();
        let mut hidden = 0;
        // Moves the arrow through the card, up and to the left.
        for _ in 0..16 {
            shell.msg("lesson:hide");
            shell.settle_page();
            let free = value_box(shell);
            shell.msg("lesson:show");
            shell.msg("lesson:unfold");
            shell.settle_page();
            let card = shell.lesson_card().expect("the card shows");
            hidden += usize::from(card.intersects(&free));
            let shown = value_box(shell);
            assert!(
                !card.intersects(&shown),
                "at {size:?} the card at {card:?} covers the value box at {shown:?}"
            );
            let from = Point::new(size.0 * 0.7, size.1 * 0.4);
            pan(shell, from, iced::Vector::new(-size.0 / 40.0, -10.0));
        }
        assert!(hidden > 0, "at {size:?} the box never came near the card");
    }
}

#[test]
fn a_part_is_framed_beside_the_card() {
    let _serial = serial();
    for size in [DESKTOP, (900.0, 700.0), (768.0, 1024.0)] {
        let mut player = Player::started(size);
        let shell = &mut player.shell;
        shell.driver_msg("add:sketch");
        shell.driver_msg("plane:xy");
        shell.driver_msg("tool:rect");
        shell.settle_page();
        shell.page_click(shell.sketch_point(-30.0, -30.0));
        shell.page_click(shell.sketch_point(30.0, 30.0));
        shell.driver_msg("finish");
        shell.driver_msg("add:extrude");
        shell.driver_msg("accept");
        shell.settle_page();
        shell.driver_msg("fit");
        shell.settle_page();
        let card = shell.lesson_card().expect("the card shows");
        for step in 0..=20 {
            let along = 3.0f64.mul_add(f64::from(step), -30.0);
            for side in [-30.0, 30.0] {
                for at in [[along, side, 0.0], [side, along, 0.0]] {
                    let shown = shell.world_point(at);
                    assert!(
                        !card.contains(shown),
                        "at {size:?} the card at {card:?} covers the part at {shown:?}"
                    );
                }
            }
        }
    }
}

impl Player {
    /// Makes a plate of these sizes around the origin, 4 mm thick, through the Extrude dialog.
    fn make_plate(&mut self, [width, height]: [f64; 2]) {
        let shell = &mut self.shell;
        shell.driver_msg("add:sketch");
        shell.driver_msg("plane:xy");
        shell.driver_msg("tool:rect");
        shell.settle_page();
        for side in [-0.5, 0.5] {
            shell.click_view(shell.sketch_point(side * width, side * height));
        }
        shell.driver_msg("finish");
        shell.driver_msg("add:extrude");
        shell.driver_msg("value:4");
        shell.settle_page();
        shell.driver_msg("accept");
        shell.settle_page();
        let text = shell.lesson_text().expect("a card shows");
        assert!(!text.contains("[Cancel]"), "the dialog closed: {text}");
        let made = shell.drawn_height().expect("the plate is made");
        assert!((made - 4.0).abs() < 1e-3, "it is {made} mm thick");
    }

    /// Asserts that the card covers nothing the user may need, `when`.
    fn clear(&mut self, size: (f32, f32), when: &str) {
        let card =
            (self.shell.lesson_card()).unwrap_or_else(|| panic!("no card {when} at {size:?}"));
        for (name, bounds) in self.shell.texts_beside_card() {
            assert!(
                card.intersection(&bounds).is_none(),
                "{when} at {size:?} the card at {card:?} covers `{name}` at {bounds:?}"
            );
        }
        let window = iced::Rectangle::with_size(iced::Size::new(size.0, size.1));
        let shown = card.intersection(&window).unwrap_or_default();
        assert!(
            (shown.area() - card.area()).abs() < 1.0,
            "{when} the card at {card:?} leaves the window of {size:?}"
        );
    }
}

/// A new user on the Projects page, in a window that shows all of it.
fn on_the_projects_page() -> ShellHarness {
    let mut shell = ShellHarness::first_launch();
    shell.resize(1280.0, 1400.0);
    shell.settle_page();
    shell
}

/// Clicks the text `label` of the Projects page.
fn click(shell: &mut ShellHarness, label: &str) {
    let at = shell
        .text_bounds(label)
        .unwrap_or_else(|| panic!("no `{label}` in {:?}", shell.texts()));
    shell.page_click(at.center());
}

fn top(shell: &ShellHarness, label: &str) -> f32 {
    shell.text_bounds(label).expect("the heading shows").y
}

/// The projects lessons lie in, newest lesson first.
fn lesson_projects(shell: &ShellHarness) -> Vec<String> {
    let open = shell.saved_lessons().open;
    open.into_iter().map(|lesson| lesson.path).collect()
}

#[test]
fn start_in_the_learning_center_puts_every_lesson_part_in_one_project() {
    let _serial = serial();
    let mut shell = on_the_projects_page();
    assert!(top(&shell, "Learning Center") < top(&shell, "Recent projects"));
    click(&mut shell, "Start");
    assert_eq!(shell.lesson(), at_step(0));
    assert!(!shell.saved_lessons().offer);
    shell.msg("lesson:done");
    shell.msg("home");
    shell.settle_page();
    assert!(top(&shell, "Learning Center") > top(&shell, "Collections"));
    click(&mut shell, "Start");
    assert_eq!(shell.lesson(), at_step(0));
    assert_eq!(lesson_projects(&shell), ["Lessons"]);
    shell.msg("home");
    shell.msg(&format!("openproject:{}", shell.project_index("Lessons")));
    shell.settle_page();
    let texts = shell.texts();
    for name in ["Key tag", "Key tag 2"] {
        assert!(texts.iter().any(|text| text == name), "{name} in {texts:?}");
    }
}

#[test]
fn continue_opens_the_part_the_lesson_was_left_in() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(1);
    let shell = &mut player.shell;
    shell.driver_msg("finish");
    shell.msg("lesson:hide");
    shell.msg("newdoc");
    shell.settle_page();
    assert_eq!(shell.lesson(), "none");
    shell.quit();
    shell.restart();
    shell.resize(1280.0, 1400.0);
    shell.settle_page();
    click(shell, "Continue at 2/7");
    assert_eq!(shell.lesson(), at_step(1));
    assert!(shell.lesson_card().is_some());
    assert_eq!(lesson_projects(shell).len(), 1);
}

#[test]
fn continue_opens_the_part_also_while_its_project_is_still_to_be_read() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(1);
    let shell = &mut player.shell;
    shell.driver_msg("finish");
    shell.quit();
    shell.restart();
    let project = lesson_projects(shell).remove(0);
    let at = shell.project_index(&project);
    let documents = shell.listed_cards()[at].1;
    let card = storage::layout::card_cache_path(&shell.projects_dir().join(&project));
    std::fs::remove_file(card).unwrap();
    shell.restart_unread_by_frame();
    shell.resize(1280.0, 1400.0);
    let at = shell.project_index(&project);
    let (_, shown, waits) = shell.listed_cards()[at].clone();
    assert_eq!((shown, waits), (0, true));

    click(shell, "Continue at 2/7");

    assert_eq!(shell.lesson(), at_step(1));
    let (_, now, waits) = shell.listed_cards()[shell.project_index(&project)].clone();
    assert_eq!((now, waits), (documents, false), "no second part was made");
    assert_eq!(lesson_projects(shell).len(), 1);
}

#[test]
fn a_finished_lesson_starts_again_in_a_new_part() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(7);
    let shell = &mut player.shell;
    shell.resize(1280.0, 1400.0);
    shell.msg("home");
    shell.msg("nav:0");
    shell.settle_page();
    assert!(shell.text_bounds("Finished").is_some());
    click(shell, "Start again");
    assert_eq!(shell.lesson(), at_step(0));
    assert_eq!(lesson_projects(shell).len(), 2);
    player.plays(1);
    let shell = &mut player.shell;
    shell.msg("home");
    shell.msg("nav:0");
    shell.settle_page();
    assert!(shell.text_bounds("Continue at 2/7").is_some());
    assert!(shell.text_bounds("Finished").is_none());
    assert!(shell.saved_lessons().done.contains_key("key-tag"));
}

#[test]
fn the_project_of_the_lessons_is_followed_and_made_again_once_deleted() {
    let _serial = serial();
    let mut shell = on_the_projects_page();
    shell.msg("lesson:open");
    shell.msg("lesson:done");
    shell.msg("home");
    shell.msg(&format!("renameproject:{}", shell.project_index("Lessons")));
    shell.msg("draft:Tags");
    shell.msg("submitdraft");
    shell.msg("lesson:open");
    assert_eq!(lesson_projects(&shell), ["Tags"]);

    shell.msg("home");
    shell.msg(&format!("delproject:{}", shell.project_index("Tags")));
    shell.msg("confirmdelproject");
    assert_eq!(shell.saved_lessons().project, None);
    shell.msg("newproject:Personal");
    shell.msg("home");
    let mine = shell.project_index("New project");
    shell.msg(&format!("renameproject:{mine}"));
    shell.msg("draft:Lessons");
    shell.msg("submitdraft");
    shell.msg("lesson:open");
    shell.settle_page();
    assert_eq!(shell.lesson(), at_step(0));
    assert_eq!(lesson_projects(&shell), ["Lessons (2)"]);
}

#[test]
fn a_selection_that_hides_the_named_control_is_cleared_first() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut player = Player::started(size);
        let asks = |player: &Player| {
            let text = player.shell.lesson_text().expect("a card shows");
            text.contains("an empty spot of the view first")
        };
        let select_the_axis = |player: &mut Player| {
            // Clear of the dimensions of the outline.
            let axis = player.shell.sketch_point(0.0, 8.0);
            player.press(axis);
            let offered = player.shell.deselected_actions();
            assert!(
                offered.contains(&"Finish".to_owned()),
                "{size:?}: {offered:?}"
            );
        };
        let press_an_empty_spot = |player: &mut Player| {
            let empty = player.shell.sketch_point(-10.0, 25.0);
            player.press(empty);
            assert_eq!(player.shell.deselected_actions(), [""; 0], "{size:?}");
        };
        player.start_sketch();
        select_the_axis(&mut player);
        assert!(!asks(&player), "{size:?}: the bar never offers Rect");
        press_an_empty_spot(&mut player);
        player.outline();
        player.hole();
        select_the_axis(&mut player);
        assert_eq!(player.shell.text_bounds("Finish and extrude"), None);
        assert!(asks(&player), "{size:?}");
        press_an_empty_spot(&mut player);
        assert!(!asks(&player), "{size:?}");
        player.solid();
        player.look_around();
        player.round();
        player.open_sketch();
        select_the_axis(&mut player);
        assert!(!asks(&player), "{size:?}: the page still shows Finish");
    }
}

#[test]
fn a_selected_plane_hides_only_what_the_bar_offers_without_it() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    assert_eq!(player.shell.deselected_actions(), [""; 0]);
    let crossing = player.shell.world_point([0.0; 3]);
    player.press(crossing + iced::Vector::new(0.0, 25.0));
    assert_eq!(player.shell.deselected_actions(), ["Sketch", "Import"]);
}

/// The part of the lesson's plate, `width` by `height` mm around the origin, is clear of the card.
fn assert_part_beside_card(player: &Player, [width, height]: [f64; 2], when: &str) {
    let card = player.shell.lesson_card().expect("the card shows");
    for step in 0..=20 {
        let along = f64::from(step) / 20.0 - 0.5;
        for side in [-0.5, 0.5] {
            for [x, y] in [[along, side], [side, along]] {
                for z in [0.0, 4.0] {
                    let shown = player.shell.world_point([x * width, y * height, z]);
                    assert!(
                        !card.contains(shown),
                        "{when} the card at {card:?} covers the part at {shown:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_card_of_a_phone_opens_beside_the_part_once_a_sheet_closed() {
    let _serial = serial();
    for size in [PHONE, (360.0, 640.0), (844.0, 390.0)] {
        for [width, height] in [[60.0, 30.0], [30.0, 60.0], [80.0, 80.0]] {
            let mut player = Player::started(size);
            player.make_plate([width, height]);
            player.shell.msg("lesson:fold");
            player.shell.settle_page();
            let before = player.shell.camera().expect("a part is open");
            player.shell.msg("lesson:unfold");
            player.shell.settle_page();

            let when = format!("at {size:?} after a {width} x {height} mm plate");
            assert_part_beside_card(&player, [width, height], &when);
            let after = player.shell.camera().expect("a part is open");
            assert_eq!(before, after, "opening the card moves nothing");

            player.shell.driver_msg("fit");
            player.shell.settle_page();
            assert_part_beside_card(&player, [width, height], &format!("{when} and Fit"));
        }
    }
}

#[test]
fn the_card_stays_in_sight_over_the_open_drawer_of_a_phone() {
    let _serial = serial();
    for size in [PHONE, (360.0, 640.0), (844.0, 390.0)] {
        let mut player = Player::started(size);
        player.make_plate([60.0, 30.0]);
        player.shell.msg("lesson:fold");
        player.shell.settle_page();
        let step = player.shell.lesson_text().expect("a card shows");
        player.shell.msg("drawer");
        player.shell.settle_page();
        assert!(player.shell.panels_shown(), "the drawer is open");
        let card = player.shell.lesson_card().expect("the card shows");
        let window = iced::Rectangle::with_size(iced::Size::new(size.0, size.1));
        assert!(card.is_within(&window), "{card:?} is in sight at {size:?}");
        let row = player.shell.text_bounds("Sketch 1").expect("a row");
        assert!(card.intersection(&row).is_none(), "{card:?} {row:?}");
        assert!(player.shell.text_bounds("Skip").is_some(), "it is open");
        let within = player.shell.lesson_text().expect("a card shows");
        assert!(
            step.ends_with(&within),
            "{within} is the step's text of {step}"
        );

        player.shell.page_tap(row.center());
        player.shell.settle_page();
        assert!(player.shell.lesson_card().is_some(), "a tap keeps it");
        player.shell.msg("drawer");
        player.shell.settle_page();
        let folded = player.shell.lesson_card().expect("the line shows");
        assert!(folded.height < 60.0, "it is as it was before: {folded:?}");
    }
}

#[test]
fn the_card_is_reached_with_f6_and_hidden_with_esc() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    let shell = &mut player.shell;
    let mut seen = Vec::new();
    while shell.ui_ring().as_deref() != Some("Close") {
        assert!(seen.len() < 12, "F6 never reaches the card: {seen:?}");
        shell.ui_key("F6");
        seen.push(shell.ui_ring());
    }
    shell.ui_key("End");
    assert_eq!(shell.ui_ring().as_deref(), Some("Skip"));
    shell.ui_key("Escape");
    assert_eq!(shell.lesson(), "hidden");
}
