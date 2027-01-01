//! The Drawing workspace and the commands of assistants write the same changes for the same edit,
//! since both call `drawing_module::tool`. Where they differ on purpose the test says so.
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

mod common;

use assembly_module::AssemblyModule;
use cadara_lib::harness::ShellHarness;
use common::drawing::{
    drawing, number, on_screen, serial, showing, source_of, with_exploded_view, LID_OFF,
};
use design_tools::commands::drawing_edit::{base_view_id, Edit};
use design_tools::drawing_edit::{candidates, plan};
use design_tools::PlanError;
use drawing_module::tool::{Refusal, LARGEST_SCALE, NOTE_LINES, PAPER_SIDES, TITLE_LETTERS};
use drawing_module::{
    Direction, Drawing, DrawingModule, DrawingTransaction as Tx, Finite, Measures, NoteChange,
    SheetChange, Shows, Side, View, ViewChange,
};
use iced::Point;
use model_cache::ModelCache;
use modeling_module::operation::extrude::ExtrudeExtent;
use modeling_module::operation::hole::Hole;
use modeling_module::operation::sketch::{Plane, Point2D, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, Delete, ModelingTransaction};
use modeling_module::ModelingModule;
use project::ProjectView;
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

/// The project before an edit in the workspace, and what that edit wrote.
struct Edited {
    before: Arc<ProjectView>,
    drawing: Drawing,
    document: Uuid,
    written: Vec<Tx>,
}

/// Runs the messages of an edit in the workspace, a dialog with its Accept.
fn edited(shell: &mut ShellHarness, messages: &[&str]) -> Edited {
    edited_by(shell, |shell| {
        for message in messages {
            shell.workspace_msg(message);
            shell.settle();
        }
    })
}

fn edited_by(shell: &mut ShellHarness, edit: impl FnOnce(&mut ShellHarness)) -> Edited {
    let before = shell.project_view().expect("a tab is on screen");
    let data = shell.tab_data().expect("a tab is on screen");
    let was = drawing(shell);
    edit(shell);
    shell.settle();
    assert_ne!(drawing(shell), was, "the edit is written");
    let written = (shell.project().history_changes_in(data, false).iter())
        .filter_map(|change| change.transaction::<DrawingModule>())
        .map(|(_, change)| change.clone())
        .collect();
    let document = before.owner_of(data).expect("a document holds it").uuid();
    Edited {
        before,
        drawing: was,
        document,
        written,
    }
}

impl Edited {
    /// What the command `edit` writes in place of the workspace, for something new with the id
    /// `new`.
    fn commanded(&self, mut edit: Value, new: Uuid) -> Vec<Tx> {
        let sheet = self.drawing.sheets().first();
        if let Some(sheet) = sheet.filter(|_| edit["action"] != "add_sheet") {
            edit["sheet"] = json!(sheet.id);
        }
        let cache = ModelCache::new(modules::kinds());
        let read: Edit = serde_json::from_value(edit.clone()).expect("a command");
        plan(&self.before, &cache, self.document, &read, new)
            .unwrap_or_else(|why| panic!("{edit}: {why:?}"))
            .writes
    }

    fn agrees(&self, edit: Value) {
        assert_eq!(self.written, self.commanded(edit, Uuid::from_u128(1)));
    }

    /// That a command adds the same dimension of one edge with its number `at` a place, or where it
    /// goes without one.
    fn adds_dimension(&self, at: Option<[f64; 2]>) {
        let [Tx::AddDimension(new)] = &self.written[..] else {
            panic!("a dimension: {:?}", self.written)
        };
        let mut command = json!({"action": "add_dimension", "view": new.view});
        if let Some(at) = at {
            command["at_mm"] = json!(at);
        }
        self.agrees_on_picks(new.view, new.measures.items().count(), command, new.id);
    }

