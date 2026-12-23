//! The parts inside placed assemblies in the Assembly workspace: their rows, the pick list, the
//! selection and Measure, driven without a window.
#![cfg(debug_driver)]

use assembly_module::AssemblyModule;
use cadara_lib::harness::{Kinds, WorkspaceHarness};
use cadara_lib::workspaces::{ASSEMBLY, PART};
use uuid::Uuid;

// What `insertsrc` calls the documents, which it counts by name.
const BOLT: usize = 0;
const GEARBOX: usize = 1;

/// Inserts the document `source` at `x` and `y`.
fn insert(harness: &mut WorkspaceHarness, source: usize, [x, y]: [f64; 2]) {
    harness.msg(&format!("insertsrc:{source}"));
    harness.msg(&format!("value:x={x}"));
    harness.msg(&format!("value:y={y}"));
    harness.msg("accept");
}

/// A Table placing a Gearbox at the origin, another 100 mm along Y and a Bolt between them, seen
/// from above. A Gearbox places two Bolts of 20 x 20 x 5 mm 40 mm apart along X.
fn table() -> WorkspaceHarness {
    let mut harness = WorkspaceHarness::create(Kinds::default(), ASSEMBLY, "/Table");
    let table = harness.data();
    harness.create_tab(PART, "/Bolt");
    harness.msg("add:sketch");
    harness.msg("plane:xy");
    harness.msg("tool:rect");
    harness.click_sketch(-10.0, -10.0);
    harness.click_sketch(10.0, 10.0);
    harness.msg("finish");
    harness.msg("add:extrude");
    harness.msg("value:5");
    harness.msg("accept");
    harness.create_tab(ASSEMBLY, "/Gearbox");
    insert(&mut harness, BOLT, [0.0, 0.0]);
    insert(&mut harness, BOLT, [40.0, 0.0]);
    harness.show_tab_of(table);
    insert(&mut harness, GEARBOX, [0.0, 0.0]);
    insert(&mut harness, GEARBOX, [0.0, 100.0]);
    insert(&mut harness, BOLT, [0.0, 50.0]);
    harness.msg("view:top");
    harness.msg("fit");
    harness
}

/// The second Bolt of the second Gearbox, from above.
const INNER: [f64; 3] = [40.0, 100.0, 5.0];

fn open_list(harness: &mut WorkspaceHarness, at: [f64; 3]) {
    let at = harness.on_screen(at);
    harness.move_to(at);
    harness.msg("picklist");
}

/// The names of what is selected inside placed assemblies, of the unfolded rows and of the
/// entries of the pick list.
fn line(harness: &WorkspaceHarness, start: &str) -> Option<String> {
    let line = (harness.dump().into_iter()).find_map(|line| {
        line.strip_prefix(&format!("debug dump {start}: "))
            .map(str::to_owned)
    });
    line
}

fn selected(harness: &WorkspaceHarness) -> (usize, Vec<Vec<Uuid>>, usize) {
    let state = harness.view_state();
    (
        state.view.selected_parts.len(),
        state.view.selected_inside.clone(),
        state.view.selected.len(),
    )
}

/// The ids of the instances down to what `indices` count to in the Table.
fn path(harness: &WorkspaceHarness, indices: [usize; 2]) -> Vec<Uuid> {
    let view = harness.view();
    let ids = |data| -> Vec<(Uuid, project::DataId)> {
        let assembly = view.open_data_by_id::<AssemblyModule>(data).unwrap();
        let instances = assembly.persistent.instances().iter();
        instances.map(|i| (i.id, i.source)).collect()
    };
    let (outer, gearbox) = ids(harness.data())[indices[0]];
    vec![outer, ids(gearbox)[indices[1]].0]
}

