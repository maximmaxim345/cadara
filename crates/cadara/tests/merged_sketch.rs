//! A sketch two people dimensioned apart against each other says so on its step in the app, and
//! its open dialog names the dimensions (`docs/specs/saved-format.md` section 8).
#![cfg(debug_driver)]

#[path = "../../modules/tests/common/peers.rs"]
mod peers;

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use modeling_module::operation::sketch::{DistanceAxis, SketchChange, SketchConstraint};
use modeling_module::operation::ModelingOperation;
use modeling_module::step_error::SketchError;
use modeling_module::ModelingModule;
use peers::{bracket_of, plain_rectangle, point, sketch_edit, sketch_of, sync};
use project::{DataId, LogEntry, LogPayload};
use storage::files::{archive_project, serialize_project};
use uuid::Uuid;

const OVER_DEFINED: &str = "These constraints over define the sketch. Remove or change one:";

/// The errors of the dump's step lines.
fn errors(part: &WorkspaceHarness) -> Vec<String> {
    let lines = part.dump().into_iter();
    lines
        .filter(|line| line.starts_with("debug dump step:") && line.contains(" error: "))
        .collect()
}

#[test]
fn a_sketch_dimensioned_apart_against_itself_says_so_until_one_dimension_goes() {
    let reg = modules::registry();
    let ModelingOperation::Sketch(mut sketch) = plain_rectangle() else {
        unreachable!("a rectangle is a sketch");
    };
    sketch.points[0].1.fixed = true;
    let mut alex = bracket_of(&reg, ModelingOperation::Sketch(sketch));
    let mut robin = alex.fork(2);
    for (peer, id, value) in [(&mut alex, 130, 41.0), (&mut robin, 131, 50.0)] {
        let constraint = SketchConstraint::Distance {
            a: point(0),
            b: point(1),
            value,
            axis: DistanceAxis::Aligned,
        };
        let id = Uuid::from_u128(id);
        peer.commit(
            &reg,
            sketch_edit(SketchChange::AddConstraint { id, constraint }),
        );
    }
    sync(&mut [&mut alex, &mut robin], &reg);
    let project = serialize_project(&alex.project, &reg).unwrap();
    let archive = archive_project(&project, std::iter::empty()).unwrap();

    let mut part = WorkspaceHarness::import(&archive, alex.part);
    let contradicts = SketchError::MergeContradicts;
    let shown = format!("debug dump step: 0 Sketch 1 error: {contradicts}");
    assert_eq!(errors(&part), [shown]);

    part.msg("edit:0");
    assert!(part.ui_text(OVER_DEFINED).is_some());
    assert!(part.ui_text(&contradicts.to_string()).is_none());
    assert!(part.ui_text("Distance 41 mm").is_some());
    assert!(part.ui_text("Distance 50 mm").is_some());
    part.msg("selcon:1");
    part.msg("delcon");
    assert!(part.ui_text(OVER_DEFINED).is_none());
    part.msg("finish");
    assert_eq!(errors(&part), Vec::<String>::new());
}

const WIDTH: Uuid = Uuid::from_u128(130);
const DEPTH: Uuid = Uuid::from_u128(131);
const DIAGONAL: Uuid = Uuid::from_u128(132);

/// The first window on a plate 40 x 25 mm whose sketch has its width, depth and diagonal as
/// `dimensions`, and the part.
fn window(dimensions: &[(Uuid, u128, u128, f64)]) -> (ShellHarness, DataId) {
    let reg = modules::registry();
    let ModelingOperation::Sketch(mut sketch) = plain_rectangle() else {
        unreachable!("a rectangle is a sketch");
    };
    sketch.points[0].1.fixed = true;
    let constraints = dimensions.iter().map(|(id, a, b, value)| {
        let (a, b) = (point(*a), point(*b));
        let axis = DistanceAxis::Aligned;
        let value = *value;
        (*id, SketchConstraint::Distance { a, b, value, axis })
    });
    sketch.constraints.extend(constraints);
    let alex = bracket_of(&reg, ModelingOperation::Sketch(sketch));
    let project = serialize_project(&alex.project, &reg).unwrap();
    let mut window = ShellHarness::new();
    window.add_project(
        "Plate",
        &archive_project(&project, std::iter::empty()).unwrap(),
    );
    open(&mut window);
    (window, alex.part)
}

fn open(window: &mut ShellHarness) {
    window.resize(1280.0, 800.0);
    window.click_text("Plate");
    window.msg("opendoc:0");
    window.settle_builds();
}

/// Types `value` into the `n`-th dimension of the sketch, leaving the sketch open.
fn type_dimension(window: &mut ShellHarness, n: usize, value: &str) {
    for message in [
        "edit:0",
        &format!("dim:{n}"),
        &format!("dimval:{value}"),
        "dimcommit",
    ] {
        window.driver_msg(message);
        window.settle_builds();
    }
}

fn finish(window: &mut ShellHarness) {
    window.driver_msg("finish");
    window.settle_builds();
}

/// The lengths between the corners of `pairs` as the committed sketch stores them.
fn stored(window: &ShellHarness, part: DataId, pairs: &[(u128, u128)]) -> Vec<f64> {
    let view = window.project_view().unwrap();
    let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
    let sketch = sketch_of(data.persistent).unwrap();
    let at = |i| sketch.point_position(point(i)).unwrap();
    let lengths = pairs.iter().map(|(a, b)| at(*a).distance(at(*b)));
    lengths.map(|length| (length * 1e6).round() / 1e6).collect()
}

const PLATE: [(Uuid, u128, u128, f64); 2] = [(WIDTH, 0, 1, 40.0), (DEPTH, 1, 2, 25.0)];

