//! Duplicate on the Projects page and in the title menu (`docs/specs/duplicate.md` section 8).
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

mod session_shells;

use cadara_lib::harness::ShellHarness;
use materials::MaterialChange;
use modeling_module::body::BodyId;
use modeling_module::expression::Parameter;
use modeling_module::persistent_data::{ModelingTransaction, SetBodyMaterial};
use modeling_module::ModelingModule;
use project::{BranchId, ChangeBuilder, DataId, Project, ProjectView};
use session_shells::common::App;
use session_shells::{dumped, Hosted};
use std::sync::{Mutex, MutexGuard, PoisonError};

fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The shell showing a new empty project.
fn empty_project() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell
}

/// Makes a Part named `name` in the shown project and goes back to the page.
fn new_part(shell: &mut ShellHarness, name: &str) {
    shell.msg("newdoc");
    shell.msg(&format!("docname:{name}"));
    shell.msg("doccommit");
    shell.msg("tab:0");
}

/// The id the page dump names for its selected document.
fn selected_id(shell: &ShellHarness) -> String {
    let dump = shell.document_dump();
    dump.split('"')
        .nth(2)
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or_else(|| panic!("no document selected: {dump}"))
        .to_string()
}

#[test]
fn a_row_copy_takes_the_first_free_number_is_selected_and_undoes_and_redoes() {
    let _serial = serial();
    let mut shell = empty_project();
    new_part(&mut shell, "Bracket");
    new_part(&mut shell, "Bracket (2)");
    shell.msg("newfolder:Bracket (3)");
    shell.msg("filter:bracket");

    shell.msg("duplicaterow:0");
    let dump = shell.document_dump();
    assert!(
        dump.starts_with("debug dump page: selected document \"Bracket (4)\"")
            && dump.ends_with("in \"/\" filter \"bracket\""),
        "{dump}"
    );
    let copy = selected_id(&shell);

    shell.key("F2");
    shell.msg("draft:Holder");
    shell.msg("submitdraft");
    assert!(shell.document_dump().contains("\"Holder\""));
    shell.command_key("z");
    assert!(shell.document_dump().contains("\"Bracket (4)\""));
    shell.command_key("z");
    assert_eq!(
        shell.shown_notice().as_deref(),
        Some("Undid creating Bracket (4)")
    );
    let dump = shell.document_dump();
    assert!(
        dump.starts_with("debug dump page: selected nothing"),
        "Undo takes the copy and its selection back: {dump}"
    );
    shell.command_key("y");
    shell.msg("opendoc:2");
    assert!(
        shell
            .document_dump()
            .starts_with(&format!("debug dump document: \"Bracket (4)\" {copy} ")),
        "Redo brings the same copy back: {}",
        shell.document_dump()
    );
}

#[test]
fn a_row_copy_below_the_fold_is_scrolled_into_view() {
    let _serial = serial();
    let mut shell = empty_project();
    for n in 1..=24 {
        new_part(&mut shell, &format!("Row {n:02}"));
    }

    shell.ui_msg("duplicaterow:23");

    assert!(shell.document_dump().contains("\"Row 24 (2)\""));
    let (scrolled, shown) = shell.page_scroll().expect("the copy's row is selected");
    assert!(
        scrolled > 0.0 && shown,
        "scrolled {scrolled}, shown {shown}"
    );
}

#[test]
fn a_filter_hiding_the_copy_is_cleared() {
    let _serial = serial();
    let mut shell = empty_project();
    new_part(&mut shell, "Bracket");
    new_part(&mut shell, "Bracket (2)");
    shell.msg("filter:(2)");

    shell.msg("duplicaterow:1");

    let dump = shell.document_dump();
    assert!(
        dump.contains("\"Bracket (3)\"") && dump.ends_with("filter \"\""),
        "{dump}"
    );
}