    /// That `command` writes the same with some `count` picks in `view`. The commands name an edge
    /// by a pick from their list, one of which is the clicked one.
    fn agrees_on_picks(&self, view: Uuid, count: usize, mut command: Value, new: Uuid) {
        let cache = ModelCache::new(modules::kinds());
        let listed = candidates(&self.before, &cache, self.document, Uuid::from_u128(5), 0);
        let listed = listed.expect("the views have edges");
        let rows = listed["items"].as_array().expect("a list").iter();
        let rows = rows.filter(|row| row["view"] == json!(view));
        let picks: Vec<&Value> = rows.map(|row| &row["selection"]).collect();
        let sets: Vec<Vec<&Value>> = match count {
            1 => picks.iter().map(|pick| vec![*pick]).collect(),
            _ => (picks.iter())
                .flat_map(|first| picks.iter().map(move |second| vec![*first, *second]))
                .filter(|pair| pair[0] != pair[1])
                .collect(),
        };
        command["sheet"] = json!(self.drawing.sheets()[0].id);
        let mut planned = sets.iter().filter_map(|picks| {
            command["picks"] = json!(picks);
            let command: Edit = serde_json::from_value(command.clone()).expect("a command");
            plan(&self.before, &cache, self.document, &command, new).ok()
        });
        assert!(
            planned.any(|planned| planned.writes == self.written),
            "one of {listed:#} measures {:?}",
            self.written
        );
    }

    fn view(&self, index: usize) -> Uuid {
        self.drawing.sheets()[0].views()[index].id
    }

    /// The view the edit added.
    fn added_view(&self) -> &View {
        let added = self.written.iter().find_map(|change| match change {
            Tx::AddView { view, .. } => Some(view),
            _ => None,
        });
        added.expect("the edit adds a view")
    }
}

fn document_of(shell: &ShellHarness, name: &str) -> Uuid {
    let view = shell.project_view().expect("a tab is on screen");
    let mut documents = view.documents();
    let found = documents.find(|document| document.name() == name);
    found.expect("the project holds it").id.uuid()
}

fn numbers(at: [Finite; 2]) -> [f64; 2] {
    at.map(Finite::get)
}

/// The shell with a new drawing of the plate, its front view on a sheet.
fn new_drawing() -> ShellHarness {
    let mut shell = showing("Plate");
    shell.msg("newdrawing");
    shell.settle();
    shell
}

#[test]
fn a_first_sheet_is_the_same() {
    let _serial = serial();
    let mut shell = showing("Plate");
    let source = document_of(&shell, "Plate");
    shell.msg("newemptydrawing");
    shell.settle();
    let dialog = ["baseview", "viewsource:1", "viewfrom:top", "accept"];
    let mut made = edited(&mut shell, &dialog);
    let [Tx::AddSheet(sheet), Tx::AddView { view, .. }] = &mut made.written[..] else {
        panic!("a sheet and its view: {:?}", made.written)
    };
    // A command takes the id of the first view from the sheet, so a replay makes the same one.
    view.id = base_view_id(sheet.id);
    let sheet = sheet.id;
    let command = json!({"action": "start_sheet", "source_document": source, "direction": "top"});
    assert_eq!(made.written, made.commanded(command, sheet));
}

#[test]
fn a_new_drawing_starts_with_the_sheet_of_the_command() {
    let _serial = serial();
    let mut shell = showing("Plate");
    let source = document_of(&shell, "Plate");
    shell.msg("newdrawing");
    shell.settle();
    let made = drawing(&shell).sheets()[0].clone();
    shell.msg("newemptydrawing");
    shell.settle();
    let dialog = ["baseview", "viewsource:1", "accept"];
    let empty = edited(&mut shell, &dialog);
    let command = json!({"action": "start_sheet", "source_document": source, "direction": "front"});
    let writes = empty.commanded(command, made.id);
    let [Tx::AddSheet(sheet), Tx::AddView { view, .. }] = &writes[..] else {
        panic!("a sheet and its view: {writes:?}")
    };
    assert_eq!(
        (&sheet.name, sheet.paper, sheet.landscape, sheet.scale),
        (&made.name, made.paper, made.landscape, made.scale)
    );
    assert_eq!(view.shows, made.views()[0].shows);
}

#[test]
fn a_new_base_view_is_the_same() {
    let _serial = serial();
    let mut shell = new_drawing();
    let source = document_of(&shell, "Plate");
    let made = edited(&mut shell, &["baseview", "viewfrom:top", "accept"]);
    let new = made.added_view();
    let Shows::Model { at, .. } = new.shows else {
        panic!("a base view shows a model")
    };
    let mut command = json!({
        "action": "add_base",
        "source_document": source,
        "direction": "top",
        "at_mm": numbers(at),
    });
    assert_eq!(made.written, made.commanded(command.clone(), new.id));
    // Without a place of its own it finds the same one.
    command["at_mm"] = json!("auto");
    assert_eq!(made.written, made.commanded(command, new.id));
}

