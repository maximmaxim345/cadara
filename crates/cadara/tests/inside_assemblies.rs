//! The parts inside placed assemblies in the Assembly workspace: their rows, the pick list, the
//! selection, Measure and hiding one, driven without a window.
#![cfg(debug_driver)]

use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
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
    let mut harness = empty_table();
    insert(&mut harness, GEARBOX, [0.0, 0.0]);
    insert(&mut harness, GEARBOX, [0.0, 100.0]);
    insert(&mut harness, BOLT, [0.0, 50.0]);
    harness.msg("view:top");
    harness.msg("fit");
    harness
}

/// The Table with nothing on it, beside the documents of the Bolt and the Gearbox.
fn empty_table() -> WorkspaceHarness {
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
        Some(r#"selected=["Bolt 2 in Gearbox 2"] hidden=[] unfolded=["Gearbox 2"]"#)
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
    let says = line(&table, "suggestions");
    let offers = r#"["Edit in place", "Open", "Open Gearbox", "Hide"]"#;
    assert_eq!(
        says,
        Some(format!(
            r#"selection=Some("Bolt 2 in Gearbox") detail=None {offers}"#
        ))
    );
    table.key("m");
    assert_eq!(table.take_notices(), ["Change it in Gearbox"]);
    assert!(!table.has_dialog(), "Move takes no inner part");

    table.msg("insidemenu:0/1");
    for entry in [
        "Edit in place",
        "Open Gearbox",
        "Open",
        "Hide",
        "Move",
        "Ground",
        "Delete",
    ] {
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

/// The dump line of Measure once the kernel answered, which it does off the drawing thread.
///
/// # Panics
/// Panics when it takes longer than 30 s.
fn measured(harness: &WorkspaceHarness) -> String {
    let start = std::time::Instant::now();
    loop {
        let measured = line(harness, "measure").expect("Measure is open");
        if measured.contains("computing=false") {
            return measured;
        }
        assert!(
            start.elapsed().as_secs() < 30,
            "still measuring: {measured}"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn measure_reads_an_inner_part_and_the_distance_between_two() {
    let mut table = table();
    table.msg("inside:1/1");
    table.msg("measure");
    let alone = measured(&table);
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
    let two = measured(&table);
    assert!(
        two.contains("picks=2") && two.contains("Distance(20.0"),
        "{two}"
    );
    table.msg("inside:1/0");
    let one = measured(&table);
    assert!(one.contains("picks=1"), "a second press drops it: {one}");
}

#[test]
fn measure_follows_a_corner_of_an_inner_part_while_the_placed_assembly_stands() {
    let mut table = table();
    table.msg("escape");
    table.msg("measure");
    table.click_world([50.0, 110.0, 5.0]);
    let corner = |table: &WorkspaceHarness| {
        let measured = measured(table);
        assert!(measured.contains("picks=1"), "{measured}");
        let state = table.view_state();
        let [snap] = &state.view.picked_snaps[..] else {
            panic!("a corner is picked");
        };
        snap.point.at.to_array()
    };
    assert_eq!(corner(&table), [50.0, 110.0, 5.0]);

    let view = std::sync::Arc::clone(table.view());
    let assembly = view.open_data_by_id::<AssemblyModule>(table.data());
    let gearbox = assembly.unwrap().persistent.instances()[1].source;
    let assembly = view.open_data_by_id::<AssemblyModule>(gearbox);
    let bolt = &assembly.unwrap().persistent.instances()[1];
    let mut placement = bolt.placement;
    placement.translation[0] += 10.0;
    let change = AssemblyTransaction::EditInstance {
        id: bolt.id,
        change: InstanceChange::SetPlacement(placement),
    };
    table.change_elsewhere::<AssemblyModule>(gearbox, [change]);
    assert_eq!(corner(&table), [60.0, 110.0, 5.0]);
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

#[test]
fn a_second_finger_takes_back_only_the_current_move_drag() {
    use iced::touch::{Event, Finger};

    for open in [false, true] {
        let mut table = table();
        table.msg("part:2");
        if open {
            table.msg("move");
            table.msg("value:x=10");
        }
        let handle = |table: &WorkspaceHarness| table.view_state().inbox.manipulator.unwrap();
        let start = handle(&table);
        let middle = table.on_screen([start.placement.translation[0], 50.0, 2.5]);
        let arrow = middle + iced::Vector::new(30.0, 0.0);
        table.touch(Event::FingerPressed {
            id: Finger(1),
            position: arrow,
        });
        let dragged = arrow + iced::Vector::new(80.0, 0.0);
        table.touch(Event::FingerMoved {
            id: Finger(1),
            position: dragged,
        });
        assert!(table.has_dialog());
        assert_ne!(handle(&table).placement, start.placement);
        let beside = dragged + iced::Vector::new(0.0, 100.0);
        table.touch(Event::FingerPressed {
            id: Finger(2),
            position: beside,
        });
        assert_eq!(table.has_dialog(), open);
        assert_eq!(handle(&table), start);

        let height = table.view_state().view.camera.view_height();
        table.touch(Event::FingerMoved {
            id: Finger(1),
            position: dragged - iced::Vector::new(0.0, 30.0),
        });
        table.touch(Event::FingerMoved {
            id: Finger(2),
            position: beside + iced::Vector::new(0.0, 30.0),
        });
        assert!(table.view_state().view.camera.view_height() < height);
    }
}

#[test]
fn a_dropped_move_drag_leaves_undo_at_the_typing_before_it() {
    use iced::touch::{Event, Finger};

    let x = |table: &WorkspaceHarness| {
        let handle = table.view_state().inbox.manipulator.expect("Move is open");
        handle.placement.translation[0]
    };
    for travels in [true, false] {
        let mut table = table();
        table.msg("part:2");
        table.msg("move");
        table.msg("value:x=2*10");
        table.msg("accept");
        table.msg("part:2");
        table.msg("move");
        let before = x(&table);
        table.msg("value:x=10");
        let typed = x(&table);
        assert!((typed - before).abs() > 1.0);
        let middle = table.on_screen([typed, 50.0, 2.5]);
        let arrow = middle + iced::Vector::new(30.0, 0.0);
        let along = table.on_screen([typed + 1.0, 50.0, 2.5]) - middle;
        // Along the arrow, or right beside it so that it snaps to no travel at all.
        let dragged = arrow
            + if travels {
                along * (80.0 / along.x.hypot(along.y))
            } else {
                iced::Vector::new(along.y, -along.x) * (25.0 / along.x.hypot(along.y))
            };
        let (first, second) = (Finger(1), Finger(2));
        let beside = dragged + iced::Vector::new(0.0, 100.0);
        table.touch(Event::FingerPressed {
            id: first,
            position: arrow,
        });
        table.touch(Event::FingerMoved {
            id: first,
            position: dragged,
        });
        assert_eq!((x(&table) - typed).abs() > 1.0, travels);
        table.touch(Event::FingerPressed {
            id: second,
            position: beside,
        });
        assert!((x(&table) - typed).abs() < 1e-9);
        table.touch(Event::FingerLifted {
            id: second,
            position: beside,
        });
        table.touch(Event::FingerLifted {
            id: first,
            position: dragged,
        });
        assert!((x(&table) - typed).abs() < 1e-9);
        table.msg("undo");
        assert!((x(&table) - before).abs() < 1e-9);
    }
}

/// How many solids Export writes, `None` where it refuses.
fn exported(harness: &mut WorkspaceHarness) -> Option<usize> {
    let file = std::env::temp_dir().join(format!("cadara-inside-{}.step", Uuid::new_v4()));
    harness.msg(&format!("export:step:{}", file.display()));
    harness.finish_export();
    let text = std::fs::read_to_string(&file).ok()?;
    std::fs::remove_file(&file).expect("the export was written");
    Some(text.matches("MANIFOLD_SOLID_BREP(").count())
}

fn hidden(harness: &WorkspaceHarness) -> String {
    let line = line(harness, "inside").expect("an Assembly dumps what is inside");
    let rest = line.split_once("hidden=").expect("the hidden ones").1;
    rest.split_once(" unfolded=").expect("the rows").0.into()
}

#[test]
fn picking_an_inner_part_for_print_or_export_picks_its_whole_assembly() {
    let picked = |table: &WorkspaceHarness| {
        table
            .view_state()
            .inbox
            .part_picks
            .clone()
            .unwrap()
            .instances
    };
    for tool in ["print", "export"] {
        let mut table = table();
        let gearbox = path(&table, [1, 1])[0];
        open_list(&mut table, INNER);
        table.msg("pickchoose:1");
        table.msg(tool);
        assert_eq!(picked(&table), [gearbox]);
        table.msg("inside:1/1");
        assert!(picked(&table).is_empty());
        table.msg("inside:1/0");
        assert_eq!(picked(&table), [gearbox]);
        if tool == "export" {
            assert_eq!(exported(&mut table), Some(2));
        }
    }
}

#[test]
fn a_hidden_inner_part_is_out_of_picks_and_exports_of_its_assembly_only() {
    let mut table = table();
    assert_eq!(exported(&mut table), Some(5));
    table.msg("insidehide:1/1");
    assert_eq!(hidden(&table), r#"["Bolt 2 in Gearbox 2"]"#);
    assert_eq!(exported(&mut table), Some(4));

    table.click_world(INNER);
    assert_eq!(selected(&table), (0, vec![], 0), "nothing is left there");
    table.click_world([40.0, 0.0, 5.0]);
    assert_eq!(selected(&table).0, 1, "the other Gearbox shows its own");
    table.msg("escape");

    table.msg("insidehide:1/1");
    assert_eq!(hidden(&table), "[]");
    assert_eq!(exported(&mut table), Some(5));
    table.click_world(INNER);
    assert_eq!(selected(&table).0, 1);
}

#[test]
fn the_bar_shows_a_hidden_inner_part_again() {
    let mut table = table();
    table.show_side_panels();
    table.msg("inside:0/1");
    let hide = |harness: &WorkspaceHarness| line(harness, "suggestions").unwrap();
    assert!(hide(&table).ends_with(r#""Hide"]"#), "{}", hide(&table));
    table.msg("insidehide:0/1");
    assert!(hide(&table).ends_with(r#""Show"]"#), "{}", hide(&table));
    assert_eq!(
        selected(&table).1,
        [path(&table, [0, 1])],
        "it stays selected like a hidden part"
    );
}

#[test]
fn an_inner_part_stays_hidden_in_a_reopened_tab_and_through_undo_and_changes_of_its_assembly() {
    let mut table = table();
    let shown = table.data();
    table.msg("insidehide:0/1");
    let name = r#"["Bolt 2 in Gearbox"]"#;
    table.reopen();
    assert_eq!(hidden(&table), name);
    assert_eq!(exported(&mut table), Some(4));

    table.msg("undo");
    assert_eq!(hidden(&table), name, "Undo takes back the last insert");
    assert_eq!(exported(&mut table), Some(3));
    table.msg("redo");

    let gearbox = {
        let view = table.view();
        let data = view.open_data_by_id::<AssemblyModule>(shown).unwrap();
        data.persistent.instances()[0].source
    };
    table.show_tab_of(gearbox);
    assert_eq!(hidden(&table), "[]", "Gearbox itself shows it");
    assert_eq!(exported(&mut table), Some(2));
    insert(&mut table, BOLT, [80.0, 0.0]);
    table.show_tab_of(shown);
    assert_eq!(hidden(&table), name);
    assert_eq!(exported(&mut table), Some(6), "both Gearboxes gained one");
}

#[test]
fn export_and_print_need_a_body_shown_inside_a_placed_assembly() {
    let mut table = empty_table();
    insert(&mut table, GEARBOX, [0.0, 0.0]);
    table.msg("insidehide:0/0");
    table.msg("insidehide:0/1");
    let hint = Some("Show a part inside a placed assembly first");
    assert_eq!(table.export_tip(), hint);
    assert_eq!(table.print_tip(), hint);
    for tool in ["export", "print"] {
        table.msg(tool);
        assert!(!table.has_dialog());
    }
    table.msg("insidehide:0/0");
    table.msg("parthide:0");
    assert_eq!(table.export_tip(), None);
    assert_eq!(table.print_tip(), None);
}

#[test]
fn hiding_every_inner_part_leaves_nothing_to_export() {
    let mut table = table();
    table.msg("parthide:1");
    table.msg("parthide:2");
    table.msg("insidehide:0/0");
    assert_eq!(exported(&mut table), Some(1));
    table.msg("insidehide:0/1");
    assert_eq!(exported(&mut table), None);
}

#[test]
fn a_hidden_inner_part_takes_part_in_no_interference() {
    let mut table = table();
    insert(&mut table, BOLT, [50.0, 0.0]);
    let overlaps = |table: &mut WorkspaceHarness| {
        table.msg("interference");
        for _ in 0..500 {
            // Any message runs a frame, which takes over what the check found.
            table.msg("fit");
            if line(table, "interference").is_some_and(|l| !l.contains("running=true")) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        table.msg("fit");
        let found = line(table, "interference").expect("the panel is open");
        table.msg("interference");
        found
    };
    let with = overlaps(&mut table);
    assert!(with.contains("Gearbox+Bolt 2"), "{with}");
    table.msg("insidehide:0/1");
    let without = overlaps(&mut table);
    assert!(without.contains("overlaps=[]"), "{without}");
    let parts = |line: &str| line.split_whitespace().next().map(str::to_owned);
    assert_eq!(parts(&without).as_deref(), Some("parts=4"));
    table.msg("insidehide:0/0");
    let gone = overlaps(&mut table);
    assert_eq!(parts(&gone).as_deref(), Some("parts=3"), "{gone}");
}

#[test]
fn undo_leaves_a_view_showing_all_of_a_moved_assembly_but_its_hidden_parts() {
    let mut table = empty_table();
    insert(&mut table, BOLT, [0.0, -60.0]);
    insert(&mut table, BOLT, [0.0, 60.0]);
    insert(&mut table, GEARBOX, [0.0, 0.0]);
    table.msg("part:2");
    table.msg("move");
    table.msg("value:y=3");
    table.msg("accept");
    table.msg("insidehide:2/1");
    table.msg("escape");
    table.msg("view:top");
    table.msg("fit");
    let beside = table.on_screen([-20.0, 0.0, 5.0]);
    table.move_to(beside);
    let far_edge = |table: &WorkspaceHarness| table.on_screen([50.0, 0.0, 5.0]).x;
    for _ in 0..60 {
        if far_edge(&table) > 1290.0 {
            break;
        }
        table.scroll(1.0);
    }
    assert!(
        far_edge(&table) > 1290.0,
        "the hidden Bolt lies out of the view"
    );
    let camera = |table: &WorkspaceHarness| format!("{:?}", table.view_state().view.camera);
    let before = camera(&table);
    table.msg("undo");
    table.move_to(beside);
    assert_eq!(camera(&table), before);
}
