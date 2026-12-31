//! Exploded views driven through the Assembly workspace: the Explode dialog, the eyes, and that
//! nothing reads a part's place while it shows apart and stores it (`docs/specs/assembly.md`).
//!
//! The project of `edit_in_place.rs`: a grounded plate of 80 x 50 x 8 mm and a turned one held
//! on it by a revolute joint, here with a third plate inserted beside them, which is free.
#![cfg(debug_driver)]

use assembly_module::assembly::{Assembly, AssemblyTransaction, Instance};
use assembly_module::explosion::{Along, ExplodeStep, Exploded, Explosion, Extent};
use assembly_module::session::AssemblySession;
use assembly_module::AssemblyModule;
use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use iced::Point;
use modeling_module::expression::{Expression, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Delete, ModelingTransaction};
use modeling_module::section_view::SectionPlane;
use modeling_module::ModelingModule;
use modeling_workspace::viewport::state::PickMode;
use modeling_workspace::viewport::value_handle::HandleTarget;
use project::DataId;
use uuid::Uuid;

const PLACED: &str = "Shown together again to place parts.";

/// The three plates, built and drawn.
fn plates() -> WorkspaceHarness {
    let folder =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place/Pair");
    let registry = modules::registry();
    let log = std::fs::read(folder.join("project.log")).expect("the fixture holds a project");
    let project = storage::files::deserialize_project(&log, &registry).expect("the project loads");
    let view = project.create_view(&registry).expect("the project replays");
    let data = view
        .documents()
        .map(|document| document.primary())
        .find(|data| view.open_data_by_id::<AssemblyModule>(*data).is_some())
        .expect("the project holds an Assembly");
    let mut assembly = WorkspaceHarness::load(&folder, data);
    assembly.msg("insertsrc:0");
    assembly.msg("accept");
    assembly.msg("escape");
    assembly.take_notices();
    assert_eq!(ids(&assembly).len(), 3);
    assembly
}

fn stored(assembly: &WorkspaceHarness) -> Assembly {
    let view = assembly.view();
    let data = view
        .open_data_by_id::<AssemblyModule>(assembly.data())
        .expect("the assembly is open");
    data.persistent.clone()
}

fn session(assembly: &WorkspaceHarness) -> AssemblySession {
    let view = assembly.view();
    let data = view
        .open_data_by_id::<AssemblyModule>(assembly.data())
        .expect("the assembly is open");
    data.session_data.clone()
}

fn ids(assembly: &WorkspaceHarness) -> Vec<Uuid> {
    stored(assembly).instances().iter().map(|i| i.id).collect()
}

fn placed(assembly: &WorkspaceHarness, part: usize) -> Instance {
    stored(assembly).instances()[part].clone()
}

/// The exploded view of the open dialog.
fn drafted(assembly: &WorkspaceHarness) -> Explosion {
    let session = session(assembly);
    let draft = session.draft.as_ref().expect("the dialog is open");
    draft
        .draft
        .item
        .explosion()
        .expect("the dialog explodes")
        .clone()
}

/// What the open dialog's steps move and how far.
fn steps(assembly: &WorkspaceHarness) -> Vec<(Vec<Uuid>, f64)> {
    let steps = drafted(assembly).steps;
    steps
        .into_iter()
        .map(|step| (step.instances.into_iter().collect(), step.distance))
        .collect()
}

/// Where the view draws each part.
fn shown(assembly: &WorkspaceHarness) -> Vec<[f64; 3]> {
    let state = assembly.view_state();
    let model = state.view.model.as_ref().expect("the view drew a model");
    model
        .0
        .occurrences
        .iter()
        .map(|o| o.placement.translation.vector.into())
        .collect()
}

/// `shown` with `part` moved by `by`.
fn moved(mut shown: Vec<[f64; 3]>, part: usize, by: [f64; 3]) -> Vec<[f64; 3]> {
    for (at, by) in shown[part].iter_mut().zip(by) {
        *at += by;
    }
    shown
}

fn assert_shown(assembly: &WorkspaceHarness, expected: &[[f64; 3]]) {
    let shown = shown(assembly);
    let near = shown.len() == expected.len()
        && shown
            .iter()
            .flatten()
            .zip(expected.iter().flatten())
            .all(|(a, b)| (a - b).abs() < 1e-9);
    assert!(near, "shown at {shown:?}, expected {expected:?}");
}

/// The plates with the exploded view `Exploded 1` moving the free one 40 mm up and the turned
/// one 25 mm along X, shown apart.
fn apart() -> WorkspaceHarness {
    let mut assembly = plates();
    assembly.msg("part:2");
    assembly.msg("explode");
    assembly.msg("along:z");
    assembly.msg("value:distance=40");
    assembly.msg("nextstep");
    assembly.msg("part:1");
    assembly.msg("along:x");
    assembly.msg("value:distance=25");
    assembly.msg("accept");
    assembly.take_notices();
    assembly
}

/// Where a press takes the arrow `line` of the open dialog, and a point `px` farther along it.
fn arrow(assembly: &WorkspaceHarness, line: u8, px: f32) -> (Point, Point) {
    let state = assembly.view_state();
    let target = HandleTarget::Explode(line);
    let arrow = state
        .inbox
        .arrows
        .iter()
        .find(|arrow| arrow.target == target)
        .unwrap_or_else(|| panic!("no arrow {line} in {:?}", state.inbox.arrows));
    let dumped = assembly
        .dump()
        .into_iter()
        .find(|l| l.starts_with(&format!("debug dump explode arrow: {target:?} ")))
        .expect("the dump lists the arrow");
    let grab: Vec<f32> = dumped
        .split("grab=Some((")
        .nth(1)
        .expect("the arrow shows")
        .trim_end_matches("))")
        .split(", ")
        .map(|n| n.parse().expect("a number"))
        .collect();
    let on_screen = |value: f64| {
        let at = arrow.at(value);
        assembly.on_screen([at.x.into(), at.y.into(), at.z.into()])
    };
    let along = on_screen(arrow.value + 5.0) - on_screen(arrow.value);
    let grab = Point::new(grab[0], grab[1]);
    (grab, grab + along * (px / along.x.hypot(along.y)))
}

#[test]
fn the_dialog_starts_with_the_selected_parts_and_accepts_as_one_undo_step() {
    let mut assembly = plates();
    let parts = ids(&assembly);
    let together = shown(&assembly);
    let mark = assembly.project().history_mark();
    assembly.msg("part:2");

    assembly.msg("explode");
    assert_eq!(steps(&assembly), [(vec![parts[2]], 0.0)]);
    assert_eq!(
        drafted(&assembly).steps[0].along,
        Along::of_assembly([0.0, 0.0, 1.0])
    );
    assembly.msg("value:distance=40");
    assert_shown(&assembly, &moved(together.clone(), 2, [0.0, 0.0, 40.0]));
    assert_eq!(
        assembly.project().history_mark(),
        mark,
        "nothing is stored before Accept"
    );
    assembly.msg("accept");

    let explosions = stored(&assembly).explosions().to_vec();
    assert_eq!(explosions.len(), 1);
    assert_eq!(explosions[0].name, "Exploded 1");
    assert_shown(&assembly, &moved(together.clone(), 2, [0.0, 0.0, 40.0]));
    assert_eq!(
        assembly.undo_notice(false).as_deref(),
        Some("Undid Exploded 1")
    );
    assert!(stored(&assembly).explosions().is_empty());
    assert_shown(&assembly, &together);
    assert_eq!(
        assembly.take_notices(),
        Vec::<String>::new(),
        "an own Undo says nothing about a deleted view"
    );
}