#[test]
fn a_copy_from_the_title_menu_opens_in_a_new_tab_and_the_original_stays() {
    let _serial = serial();
    let mut shell = empty_project();
    new_part(&mut shell, "Bracket");
    shell.msg("opendoc:0");

    shell.msg("duplicate");

    let dump = shell.document_dump();
    assert!(
        dump.starts_with("debug dump document: \"Bracket (2)\"")
            && dump.ends_with("in \"/\" duplicated true"),
        "{dump}"
    );
    shell.msg("tab:1");
    let dump = shell.document_dump();
    assert!(
        dump.starts_with("debug dump document: \"Bracket\"")
            && dump.ends_with("in \"/\" duplicated false"),
        "{dump}"
    );
}

#[test]
fn a_copy_of_a_document_deleted_meanwhile_fails_and_keeps_the_page() {
    let _serial = serial();
    let mut shell = empty_project();
    new_part(&mut shell, "Bracket");
    new_part(&mut shell, "Plate");
    shell.msg("docmenu:0");
    shell.delete_behind(0);
    let selected = shell.document_dump();

    shell.click_text("Duplicate");

    assert_eq!(
        shell.shown_notice().as_deref(),
        Some("Duplicating failed. The document no longer exists.")
    );
    assert_eq!(shell.document_dump(), selected);
    shell.msg("opendoc:0");
    assert!(shell
        .document_dump()
        .starts_with("debug dump document: \"Plate\""));
}

/// The page with `Table`, an Assembly whose inline part is a 40 x 25 x 5 mm plate, and its
/// copy `Table (2)` made from the row, the copy's inline part open in a tab.
fn table_copy_with_its_part_open() -> ShellHarness {
    let mut shell = empty_project();
    shell.msg("newassembly");
    shell.msg("docname:Table");
    shell.msg("doccommit");
    shell.workspace_msg("newpart");
    shell.msg("backtohost");
    shell.workspace_msg("partopen:0");
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    shell.workspace_msg("tool:rect");
    shell.workspace_msg("finish");
    shell.msg("tab:0");
    shell.msg("duplicaterow:0");
    shell.msg("opendoc:1");
    assert!(shell.document_dump().contains("\"Table (2)\""));
    shell.workspace_msg("partopen:0");
    assert_eq!(shell.tab_kind(), Some("Part"));
    shell
}

const KEPT: &str =
    "Table (2) was changed since it was made, so Undo can't take it back. Delete it instead.";

/// Ctrl/Cmd+Z on the page, then whether `Table (2)` is still a document.
fn undo_on_the_page(shell: &mut ShellHarness) -> bool {
    shell.msg("tab:0");
    shell.command_key("z");
    shell
        .document_names()
        .iter()
        .any(|name| name == "Table (2)")
}

#[test]
fn undo_on_the_page_keeps_a_copy_changed_since_it_was_made() {
    let _serial = serial();
    let mut shell = table_copy_with_its_part_open();
    shell.workspace_msg("addparam:width=12 mm");
    assert!(undo_on_the_page(&mut shell));
    assert_eq!(shell.shown_notice().as_deref(), Some(KEPT));
}

#[test]
fn undo_on_the_page_keeps_a_copy_with_a_draft_open_or_kept() {
    let _serial = serial();
    let mut shell = table_copy_with_its_part_open();
    shell.workspace_msg("add:sketch");
    assert!(undo_on_the_page(&mut shell));
    assert_eq!(shell.shown_notice().as_deref(), Some(KEPT));

    // The tabs: Table, its Leg, Table (2) and the copy's Leg.
    assert_eq!(shell.tab_count(), 4);
    shell.msg("closetab:4");
    assert_eq!(shell.tab_count(), 3);
    assert!(undo_on_the_page(&mut shell));
    assert_eq!(shell.shown_notice().as_deref(), Some(KEPT));
}

#[test]
fn undo_on_the_page_takes_back_a_copy_whose_camera_alone_moved() {
    let _serial = serial();
    let mut shell = table_copy_with_its_part_open();
    shell.workspace_msg("view:top");
    shell.msg("tab:3");
    assert!(shell.document_dump().contains("\"Table (2)\""));
    shell.workspace_msg("view:top");
    assert!(!undo_on_the_page(&mut shell));
    assert_eq!(
        shell.shown_notice().as_deref(),
        Some("Undid creating Table (2)")
    );
}