/// The place a new base view takes on its own, which the command `auto` takes too.
fn free_place(shell: &mut ShellHarness) -> [f64; 2] {
    let source = document_of(shell, "Plate");
    let made = edited(shell, &["baseview", "viewfrom:left", "accept"]);
    let Shows::Model { at, .. } = made.added_view().shows else {
        panic!("a base view shows a model")
    };
    let command = json!({
        "action": "add_base",
        "source_document": source,
        "direction": "left",
        "at_mm": "auto",
    });
    let commanded = made.commanded(command, made.added_view().id);
    assert_eq!(made.written, commanded);
    shell.msg("undo");
    shell.settle();
    numbers(at)
}

#[test]
fn a_new_view_keeps_clear_of_the_same_marks() {
    let _serial = serial();
    let mut shell = new_drawing();
    let free = free_place(&mut shell);

    // The front view is as high as its scale below it is not: the free place lies below the view,
    // on the scale once the view has one of its own.
    let sheet = drawing(&shell).sheets()[0].clone();
    let front = sheet.views()[0].id;
    let move_front = |shell: &mut ShellHarness, at: [f64; 2]| {
        let at = at.map(|at| at.try_into().unwrap());
        let change = ViewChange::SetPlace(at);
        common::drawing::change_drawing(shell, Tx::EditView { id: front, change });
    };
    // Right of it is no room, so the new view goes below it.
    move_front(&mut shell, [sheet.border().high[0] - 45.0, 180.0]);
    let below = free_place(&mut shell);
    assert_ne!(below, free);
    let dialog = ["editview:0", "scale:21:20", "accept"];
    edited(&mut shell, &dialog);
    assert!(free_place(&mut shell)[1] < below[1], "past the scale");

    // The gap between the lines of a note is part of it.
    let lines = ["note", "typenote:1=Deburr", "typenote:8=all edges"];
    for message in lines {
        shell.workspace_msg(message);
    }
    shell.workspace_msg("accept");
    shell.settle();
    let note = drawing(&shell).sheets()[0].notes()[0].id;
    let [x, y] = below;
    let change = NoteChange::SetPlace([x, y + 20.0].map(|at| at.try_into().unwrap()));
    common::drawing::change_drawing(&mut shell, Tx::EditNote { id: note, change });
    assert_ne!(free_place(&mut shell), below);
}

#[test]
fn a_place_found_on_its_own_is_rounded() {
    let _serial = serial();
    let mut shell = new_drawing();
    let front = drawing(&shell).sheets()[0].views()[0].id;
    let change = ViewChange::SetPlace([70.123, 150.456].map(|at| at.try_into().unwrap()));
    common::drawing::change_drawing(&mut shell, Tx::EditView { id: front, change });
    // At a scale of its own no side of the front view is a round number of paper.
    edited(&mut shell, &["editview:0", "scale:1:3", "accept"]);
    for at in free_place(&mut shell) {
        assert!((at * 100.0 - (at * 100.0).round()).abs() < 1e-6, "{at}");
    }
}

#[test]
fn a_new_side_view_is_the_same_but_for_making_room() {
    let _serial = serial();
    let mut shell = new_drawing();
    let lines = ["editview:0", "hidden:on", "centers:off", "accept"];
    edited(&mut shell, &lines);
    let made = edited(&mut shell, &["selectview:0", "sideview", "accept"]);
    let (new, parent) = (made.added_view(), made.view(0));
    let Shows::Side {
        side: Side::Right, ..
    } = new.shows
    else {
        panic!("it has room on the right: {new:?}")
    };
    let command = json!({"action": "add_side", "parent": parent, "side": "right"});
    assert_eq!(made.written, made.commanded(command, new.id));

    // The dialog moves the front view when its new side has no room. A command never moves what it
    // does not name, and says in its reply that views lie on each other.
    let place = drawing(&shell).sheets()[0].room();
    // The view from the left lies on the right in first angle, where the border is near.
    let near = [place.high[0] - 45.0, place.middle()[1]];
    let front = drawing(&shell).sheets()[0].views()[0].id;
    common::drawing::change_drawing(
        &mut shell,
        Tx::EditView {
            id: front,
            change: ViewChange::SetPlace(near.map(|at| at.try_into().unwrap())),
        },
    );
    let dialog = ["selectview:0", "sideview", "viewside:left", "accept"];
    let made = edited(&mut shell, &dialog);
    let command = json!({"action": "add_side", "parent": front, "side": "left"});
    let commanded = made.commanded(command, made.added_view().id);
    assert!(matches!(
        made.written[0],
        Tx::EditView { id, change: ViewChange::SetPlace(_) } if id == front
    ));
    assert_eq!(made.written[1..], commanded);
}