#[test]
fn cancel_shows_what_showed_before() {
    let mut assembly = apart();
    let before = (session(&assembly).exploded, shown(&assembly));
    assembly.msg("part:0");
    assembly.msg("explode");
    assembly.msg("value:distance=30");
    assert_ne!(shown(&assembly), before.1);

    assembly.msg("cancel");

    assert_eq!((session(&assembly).exploded, shown(&assembly)), before);
    assert_eq!(assembly.view_state().inbox.pick_mode, PickMode::Normal);
    assert!(assembly.view_state().inbox.arrows.is_empty());

    assembly.msg("undo");
    assert_eq!(drafted(&assembly).steps[0].distance, 30.0);
    assert_eq!(
        session(&assembly).exploded.map(|e| e.explosion),
        Some(drafted(&assembly).id),
        "Undo after Cancel shows the dialog's view again"
    );

    assembly.msg("cancel");
    assert_eq!(
        (session(&assembly).exploded, shown(&assembly)),
        before,
        "a second Cancel shows what showed before the first"
    );
}

#[test]
fn accept_and_an_eye_bring_parts_moved_out_of_the_view_back_into_it() {
    let mut assembly = plates();
    assembly.msg("part:2");
    assembly.msg("explode");
    assembly.msg("value:distance=600");
    let lifted = |assembly: &WorkspaceHarness| assembly.on_screen(shown(assembly)[2]).y;
    assert!(lifted(&assembly) < 0.0, "a typed distance moves no camera");

    assembly.msg("accept");
    assembly.wait(1000);

    assert!(lifted(&assembly) > 0.0, "{}", lifted(&assembly));

    let camera = assembly.view_state().view.camera.clone();
    assembly.msg("puttogether");
    assembly.wait(1000);
    assembly.msg("explosioneye:0");
    assembly.wait(1000);
    assert_eq!(
        assembly.view_state().view.camera,
        camera,
        "every part shows already"
    );
}

#[test]
fn a_joined_part_leaves_along_its_joint_and_turns_with_it() {
    let mut assembly = plates();
    let parts = ids(&assembly);
    let together = shown(&assembly);
    assembly.msg("part:1");
    assembly.msg("explode");

    let along = drafted(&assembly).steps[0].along;
    assert_eq!(along.of, Some(parts[1]));
    assembly.msg("value:distance=10");
    let by = shown(&assembly)[1][2] - together[1][2];
    assert!((by - 10.0).abs() < 1e-9, "the upper plate leaves up, {by}");
    assembly.msg("flip");
    let by = shown(&assembly)[1][2] - together[1][2];
    assert!((by + 10.0).abs() < 1e-9, "Flip turns it, {by}");
}

#[test]
fn clicks_in_the_view_and_on_rows_take_parts_and_drop_them_again() {
    let mut assembly = plates();
    let parts = ids(&assembly);
    assembly.msg("explode");
    assert_eq!(steps(&assembly), [(vec![], 0.0)]);
    let middle = shown(&assembly)[2];
    let on_plate = [middle[0] + 10.0, middle[1] + 10.0, middle[2] + 8.0];

    assembly.click_world(on_plate);
    assert_eq!(steps(&assembly)[0].0, [parts[2]]);
    assembly.msg("part:0");
    assert_eq!(steps(&assembly)[0].0.len(), 2);
    assert_eq!(assembly.view_state().view.selected_parts.len(), 2);

    assembly.wait(1000);
    assembly.click_world(on_plate);
    assert_eq!(steps(&assembly)[0].0, [parts[0]]);
    assembly.msg("undo");
    assert_eq!(
        steps(&assembly)[0].0.len(),
        2,
        "each click is one undo step"
    );
}

#[test]
fn pulling_an_arrow_gives_direction_and_distance_and_another_one_starts_a_step() {
    let mut assembly = plates();
    let parts = ids(&assembly);
    assembly.msg("part:2");
    assembly.msg("explode");

    let (from, to) = arrow(&assembly, 2, 60.0);
    assembly.ui_press(from);
    assembly.ui_move(to);
    assembly.ui_release();
    let up = steps(&assembly);
    assert_eq!(up.len(), 1);
    assert!(up[0].1 > 1.0, "{up:?}");

    let (from, to) = arrow(&assembly, 0, 60.0);
    assembly.ui_press(from);
    assembly.ui_move(to);
    assembly.ui_release();
    let both = steps(&assembly);
    assert_eq!(both.len(), 2, "{both:?}");
    assert_eq!(both[0], up[0]);
    assert_eq!(both[1].0, [parts[2]]);
    assert!(both[1].1 > 1.0, "{both:?}");
    assert_eq!(
        drafted(&assembly).steps[1].along,
        Along::of_assembly([1.0, 0.0, 0.0])
    );

    assembly.msg("undo");
    assert_eq!(steps(&assembly), up, "one pull is one undo step");
}

#[test]
fn esc_during_a_pull_puts_the_steps_back() {
    let mut assembly = plates();
    assembly.msg("part:2");
    assembly.msg("explode");
    assembly.msg("value:distance=15");
    let before = drafted(&assembly);

    let (from, to) = arrow(&assembly, 0, 60.0);
    assembly.ui_press(from);
    assembly.ui_move(to);
    assert_eq!(steps(&assembly).len(), 2);
    assembly.ui_key("Escape");

    assert_eq!(drafted(&assembly), before);
    assembly.ui_release();
    assert_eq!(drafted(&assembly), before);
    assert_eq!(
        session(&assembly).exploded.map(|e| e.extent),
        Some(Extent::UpTo(before.steps[0].id))
    );
}

#[test]
fn the_open_step_shows_the_steps_up_to_it() {
    let mut assembly = apart();
    let all = shown(&assembly);
    assembly.msg("explode:0");
    assert_shown(&assembly, &all);

    assembly.msg("step:0");
    assert_shown(&assembly, &moved(all.clone(), 1, [-25.0, 0.0, 0.0]));

    assembly.msg("stepdown:0");
    assert_eq!(steps(&assembly)[0].1, 25.0, "the 25 mm step comes first");
    assert_shown(&assembly, &all);
    assembly.msg("stepdelete:0");
    assert_shown(&assembly, &moved(all, 1, [-25.0, 0.0, 0.0]));
    assert_eq!(steps(&assembly).len(), 1);
}

#[test]
fn accept_waits_for_parts_and_a_distance_and_drops_empty_steps() {
    let mut assembly = plates();
    let blocked = |assembly: &WorkspaceHarness| {
        assembly
            .dump()
            .into_iter()
            .find(|line| line.starts_with("debug dump accept:"))
            .expect("the dialog is open")
    };
    assembly.msg("explode");
    assert!(blocked(&assembly).contains("Click the parts to move."));
    assembly.msg("part:2");
    assert!(blocked(&assembly).contains("Pull an arrow or type a distance."));
    assembly.msg("nextstep");
    assert_eq!(
        steps(&assembly).len(),
        1,
        "a step that moves nothing holds the next"
    );
    assembly.msg("value:distance=-5");
    assert!(blocked(&assembly).contains("None"));
    assembly.msg("nextstep");
    assert_eq!(steps(&assembly).len(), 2);

    assembly.msg("accept");

    let stored = stored(&assembly);
    assert_eq!(stored.explosions()[0].steps.len(), 1);
    assert_eq!(stored.explosions()[0].steps[0].distance, -5.0);
}