const COPY: &str = "Workshop (2)";

fn copy_in(view: &ProjectView) -> Option<DataId> {
    let mut documents = view.documents();
    let copy = documents.find(|document| document.name() == COPY)?;
    Some(copy.primary())
}

/// The value of the parameter `width` of the copy the shell shows.
fn width(shell: &ShellHarness) -> Option<String> {
    let view = shell.project_view()?;
    let part = view.open_data_by_id::<ModelingModule>(copy_in(&view)?)?;
    let width = part.persistent.parameters().first()?;
    Some(width.expression.text.clone())
}

fn guest(alex: &mut App) -> &mut Project {
    alex.project.as_mut().unwrap()
}

/// The shell hosts a Part and its copy. Alex sets the copy's width on a branch of their own,
/// merges that into Main and takes the width back on the branch. Gives the branch as well.
fn copy_edited_through_a_merge(test: &str) -> (Hosted, DataId, BranchId) {
    let mut both = Hosted::joined(test, "shared");
    duplicated(&mut both);

    let reg = modules::registry();
    let project = guest(&mut both.alex);
    let copy = primary_of(project, COPY);
    let tall = BranchId::new();
    project.create_branch(tall, "Tall", &reg).unwrap();
    project.open_branch(tall);
    let view = project.create_view(&reg).unwrap();
    let mut changes = ChangeBuilder::from(&view);
    let part = view.open_data_by_id::<ModelingModule>(copy).unwrap();
    let width = Parameter::new("width", "12 mm");
    part.apply_persistent(ModelingTransaction::SetParameter(width), &mut changes);
    project.apply_changes_in(changes, copy, &reg).unwrap();
    project.open_branch(BranchId::main());
    let taken = project.heads();
    project
        .merge_branch_at(tall, BranchId::main(), taken)
        .unwrap();
    project.open_branch(tall);
    project.undo_in(copy);
    both.alex.save();
    both.arrived();
    (both, copy, tall)
}

#[test]
fn undo_on_the_page_keeps_a_copy_with_work_of_another_person_that_a_merge_brought() {
    let _serial = serial();
    let (mut both, _, tall) = copy_edited_through_a_merge("duplicate-merged-work");
    assert_eq!(width(&both.shell).as_deref(), Some("12 mm"));

    assert!(is_kept(&mut both.shell));
    assert_eq!(width(&both.shell).as_deref(), Some("12 mm"));

    // Main takes what Alex undid on Tall too, and nothing changes the copy anymore.
    let project = guest(&mut both.alex);
    project.open_branch(BranchId::main());
    let taken = project.heads();
    project
        .merge_branch_at(tall, BranchId::main(), taken)
        .unwrap();
    both.alex.save();
    both.arrived();
    assert_eq!(width(&both.shell), None);
    assert!(!is_kept(&mut both.shell));
}

fn primary_of(project: &Project, name: &str) -> DataId {
    let view = project.create_view(&modules::registry()).unwrap();
    let mut documents = view.documents();
    documents.find(|d| d.name() == name).unwrap().primary()
}

/// Duplicates the first document from its row and waits until Alex has the copy.
fn duplicated(both: &mut Hosted) {
    both.shell.msg("tab:0");
    both.shell.msg("duplicaterow:0");
    both.until("the copy", |_, alex, _| alex.parts().len() == 2);
}

/// Ctrl/Cmd+Z on the page, then whether the copy is still there, which the page explains.
fn is_kept(shell: &mut ShellHarness) -> bool {
    shell.msg("tab:0");
    shell.command_key("z");
    let kept = shell.document_names().iter().any(|name| name == COPY);
    let says = format!(
        "{COPY} was changed since it was made, so Undo can't take it back. Delete it instead."
    );
    assert_eq!(shell.shown_notice() == Some(says), kept);
    kept
}

/// Alex commits what `plan` makes of the view and the library in the undo history of `scope`,
/// that of the library while `None`.
fn alex_writes(
    both: &mut Hosted,
    scope: Option<DataId>,
    plan: impl FnOnce(&ProjectView, DataId, &mut ChangeBuilder),
) {
    let library = materials::library_id(guest(&mut both.alex));
    both.alex_writes(scope.unwrap_or(library), |view, changes| {
        plan(view, library, changes);
    });
}