#[test]
fn edits_of_a_view_are_the_same() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let dialog = [
        "editview:0",
        "hidden:on",
        "tangent:on",
        "centers:off",
        "axes:on",
        "scale:2:1",
        "accept",
    ];
    let made = edited(&mut shell, &dialog);
    made.agrees(json!({
        "action": "edit_view",
        "view": made.view(0),
        "hidden": true,
        "tangent": true,
        "centers": false,
        "center_lines": true,
        "scale": [2, 1],
    }));

    let made = edited(
        &mut shell,
        &["editview:0", "scale", "viewfrom:left", "accept"],
    );
    made.agrees(json!({
        "action": "edit_view",
        "view": made.view(0),
        "direction": "left",
        "scale": "inherit",
    }));

    let made = edited(&mut shell, &["deleteview:1"]);
    made.agrees(json!({"action": "delete_view", "view": made.view(1)}));
}

#[test]
fn another_model_in_a_view_is_the_same() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let source = document_of(&shell, "Two plates");
    let made = edited(&mut shell, &["editview:0", "viewsource:0", "accept"]);
    made.agrees(json!({
        "action": "edit_view",
        "view": made.view(0),
        "source_document": source,
    }));
    // The view showed no exploded view, so there is none to end.
    assert!(matches!(
        made.written[..],
        [Tx::EditView {
            change: ViewChange::SetSource(_),
            ..
        }]
    ));
}

#[test]
fn leaving_parts_out_is_the_same() {
    let _serial = serial();
    let (mut shell, assembly) = with_exploded_view();
    let view = shell.project_view().expect("a tab is on screen");
    let placed = view.open_data_by_id::<AssemblyModule>(assembly);
    let second = placed.expect("the Assembly").persistent.instances()[1].id;
    let made = edited(&mut shell, &["editview:0", "viewpart:1", "accept"]);
    made.agrees(json!({"action": "edit_view", "view": made.view(0), "left_out": [second]}));
    let made = edited(&mut shell, &["editview:0", "viewpart:all", "accept"]);
    made.agrees(json!({"action": "edit_view", "view": made.view(0), "left_out": []}));
}

/// Drags the middle of the view `name` by pixels.
fn drag(shell: &mut ShellHarness, name: &str, by: [f32; 2]) {
    let from = on_screen(shell, name);
    let path: Vec<_> = (0..=10u8)
        .map(|n| f32::from(n) / 10.0)
        .map(|part| Point::new(from.x + by[0] * part, from.y + by[1] * part))
        .collect();
    shell.drag_view(&path);
}

#[test]
fn a_drag_writes_what_the_command_with_its_place_does() {
    let _serial = serial();
    let mut shell = new_drawing();
    edited(&mut shell, &["selectview:0", "sideview", "accept"]);

    let made = edited_by(&mut shell, |shell| drag(shell, "Front", [50.0, 30.0]));
    let [Tx::EditView {
        change: ViewChange::SetPlace(at),
        ..
    }] = made.written[..]
    else {
        panic!("a new place: {:?}", made.written)
    };
    made.agrees(json!({
        "action": "edit_view",
        "view": made.view(0),
        "at_mm": numbers(at),
    }));

    let made = edited_by(&mut shell, |shell| drag(shell, "Right", [30.0, 10.0]));
    let [Tx::EditView {
        change: ViewChange::SetGap(gap),
        ..
    }] = made.written[..]
    else {
        panic!("a new gap: {:?}", made.written)
    };
    made.agrees(json!({
        "action": "edit_view",
        "view": made.view(1),
        "gap_mm": gap.get(),
    }));
}