#[test]
fn the_pick_list_names_an_inner_part_and_choosing_it_selects_it_and_unfolds_its_rows() {
    let mut table = table();
    open_list(&mut table, INNER);
    let list = line(&table, "pick list").expect("the pick list opens");
    assert!(
        list.ends_with(r#"["Face of Bolt 2", "Bolt 2 in Gearbox 2", "Gearbox 2"]"#),
        "{list}"
    );

    table.msg("pickchoose:1");
    assert_eq!(selected(&table), (0, vec![path(&table, [1, 1])], 0));
    assert_eq!(
        line(&table, "inside").as_deref(),
        Some(r#"selected=["Bolt 2 in Gearbox 2"] unfolded=["Gearbox 2"]"#)
    );

    table.click_world(INNER);
    assert_eq!(
        selected(&table),
        (0, vec![], 1),
        "the next click takes the face"
    );
    table.msg("escape");
    table.click_world([0.0, 100.0, 5.0]);
    assert_eq!(
        selected(&table),
        (1, vec![], 0),
        "a click takes the whole Gearbox as before"
    );
}

#[test]
fn escape_closes_the_pick_list_and_then_drops_the_inner_selection() {
    let mut table = table();
    table.msg("inside:1/0");
    open_list(&mut table, INNER);
    table.msg("escape");
    assert_eq!(line(&table, "pick list"), None);
    assert_eq!(selected(&table).1, [path(&table, [1, 0])]);
    table.msg("escape");
    assert_eq!(selected(&table), (0, vec![], 0));
}

#[test]
fn a_placed_assembly_unfolds_to_rows_whose_parts_select_open_and_say_who_changes_them() {
    let mut table = table();
    table.show_side_panels();
    assert!(table.ui_text("Bolt 2").is_none(), "closed at first");
    table.msg("insidefold:0");
    let row = table.ui_text("Bolt 2").expect("the inner Bolt has a row");

    table.ui_click(row.center());
    assert_eq!(selected(&table), (0, vec![path(&table, [0, 1])], 0));
    let blocker = "Change it in Gearbox";
    assert_eq!(
        line(&table, "suggestions"),
        Some(format!(
            r#"selection=Some("Bolt 2 in Gearbox") detail=Some({blocker:?}) ["Open", "Open Gearbox"]"#
        ))
    );
    table.key("m");
    assert_eq!(table.take_notices(), [blocker]);
    assert!(!table.has_dialog(), "Move takes no inner part");

    table.msg("insidemenu:0/1");
    for entry in ["Open", "Open Gearbox", "Move", "Ground", "Delete"] {
        assert!(table.ui_text(entry).is_some(), "the menu has {entry}");
    }
    table.msg("escape");
    table.msg("insidefold:0");
    assert!(table.ui_text("Bolt 2").is_none(), "folded again");
}

#[test]
fn an_inner_part_that_is_deleted_leaves_the_selection() {
    let mut table = table();
    let shown = table.data();
    table.msg("inside:0/1");
    let gearbox = {
        let view = table.view();
        let data = view.open_data_by_id::<AssemblyModule>(shown).unwrap();
        data.persistent.instances()[0].source
    };
    table.show_tab_of(gearbox);
    table.msg("partdelete:1");
    table.show_tab_of(shown);
    assert_eq!(selected(&table), (0, vec![], 0));
}

#[test]
fn measure_reads_an_inner_part_and_the_distance_between_two() {
    let mut table = table();
    table.msg("inside:1/1");
    table.msg("measure");
    for _ in 0..500 {
        if line(&table, "measure").is_some_and(|m| m.ends_with("computing=false")) {
            break;
        }
        table.wait(10);
    }
    let alone = line(&table, "measure").expect("Measure is open");
    assert!(alone.contains("picks=1"), "{alone}");
    let volume = alone.split_once("Volume(").and_then(|(_, rest)| {
        let (number, _) = rest.split_once(')')?;
        number.parse::<f64>().ok()
    });
    assert!(volume.is_some_and(|v| (v - 2000.0).abs() < 1e-6), "{alone}");
    assert!(
        alone.contains("CenterOfMass([40.0, 100.0, 2.5"),
        "where the Table places it: {alone}"
    );

    table.msg("inside:1/0");
    let two = line(&table, "measure").expect("Measure stays open");
    assert!(
        two.contains("picks=2") && two.contains("Distance(20.0"),
        "{two}"
    );
    table.msg("inside:1/0");
    let one = line(&table, "measure").expect("Measure stays open");
    assert!(one.contains("picks=1"), "a second press drops it: {one}");
}

#[test]
fn choosing_the_same_inner_part_again_unfolds_its_rows_again() {
    let mut table = table();
    let choose = |table: &mut WorkspaceHarness| {
        open_list(table, INNER);
        table.msg("pickchoose:1");
        line(table, "inside").expect("an Assembly dumps what is inside")
    };
    let unfolded = choose(&mut table);
    assert!(
        unfolded.ends_with(r#"unfolded=["Gearbox 2"]"#),
        "{unfolded}"
    );
    table.msg("insidefold:1");
    let folded = line(&table, "inside").unwrap();
    assert!(folded.ends_with("unfolded=[]"), "{folded}");
    assert_eq!(choose(&mut table), unfolded);
}

#[test]
fn enter_with_the_pick_list_open_accepts_no_draft() {
    let mut table = table();
    table.msg("part:2");
    table.msg("move");
    assert!(table.has_dialog());
    open_list(&mut table, INNER);
    table.key("Enter");
    assert!(table.has_dialog(), "the list is over the dialog");
    table.msg("escape");
    table.key("Enter");
    assert!(!table.has_dialog());
}

/// Holds the left button at `at` past the long press.
fn hold(harness: &mut WorkspaceHarness, at: iced::Point) {
    harness.move_to(at);
    harness.press();
    harness.wait(600);
    harness.move_to(at);
}

#[test]
fn a_press_held_on_an_arrow_of_a_placed_part_drags_it_and_opens_no_pick_list() {
    let mut table = table();
    let shown = |table: &WorkspaceHarness| table.view_state().tools.pick_list.is_some();
    let beside = table.on_screen([0.0, 45.0, 5.0]);
    hold(&mut table, beside);
    assert!(shown(&table), "held on the part it opens the list");
    table.msg("escape");
    table.release();

    table.msg("part:2");
    let middle = table.on_screen([0.0, 50.0, 2.5]);
    let arrow = middle + iced::Vector::new(30.0, 0.0);
    hold(&mut table, arrow);
    assert!(!shown(&table));
    table.move_to(arrow + iced::Vector::new(80.0, 0.0));
    table.release();
    assert!(table.has_dialog(), "the drag opened Move");
    let placed = (table.view_state().inbox.manipulator).expect("Move shows the arrows");
    let [x, y, _] = placed.placement.translation;
    assert!(x > 5.0 && (y - 50.0).abs() < 1e-6, "{x} {y}");
}
