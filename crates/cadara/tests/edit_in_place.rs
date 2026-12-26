//! Editing a placed part in place in its assembly (`docs/specs/edit-in-place.md`).
//!
//! The project in `tests/data/edit-in-place` was built with the debug driver by
//! `tests/data/edit-in-place/build.txt`: the Part `Untitled 1`, a plate of 80 x 50 mm with
//! two holes, extruded by its parameter `thickness` of 8 mm, and the Assembly `Untitled 2`
//! placing it twice: `Untitled 1` grounded, `Untitled 1 (2)` turned 90 degrees about Z,
//! overriding `thickness` with 4 mm and joined to the first by a revolute joint through a
//! hole of each.
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use assembly_module::AssemblyModule;
use cadara_lib::harness::ShellHarness;
use modeling_module::operation::pattern::{AxisRef, Pattern};
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;
use project::DataId;
use std::sync::{Mutex, MutexGuard, PoisonError};
use uuid::Uuid;

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The shell showing the Assembly of the pair, built and drawn.
fn assembly() -> ShellHarness {
    sized(1440.0, 900.0)
}

/// The shell showing the Assembly of the pair in a window of `width` by `height`.
fn sized(width: f32, height: f32) -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(width, height);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    shell
}

/// The ids of the pair: the Assembly, the Part and its two instances, the grounded one first.
struct Pair {
    assembly: DataId,
    part: DataId,
    first: Uuid,
    second: Uuid,
}

fn pair(shell: &ShellHarness) -> Pair {
    let view = shell.project_view().expect("a tab is on screen");
    let assembly = shell.tab_data().expect("a tab is on screen");
    let data = view
        .open_data_by_id::<AssemblyModule>(assembly)
        .expect("the tab shows the Assembly");
    let instances = data.persistent.instances();
    Pair {
        assembly,
        part: instances[0].source,
        first: instances[0].id,
        second: instances[1].id,
    }
}

/// Edits the turned instance in place: selects it, then clicks `Edit in place` on the
/// suggestion bar's One part row, behind `More` where the row is short.
fn enter(shell: &mut ShellHarness) {
    shell.workspace_msg("part:1");
    if !shell.shows_text("Edit in place") {
        shell.click_text("More");
    }
    shell.click_text("Edit in place");
    shell.settle();
}

/// The number of steps of `part` and whether it has an open draft.
fn steps_and_draft(shell: &ShellHarness, part: DataId) -> (usize, bool) {
    let view = shell.project_view().expect("a tab is on screen");
    let part = view
        .open_data_by_id::<ModelingModule>(part)
        .expect("the project holds the part");
    (
        part.persistent.steps().len(),
        part.session_data.draft.is_some(),
    )
}

/// Where the tab on screen draws the point `at` of its own coordinates.
fn on_screen(shell: &ShellHarness, at: [f64; 3]) -> iced::Point {
    shell
        .camera()
        .expect("the view has a camera")
        .world_to_screen(at, iced::Rectangle::new(iced::Point::ORIGIN, WINDOW))
        .expect("the point lies in front of the camera")
}

const WINDOW: iced::Size = iced::Size::new(1440.0, 900.0);

/// The center of the turned instance in the Assembly, from its bounds in `dump`, and of the
/// part in its own coordinates: 80 x 50 mm, 4 mm thick at this instance.
const SECOND_CENTER: [f64; 3] = [50.0, 20.0, 10.0];
const PART_CENTER: [f64; 3] = [0.0, 0.0, 2.0];

fn has(dump: &[String], text: &str) -> bool {
    dump.iter().any(|line| line.contains(text))
}

fn close(a: iced::Point, b: iced::Point) -> bool {
    (a.x - b.x).abs() < 0.5 && (a.y - b.y).abs() < 0.5
}