#[test]
fn the_paper_the_scale_and_the_units_are_the_same() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    edited(&mut shell, &["note", "typenote:1=Weld", "accept"]);
    let dialog = [
        "editsheet",
        "paper:a3",
        "landscape:off",
        "scale:1:2",
        "angle:third",
        "lengths:inch",
        "accept",
    ];
    let made = edited(&mut shell, &dialog);
    made.agrees(json!({
        "action": "set_sheet",
        "paper": "a3",
        "landscape": false,
        "scale": [1, 2],
        "projection_angle": "third",
        "length_unit": "inch",
    }));

    let dialog = [
        "editsheet",
        "paper:custom",
        "typewidth:500",
        "typeheight:333.333",
        "accept",
    ];
    let made = edited(&mut shell, &dialog);
    made.agrees(json!({
        "action": "set_sheet",
        "paper": {"width_mm": 500.0, "height_mm": 333.333},
    }));

    // Another typed size changes nothing but the paper, also when it is picked again first.
    let dialog = [
        "editsheet",
        "paper:custom",
        "typewidth:300",
        "typeheight:420",
        "accept",
    ];
    let made = edited(&mut shell, &dialog);
    made.agrees(json!({
        "action": "set_sheet",
        "paper": {"width_mm": 300.0, "height_mm": 420.0},
    }));
    let lies = |change: &Tx| {
        let Tx::EditSheet { change, .. } = change else {
            return false;
        };
        matches!(change, SheetChange::SetLandscape(_))
    };
    assert!(!made.written.iter().any(lies), "{:?}", made.written);
    let dialog = ["editsheet", "paper:custom", "typewidth:500", "accept"];
    edited(&mut shell, &dialog);

    // Named paper lies as the typed sides did.
    let made = edited(&mut shell, &["editsheet", "paper:a4", "accept"]);
    assert!(drawing(&shell).sheets()[0].landscape);
    made.agrees(json!({"action": "set_sheet", "paper": "a4"}));
}

#[test]
fn the_texts_of_the_title_block_and_notes_are_the_same() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let dialog = ["edittitle", "typetitle:number=EB-02", "accept"];
    let made = edited(&mut shell, &dialog);
    made.agrees(json!({"action": "set_title", "field": "number", "text": "EB-02"}));

    let dialog = [
        "note",
        "typenote:1=Deburr",
        "typenote:3=all edges",
        "accept",
    ];
    let made = edited(&mut shell, &dialog);
    let [Tx::AddNote { note, .. }] = &made.written[..] else {
        panic!("a note: {:?}", made.written)
    };
    let command = json!({"action": "add_note", "text": "Deburr\n\nall edges"});
    assert_eq!(made.written, made.commanded(command, note.id));

    let made = edited(&mut shell, &["editnote:0", "typenote:3=", "accept"]);
    let note = made.drawing.sheets()[0].notes()[0].id;
    made.agrees(json!({"action": "edit_note", "note": note, "text": "Deburr"}));
    let made = edited(&mut shell, &["deletenote:0"]);
    made.agrees(json!({"action": "delete_note", "note": note}));
}

/// Clicks the places `off` millimeters of paper from the middle of the view `name`.
fn click(shell: &mut ShellHarness, name: &str, places: &[[f64; 2]]) {
    for off in places {
        let middle = on_screen(shell, name);
        let zoom = number(&shell.dump()[0], "zoom=");
        #[expect(clippy::cast_possible_truncation, reason = "pixels")]
        let [x, y] = off.map(|off| (off * zoom) as f32);
        shell.click_view(Point::new(middle.x + x, middle.y - y));
    }
}