/// The shell hosts a Part with a body of PLA and its copy. Gives both.
fn copy_of_pla(test: &str) -> (Hosted, [DataId; 2]) {
    let mut both = Hosted::joined(test, "shared");
    let pla = materials::built_in_named("PLA").unwrap().id;
    alex_writes(&mut both, None, |view, library, changes| {
        assert!(materials::plan_use(view, library, pla, changes).unwrap());
    });
    let original = primary_of(guest(&mut both.alex), "Workshop");
    alex_writes(&mut both, Some(original), |view, _, changes| {
        let id = BodyId {
            step: uuid::Uuid::new_v4(),
            seed: None,
            index: 0,
        };
        let material = Some(pla);
        let set = ModelingTransaction::SetBodyMaterial(SetBodyMaterial { id, material });
        let part = view.open_data_by_id::<ModelingModule>(original).unwrap();
        part.apply_persistent(set, changes);
    });
    duplicated(&mut both);
    let copy = primary_of(guest(&mut both.alex), COPY);
    (both, [original, copy])
}

/// How many bodies of `part` have a material.
fn with_material(shell: &ShellHarness, part: DataId) -> usize {
    let view = shell.project_view().unwrap();
    let part = view.open_data_by_id::<ModelingModule>(part).unwrap();
    let given = part.persistent.body_materials().iter();
    given.filter(|(_, material)| material.is_some()).count()
}

#[test]
fn undo_on_the_page_keeps_a_copy_somebody_changed_from_another_part() {
    let _serial = serial();
    let (mut both, [original, copy]) = copy_of_pla("duplicate-changed-from-outside");
    let pla = materials::built_in_named("PLA").unwrap().id;
    assert_eq!(with_material(&both.shell, copy), 1);
    alex_writes(&mut both, Some(original), |view, library, changes| {
        materials::plan_delete(view, library, pla, changes).unwrap();
        let cleared = modeling_module::fields::plan_clear_material(view, pla, changes);
        assert_eq!(cleared.len(), 2);
    });
    assert_eq!(with_material(&both.shell, copy), 0);
    assert!(is_kept(&mut both.shell));

    guest(&mut both.alex).undo_in(original);
    both.alex.save();
    both.arrived();
    assert_eq!(with_material(&both.shell, copy), 1);
    assert!(!is_kept(&mut both.shell), "nothing changed the copy");
}

#[test]
fn undo_on_the_page_takes_back_a_copy_whose_tab_only_changed_a_material() {
    let _serial = serial();
    let (mut both, [_, copy]) = copy_of_pla("duplicate-changed-material");
    let pla = materials::built_in_named("PLA").unwrap().id;
    alex_writes(&mut both, Some(copy), |view, library, changes| {
        let density = MaterialChange::SetDensity(Some(1300.0));
        materials::plan_edit(view, library, pla, density, changes).unwrap();
    });
    assert!(!is_kept(&mut both.shell));
}

#[test]
fn undo_on_the_page_keeps_a_copy_somebody_else_has_a_draft_of() {
    let _serial = serial();
    let mut both = Hosted::joined("duplicate-draft-of-alex", "shared");
    duplicated(&mut both);
    both.shell.msg("opendoc:1");
    let copy = primary_of(guest(&mut both.alex), COPY);
    both.alex_drafts_a_coil(copy);
    assert!(is_kept(&mut both.shell));
    both.shell.msg("closetab:2");
    assert!(is_kept(&mut both.shell), "its tab is closed");

    both.shell.msg("opendoc:1");
    both.until("the draft", |shell, _, _| {
        dumped(shell, "draft 0 Alex") == 1
    });
    both.guest.peer_mut().clear_unsaved(copy.uuid());
    both.until("the cancel", |shell, _, _| {
        dumped(shell, "draft 0 Alex") == 0
    });
    assert!(!is_kept(&mut both.shell));
}