#[test]
fn the_one_part_row_edits_the_part_where_its_instance_sits() {
    let _serial = serial();
    let mut shell = assembly();
    let ids = pair(&shell);
    let seen = on_screen(&shell, SECOND_CENTER);
    enter(&mut shell);
    assert_eq!(shell.tab_kind(), Some("Part"));
    assert_eq!(shell.tab_data(), Some(ids.part));
    let in_place = shell.in_place().expect("the tab edits in place");
    assert_eq!(
        (in_place.host, in_place.instance),
        (ids.assembly, ids.second)
    );
    assert!(shell.shows_text("‹ Back to Untitled 2"));
    assert!(shell.shows_text("Untitled 1 (2) in Untitled 2"));
    // The camera stays: the part sits on screen where the instance sat.
    let shown = on_screen(&shell, PART_CENTER);
    assert!(close(seen, shown), "{seen:?} became {shown:?}");
    // Built with the override of the instance, 4 mm, not the part's own 8 mm.
    let height = shell.drawn_height().expect("the view has the part");
    assert!((height - 4.0).abs() < 0.05, "{height}");
}

#[test]
fn the_drawer_closes_when_another_view_comes_under_it() {
    let _serial = serial();
    for (width, height) in [(390.0, 844.0), (844.0, 390.0), (820.0, 1180.0)] {
        let mut shell = sized(width, height);
        let mut closes = |what: &str, change: &dyn Fn(&mut ShellHarness)| {
            shell.msg("drawer");
            assert!(shell.panels_shown());
            change(&mut shell);
            assert!(!shell.panels_shown(), "{what} at {width} x {height}");
        };
        // A phone on its side cuts the row off.
        if height > 400.0 {
            closes("editing in place", &|shell| {
                shell.right_click_text("Untitled 1 (2)");
                shell.click_text("Edit in place");
            });
            closes("going back", &|shell| {
                shell.click_text("‹ Back to Untitled 2")
            });
        }
        closes("opening another document", &|shell| shell.msg("opendoc:0"));
        closes("showing another tab", &|shell| shell.msg("tab:1"));
        closes("a new document", &|shell| shell.msg("newdoc"));
        closes("the Projects page", &|shell| shell.msg("home"));
    }
    let mut shell = assembly();
    enter(&mut shell);
    assert!(shell.panels_shown(), "a column stays beside the view");
}

#[test]
fn a_tap_beside_the_view_ends_what_a_mouse_lit_in_it() {
    let _serial = serial();
    let mut shell = assembly();
    let at = on_screen(&shell, SECOND_CENTER);
    shell.click_view(at);
    assert!(shell.view_lights());
    shell.tap_at(shell.text_bounds("Untitled 2").expect("the title").center());
    shell.settle();
    assert!(!shell.view_lights());
}

#[test]
fn the_debug_driver_edits_in_place_and_goes_back() {
    let _serial = serial();
    let mut shell = assembly();
    let ids = pair(&shell);
    shell.workspace_msg("partinplace:0");
    shell.settle();
    assert_eq!(shell.in_place().map(|p| p.instance), Some(ids.first));
    let height = shell.drawn_height().expect("the view has the part");
    assert!((height - 8.0).abs() < 0.05, "{height}");
    shell.msg("backtohost");
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    assert_eq!(shell.in_place(), None);
}

#[test]
fn back_returns_to_the_assembly_s_camera() {
    let _serial = serial();
    let mut shell = assembly();
    let before = format!("{:?}", shell.camera());
    enter(&mut shell);
    shell.driver_msg("view:top");
    shell.settle();
    shell.click_text("‹ Back to Untitled 2");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    assert_eq!(format!("{:?}", shell.camera()), before);
}

/// Two corners of the part and its center, which no other camera shows at the same places.
const PART_POINTS: [[f64; 3]; 3] = [[-40.0, -25.0, 0.0], [40.0, 25.0, 4.0], PART_CENTER];