#[test]
fn dimensions_are_the_same() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    // The lower edge of the plate, then where its number goes.
    let made = edited_by(&mut shell, |shell| {
        shell.workspace_msg("dimension");
        click(shell, "Top", &[[0.0, -25.0], [0.0, -35.0]]);
        shell.key("Escape");
    });
    let [Tx::AddDimension(new)] = &made.written[..] else {
        panic!("a dimension: {:?}", made.written)
    };
    let middle = made
        .drawing
        .places(made.drawing.sheets()[0].id, |_| [0.0; 2]);
    let (_, middle) = *(middle.iter().find(|(id, _)| *id == new.view)).expect("it is placed");
    let anchor = [0.0, -25.0];
    let at = [0, 1].map(|axis| middle[axis] + anchor[axis] + new.at[axis].get());
    made.adds_dimension(Some(at));

    let id = new.id;
    let made = edited(&mut shell, &["editdimension:0", "decimals:3", "accept"]);
    made.agrees(json!({"action": "edit_dimension", "dimension": id, "decimals": 3}));

    // Both write the kind before the digits, since the first change names the undo step. Two
    // circles have several kinds.
    edited_by(&mut shell, |shell| {
        shell.workspace_msg("dimension");
        click(shell, "Top", &[[-21.0, -10.0], [21.0, 10.0], [0.0, 32.0]]);
        shell.key("Escape");
    });
    let dialog = [
        "editdimension:1",
        "dimkind:vertical",
        "decimals:1",
        "accept",
    ];
    let made = edited(&mut shell, &dialog);
    made.agrees(json!({
        "action": "edit_dimension",
        "dimension": made.drawing.sheets()[0].dimensions()[1].id,
        "kind": "vertical",
        "decimals": 1,
    }));

    // The first one is a length.
    let set = |shell: &mut ShellHarness, messages: &[&str], fields: Value| {
        let dialog: Vec<_> = (["editdimension:0"].iter())
            .chain(messages)
            .chain(["accept"].iter())
            .copied()
            .collect();
        let mut edit = json!({"action": "edit_dimension", "dimension": id});
        let all = edit.as_object_mut().unwrap();
        all.extend(fields.as_object().unwrap().clone());
        edited(shell, &dialog).agrees(edit);
    };
    set(
        &mut shell,
        &["tolerance:symmetric", "typedimension:symmetric=0.05"],
        json!({"tolerance": {"symmetric_mm": 0.05}}),
    );
    set(
        &mut shell,
        &[
            "tolerance:limits",
            "typedimension:upper=0,2",
            "typedimension:lower=-0.1",
            "typedimension:before= 2x ",
        ],
        json!({
            "tolerance": {"upper_mm": 0.2, "lower_mm": -0.1},
            "text": {"before": " 2x "},
        }),
    );
    set(
        &mut shell,
        &["tolerance:fit", "typedimension:fit=H7 / g6"],
        json!({"tolerance": {"fit": "H7 / g6"}}),
    );
    // The tolerance leaves with the number in both.
    set(
        &mut shell,
        &["dimnumber:own", "typedimension:text=see note"],
        json!({"text": {"instead": "see note"}}),
    );
    set(
        &mut shell,
        &["dimnumber:measured"],
        json!({"text": "measured"}),
    );

    let made = edited(&mut shell, &["deletedimension:0"]);
    made.agrees(json!({"action": "delete_dimension", "dimension": id}));
}

#[test]
fn the_number_of_a_new_dimension_goes_to_the_same_side() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let sheet = drawing(&shell).sheets()[0].clone();
    let place = |shell: &mut ShellHarness, looking: Direction, at: [f64; 2]| {
        let shown = |view: &&View| matches!(view.shows, Shows::Model { direction, .. } if direction == looking);
        let id = sheet.views().iter().find(shown).unwrap().id;
        let change = ViewChange::SetPlace(at.map(|at| at.try_into().unwrap()));
        common::drawing::change_drawing(shell, Tx::EditView { id, change });
    };
    let placed = |shell: &mut ShellHarness| {
        let made = edited_by(shell, |shell| {
            shell.workspace_msg("dimension");
            click(shell, "Top", &[[0.0, -25.0]]);
            shell.workspace_msg("accept");
            shell.key("Escape");
        });
        made.adds_dimension(None);
        let [Tx::AddDimension(new)] = &made.written[..] else {
            panic!("a dimension: {:?}", made.written)
        };
        new.at[1].get()
    };
    // Below the top view is room for it.
    place(&mut shell, Direction::Front, [70.0, 150.0]);
    place(&mut shell, Direction::Iso, [70.0, 80.0]);
    let high = sheet.title_block().high[1];
    place(&mut shell, Direction::Top, [200.0, high + 60.0]);
    assert!(placed(&mut shell) < 0.0);
    shell.msg("undo");
    // On the title block it goes above, unless something is there.
    place(&mut shell, Direction::Top, [200.0, high + 27.0]);
    assert!(placed(&mut shell) > 50.0);
    assert!(placed(&mut shell) < 0.0, "on the first one");
}