#[test]
fn suggested_steps_fill_an_empty_dialog_and_one_undo_takes_them_back() {
    let mut assembly = plates();
    let ids = ids(&assembly);
    let together = shown(&assembly);
    assembly.msg("explode");
    assembly.msg("suggeststeps");
    let suggested = steps(&assembly);
    let mut moved: Vec<Uuid> = suggested
        .iter()
        .flat_map(|(parts, _)| parts.clone())
        .collect();
    moved.sort();
    let mut expected = ids[1..].to_vec();
    expected.sort();
    assert_eq!(moved, expected, "the grounded plate stays");
    assert!(suggested.iter().all(|(_, distance)| *distance > 0.0));
    // The whole view shows, the last step open.
    let apart = shown(&assembly);
    assert_eq!(apart[0], together[0]);
    assert!((1..3).all(|part| apart[part] != together[part]));
    // Steps with parts are not replaced.
    assembly.msg("suggeststeps");
    assert_eq!(steps(&assembly), suggested);

    assembly.msg("undo");
    assert_eq!(steps(&assembly), [(Vec::new(), 0.0)]);
    assembly.msg("suggeststeps");
    assembly.msg("accept");
    assert_eq!(stored(&assembly).explosions().len(), 1);
    assert_shown(&assembly, &apart);
}

#[test]
fn an_even_step_spreads_its_parts() {
    let mut assembly = plates();
    let together = shown(&assembly);
    assembly.msg("part:1");
    assembly.msg("explode");
    assembly.msg("part:2");
    assembly.msg("along:x");
    assembly.msg("value:distance=30");
    let alike = moved(
        moved(together.clone(), 1, [30.0, 0.0, 0.0]),
        2,
        [30.0, 0.0, 0.0],
    );
    assert_shown(&assembly, &alike);
    assembly.msg("evenly");
    // The free plate was inserted beside the others, so it lies farther along X.
    assert_eq!(steps(&assembly).len(), 1);
    assert!(drafted(&assembly).steps[0].evenly);
    assert_shown(&assembly, &moved(alike.clone(), 2, [30.0, 0.0, 0.0]));
    assembly.msg("evenly");
    assert_shown(&assembly, &alike);
}

#[test]
fn a_direction_picked_on_a_part_follows_the_part() {
    let mut assembly = plates();
    let parts = ids(&assembly);
    assembly.msg("part:2");
    assembly.msg("explode");
    assembly.msg("along");
    assert_eq!(assembly.view_state().inbox.pick_mode, PickMode::Axis);
    assert!(assembly.view_state().inbox.arrows.is_empty());
    let at = shown(&assembly)[2];

    assembly.click_world([at[0] + 10.0, at[1] + 10.0, at[2] + 8.0]);

    let along = drafted(&assembly).steps[0].along;
    assert_eq!(along.of, Some(parts[2]));
    assert!((along.direction[2] - 1.0).abs() < 1e-9, "{along:?}");
    assert_eq!(assembly.view_state().inbox.pick_mode, PickMode::Parts);
    assembly.msg("along");
    assembly.ui_key("Escape");
    assert_eq!(assembly.view_state().inbox.pick_mode, PickMode::Parts);
    assert!(
        session(&assembly).draft.is_some(),
        "Esc leaves the pick first"
    );
}

#[test]
fn one_eye_opens_at_a_time_and_stores_nothing() {
    let mut assembly = apart();
    let first = shown(&assembly);
    assembly.msg("explosioncopy:0");
    assembly.msg("explode:1");
    assembly.msg("step:0");
    assembly.msg("value:distance=90");
    assembly.msg("accept");
    let explosions = stored(&assembly).explosions().to_vec();
    assert_eq!(explosions[1].name, "Exploded 2");
    let entries = assembly.project().log_len();

    assembly.msg("explosioneye:0");
    assert_eq!(
        session(&assembly).exploded,
        Some(Exploded {
            explosion: explosions[0].id,
            extent: Extent::APART
        })
    );
    assert_shown(&assembly, &first);
    assembly.msg("explosioneye:0");
    assert_eq!(session(&assembly).exploded, None);
    assert_eq!(
        assembly.project().log_len(),
        entries,
        "eyes add nothing to the log"
    );
}

/// How far the shown exploded view is apart, `None` while the parts show together or its dialog is open.
fn amount(assembly: &WorkspaceHarness) -> Option<u16> {
    session(assembly).exploded?.extent.amount()
}

fn playing(assembly: &WorkspaceHarness) -> bool {
    let lines = assembly.dump();
    let slide = lines.iter().find(|l| l.starts_with("debug dump slide:"));
    slide.is_some_and(|line| line.contains("playing=true"))
}

#[test]
fn the_slider_shows_the_steps_one_after_another_and_stores_nothing() {
    let together = shown(&plates());
    let mut assembly = apart();
    let entries = assembly.project().log_len();
    let camera = assembly.view_state().view.camera.clone();

    assembly.msg("slide:500");
    assert_shown(&assembly, &moved(together.clone(), 2, [0.0, 0.0, 40.0]));
    assembly.msg("slide:0");
    assert_shown(&assembly, &together);
    assembly.msg("slide:750");
    let half = moved(
        moved(together.clone(), 2, [0.0, 0.0, 40.0]),
        1,
        [12.5, 0.0, 0.0],
    );
    assert_shown(&assembly, &half);

    assert_eq!(assembly.project().log_len(), entries);
    assembly.wait(1000);
    assert_eq!(
        assembly.view_state().view.camera,
        camera,
        "the slider moves no camera"
    );

    assembly.msg("puttogether");
    assert_shown(&assembly, &together);
    assembly.msg("explosioneye:0");
    assert_shown(&assembly, &half);
    assembly.msg("explode:0");
    assembly.msg("accept");
    assert_eq!(
        amount(&assembly),
        Some(Extent::FULL),
        "Accept shows it whole"
    );

    // An eye never opens on parts that show together.
    assembly.msg("slide:0");
    assembly.msg("explosioneye:0");
    assembly.msg("explosioneye:0");
    assert_eq!(amount(&assembly), Some(Extent::FULL));
}

#[test]
fn play_runs_back_from_apart_and_then_apart_again_a_second_per_step() {
    let mut assembly = apart();
    let together = shown(&plates());
    let whole = shown(&assembly);

    assembly.msg("playexploded");
    assert!(playing(&assembly));
    assembly.msg("playframe:0.5");
    assert_eq!(amount(&assembly), Some(750));
    assembly.msg("playframe:2");
    assert_shown(&assembly, &together);
    assert!(!playing(&assembly), "it ends together");

    assembly.msg("playexploded");
    assembly.msg("playframe:1");
    assert_eq!(amount(&assembly), Some(500));
    assembly.msg("playexploded");
    assert!(!playing(&assembly), "a second press stops it where it is");
    assert_eq!(amount(&assembly), Some(500));
    assembly.msg("playexploded");
    assembly.msg("playframe:1");
    assert_shown(&assembly, &whole);
    assert!(!playing(&assembly));
}

#[test]
fn a_click_esc_the_slider_and_a_tool_stop_the_play() {
    let mut assembly = apart();
    let start = |assembly: &mut WorkspaceHarness| {
        // Two steps take 2 s from apart to together.
        assembly.msg("slide:1000");
        assembly.msg("playexploded");
        assembly.msg("playframe:0.2");
        assert!(playing(assembly));
    };

    start(&mut assembly);
    let at = shown(&assembly)[0];
    assembly.click_world([at[0] + 70.0, at[1] + 40.0, at[2] + 8.0]);
    assert!(!playing(&assembly));
    assert!(
        assembly.view_state().view.selected_parts.is_empty(),
        "the click that stops it picks nothing"
    );
    assert!(amount(&assembly).is_some());

    start(&mut assembly);
    assembly.msg("escape");
    assert!(!playing(&assembly));
    assert!(
        session(&assembly).exploded.is_some(),
        "the parts stay apart"
    );

    start(&mut assembly);
    assembly.msg("slide:300");
    assert!(!playing(&assembly));
    assert_eq!(amount(&assembly), Some(300));

    start(&mut assembly);
    assembly.msg("move:2");
    assert!(!playing(&assembly));
    assert_eq!(session(&assembly).exploded, None);
}