/// Whether the tab on screen has the named view `name`.
fn lists_view(shell: &ShellHarness, name: &str) -> bool {
    has(&shell.dump(), &format!("debug dump view: {name} id="))
}

#[test]
fn named_views_in_place_are_the_part_s_and_back_shows_the_assembly_s() {
    let _serial = serial();
    let mut shell = assembly();
    shell.driver_msg("saveview");
    shell.driver_msg("renameview:View 1=Whole table");
    shell.lay_out();
    shell.settle();
    assert!(lists_view(&shell, "Whole table"));
    let before = format!("{:?}", shell.camera());

    enter(&mut shell);
    assert!(!lists_view(&shell, "Whole table"));
    shell.lay_out();
    shell.settle();
    let saved = PART_POINTS.map(|at| on_screen(&shell, at));
    shell.driver_msg("saveview");
    shell.driver_msg("renameview:View 1=Leg corner");
    assert!(lists_view(&shell, "Leg corner"));
    shell.driver_msg("view:top");
    shell.settle();
    assert!(!close(on_screen(&shell, PART_POINTS[0]), saved[0]));
    shell.driver_msg("recallview:Leg corner");
    shell.settle();
    let recalled = PART_POINTS.map(|at| on_screen(&shell, at));
    for (saved, recalled) in saved.into_iter().zip(recalled) {
        assert!(close(saved, recalled), "{saved:?} became {recalled:?}");
    }

    shell.msg("backtohost");
    shell.settle();
    assert_eq!(format!("{:?}", shell.camera()), before);
    assert!(lists_view(&shell, "Whole table"));
    assert!(!lists_view(&shell, "Leg corner"));

    // The part's own tab shows the view saved in place.
    shell.msg("opendoc:0");
    shell.settle();
    assert!(lists_view(&shell, "Leg corner"));
    assert!(!lists_view(&shell, "Whole table"));
}

#[test]
fn picks_land_in_the_part_s_coordinates_and_the_host_takes_none() {
    let _serial = serial();
    let mut shell = assembly();
    // The grounded plate's top face, which only the Assembly around the part draws.
    let host = on_screen(&shell, [-20.0, 0.0, 8.0]);
    enter(&mut shell);
    // The joint turns the instance over, so the face toward the camera is the part's bottom.
    shell.click_view(on_screen(&shell, [0.0, 0.0, 0.0]));
    let dump = shell.dump();
    assert!(has(&dump, "selected: Face TopoName"), "{dump:#?}");
    let anchor = dump
        .iter()
        .find_map(|line| line.split_once("anchor=[").map(|(_, rest)| rest))
        .and_then(|rest| rest.split(']').next())
        .expect("the face has its depth handle");
    let z: f64 = anchor.split(", ").nth(2).unwrap().parse().unwrap();
    assert!(z.abs() < 1e-3, "the handle sits at {anchor} of the part");

    shell.click_view(host);
    assert!(has(&shell.dump(), "selection=Some(\"Nothing selected\")"));
}

/// Opens a new Extrude of the part's face toward the camera 6 mm deep, picked at `at` of the
/// face, Esc first clearing what is selected.
fn extrude_face_at(shell: &mut ShellHarness, at: [f64; 3]) {
    shell.key("Escape");
    shell.click_view(on_screen(shell, at));
    shell.driver_msg("add:extrude");
    shell.driver_msg("value:6");
    shell.settle();
}

fn extrude_face(shell: &mut ShellHarness) {
    extrude_face_at(shell, [0.0, 0.0, 0.0]);
}

