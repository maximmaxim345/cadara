//! The Drawing workspace and the commands of assistants write the same changes for the same edit,
//! since both call `drawing_module::tool`. Where they differ on purpose the test says so.
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

mod common;

use cadara_lib::harness::ShellHarness;
use common::drawing::{drawing, number, on_screen, serial, showing};
use design_tools::commands::drawing_edit::{base_view_id, Edit};
use design_tools::drawing_edit::{candidates, plan};
use drawing_module::{
    Drawing, DrawingModule, DrawingTransaction as Tx, Finite, Shows, Side, View, ViewChange,
};
use iced::Point;
use model_cache::ModelCache;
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
        if let Some(sheet) = self.drawing.sheets().first() {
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
    let dialog = ["baseview", "viewsource:0", "viewfrom:top", "accept"];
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
    let dialog = ["baseview", "viewsource:0", "accept"];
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
    let made = edited(&mut shell, &["editview:0", "viewsource:1", "accept"]);
    made.agrees(json!({
        "action": "edit_view",
        "view": made.view(0),
        "source_document": source,
    }));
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
fn dimensions_are_the_same_but_for_the_order_of_their_edits() {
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
    // The commands name an edge by a pick from their list, one of which is the clicked one.
    let cache = ModelCache::new(modules::kinds());
    let listed = candidates(&made.before, &cache, made.document, Uuid::from_u128(5), 0);
    let listed = listed.expect("the views have edges");
    let picks = listed["items"].as_array().expect("a list").iter();
    let sheet = made.drawing.sheets()[0].id;
    let mut planned = picks
        .filter(|row| row["view"] == json!(new.view))
        .filter_map(|row| {
            let command = json!({
                "action": "add_dimension",
                "sheet": sheet,
                "view": new.view,
                "picks": [row["selection"]],
                "at_mm": at,
            });
            let command: Edit = serde_json::from_value(command).expect("a command");
            plan(&made.before, &cache, made.document, &command, new.id).ok()
        });
    assert!(
        planned.any(|planned| planned.writes == made.written),
        "one of {listed:#} measures {:?}",
        made.written
    );

    let id = new.id;
    let made = edited(&mut shell, &["editdimension:0", "decimals:3", "accept"]);
    made.agrees(json!({"action": "edit_dimension", "dimension": id, "decimals": 3}));

    // Another kind with other digits is the same edit, but the first change names the undo step:
    // the dialog writes the kind first and the command the digits. Two circles have several kinds.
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
    let mut made = edited(&mut shell, &dialog);
    let command = json!({
        "action": "edit_dimension",
        "dimension": made.drawing.sheets()[0].dimensions()[1].id,
        "kind": "vertical",
        "decimals": 1,
    });
    made.written.reverse();
    made.agrees(command);

    let made = edited(&mut shell, &["deletedimension:0"]);
    made.agrees(json!({"action": "delete_dimension", "dimension": id}));
}