#[test]
fn a_tool_says_nothing_about_parts_slid_together() {
    let mut assembly = apart();
    assembly.msg("slide:0");
    assembly.msg("move:2");
    assert_eq!(session(&assembly).exploded, None);
    assert_eq!(assembly.take_notices(), Vec::<String>::new());
}

#[test]
fn trail_lines_run_from_where_a_part_stands_to_where_it_shows() {
    let mut assembly = apart();
    let trails = |assembly: &WorkspaceHarness| assembly.view_state().inbox.trails.clone();
    let lines = trails(&assembly);
    assert_eq!(lines.len(), 2, "{lines:?}");
    let ways: Vec<glam::Vec3> = lines.iter().map(|l| l[l.len() - 1] - l[0]).collect();
    assert_eq!(lines[0].len(), 2);
    assert!(
        ways[0].distance(glam::vec3(25.0, 0.0, 0.0)) < 1e-3,
        "{ways:?}"
    );
    assert!(
        ways[1].distance(glam::vec3(0.0, 0.0, 40.0)) < 1e-3,
        "{ways:?}"
    );
    // They start in the middle of the part where it stands.
    let stands = placed(&assembly, 2).placement.translation;
    let middle = glam::dvec3(stands[0], stands[1], stands[2] + 4.0).as_vec3();
    assert!(lines[1][0].distance(middle) < 1e-2, "{lines:?}, {middle}");

    assembly.msg("slide:250");
    assert_eq!(trails(&assembly).len(), 1, "one part moved so far");
    assembly.msg("slide:1000");
    assembly.msg("parthide:2");
    assert_eq!(trails(&assembly).len(), 1, "a hidden part has none");
    assembly.msg("parthide:2");

    assembly.msg("explode:0");
    assert_eq!(trails(&assembly).len(), 2);
    assembly.msg("traillines");
    assert!(trails(&assembly).is_empty());
    assembly.msg("undo");
    assert_eq!(trails(&assembly).len(), 2, "the switch is an undo step");
    assembly.msg("traillines");
    assembly.msg("accept");
    assert!(!stored(&assembly).explosions()[0].trails);
    assert!(trails(&assembly).is_empty());

    assembly.msg("puttogether");
    assert!(trails(&assembly).is_empty());
}

#[test]
fn ground_while_apart_grounds_the_part_where_it_stands() {
    let mut assembly = apart();
    let real = [placed(&assembly, 1), placed(&assembly, 2)];
    let mut twin = plates();

    for part in [1, 2] {
        assembly.msg(&format!("ground:{part}"));
        twin.msg(&format!("ground:{part}"));
    }

    assert_ne!(shown(&assembly), shown(&twin), "the parts still show apart");
    assert!(placed(&assembly, 1).grounded && placed(&assembly, 2).grounded);
    assert_eq!(placed(&assembly, 1).placement, placed(&twin, 1).placement);
    assert_eq!(placed(&assembly, 2).placement, real[1].placement);
}

#[test]
fn a_drag_on_a_part_shown_apart_moves_no_part() {
    let mut assembly = apart();
    let before = (stored(&assembly), assembly.project().log_len());
    let at = shown(&assembly)[2];
    let on_plate = assembly.on_screen([at[0] + 10.0, at[1] + 10.0, at[2] + 8.0]);

    assembly.ui_drag(on_plate, on_plate + iced::Vector::new(90.0, 40.0));

    assert_eq!((stored(&assembly), assembly.project().log_len()), before);
    assert_eq!(session(&assembly).draft, None);
    let state = assembly.view_state();
    assembly.msg("part:2");
    assert!(state.inbox.part_motions.is_empty());
    assert_eq!(assembly.view_state().inbox.manipulator, None);
    assert_eq!(assembly.view_state().inbox.joint_handles, None);
    let handles = assembly
        .dump()
        .into_iter()
        .find(|line| line.starts_with("debug dump handles:"))
        .expect("the dump lists the handles");
    assert!(handles.contains("lock=None"), "{handles}");
}