#[test]
fn cancel_puts_back_the_part_and_accept_writes_one_change_undo_takes_back() {
    let _serial = serial();
    let mut shell = assembly();
    let ids = pair(&shell);
    enter(&mut shell);
    extrude_face(&mut shell);
    assert_eq!(steps_and_draft(&shell, ids.part), (2, true));
    // The draft previews under the instance's override: 4 mm and 6 mm.
    let height = shell.drawn_height().expect("the view has the part");
    assert!((height - 10.0).abs() < 0.05, "{height}");

    shell.driver_msg("cancel");
    shell.settle();
    assert_eq!(steps_and_draft(&shell, ids.part), (2, false));
    let height = shell.drawn_height().expect("the view has the part");
    assert!((height - 4.0).abs() < 0.05, "{height}");

    // Away from the first pick, which a second click there would make a double click.
    extrude_face_at(&mut shell, [15.0, 5.0, 0.0]);
    assert_eq!(steps_and_draft(&shell, ids.part), (2, true));
    shell.driver_msg("accept");
    shell.settle();
    assert_eq!(steps_and_draft(&shell, ids.part), (3, false));
    assert!(shell.in_place().is_some());

    shell.driver_msg("undo");
    shell.settle();
    assert_eq!(steps_and_draft(&shell, ids.part), (2, false));
    assert!(shell.in_place().is_some(), "Undo is the part's, in place");
}

#[test]
fn removing_the_instance_ends_editing_in_place() {
    let _serial = serial();
    let mut shell = assembly();
    let ids = pair(&shell);
    enter(&mut shell);
    shell.change_assembly(
        ids.assembly,
        assembly_module::assembly::AssemblyTransaction::RemoveInstance(ids.second),
    );
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    assert_eq!(shell.in_place(), None);
    assert_eq!(
        shell.notice().as_deref(),
        Some("Untitled 1 (2) was removed, so editing in place ended.")
    );
}

#[test]
fn deleting_the_part_with_a_draft_says_so_and_ends_editing_in_place() {
    let _serial = serial();
    let mut shell = assembly();
    enter(&mut shell);
    extrude_face(&mut shell);
    shell.msg("tab:0");
    shell.msg("deldoc:0");
    let question = shell.delete_question().expect("the confirm is open");
    assert!(
        question.ends_with("Its unfinished edit goes too."),
        "{question}"
    );
    shell.msg("confirmdel");
    shell.settle();
    shell.msg("tab:1");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    assert_eq!(
        shell.notice().as_deref(),
        Some(
            "Untitled 1 was deleted, so editing in place ended. Its unfinished edit comes back if the deletion is undone."
        )
    );
}

#[test]
fn the_part_s_own_tab_shows_the_draft_made_in_place() {
    let _serial = serial();
    let mut shell = assembly();
    enter(&mut shell);
    extrude_face(&mut shell);
    shell.msg("tab:0");
    shell.msg("opendoc:0");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Part"));
    assert_eq!(shell.in_place(), None);
    assert!(has(&shell.dump(), "draft: Some((\"Extrude 2\""));
    // Its own tab builds with the part's own 8 mm.
    let height = shell.drawn_height().expect("the view has the part");
    assert!((height - 14.0).abs() < 0.05, "{height}");
}

#[test]
fn the_app_opens_the_assembly_again_outside_editing_in_place_with_the_draft_kept() {
    let _serial = serial();
    let mut shell = assembly();
    let ids = pair(&shell);
    enter(&mut shell);
    extrude_face(&mut shell);
    shell.quit();
    shell.restart();
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    assert_eq!(shell.in_place(), None);
    assert_eq!(steps_and_draft(&shell, ids.part), (2, true));
}

#[test]
fn a_hidden_instance_shows_while_edited_in_place() {
    let _serial = serial();
    let mut shell = assembly();
    let ids = pair(&shell);
    shell.workspace_msg("parthide:1");
    let hidden = format!("hidden={{{}}}", ids.second);
    assert!(has(&shell.dump(), &hidden), "{:#?}", shell.dump());
    shell.workspace_msg("partinplace:1");
    shell.settle();
    assert_eq!(shell.in_place().map(|p| p.instance), Some(ids.second));
    let height = shell.drawn_height().expect("the view has the part");
    assert!((height - 4.0).abs() < 0.05, "{height}");
    shell.msg("backtohost");
    assert!(has(&shell.dump(), &hidden), "{:#?}", shell.dump());
}