#[test]
fn a_sketch_finished_after_another_windows_edit_arrived_stores_positions_for_both() {
    let (mut first, part) = window(&PLATE);
    first.msg("save");
    let mut second = first.another_window();
    open(&mut second);
    type_dimension(&mut second, 1, "30");

    type_dimension(&mut first, 0, "50");
    finish(&mut first);
    first.msg("save");
    second.msg("save");
    finish(&mut second);

    assert_eq!(stored(&second, part, &[(0, 1), (1, 2)]), [50.0, 30.0]);
}

#[test]
fn a_recovered_draft_finished_on_a_changed_sketch_stores_positions_for_both() {
    let (mut first, part) = window(&PLATE);
    first.msg("save");
    let mut second = first.another_window();
    open(&mut second);
    type_dimension(&mut second, 1, "30");
    second.msg("save");
    second.quit();

    type_dimension(&mut first, 0, "50");
    finish(&mut first);
    first.msg("save");
    second.restart();
    open(&mut second);
    finish(&mut second);

    assert_eq!(stored(&second, part, &[(0, 1), (1, 2)]), [50.0, 30.0]);
}

/// Whether the open sketch names its three distances as the constraints that contradict.
fn names_distances(window: &ShellHarness, lengths: [&str; 3]) -> bool {
    let named = |length: &str| window.shows_text(&format!("Distance {length} mm"));
    window.shows_text(OVER_DEFINED) && lengths.into_iter().all(named)
}

/// A triangle of the plate's sides and diagonal, which its sides close at the first lengths.
fn triangle() -> [(Uuid, u128, u128, f64); 3] {
    [PLATE[0], PLATE[1], (DIAGONAL, 0, 2, 40f64.hypot(25.0))]
}

#[test]
fn a_sketch_another_window_left_contradicting_stays_open_at_finish_until_it_is_seen() {
    let (mut first, part) = window(&triangle());
    first.msg("save");
    let mut second = first.another_window();
    open(&mut second);
    type_dimension(&mut second, 1, "8");

    type_dimension(&mut first, 0, "23");
    finish(&mut first);
    first.msg("save");
    second.msg("save");
    assert!(!second.shows_text(OVER_DEFINED));
    let before = stored_changes(&second);
    finish(&mut second);
    assert!(names_distances(&second, ["23", "8", "47.17"]));
    second.msg("save");
    assert_eq!(stored_changes(&second), before, "nothing is written yet");

    second.driver_msg("undo");
    second.settle_builds();
    assert!(
        !second.shows_text(OVER_DEFINED),
        "undo keeps the other edit"
    );
    second.driver_msg("redo");
    second.settle_builds();
    assert!(names_distances(&second, ["23", "8", "47.17"]));

    second.driver_msg("selcon:2");
    second.driver_msg("delcon");
    second.settle_builds();
    assert!(!second.shows_text(OVER_DEFINED));
    finish(&mut second);
    assert_eq!(stored(&second, part, &[(0, 1), (1, 2)]), [23.0, 8.0]);
}

#[test]
fn a_recovered_draft_that_contradicts_a_changed_sketch_opens_with_the_constraints_named() {
    let (mut first, _) = window(&triangle());
    first.msg("save");
    let mut second = first.another_window();
    open(&mut second);
    type_dimension(&mut second, 1, "8");
    second.msg("save");
    second.quit();

    type_dimension(&mut first, 0, "23");
    finish(&mut first);
    first.msg("save");
    second.restart();
    open(&mut second);
    assert!(names_distances(&second, ["23", "8", "47.17"]));

    // The dialog has said so, so Finish works as on any over defined sketch.
    finish(&mut second);
    assert!(!second.shows_text("Finish"));
}

/// How many changes the log of the plate in the projects folder holds.
fn stored_changes(window: &ShellHarness) -> usize {
    let log = std::fs::read(storage::layout::log_path(
        &window.projects_dir().join("Plate"),
    ));
    let reg = modules::registry();
    let project = storage::files::deserialize_project(&log.unwrap(), &reg).unwrap();
    let changes = |entry: &&LogEntry| matches!(entry.payload(), LogPayload::Changes(_));
    project.log().iter().filter(changes).count()
}

/// Two windows on a plate whose sketch both edited apart, the second with both edits.
fn windows_on_a_marked_sketch() -> [ShellHarness; 2] {
    let (mut first, _) = window(&PLATE);
    first.msg("save");
    let mut second = first.another_window();
    open(&mut second);
    type_dimension(&mut second, 1, "30");
    finish(&mut second);
    type_dimension(&mut first, 0, "50");
    finish(&mut first);
    first.msg("save");
    second.msg("save");
    [first, second]
}

#[test]
fn the_recovery_file_leaves_out_the_mark_of_a_merged_sketch() {
    let [_first, mut window] = windows_on_a_marked_sketch();
    let marked = |window: &ShellHarness| {
        let view = window.project_view().unwrap();
        let part = window.tab_data().unwrap();
        let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
        let draft = data
            .session_data
            .draft
            .as_ref()
            .expect("the sketch is open");
        (data.persistent.steps()[0].merged, draft.item.merged)
    };
    type_dimension(&mut window, 1, "31");
    assert_eq!(marked(&window), (true, true));
    window.msg("save");
    window.quit();
    let folder = window.projects_dir().join("Plate");
    let kept = storage::recovery::read(&folder, &modules::registry()).unwrap();
    assert_eq!(kept.len(), 1);
    assert!(!serde_json::to_string(&kept[0].draft)
        .unwrap()
        .contains("merged"));

    window.restart();
    open(&mut window);
    assert_eq!(
        marked(&window),
        (true, true),
        "the committed step gives it again"
    );
}