#[test]
fn export_and_thumbnail_read_where_the_parts_stand() {
    let folder = std::env::temp_dir().join(format!("cadara-apart-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&folder).expect("a scratch folder");
    let mut assembly = apart();
    let mut twin = plates();
    let export = |assembly: &mut WorkspaceHarness, format: &str, name: &str| {
        let path = folder.join(name);
        assembly.msg(&format!("export:{format}:{}", path.display()));
        assembly.finish_export();
        std::fs::read(path).expect("the export wrote the file")
    };

    for format in ["stl", "dxf"] {
        assert!(
            export(&mut assembly, format, "apart") == export(&mut twin, format, "together"),
            "the {format} file holds the parts as designed"
        );
    }
    std::fs::remove_dir_all(&folder).expect("the scratch folder goes");
    assert!(assembly.thumbnail().is_some());
    assert!(
        assembly.thumbnail() == twin.thumbnail(),
        "the thumbnail shows the parts together"
    );
}

#[test]
fn tools_that_place_parts_show_them_together_and_say_so_once() {
    let together = shown(&plates());
    for (tool, notice) in [
        ("insert", PLACED),
        ("insertsrc:0", PLACED),
        ("newpart", PLACED),
        ("move:2", PLACED),
        ("joint", PLACED),
        ("editjoint:0", PLACED),
        ("partinplace:1", "Shown together again to edit a part."),
        ("interference", "Shown together again to find overlaps."),
        ("animate:0", "Shown together again to play the joints."),
    ] {
        let mut assembly = apart();
        assembly.msg(tool);
        assert_eq!(session(&assembly).exploded, None, "{tool}");
        assert_eq!(assembly.take_notices(), [notice], "{tool}");
        if tool != "animate:0" {
            assert_shown(&assembly, &{
                let mut now = together.clone();
                now.extend_from_slice(&shown(&assembly)[3.min(shown(&assembly).len())..]);
                now
            });
        }
    }
    for tool in [
        "parthide:0",
        "partrename:0",
        "section",
        "measure",
        "partparams:0",
    ] {
        let mut assembly = apart();
        assembly.msg(tool);
        assert!(session(&assembly).exploded.is_some(), "{tool} stays apart");
        assert_eq!(assembly.take_notices(), Vec::<String>::new(), "{tool}");
    }
}

#[test]
fn showing_the_parts_apart_closes_interference() {
    let open = |assembly: &WorkspaceHarness| {
        let mut lines = assembly.dump().into_iter();
        lines.any(|line| line.contains("dump interference:"))
    };
    let mut assembly = apart();
    assembly.msg("puttogether");
    assembly.msg("interference");
    assert!(open(&assembly));
    assembly.msg("explosioneye:0");
    assert!(session(&assembly).exploded.is_some());
    assert!(!open(&assembly), "it would read the parts apart");
}

/// What Measure lists: how many picks, whether they stand apart, the names of the quantities
/// and their numbers.
fn measured(assembly: &WorkspaceHarness) -> (usize, bool, Vec<String>, Vec<f64>) {
    let line = loop {
        let mut lines = assembly.dump().into_iter();
        let line = lines
            .find(|line| line.starts_with("debug dump measure:"))
            .expect("Measure is open");
        if line.contains("computing=false") {
            break line;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    let between = |from: &str, to: &str| {
        let rest = line.split_once(from).expect("the line has the field").1;
        rest.split_once(to).map_or(rest, |(field, _)| field)
    };
    let quantities = between("quantities=", " mass=");
    let words: Vec<&str> = quantities
        .split(|c: char| !(c.is_alphanumeric() || ".-".contains(c)))
        .filter(|word| !word.is_empty())
        .collect();
    let (numbers, names): (Vec<&str>, Vec<&str>) = words
        .into_iter()
        .partition(|word| word.parse::<f64>().is_ok());
    (
        between("picks=", " ").parse().expect("a count"),
        between("apart=", " ") == "true",
        names.into_iter().map(str::to_owned).collect(),
        numbers
            .iter()
            .map(|n| n.parse().expect("a number"))
            .collect(),
    )
}

fn assert_measures(assembly: &WorkspaceHarness, expected: &(usize, bool, Vec<String>, Vec<f64>)) {
    let now = measured(assembly);
    assert_eq!(
        (now.0, now.1, &now.2),
        (expected.0, expected.1, &expected.2)
    );
    assert_eq!(now.3.len(), expected.3.len());
    for (now, expected) in now.3.iter().zip(&expected.3) {
        assert!((now - expected).abs() < 1e-3, "{now} is not {expected}");
    }
}

#[test]
fn a_part_measures_the_same_apart_and_together_and_reads_where_it_stands() {
    let mut assembly = apart();
    assembly.msg("puttogether");
    assembly.msg("part:2");
    assembly.msg("measure");
    let together = measured(&assembly);
    assert_eq!(together.0, 1);
    assert!(
        together.2.contains(&"CenterOfMass".to_string()),
        "{together:?}"
    );
    assembly.msg("explosioneye:0");
    assert_measures(&assembly, &together);
    assembly.msg("slide:300");
    assert_measures(&assembly, &together);
    assembly.msg("puttogether");
    assert_measures(&assembly, &together);
}

fn free_plate_bounds(assembly: &WorkspaceHarness) -> ([f64; 3], [f64; 3]) {
    let state = assembly.view_state();
    let model = &state
        .view
        .model
        .as_ref()
        .expect("the view shows the plates")
        .0;
    let shape = model.occurrences[2]
        .placed_shape()
        .expect("the plate builds");
    shape.bounding_box().expect("the plate has a size")
}

#[test]
fn measure_drops_a_corner_when_its_source_changes_or_disappears() {
    for delete in [false, true] {
        let mut assembly = apart();
        assembly.msg("measure");
        let (low, high) = free_plate_bounds(&assembly);
        assembly.click_world([high[0], low[1], high[2]]);
        assert_eq!(measured(&assembly).2, ["Position"]);
        let source = placed(&assembly, 2).source;
        let step = assembly
            .view()
            .open_data_by_id::<ModelingModule>(source)
            .expect("the plate is a Part")
            .persistent
            .steps()
            .iter()
            .find(|step| matches!(step.operation, ModelingOperation::Extrude(_)))
            .expect("the plate is extruded")
            .clone();
        let change = if delete {
            ModelingTransaction::Delete(Delete {
                id: step.id,
                name: step.name,
            })
        } else {
            ModelingTransaction::SetExpression {
                step_id: step.id,
                input: Input::Number(Number::Depth),
                expression: Some(Expression::new("30 mm", Units::default())),
                settled: None,
            }
        };
        assembly.change_elsewhere::<ModelingModule>(source, [change]);
        assert_eq!(measured(&assembly).0, 0);
        assert!(assembly.view_state().view.picked_snaps.is_empty());
    }
}

#[test]
fn picks_on_a_part_shown_apart_stay_when_it_goes_together() {
    let mut assembly = apart();
    assembly.msg("measure");
    assert!(session(&assembly).exploded.is_some());
    let (low, high) = free_plate_bounds(&assembly);
    let corner = [high[0], low[1], high[2]];
    assembly.click_world(corner);
    let point = measured(&assembly);
    assert_eq!(
        (point.0, point.1, point.2),
        (1, false, vec!["Position".into()])
    );
    let stands = [corner[0], corner[1], corner[2] - 40.0];
    assert_eq!(point.3.len(), 3);
    // The box around a meshed plate is up to a hundredth larger than the plate.
    for (at, stands) in point.3.iter().zip(stands) {
        assert!((at - stands).abs() < 1e-2, "{at} is not {stands}");
    }

    assembly.wait(1000);
    assembly.click_world([low[0] + 10.0, high[1] - 10.0, high[2]]);
    let pair = measured(&assembly);
    assert_eq!((pair.0, pair.1), (2, false), "both lie on one part");
    assert_eq!(pair.2[0], "Distance");
    assembly.msg("puttogether");
    assert_measures(&assembly, &pair);
    assembly.msg("explosioneye:0");
    assert_measures(&assembly, &pair);
}

#[test]
fn parts_shown_apart_from_each_other_measure_nothing_until_they_are_together() {
    let mut assembly = apart();
    assembly.msg("measure");
    assembly.msg("part:1");
    assembly.msg("part:2");
    assert_eq!(measured(&assembly), (2, true, Vec::new(), Vec::new()));
    assert!(assembly.ui_text("These parts are apart.").is_some());
    assembly.msg("puttogether");
    let together = measured(&assembly);
    assert_eq!((together.0, together.1), (2, false), "both picks stay");
    assert_eq!(together.2[0], "Distance");
    assert!(assembly.ui_text("These parts are apart.").is_none());
    assembly.msg("measure");

    assembly.msg("escape");
    assembly.msg("explode");
    assembly.msg("part:1");
    assembly.msg("part:2");
    assembly.msg("along:z");
    assembly.msg("value:distance=30");
    assembly.msg("accept");
    assembly.msg("measure");
    assembly.msg("part:1");
    assembly.msg("part:2");
    assert_eq!(amount(&assembly), Some(Extent::FULL));
    assert_measures(&assembly, &together);
}

#[test]
fn an_insert_while_apart_goes_beside_the_parts_where_they_stand() {
    let mut assembly = apart();
    let mut twin = plates();
    for assembly in [&mut assembly, &mut twin] {
        assembly.msg("insertsrc:0");
        assembly.msg("accept");
    }
    assert_eq!(placed(&assembly, 3).placement, placed(&twin, 3).placement);
}

#[test]
fn undo_while_apart_stays_apart() {
    let mut assembly = apart();
    let before = shown(&assembly);
    assembly.msg("ground:2");
    let camera = assembly.view_state().view.camera.clone();

    assembly.msg("undo");

    assert!(session(&assembly).exploded.is_some());
    assert_shown(&assembly, &before);
    assert_eq!(
        assembly.view_state().view.camera,
        camera,
        "no part moved, so the camera stays"
    );
}

#[test]
fn a_deleted_part_leaves_its_step_and_undo_brings_it_back() {
    let mut assembly = apart();
    let explosion = stored(&assembly).explosions()[0].clone();
    let before = shown(&assembly);

    assembly.msg("partdelete:2");
    assert_eq!(
        stored(&assembly).explosions(),
        std::slice::from_ref(&explosion)
    );
    assert_shown(&assembly, &before[..2]);
    assembly.msg("explode:0");
    assembly.msg("step:0");
    let status = |assembly: &WorkspaceHarness| {
        let lines = assembly.dump();
        lines.iter().any(|l| l.contains("Its parts are gone."))
    };
    assert!(
        status(&assembly),
        "the dialog says why the step does nothing"
    );
    assembly.msg("cancel");

    assembly.msg("undo");
    assert_shown(&assembly, &before);
    assert_eq!(stored(&assembly).explosions(), [explosion]);
}

#[test]
fn deleting_the_shown_view_puts_the_parts_together() {
    let together = shown(&plates());
    let mut assembly = apart();
    let names = assembly.history_names();
    assert_eq!(names.0.as_deref(), Some("Exploded 1"));

    assembly.msg("explosiondelete:0");

    assert_shown(&assembly, &together);
    assert_eq!(assembly.take_notices(), Vec::<String>::new());
    assert_eq!(
        assembly.history_names().0.as_deref(),
        Some("deleting Exploded 1")
    );
    assert_eq!(
        assembly.undo_notice(false).as_deref(),
        Some("Undid deleting Exploded 1")
    );
    assert_eq!(stored(&assembly).explosions().len(), 1);
}

#[test]
fn a_rename_is_one_undo_step() {
    let mut assembly = apart();
    assembly.msg("explosionrename:0");
    assembly.msg("renametext:For_the_manual");
    assembly.msg("renamecommit");
    assert_eq!(stored(&assembly).explosions()[0].name, "For the manual");
    assembly.msg("undo");
    assert_eq!(stored(&assembly).explosions()[0].name, "Exploded 1");
}

#[test]
fn a_reopened_tab_keeps_the_open_dialog_and_shows_its_view() {
    let mut assembly = plates();
    assembly.msg("part:2");
    assembly.msg("explode");
    assembly.msg("value:distance=40");
    let (open, apart) = (drafted(&assembly), shown(&assembly));

    assembly.reopen();

    assert_eq!(drafted(&assembly), open);
    assert_shown(&assembly, &apart);
}

#[test]
fn a_named_view_recalls_the_parts_as_far_apart_as_it_was_saved() {
    let mut assembly = apart();
    let explosion = stored(&assembly).explosions()[0].id;
    assembly.msg("slide:600");
    let far = shown(&assembly);
    assembly.msg("saveview");
    assembly.msg("puttogether");
    let together = shown(&assembly);
    assembly.msg("saveview");
    let mark = assembly.project().history_mark();

    assembly.msg("recallview:View 1");
    let exploded = Some(Exploded {
        explosion,
        extent: Extent::Amount(600),
    });
    assert_eq!(session(&assembly).exploded, exploded);
    assert_shown(&assembly, &far);
    assembly.msg("recallview:View 2");
    assert_eq!(session(&assembly).exploded, None);
    assert_shown(&assembly, &together);
    assembly.msg("explosioneye:0");
    assert_eq!(
        session(&assembly).exploded,
        exploded,
        "the eye shows it as the view did"
    );
    assert_eq!(assembly.project().history_mark(), mark, "no undo step");
    assert_eq!(assembly.take_notices(), Vec::<String>::new());

    assembly.msg("explode:0");
    assembly.msg("step:0");
    assembly.msg("value:distance=90");
    assembly.msg("accept");
    assembly.msg("puttogether");
    assembly.msg("recallview:View 1");
    assert_shown(
        &assembly,
        &moved(moved(together, 2, [0.0, 0.0, 90.0]), 1, [5.0, 0.0, 0.0]),
    );
}

#[test]
fn a_named_view_of_a_deleted_exploded_view_shows_the_parts_together_and_says_so() {
    let mut assembly = apart();
    assembly.msg("saveview");
    assembly.msg("explosiondelete:0");
    let together = shown(&assembly);
    assembly.take_notices();
    assembly.msg("recallview:View 1");
    assert_eq!(session(&assembly).exploded, None);
    assert_shown(&assembly, &together);
    assert_eq!(
        assembly.take_notices(),
        ["The exploded view was deleted, so the parts show together again."]
    );
    assembly.msg("undo");
    assembly.msg("recallview:View 1");
    assert_eq!(
        amount(&assembly),
        Some(Extent::FULL),
        "Undo of the delete brings it back"
    );
}

#[test]
fn a_named_view_saved_in_the_dialog_keeps_only_an_exploded_view_that_is_saved() {
    let mut assembly = plates();
    assembly.msg("part:2");
    assembly.msg("explode");
    assembly.msg("value:distance=15");
    assembly.msg("saveview");
    assembly.msg("cancel");
    let together = shown(&assembly);
    assembly.take_notices();
    assembly.msg("recallview:View 1");
    assert_eq!(session(&assembly).exploded, None);
    assert_shown(&assembly, &together);
    assert_eq!(
        assembly.take_notices(),
        Vec::<String>::new(),
        "nothing was deleted"
    );

    let mut assembly = apart();
    let apart = shown(&assembly);
    assembly.msg("explode:0");
    assembly.msg("value:distance=90");
    assembly.msg("saveview");
    assembly.msg("cancel");
    assembly.msg("puttogether");
    assembly.msg("recallview:View 1");
    assert_eq!(amount(&assembly), Some(Extent::FULL));
    assert_shown(&assembly, &apart);
}

#[test]
fn a_named_view_recalls_its_exploded_view_in_history() {
    let mut shell = shell();
    lift(&mut shell);
    shell.workspace_msg("saveview");
    shell.workspace_msg("puttogether");
    shell.settle();
    let shown = |shell: &ShellHarness| {
        let lines = shell.dump();
        lines
            .iter()
            .any(|line| line.contains("exploded view: Lid off shown=true"))
    };

    shell.msg("history");
    shell.settle();
    shell.workspace_msg("recallview:View 1");
    shell.settle();
    assert!(shown(&shell));
    assert_eq!(shell.notice(), None);
    shell.msg("present");
    shell.settle();
    assert!(!shown(&shell));
}

#[test]
fn a_recall_leaves_an_open_dialog_together() {
    let mut assembly = apart();
    assembly.msg("saveview");
    assembly.msg("move:2");
    assert_eq!(session(&assembly).exploded, None);
    assembly.msg("recallview:View 1");
    assert!(session(&assembly).draft.is_some(), "the dialog stays open");
    assert_eq!(session(&assembly).exploded, None, "it places parts");
    assembly.msg("cancel");
    assembly.msg("recallview:View 1");
    assert_eq!(amount(&assembly), Some(Extent::FULL));
}

/// The shell showing the Assembly of the pair of plates in a window of 1440 by 900.
fn shell() -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    shell
}

/// Lifts the turned plate of `shell` by 5 mm in an exploded view another person adds, shown here.
fn lift(shell: &mut ShellHarness) -> (DataId, Uuid) {
    let data = shell.tab_data().expect("a tab is on screen");
    let view = shell.project_view().expect("a tab is on screen");
    let part = view
        .open_data_by_id::<AssemblyModule>(data)
        .expect("the tab shows the Assembly")
        .persistent
        .instances()[1]
        .id;
    let id = Uuid::from_u128(1);
    shell.change_assembly(
        data,
        AssemblyTransaction::AddExplosion(Explosion {
            id,
            name: "Lid off".into(),
            steps: vec![ExplodeStep {
                id: Uuid::from_u128(2),
                instances: [part].into(),
                along: Along::of_assembly([0.0, 0.0, 1.0]),
                distance: 5.0,
                evenly: false,
            }],
            trails: true,
        }),
    );
    shell.workspace_msg("explosioneye:0");
    shell.settle();
    assert!(shell.shows_text("Put together"), "{:?}", shell.texts());
    (data, id)
}

#[test]
fn a_view_another_person_deletes_shows_the_parts_together_and_says_so() {
    let mut shell = shell();
    let (data, id) = lift(&mut shell);
    shell.change_assembly(data, AssemblyTransaction::RemoveExplosion(id));
    shell.settle();
    assert!(!shell.shows_text("Put together"));
    assert_eq!(
        shell.notice().as_deref(),
        Some("The exploded view was deleted, so the parts show together again.")
    );
}

#[test]
fn editing_in_place_from_an_exploded_view_shows_the_part_where_it_stands() {
    let enter = |shell: &mut ShellHarness| {
        shell.workspace_msg("partinplace:1");
        shell.settle_drawn();
        assert!(shell.in_place().is_some());
    };
    let mut twin = shell();
    let before = twin.camera().expect("the view has a camera");
    enter(&mut twin);
    let mut shell = shell();
    lift(&mut shell);
    assert_eq!(
        shell.camera(),
        Some(before),
        "the lifted plate stays in view"
    );

    enter(&mut shell);

    // Half a turn of roll reads as either sign, so the places are compared.
    let looks = |shell: &ShellHarness| {
        let camera = shell.camera().expect("the view has a camera");
        (camera.pos, camera.target)
    };
    assert_eq!(looks(&shell), looks(&twin));
    assert_eq!(shell.in_place(), twin.in_place());
}

/// The offset of the section the open panel cuts.
fn cut_offset(assembly: &WorkspaceHarness) -> f64 {
    let state = assembly.view_state();
    let [section] = state.inbox.sections.as_slice() else {
        panic!("one section cuts, not {:?}", state.inbox.sections);
    };
    section.offset
}

#[test]
fn a_new_section_while_apart_starts_where_it_would_together() {
    let (mut assembly, mut twin) = (apart(), plates());
    for assembly in [&mut assembly, &mut twin] {
        for plane in ["xy", "xz", "yz"] {
            assembly.msg(&format!("section:{plane}"));
        }
        assembly.msg("section:xy");
    }
    assert_eq!(
        cut_offset(&assembly),
        cut_offset(&twin),
        "on an origin plane"
    );

    for assembly in [&mut assembly, &mut twin] {
        assembly.msg("section:cancel");
        // From above no origin plane lies in front of the plate.
        assembly.msg("view:top");
        assembly.wait(1000);
        assembly.msg("section");
        let at = shown(assembly)[2];
        assembly.click_world([at[0] + 10.0, at[1] + 10.0, at[2] + 8.0]);
    }
    let state = assembly.view_state();
    assert!(
        matches!(state.inbox.sections[0].plane, SectionPlane::Face(_)),
        "the click picks the top of the free plate: {:?}",
        state.inbox.sections
    );
    assert_eq!(cut_offset(&assembly), cut_offset(&twin), "on a face");
}

#[test]
fn the_controls_show_whatever_is_selected() {
    let mut shell = shell();
    lift(&mut shell);
    for part in [None, Some("part:0"), Some("part:1")] {
        if let Some(part) = part {
            shell.workspace_msg(part);
            shell.settle();
        }
        let texts = shell.texts();
        let together = texts.iter().filter(|text| *text == "Put together");
        assert_eq!(together.count(), 1, "with {part:?}: {texts:?}");
    }
    shell.workspace_msg("puttogether");
    shell.settle();
    assert!(!shell.shows_text("Put together"));
}

#[test]
fn an_eye_shows_the_parts_apart_in_history_and_nothing_there_edits() {
    let mut shell = shell();
    lift(&mut shell);
    let shows = |shell: &ShellHarness, name: &str| {
        let lines = shell.dump();
        let start = format!("debug dump exploded view: {name} ");
        let line = lines.iter().find(|line| line.starts_with(&start));
        line.expect("the dump lists the view")
            .contains("shown=true")
    };
    shell.workspace_msg("puttogether");
    shell.settle();
    let entries = shell.log_len();

    shell.msg("history");
    shell.settle();
    assert!(!shows(&shell, "Lid off"));
    shell.workspace_msg("explosioneye:0");
    shell.settle();
    assert!(shows(&shell, "Lid off"));
    assert_eq!(shell.notice(), None);
    assert!(!shell.shows_text("Put together"), "{:?}", shell.texts());
    for change in [
        "explode",
        "explode:0",
        "explosioncopy:0",
        "explosiondelete:0",
    ] {
        shell.workspace_msg(change);
        assert_eq!(
            shell.notice().as_deref(),
            Some(&*workspace::ReadOnly::HISTORY.text),
            "{change}"
        );
    }
    shell.workspace_msg("explosioneye:0");
    assert!(!shows(&shell, "Lid off"));

    shell.workspace_msg("explosioneye:0");
    shell.msg("present");
    shell.settle();
    assert!(!shows(&shell, "Lid off"), "the present shows what it did");
    assert_eq!(shell.log_len(), entries);
}

#[test]
fn undo_during_a_pull_takes_back_the_pull_alone() {
    let mut assembly = plates();
    assembly.msg("part:2");
    assembly.msg("explode");
    assembly.msg("value:distance=15");
    let before = drafted(&assembly);

    let (from, to) = arrow(&assembly, 0, 60.0);
    assembly.ui_press(from);
    assembly.ui_move(to);
    assert_eq!(steps(&assembly).len(), 2);
    assembly.msg("undo");

    assert_eq!(drafted(&assembly), before);
    assembly.ui_move(to + iced::Vector::new(20.0, 0.0));
    assert_eq!(drafted(&assembly), before, "the pull ended with the undo");
    assembly.ui_release();
    assert_eq!(drafted(&assembly), before);
}

#[test]
fn interference_waits_until_the_parts_draw_together() {
    const WAITS: &str = "Checks once the parts stand together again.";
    let mut shell = shell();
    lift(&mut shell);

    shell.workspace_msg("interference");
    assert!(shell.shows_text(WAITS), "{:?}", shell.texts());

    shell.settle();
    assert!(!shell.shows_text(WAITS), "{:?}", shell.texts());
    assert!(
        shell.shows_text("Checks the 2 shown parts."),
        "{:?}",
        shell.texts()
    );
}

#[test]
fn the_value_box_keeps_clear_of_the_other_arrows() {
    let window = iced::Rectangle::new(Point::ORIGIN, iced::Size::new(1280.0, 800.0));
    let mut assembly = plates();
    assembly.msg("part:1");
    assembly.msg("explode");
    for (axis, distance) in [("x", 15), ("x", -30), ("y", 15), ("y", -30), ("z", 15)] {
        assembly.msg(&format!("along:{axis}"));
        assembly.msg(&format!("value:distance={distance}"));
        let line = assembly
            .dump()
            .into_iter()
            .find(|line| line.starts_with("debug dump offset box:"))
            .expect("the dump names the box");
        let at = line.split("Vec2(").nth(1).expect("the box shows");
        let at: Vec<f32> = at[..at.find(')').expect("a point ends")]
            .split(", ")
            .map(|n| n.parse().expect("a number"))
            .collect();
        let state = assembly.view_state();
        for other in state.inbox.arrows.iter().skip(1) {
            let line = other.outline(other.value, &state.view.camera, window);
            for end in line.into_iter().flatten() {
                let end = assembly.on_screen([end.x.into(), end.y.into(), end.z.into()]);
                assert!(
                    (end.x - at[0]).abs() > 60.0 || (end.y - at[1]).abs() > 23.0,
                    "{axis} {distance}: {:?} at {end:?} under {at:?}",
                    other.target
                );
            }
        }
    }
}

#[test]
fn accept_brings_back_the_open_view_another_person_deleted() {
    let mut shell = shell();
    let (data, id) = lift(&mut shell);
    let views = |shell: &ShellHarness| {
        let view = shell.project_view().expect("a tab is on screen");
        let data = view
            .open_data_by_id::<AssemblyModule>(data)
            .expect("the tab shows the Assembly");
        data.persistent.explosions().to_vec()
    };
    shell.workspace_msg("explode:0");
    shell.workspace_msg("value:distance=7");
    shell.settle();
    shell.change_assembly(data, AssemblyTransaction::RemoveExplosion(id));
    shell.settle();
    assert_eq!(views(&shell), []);

    shell.workspace_msg("accept");
    shell.settle();

    let [view] = &views(&shell)[..] else {
        panic!("Accept adds the view again: {:?}", views(&shell));
    };
    assert_eq!((view.id, view.name.as_str()), (id, "Lid off"));
    assert_eq!(view.steps[0].distance, 7.0);
    assert!(shell.shows_text("Put together"), "{:?}", shell.texts());
    assert_eq!(shell.notice(), None);
}

/// What the debug driver says of the slider, its play and the lines.
fn slide_line(shell: &ShellHarness) -> String {
    let lines = shell.dump();
    let slide = lines.iter().find(|l| l.starts_with("debug dump slide:"));
    slide.expect("the Assembly dumps its slider").clone()
}

#[test]
fn leaving_the_tab_stops_the_play() {
    let mut shell = shell();
    lift(&mut shell);
    shell.workspace_msg("playexploded");
    assert!(slide_line(&shell).contains("playing=true"));

    shell.msg("tab:0");
    shell.msg("tab:1");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    let line = slide_line(&shell);
    assert!(line.contains("playing=false"), "{line}");
}

#[test]
fn the_controls_slide_the_view_at_every_window_size() {
    let mut shell = shell();
    let (data, _) = lift(&mut shell);
    let exploded = |shell: &ShellHarness| {
        let view = shell.project_view().expect("a tab is on screen");
        let data = view
            .open_data_by_id::<AssemblyModule>(data)
            .expect("the tab shows the Assembly");
        data.session_data.exploded.and_then(|e| e.extent.amount())
    };
    for (width, height) in [
        (1440.0, 900.0),
        (820.0, 1180.0),
        (390.0, 844.0),
        (844.0, 390.0),
    ] {
        shell.resize(width, height);
        shell.settle();
        let size = format!("{width} by {height}");
        let button = shell
            .text_bounds("Put together")
            .unwrap_or_else(|| panic!("no controls at {size}: {:?}", shell.texts()));
        let bar = shell
            .text_bounds("Nothing selected")
            .expect("the suggestion bar shows");
        assert!(
            button.y + button.height < bar.y,
            "{size}: {button:?} over {bar:?}"
        );
        assert!(
            button.x >= 0.0 && button.x + button.width <= width && button.y >= 0.0,
            "{size}: {button:?}"
        );
        // The slider lies left of the button, or on the line below it.
        let line = if width < 400.0 { 49.0 } else { 0.0 };
        let at = Point::new(button.x - 90.0, button.center_y() + line);
        let before = exploded(&shell);
        shell.click_at(at);
        shell.settle();
        let after = exploded(&shell);
        assert!(
            after.is_some_and(|a| a > 0 && a < Extent::FULL) && after != before,
            "{size}: a press at {at:?} slid from {before:?} to {after:?}"
        );
        shell.workspace_msg("slide:1000");
    }
}

#[test]
fn the_keyboard_moves_the_slider_and_puts_the_parts_together() {
    let mut shell = shell();
    lift(&mut shell);
    let ring = |shell: &mut ShellHarness| shell.ui_ring().unwrap_or_default();
    for _ in 0..12 {
        shell.ui_key("Tab");
        if ring(&mut shell) == "Play" {
            break;
        }
    }
    assert_eq!(ring(&mut shell), "Play");
    shell.ui_key("ArrowRight");
    assert_eq!(ring(&mut shell), "How far apart");
    for (key, amount) in [("ArrowLeft", 950), ("ArrowLeft", 900), ("ArrowRight", 950)] {
        shell.ui_key(key);
        let line = slide_line(&shell);
        assert!(line.contains(&format!("amount=Some({amount})")), "{line}");
        assert_eq!(ring(&mut shell), "How far apart");
    }
    shell.ui_key("Home");
    assert_eq!(ring(&mut shell), "Play");
    shell.ui_key("Space");
    assert!(slide_line(&shell).contains("playing=true"));
    shell.ui_key("End");
    assert_eq!(ring(&mut shell), "Put together");
    shell.ui_key("Enter");
    shell.settle();
    assert!(!shell.shows_text("Put together"));
}

#[test]
fn the_keys_of_a_row_hide_rename_and_delete_its_view() {
    let mut shell = shell();
    lift(&mut shell);
    let to_row = |shell: &mut ShellHarness, name: &str| {
        let mut seen = Vec::new();
        while shell.ui_ring().as_deref() != Some(name) {
            assert!(seen.len() < 60, "no key reaches {name}: {seen:?}");
            let in_panel = shell.ui_ring().as_deref() == Some("Views");
            shell.ui_key(if in_panel { "ArrowDown" } else { "Tab" });
            seen.push(shell.ui_ring());
        }
    };
    to_row(&mut shell, "Lid off");
    for shown in [false, true] {
        shell.ui_key("h");
        assert_eq!(shell.shows_text("Put together"), shown);
    }
    shell.ui_key("F2");
    shell.ui_key("x");
    shell.ui_key("Enter");
    to_row(&mut shell, "x");
    shell.ui_key("Delete");
    assert!(!shell.shows_text("Views"), "{:?}", shell.texts());
    assert!(!shell.shows_text("Put together"));
}

/// Where the window shows the text `label` among its texts.
fn place(shell: &ShellHarness, label: &str) -> usize {
    let texts = shell.texts();
    let at = texts.iter().position(|text| text == label);
    at.unwrap_or_else(|| panic!("no {label} in {texts:?}"))
}

#[test]
fn the_views_panel_lists_exploded_views_then_sections_then_named_views() {
    let mut shell = shell();
    lift(&mut shell);
    assert!(shell.shows_text("Views"), "one exploded view shows it");
    for name in ["section:xz", "section:ok", "saveview"] {
        shell.workspace_msg(name);
    }
    shell.key("Escape");

    let places = [
        "Joints",
        "Views",
        "Lid off",
        "Section 1",
        "View 1",
        "Parameters",
    ]
    .map(|t| place(&shell, t));
    assert!(places.is_sorted(), "{places:?}");
    assert!(!shell.shows_text("Exploded views"));
}

#[test]
fn an_exploded_view_accepted_or_renamed_opens_a_folded_views_panel() {
    let mut shell = shell();
    lift(&mut shell);
    // The bar of a view shown apart names it too.
    shell.workspace_msg("puttogether");
    shell.resize(1440.0, 600.0);
    for number in 0..12 {
        shell.workspace_msg(&format!("addparam:width_{number}=80 mm"));
    }
    shell.workspace_msg("openparams");
    assert!(!shell.shows_text("Lid off"), "Parameters is open");
    shell.workspace_msg("explode:0");
    shell.workspace_msg("accept");
    shell.workspace_msg("puttogether");
    assert!(shell.shows_text("Lid off"), "Accept opens Views");

    shell.workspace_msg("openparams");
    assert!(!shell.shows_text("Lid off"));
    shell.workspace_msg("explosionrename:0");
    assert_eq!(shell.field_count(), 1, "the name is typed");
}

#[test]
fn a_viewer_slides_and_plays_an_exploded_view() {
    let mut shell = shell();
    lift(&mut shell);
    shell.msg("save");
    shell.quit();
    let folder = shell.projects_dir().join("Pair");
    let log = std::fs::read(storage::layout::log_path(&folder)).unwrap();
    let reg = modules::registry();
    let mut project = storage::files::deserialize_project(&log, &reg).unwrap();
    project.set_access(project::Access::View);
    storage::beside::write(&folder, &project, &reg).unwrap();
    shell.restart();
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle();

    assert!(!shell.shows_text("Put together"));
    shell.workspace_msg("explosioneye:0");
    shell.settle();
    let button = shell
        .text_bounds("Put together")
        .expect("the controls show");
    assert!(slide_line(&shell).contains("amount=Some(1000)"));
    shell.click_at(Point::new(button.x - 90.0, button.center_y()));
    shell.settle();
    assert!(
        !slide_line(&shell).contains("amount=Some(1000)"),
        "a press on the slider moves it"
    );
    shell.workspace_msg("playexploded");
    assert!(slide_line(&shell).contains("playing=true"));
    shell.workspace_msg("playframe:60");
    assert!(slide_line(&shell).contains("amount=Some(1000)"));
    shell.resize(390.0, 844.0);
    shell.settle();
    let button = shell.text_bounds("Put together").expect("also on a phone");
    assert!(button.x + button.width < 390.0 && button.y + button.height < 844.0);
    shell.click_text("Put together");
    shell.settle();
    assert!(!shell.shows_text("Put together"));
    assert_eq!(shell.shown_notice(), None);
}