#[test]
fn an_open_draft_of_the_assembly_greys_edit_in_place() {
    let _serial = serial();
    let mut shell = assembly();
    shell.workspace_msg("insertsrc:0");
    shell.workspace_msg("partinplace:1");
    shell.settle();
    assert_eq!(shell.in_place(), None);
    assert_eq!(shell.tab_kind(), Some("Assembly"));
}

#[test]
fn esc_and_switching_tabs_keep_editing_in_place() {
    let _serial = serial();
    let mut shell = assembly();
    enter(&mut shell);
    shell.key("Escape");
    shell.key("Escape");
    assert!(shell.in_place().is_some());
    shell.msg("tab:0");
    shell.msg("tab:1");
    shell.settle();
    assert!(shell.in_place().is_some());
    assert!(shell.shows_text("‹ Back to Untitled 2"));
}

#[test]
fn a_phone_goes_back_with_the_floating_button() {
    let _serial = serial();
    let mut shell = sized(390.0, 844.0);
    shell.workspace_msg("partinplace:1");
    shell.settle();
    assert!(shell.in_place().is_some());
    shell.click_text("‹ Untitled 2");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
}

/// The points of the sketch being edited, as `dump` lists them.
fn sketch_points(shell: &ShellHarness) -> String {
    shell
        .dump()
        .into_iter()
        .find(|line| line.starts_with("debug dump points: "))
        .expect("a sketch is being edited")
}

#[test]
fn undo_and_redo_keep_their_place_on_a_phone() {
    let _serial = serial();
    for width in [390.0, 360.0] {
        let mut shell = sized(width, 844.0);
        let ids = pair(&shell);
        let redo = iced::Point::new(width - 34.0, 844.0 - 34.0);
        let undo = iced::Point::new(redo.x - 52.0, redo.y);
        // The outer pixels of Redo take the press too, so it has its whole size.
        let redo_edge = iced::Point::new(redo.x + 20.0, redo.y);
        enter(&mut shell);

        shell.driver_msg("edit:0");
        shell.settle_builds();
        assert!(shell.shows_text("Finish"));
        let before = sketch_points(&shell);
        shell.driver_msg("tool:circle");
        shell.click_view(iced::Point::new(60.0, 300.0));
        shell.click_view(iced::Point::new(90.0, 300.0));
        let drawn = sketch_points(&shell);
        assert_ne!(drawn, before);
        shell.click_at(undo);
        assert_eq!(sketch_points(&shell), before, "Undo at {width} px");
        shell.click_at(redo_edge);
        assert_eq!(sketch_points(&shell), drawn, "Redo at {width} px");

        shell.click_text("Finish");
        shell.settle();
        assert_eq!(steps_and_draft(&shell, ids.part), (2, false));
        let steps = |shell: &ShellHarness| {
            let view = shell.project_view().expect("a tab is on screen");
            let part = view.open_data_by_id::<ModelingModule>(ids.part);
            format!("{:?}", part.expect("the part is there").persistent.steps())
        };
        let finished = steps(&shell);
        shell.click_at(undo);
        assert_ne!(steps(&shell), finished, "Undo at {width} px");
        shell.click_at(redo_edge);
        assert_eq!(steps(&shell), finished, "Redo at {width} px");
        shell.settle();
        shell.click_text("‹ Untitled 2");
        shell.settle();
        assert_eq!(shell.tab_kind(), Some("Assembly"));
    }
}

#[test]
fn a_tablet_names_the_part_edited_in_place_beside_the_way_back() {
    let _serial = serial();
    let mut shell = sized(820.0, 1180.0);
    assert!(shell.shows_text("Untitled 2"));

    shell.workspace_msg("partinplace:1");
    shell.settle();

    assert!(shell.shows_text("Untitled 1"), "{:?}", shell.texts());
    assert!(!shell.shows_text("Untitled 2"));
    shell.click_text("\u{2039} Untitled 2");
    shell.settle();
    assert!(shell.shows_text("Untitled 2"));
}