#[test]
fn an_exploded_view_is_shown_and_ended_alike() {
    let _serial = serial();
    let (mut shell, _) = with_exploded_view();
    let [plate, plates] = ["Plate", "Two plates"].map(|name| document_of(&shell, name));
    let made = edited(&mut shell, &["editview:0", "viewexploded:0", "accept"]);
    let view = made.view(0);
    let command = |explosion: Value| {
        json!({
            "action": "set_explosion",
            "view": view,
            "source_document": plates,
            "explosion": explosion,
        })
    };
    made.agrees(command(json!(LID_OFF)));
    let made = edited(&mut shell, &["editview:0", "viewexploded:off", "accept"]);
    made.agrees(command(json!("assembled")));

    // Another source ends the exploded view of the last one, so its own comes after it.
    edited(&mut shell, &["editview:0", "viewsource:1", "accept"]);
    let dialog = ["editview:0", "viewsource:0", "viewexploded:0", "accept"];
    let made = edited(&mut shell, &dialog);
    assert_eq!(made.written.len(), 2, "{:?}", made.written);
    made.agrees(json!({
        "action": "edit_view",
        "view": view,
        "source_document": plates,
        "explosion": LID_OFF,
    }));
    let made = edited(&mut shell, &["editview:0", "viewsource:1", "accept"]);
    made.agrees(json!({"action": "edit_view", "view": view, "source_document": plate}));
}

#[test]
fn a_side_view_turns_to_another_side_alike_and_keeps_its_view_from_iso() {
    let _serial = serial();
    let mut shell = new_drawing();
    edited(&mut shell, &["selectview:0", "sideview", "accept"]);
    let made = edited(&mut shell, &["editview:1", "viewside:left", "accept"]);
    made.agrees(json!({"action": "edit_view", "view": made.view(1), "side": "left"}));

    // The dialog says why it does not take it, and the command says the same.
    let before = drawing(&shell);
    shell.workspace_msg("editview:0");
    let why = Refusal::HasSides.text();
    assert!(shell.shows_text(why), "{:#?}", shell.texts());
    shell.workspace_msg("cancel");
    assert_eq!(drawing(&shell), before);
    let command = json!({
        "action": "edit_view",
        "sheet": before.sheets()[0].id,
        "view": made.view(0),
        "direction": "iso",
    });
    let command: Edit = serde_json::from_value(command).expect("a command");
    let view = shell.project_view().expect("a tab is on screen");
    let cache = ModelCache::new(modules::kinds());
    let refused = plan(&view, &cache, made.document, &command, Uuid::from_u128(1)).err();
    let Some(PlanError::Input(reason)) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(reason, why);
}

#[test]
fn an_angle_is_the_same() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let made = edited_by(&mut shell, |shell| {
        shell.workspace_msg("dimension");
        // Two edges with a corner between them, then the place of the number.
        let places = [[10.0, 25.0], [40.0, 0.0], [30.0, 15.0]];
        click(shell, "Top", &places);
        shell.key("Escape");
    });
    let [Tx::AddDimension(new)] = &made.written[..] else {
        panic!("a dimension: {:?}", made.written)
    };
    assert!(matches!(new.measures, Measures::Angle { .. }));
    let sheet = made.drawing.sheets()[0].id;
    let places = made.drawing.places(sheet, |_| [0.0; 2]);
    let (_, middle) = *(places.iter().find(|(id, _)| *id == new.view)).expect("it is placed");
    // The place of an angle counts from its corner.
    let corner = [40.0, 25.0];
    let at = [0, 1].map(|axis| middle[axis] + corner[axis] + new.at[axis].get());
    made.adds_dimension(Some(at));
}