#[test]
fn back_keeps_the_draft_and_editing_in_place_again_shows_it() {
    let _serial = serial();
    let mut shell = assembly();
    let ids = pair(&shell);
    enter(&mut shell);
    extrude_face(&mut shell);
    shell.msg("backtohost");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    assert_eq!(steps_and_draft(&shell, ids.part), (2, true));
    enter(&mut shell);
    assert!(has(&shell.dump(), "draft: Some((\"Extrude 2\""));
}

#[test]
fn a_draft_of_the_part_s_own_tab_shows_in_place_and_undoes_there() {
    let _serial = serial();
    let mut shell = assembly();
    let ids = pair(&shell);
    shell.msg("tab:0");
    shell.msg("opendoc:0");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Part"));
    // In its own tab the part is 8 mm thick, its top face toward the camera.
    extrude_face_at(&mut shell, [0.0, 0.0, 8.0]);
    assert_eq!(steps_and_draft(&shell, ids.part), (2, true));

    shell.msg("tab:1");
    shell.settle();
    enter(&mut shell);
    assert!(has(&shell.dump(), "draft: Some((\"Extrude 2\""));
    shell.driver_msg("accept");
    shell.settle();
    assert_eq!(steps_and_draft(&shell, ids.part), (3, false));

    shell.msg("tab:2");
    shell.settle();
    assert_eq!(shell.in_place(), None);
    shell.driver_msg("undo");
    shell.settle();
    assert_eq!(steps_and_draft(&shell, ids.part), (2, false));
}

/// The text the open dialog's Depth field shows, from `dump`.
fn depth_text(shell: &ShellHarness) -> Option<String> {
    shell.dump().iter().find_map(|line| {
        let numbers = line.split_once("debug dump numbers: ")?.1;
        let depth = numbers.split_once("Depth=\"")?.1;
        Some(depth.split('"').next()?.to_string())
    })
}

#[test]
fn a_value_typed_in_the_other_view_of_the_draft_shows_on_coming_back() {
    let _serial = serial();
    let mut shell = assembly();
    enter(&mut shell);
    extrude_face(&mut shell);
    assert_eq!(depth_text(&shell).as_deref(), Some("6"));

    shell.msg("tab:0");
    shell.msg("opendoc:0");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Part"));
    assert_eq!(depth_text(&shell).as_deref(), Some("6"));
    shell.driver_msg("value:15");
    shell.settle();

    shell.msg("tab:1");
    shell.settle();
    assert!(shell.in_place().is_some());
    assert_eq!(
        depth_text(&shell).as_deref(),
        Some("15"),
        "the field in place shows what the part's own tab typed"
    );
    shell.driver_msg("value:9");
    shell.settle();

    shell.msg("tab:2");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Part"));
    assert_eq!(
        depth_text(&shell).as_deref(),
        Some("9"),
        "the part's own tab shows what was typed in place"
    );
    shell.driver_msg("accept");
    shell.settle();
    // Its own tab builds with the part's own 8 mm and the accepted 9 mm.
    let height = shell.drawn_height().expect("the view has the part");
    assert!((height - 17.0).abs() < 0.05, "{height}");
}

#[test]
fn an_instance_its_override_keeps_from_building_opens_in_place_with_the_failing_step() {
    let _serial = serial();
    let mut shell = assembly();
    shell.workspace_msg("partparams:1");
    shell.workspace_msg("override:thickness=0");
    shell.driver_msg("accept");
    shell.settle();
    enter(&mut shell);
    assert!(shell.in_place().is_some(), "Edit in place opens the part");
    let dump = shell.dump();
    assert!(
        dump.iter()
            .any(|line| line.contains("debug dump step: ") && line.contains("Extrude 1 error: ")),
        "the Design tree shows why the instance fails: {dump:#?}"
    );
}

#[test]
fn the_parameters_panel_names_the_value_at_each_instance() {
    let _serial = serial();
    let mut shell = assembly();
    enter(&mut shell);
    assert!(shell.shows_text("Untitled 1 (2) (this one) uses 4 mm"));
    assert!(shell.shows_text("Untitled 1: 8 mm"));
}

/// The cameras the part and the Assembly keep in their user data.
fn saved_views(
    shell: &ShellHarness,
    ids: &Pair,
) -> (
    Option<modeling_module::persistent_user_data::SavedView>,
    Option<modeling_module::persistent_user_data::SavedView>,
) {
    let view = shell.project_view().expect("a tab is on screen");
    let part = view
        .open_data_by_id::<ModelingModule>(ids.part)
        .expect("the project holds the part");
    let assembly = view
        .open_data_by_id::<AssemblyModule>(ids.assembly)
        .expect("the project holds the Assembly");
    (part.persistent_user.view, assembly.persistent_user.view)
}

#[test]
fn the_camera_moved_in_place_is_saved_as_neither_the_part_s_nor_the_assembly_s() {
    let _serial = serial();
    let mut shell = assembly();
    let ids = pair(&shell);
    let before = saved_views(&shell, &ids);
    enter(&mut shell);
    shell.driver_msg("view:top");
    shell.settle();
    shell.msg("backtohost");
    shell.settle();
    assert_eq!(saved_views(&shell, &ids), before, "after Back");
    shell.quit();
    shell.restart();
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle();
    assert_eq!(saved_views(&shell, &ids), before, "after quitting");
}

/// Middle of an edge of the part's face toward the camera, and a point on its line past the plate.
const LONG_EDGE: [f64; 3] = [15.0, -25.0, 0.0];
const PAST_THE_LONG_EDGE: [f64; 3] = [44.0, -25.0, 0.0];

#[test]
fn a_datum_axis_made_in_place_lies_on_the_part_and_picks_there() {
    let _serial = serial();
    let mut shell = assembly();
    let ids = pair(&shell);
    enter(&mut shell);
    shell.driver_msg("add:datum");
    shell.driver_msg("dtype:axis");
    shell.click_view(on_screen(&shell, LONG_EDGE));
    shell.driver_msg("accept");
    shell.settle();
    assert_eq!(steps_and_draft(&shell, ids.part), (3, false));
    let view = shell.project_view().expect("a tab is on screen");
    let part = view
        .open_data_by_id::<ModelingModule>(ids.part)
        .expect("the project holds the part");
    let axes = part.persistent.build().datum_axes.clone();
    let [(step, line)] = axes.as_slice() else {
        panic!("expected one datum axis, got {axes:?}");
    };
    let (origin, direction): ([f64; 3], [f64; 3]) = (line.origin.into(), line.direction.into());
    assert!((origin[1] + 25.0).abs() < 1e-6 && origin[2].abs() < 1e-6);
    assert!((direction[0].abs() - 1.0).abs() < 1e-6, "{direction:?}");

    shell.driver_msg("add:pattern");
    shell.driver_msg("ptype:circular");
    shell.driver_msg("field:axis");
    shell.click_view(on_screen(&shell, PAST_THE_LONG_EDGE));
    let view = shell.project_view().expect("a tab is on screen");
    let part = view
        .open_data_by_id::<ModelingModule>(ids.part)
        .expect("the project holds the part");
    let draft = part.session_data.draft.as_ref().expect("a dialog is open");
    let ModelingOperation::Pattern(Pattern::Circular { axis, .. }) = &draft.item.operation else {
        panic!("expected a circular pattern, got {draft:?}");
    };
    assert_eq!(axis.reference, AxisRef::DatumAxis(*step));
}