/// Drills a hole 6 mm wide through the middle of the plate as the step `step`, or takes it out.
fn drill(shell: &mut ShellHarness, step: u128, out: bool) {
    let part = source_of(shell, "Plate");
    let (id, name) = (Uuid::from_u128(step), "Hole 1".to_owned());
    let change = if out {
        ModelingTransaction::Delete(Delete { id, name })
    } else {
        ModelingTransaction::Create(Create {
            id,
            before: None,
            name,
            operation: ModelingOperation::Hole(Hole {
                plane: SketchPlane::World(Plane::XY),
                centers: vec![Point2D::new(0.0, 0.0)],
                extent: ExtrudeExtent::ThroughAll,
                drill: None,
                ..Hole::new(6.0)
            }),
            part_number: None,
            folder: None,
            joins_touching: true,
        })
    };
    shell.change_project(|view, cb| {
        let part = view.open_data_by_id::<ModelingModule>(part);
        (part.expect("the project holds the part")).apply_persistent(change, cb);
    });
    shell.settle();
}

#[test]
fn a_doubted_dimension_is_confirmed_and_a_lost_one_picked_again_alike() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    drill(&mut shell, 7, false);
    let made = edited_by(&mut shell, |shell| {
        shell.workspace_msg("dimension");
        click(shell, "Top", &[[3.0, 0.0], [10.0, 12.0]]);
        shell.key("Escape");
    });
    let [Tx::AddDimension(new)] = &made.written[..] else {
        panic!("a dimension: {:?}", made.written)
    };
    drill(&mut shell, 7, true);
    drill(&mut shell, 8, false);
    let made = edited(&mut shell, &["looksright:0"]);
    made.agrees(json!({"action": "confirm_dimension", "dimension": new.id}));

    drill(&mut shell, 8, true);
    let made = edited_by(&mut shell, |shell| {
        shell.workspace_msg("pickagain:0");
        click(shell, "Top", &[[-21.0, 10.0]]);
        shell.workspace_msg("accept");
    });
    let command = json!({"action": "repick_dimension", "dimension": new.id});
    made.agrees_on_picks(new.view, 1, command, new.id);
}

#[test]
fn commands_keep_the_bounds_of_the_tool() {
    let id = Uuid::from_u128(1);
    let valid = |command: Value| {
        let command: Edit = serde_json::from_value(command).expect("a command");
        command.valid()
    };
    let paper = |side: f64| {
        let paper = json!({"width_mm": side, "height_mm": 210});
        valid(json!({"action": "set_sheet", "sheet": id, "paper": paper}))
    };
    let [shortest, longest] = PAPER_SIDES;
    assert!(paper(shortest) && paper(longest));
    assert!(!paper(shortest - 0.1) && !paper(longest + 0.1));
    let scale =
        |model: u32| valid(json!({"action": "set_sheet", "sheet": id, "scale": [1, model]}));
    assert!(scale(LARGEST_SCALE) && !scale(LARGEST_SCALE + 1) && !scale(0));
    let title = |letters: usize| {
        let text = "a".repeat(letters);
        valid(json!({"action": "set_title", "sheet": id, "field": "title", "text": text}))
    };
    assert!(title(TITLE_LETTERS) && !title(TITLE_LETTERS + 1));
    let note = |lines: usize| {
        let text = vec!["a"; lines].join("\n");
        valid(json!({"action": "add_note", "sheet": id, "text": text}))
    };
    assert!(note(NOTE_LINES) && !note(NOTE_LINES + 1));
}

#[test]
fn sheets_are_added_named_and_moved_alike() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let source = document_of(&shell, "Plate");
    let dialog = ["newsheet", "viewfrom:top", "accept"];
    let mut made = edited(&mut shell, &dialog);
    let [Tx::AddSheet(sheet), Tx::AddView { view, .. }] = &mut made.written[..] else {
        panic!("a sheet and its view: {:?}", made.written)
    };
    view.id = base_view_id(sheet.id);
    let sheet = sheet.id;
    let command = json!({"action": "add_sheet", "source_document": source, "direction": "top"});
    assert_eq!(made.written, made.commanded(command, sheet));

    // The commands of these name the first sheet.
    let dialog = ["editsheet:0", "typesheetname:Overview", "accept"];
    let made = edited(&mut shell, &dialog);
    made.agrees(json!({"action": "rename_sheet", "name": "Overview"}));
    let made = edited(&mut shell, &["showsheet:0", "movesheet:1"]);
    made.agrees(json!({"action": "move_sheet", "position": 2}));
}
