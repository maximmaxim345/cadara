//! What the user typed stays when another person deletes the thing it was typed for: a notice names
//! the thing and who deleted it and keeps the text to copy (`docs/specs/sessions.md` section 4).
#![cfg(debug_driver)]

mod common;

use annotations::AnnotationsChange;
use assembly_module::assembly::{AssemblyTransaction, Instance};
use assembly_module::AssemblyModule;
use cadara_lib::harness::ShellHarness;
use common::drawing::{at, drawing, serial, sheet_point, showing};
use drawing_module::{Drawing, DrawingModule, DrawingTransaction};
use modeling_module::persistent_data::{Delete, ModelingTransaction};
use modeling_module::ModelingModule;
use project::{BranchId, ChangeBuilder, DataId, LogEntry, Project, ProjectView, UserId};
use std::time::{Duration, Instant};

/// Another person with a copy of the project.
struct Other {
    project: Project,
}

impl Other {
    fn joins(shell: &ShellHarness, name: Option<&str>) -> Self {
        let user = UserId::new();
        let mut project = shell.project().fork_replica(user);
        project.set_user(user, name.map(String::from));
        Self { project }
    }

    /// The user of the window, in another window.
    fn window(shell: &ShellHarness) -> Self {
        let project = shell.project().fork_replica(shell.project().user());
        Self { project }
    }

    /// Writes `change`, and waits until the window shows it.
    fn writes(
        &mut self,
        shell: &mut ShellHarness,
        change: impl FnOnce(&ProjectView, &mut ChangeBuilder),
    ) {
        let written = self.keeps(change);
        arrive(shell, &written);
    }

    /// Writes `change` without sending it, giving its entries.
    fn keeps(&mut self, change: impl FnOnce(&ProjectView, &mut ChangeBuilder)) -> Vec<LogEntry> {
        let reg = modules::registry();
        let held = self.project.log_len();
        let view = self.project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        change(&view, &mut cb);
        self.project.apply_changes(cb, &reg).expect("it applies");
        self.project.log()[held..].to_vec()
    }

    /// Sends what was written since the log held `held` entries.
    fn sends(&self, shell: &mut ShellHarness, held: usize) {
        arrive(shell, &self.project.log()[held..]);
    }
}

/// Hands the window `entries`, and waits until it shows them.
fn arrive(shell: &mut ShellHarness, entries: &[LogEntry]) {
    shell.entries_arrive(entries);
    let start = Instant::now();
    while !holds(shell, entries) {
        assert!(start.elapsed() < Duration::from_secs(30), "it shows");
        std::thread::sleep(Duration::from_millis(5));
        shell.poll();
    }
    shell.settle();
}

/// Whether the log of the window has all of `entries`.
fn holds(shell: &ShellHarness, entries: &[LogEntry]) -> bool {
    let log = shell.project_log();
    let has = |entry: &LogEntry| log.iter().any(|held| held.key() == entry.key());
    entries.iter().all(has)
}

fn folder(name: &str) -> project::Path {
    project::Path::try_from(format!("/{name}")).unwrap()
}

fn add_folder(name: &'static str) -> impl FnOnce(&ProjectView, &mut ChangeBuilder) {
    move |view, cb| view.create_folder(cb, folder(name)).unwrap()
}

/// A window on a new part with one sketch.
fn part() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    for message in ["add:sketch", "plane:xy", "tool:rect"] {
        shell.driver_msg(message);
        shell.settle_builds();
    }
    shell.comes_to_rest();
    shell.settle();
    for (x, y) in [(0.0, 0.0), (40.0, 25.0)] {
        let at = shell.sketch_on_screen(x, y);
        shell.click_view(at);
    }
    shell.driver_msg("finish");
    shell.settle_builds();
    shell
}

fn delete_document(shell: &ShellHarness) -> impl FnOnce(&ProjectView, &mut ChangeBuilder) {
    let data = shell.tab_data().expect("a tab is on screen");
    move |view, cb| {
        let document = view.owner_of(data).expect("its document");
        view.open_document(document).unwrap().delete(cb);
    }
}

/// Deletes the first step of the part on screen.
fn delete_step(shell: &ShellHarness) -> impl FnOnce(&ProjectView, &mut ChangeBuilder) {
    let data = shell.tab_data().expect("a tab is on screen");
    move |view, cb| {
        let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
        let step = &part.persistent.steps()[0];
        let (id, name) = (step.id, step.name.clone());
        part.apply_persistent(ModelingTransaction::Delete(Delete { id, name }), cb);
    }
}

/// Deletes the first comment of the first thread of the part on screen.
fn delete_comment(shell: &ShellHarness) -> impl FnOnce(&ProjectView, &mut ChangeBuilder) {
    let data = shell.tab_data().expect("a tab is on screen");
    move |view, cb| {
        let threads = annotations::threads_about(view, data);
        let (saved_in, thread) = (threads[0].saved_in, threads[0].thread);
        let change = AnnotationsChange::DeleteComment {
            thread: thread.id,
            comment: thread.comments[0].id,
        };
        view.open_data_by_id::<annotations::AnnotationsModule>(saved_in)
            .unwrap()
            .apply_persistent(change, cb);
    }
}

fn change_sheets(
    shell: &ShellHarness,
    change: DrawingTransaction,
) -> impl FnOnce(&ProjectView, &mut ChangeBuilder) {
    let data = shell.tab_data().expect("a tab is on screen");
    move |view, cb| {
        let drawing = view.open_data_by_id::<DrawingModule>(data).unwrap();
        drawing.apply_persistent(change, cb);
    }
}

/// Whether a notice tells of something deleted.
fn tells(shell: &ShellHarness) -> bool {
    shell
        .texts()
        .iter()
        .any(|text| text.contains("” was deleted"))
}

#[track_caller]
fn assert_says(shell: &ShellHarness, sentence: &str, typed: &str) {
    for text in [sentence, typed] {
        assert!(
            shell.shows_text(text),
            "no {text:?} in {:#?}",
            shell.texts()
        );
    }
}

#[test]
fn the_name_typed_for_a_deleted_step_stays() {
    let _serial = serial();
    let mut shell = part();
    shell.driver_msg("rename:0");
    shell.driver_msg("renametext:Riser_plate");
    let mut robin = Other::joins(&shell, Some("Robin"));
    let change = delete_step(&shell);
    robin.writes(&mut shell, change);
    assert_says(&shell, "“Sketch 1” was deleted by Robin.", "Riser plate");
}

#[test]
fn the_answer_typed_to_a_deleted_comment_stays() {
    let _serial = serial();
    let mut shell = part();
    for message in [
        "commentwhole",
        "commenttext:Too thin",
        "commentpost",
        "commentopen:1",
    ] {
        shell.driver_msg(message);
    }
    shell.driver_msg("commenttext:Wait for the new nozzle");
    let mut other = Other::joins(&shell, None);
    let change = delete_comment(&shell);
    other.writes(&mut shell, change);
    let sentence = "“Comment 1” was deleted by another person.";
    assert_says(&shell, sentence, "Wait for the new nozzle");
}

#[test]
fn the_new_text_of_a_deleted_note_stays() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    for message in ["note", "typenote:1=Break all edges", "accept", "editnote:0"] {
        shell.driver_msg(message);
    }
    shell.driver_msg("typenote:1=Break all edges 0.5 mm");
    let note = drawing(&shell).sheets()[0].notes()[0].id;
    let mut robin = Other::joins(&shell, Some("Robin"));
    let change = change_sheets(&shell, DrawingTransaction::RemoveNote(note));
    robin.writes(&mut shell, change);
    let sentence = "“Break all edges” was deleted by Robin.";
    assert_says(&shell, sentence, "Break all edges 0.5 mm");
}

#[test]
fn the_title_typed_for_a_deleted_document_stays() {
    let _serial = serial();
    let mut shell = part();
    shell.msg("docrename");
    shell.msg("docname:Desk_lamp_foot");
    let mut robin = Other::joins(&shell, Some("Robin"));
    let change = delete_document(&shell);
    robin.writes(&mut shell, change);
    assert_says(
        &shell,
        "“Untitled 1” was deleted by Robin.",
        "Desk lamp foot",
    );
    assert_eq!(shell.file_banner(), None, "one notice says it");
}

#[test]
fn the_user_is_not_called_another_person() {
    let _serial = serial();
    let mut shell = part();
    shell.driver_msg("rename:0");
    shell.driver_msg("renametext:Riser_plate");
    let mut window = Other::window(&shell);
    let change = delete_step(&shell);
    window.writes(&mut shell, change);
    let sentence = "“Sketch 1” was deleted in another window.";
    assert_says(&shell, sentence, "Riser plate");
}

#[test]
fn nothing_typed_and_a_deletion_of_ones_own_tell_nothing() {
    let _serial = serial();
    let mut shell = part();
    shell.driver_msg("rename:0");
    let mut robin = Other::joins(&shell, Some("Robin"));
    let change = delete_step(&shell);
    robin.writes(&mut shell, change);
    assert!(
        !tells(&shell),
        "the name was not changed: {:#?}",
        shell.texts()
    );

    let mut shell = part();
    shell.driver_msg("rename:0");
    shell.driver_msg("renametext:Riser_plate");
    let change = delete_step(&shell);
    shell.change_project(change);
    assert!(!tells(&shell), "the user deleted it: {:#?}", shell.texts());
}

#[test]
fn the_text_is_copied_and_goes_once_the_notice_is_closed() {
    let _serial = serial();
    let mut shell = part();
    shell.driver_msg("rename:0");
    shell.driver_msg("renametext:Riser_plate");
    let mut robin = Other::joins(&shell, Some("Robin"));
    let change = delete_step(&shell);
    robin.writes(&mut shell, change);
    assert!(shell.shows_text("What you typed for it:"));
    shell.click_text("Copy");
    assert!(shell.shows_text("Copied"), "{:#?}", shell.texts());
    // It stays on the Projects page and for as long as it takes.
    shell.end_notice();
    shell.msg("home");
    assert_says(&shell, "“Sketch 1” was deleted by Robin.", "Riser plate");
    shell.click_text("Close");
    assert!(!tells(&shell) && !shell.shows_text("Riser plate"));
}

#[test]
fn two_lost_texts_show_one_after_the_other() {
    let _serial = serial();
    let mut shell = part();
    let typed = [
        "commentwhole",
        "commenttext:Too thin",
        "commentclose",
        "docrename",
        "docname:Foot",
    ];
    for message in typed {
        shell.driver_msg(message);
    }
    let mut robin = Other::joins(&shell, Some("Robin"));
    let change = delete_document(&shell);
    robin.writes(&mut shell, change);
    assert_says(&shell, "“Untitled 1” was deleted by Robin.", "Too thin");
    shell.click_text("Copy");
    let first = shell.delay_text_copy();
    shell.click_text("Close");
    first(&mut shell, true);
    assert_says(&shell, "“Untitled 1” was deleted by Robin.", "Foot");
    assert!(shell.shows_text("Copy"));
    assert!(!shell.shows_text("Copied"));
    shell.click_text("Copy");
    let earlier = shell.delay_text_copy();
    shell.click_text("Copy");
    earlier(&mut shell, false);
    assert!(shell.shows_text("Copied"));
    shell.click_text("Close");
    assert!(!tells(&shell));
}

#[test]
fn the_texts_typed_into_the_title_block_of_a_deleted_sheet_stay() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let sheet = drawing(&shell).sheets()[0].clone();
    for message in ["edittitle", "typetitle:Number=17-4", "typetitle:Author=Kim"] {
        shell.driver_msg(message);
    }
    let mut robin = Other::joins(&shell, Some("Robin"));
    let change = change_sheets(&shell, DrawingTransaction::RemoveSheet(sheet.id));
    robin.writes(&mut shell, change);
    let sentence = format!("“{}” was deleted by Robin.", sheet.name);
    assert_says(&shell, &sentence, "17-4\nKim");
}

#[test]
fn a_dialog_without_a_text_says_that_its_choices_are_gone() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let view = drawing(&shell).sheets()[0].views()[0].id;
    shell.driver_msg("editview:0");
    shell.driver_msg("scale:1:5");
    let mut robin = Other::joins(&shell, Some("Robin"));
    let change = change_sheets(&shell, DrawingTransaction::RemoveView(view));
    robin.writes(&mut shell, change);
    let hint = "Its dialog closed, and what you changed there was not saved.";
    assert_says(&shell, "“Front” was deleted by Robin.", hint);
    assert!(!shell.shows_text("Copy"));
}

/// A window on an assembly that places the part "Untitled 1" twice.
/// Opens a dialog on the sheet of `document` with `messages`, has Robin make `change`, and expects
/// the notice to say `sentence` and `typed`.
#[track_caller]
fn loses(
    document: &str,
    messages: &[&str],
    change: impl FnOnce(&Drawing) -> DrawingTransaction,
    sentence: &str,
    typed: &str,
) {
    let mut shell = showing(document);
    for message in messages {
        shell.driver_msg(message);
        shell.settle();
    }
    let change = change(&drawing(&shell));
    let change = change_sheets(&shell, change);
    Other::joins(&shell, Some("Robin")).writes(&mut shell, change);
    assert_says(&shell, sentence, typed);
}

const CHOICES: &str = "Its dialog closed, and what you changed there was not saved.";

#[test]
fn the_dialog_of_a_deleted_parts_list_is_told() {
    let _serial = serial();
    loses(
        "Two plates drawing",
        &["partslist", "accept", "editpartslist:0", "balloons:off"],
        |drawing| DrawingTransaction::RemovePartsTable(drawing.sheets()[0].parts_tables()[0].id),
        "“Parts list” was deleted by Robin.",
        CHOICES,
    );
    // A new one goes with the view whose parts it would list.
    loses(
        "Two plates drawing",
        &["partslist", "balloons:off"],
        |drawing| DrawingTransaction::RemoveView(drawing.sheets()[0].views()[0].id),
        "“Front” was deleted by Robin.",
        CHOICES,
    );
}

#[test]
fn the_dialog_of_a_section_is_told_once_what_it_cuts_or_itself_is_deleted() {
    let _serial = serial();
    let cut = ["section", "sectionline:1 0,-40 0,40"];
    loses(
        "Plate drawing",
        &cut,
        |drawing| DrawingTransaction::RemoveView(drawing.sheets()[0].views()[1].id),
        "“Top” was deleted by Robin.",
        CHOICES,
    );
    let [section, line] = cut;
    loses(
        "Plate drawing",
        &[section, line, "accept", "editview:3", "sectionflip"],
        |drawing| DrawingTransaction::RemoveView(drawing.sheets()[0].views()[3].id),
        "“Section A-A” was deleted by Robin.",
        CHOICES,
    );
}

#[test]
fn the_name_typed_for_a_deleted_sheet_stays() {
    let _serial = serial();
    loses(
        "Plate drawing",
        &["editsheet", "typesheetname:Drill plan"],
        |drawing| DrawingTransaction::RemoveSheet(drawing.sheets()[0].id),
        "“Sheet 1” was deleted by Robin.",
        "Drill plan",
    );
}

#[test]
fn the_text_typed_beside_the_number_of_a_deleted_dimension_stays() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    shell.driver_msg("dimension");
    // The lower edge of the plate, then where its number goes.
    for off in [-25.0, -35.0] {
        let [x, y] = at(&shell, "Top");
        let place = sheet_point(&shell, [x, y + off]);
        shell.click_view(place);
        shell.settle();
    }
    shell.key("Escape");
    let id = drawing(&shell).sheets()[0].dimensions()[0].id;
    shell.driver_msg("editdimension:0");
    shell.driver_msg("typedimension:after= typ.");
    let change = change_sheets(&shell, DrawingTransaction::RemoveDimension(id));
    Other::joins(&shell, Some("Robin")).writes(&mut shell, change);
    assert_says(&shell, "“Dimension” was deleted by Robin.", "typ.");
}

#[test]
fn a_new_view_with_its_own_sheet_outlives_the_other_sheets() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let sheet = drawing(&shell).sheets()[0].id;
    for message in ["newsheet", "viewfrom:top"] {
        shell.driver_msg(message);
    }
    let change = change_sheets(&shell, DrawingTransaction::RemoveSheet(sheet));
    Other::joins(&shell, Some("Robin")).writes(&mut shell, change);
    assert!(!tells(&shell), "{:#?}", shell.texts());
    shell.click_text("Accept");
    shell.settle();
    assert_eq!(drawing(&shell).sheets().len(), 1);
}

#[test]
fn the_name_typed_for_a_step_an_assistant_deletes_stays() {
    let _serial = serial();
    let mut shell = part();
    shell.driver_msg("rename:0");
    shell.driver_msg("renametext:Riser_plate");
    let mut assistant = Other::joins(&shell, Some("Assistant Codex"));
    let written = assistant.keeps(delete_step(&shell));
    shell.assistant_writes(&written);
    let sentence = "“Sketch 1” was deleted by Assistant Codex.";
    assert_says(&shell, sentence, "Riser plate");
}

fn placed_parts() -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle();
    shell
}

/// Removes the placed part at `index` from the assembly `host`.
fn remove_instance(host: DataId, index: usize) -> impl FnOnce(&ProjectView, &mut ChangeBuilder) {
    move |view, cb| {
        let assembly = view.open_data_by_id::<AssemblyModule>(host).unwrap();
        let instance = assembly.persistent.instances()[index].id;
        assembly.apply_persistent(AssemblyTransaction::RemoveInstance(instance), cb);
    }
}

#[test]
fn the_name_typed_for_a_placed_part_stays() {
    let _serial = serial();
    let mut shell = placed_parts();
    shell.driver_msg("partrename:0");
    shell.driver_msg("renametext:Left_arm");
    let host = shell.tab_data().unwrap();
    let mut robin = Other::joins(&shell, Some("Robin"));
    robin.writes(&mut shell, remove_instance(host, 0));
    assert_says(&shell, "“Untitled 1” was deleted by Robin.", "Left arm");
}

#[test]
fn a_name_typed_on_the_projects_page_stays() {
    let _serial = serial();
    let mut shell = part();
    let change = delete_document(&shell);
    shell.msg("home");
    shell.msg("renamerow:0");
    shell.msg("draft:Desk_lamp_foot");
    let mut robin = Other::joins(&shell, Some("Robin"));
    robin.writes(&mut shell, change);
    assert_says(
        &shell,
        "“Untitled 1” was deleted by Robin.",
        "Desk lamp foot",
    );
}

/// The page of a project with the folder "Shelves", where the name "Boards" is typed for it.
fn naming_a_folder() -> ShellHarness {
    let mut shell = part();
    shell.msg("home");
    shell.msg("newfolder:Shelves");
    shell.click_text("Shelves");
    shell.key("F2");
    shell.msg("draft:Boards");
    shell
}

fn rename_shelves(view: &ProjectView, cb: &mut ChangeBuilder) {
    view.move_folder(cb, &folder("Shelves"), folder("Racks"))
        .unwrap();
}

#[track_caller]
fn assert_still_named(shell: &ShellHarness) {
    assert!(!tells(shell), "{:#?}", shell.texts());
    assert_eq!(shell.page_draft().as_deref(), Some("Boards"));
}

#[test]
fn a_folder_somebody_renames_keeps_the_name_typed_for_it() {
    let _serial = serial();
    let mut shell = naming_a_folder();
    let mut robin = Other::joins(&shell, Some("Robin"));
    robin.writes(&mut shell, rename_shelves);
    assert_still_named(&shell);
    robin.writes(&mut shell, |view, cb| {
        view.delete_folder(cb, &folder("Racks"))
    });
    assert_says(&shell, "“Racks” was deleted by Robin.", "Boards");
    assert_eq!(shell.page_draft(), None);
}

#[test]
fn a_folder_renamed_on_another_branch_keeps_the_name_typed_for_it() {
    let _serial = serial();
    let mut shell = naming_a_folder();
    let mut robin = Other::joins(&shell, Some("Robin"));
    let held = robin.project.log_len();
    let tall = BranchId::new();
    let reg = modules::registry();
    robin.project.create_branch(tall, "Tall", &reg).unwrap();
    robin.project.switch_branch(tall);
    robin.keeps(rename_shelves);
    robin.sends(&mut shell, held);
    assert_still_named(&shell);
}

#[test]
fn a_folder_whose_rename_is_undone_keeps_the_name_typed_for_it() {
    let _serial = serial();
    let mut shell = naming_a_folder();
    let mut robin = Other::joins(&shell, Some("Robin"));
    robin.writes(&mut shell, rename_shelves);
    let held = robin.project.log_len();
    robin.project.undo();
    robin.sends(&mut shell, held);
    let folders = shell.project_view().unwrap().folders().clone();
    assert!(folders.contains(&folder("Shelves")), "{folders:?}");
    assert_still_named(&shell);
    let held = robin.project.log_len();
    robin.project.redo();
    robin.sends(&mut shell, held);
    assert_still_named(&shell);
}

#[test]
fn the_name_typed_for_a_deleted_branch_stays() {
    let _serial = serial();
    let mut shell = part();
    shell.msg("branch:new:Tall");
    shell.msg("branch:switch:Main");
    shell.msg("history");
    shell.msg("branchrename:Tall");
    shell.msg("branchname:Taller");
    let mut robin = Other::joins(&shell, Some("Robin"));
    let reg = modules::registry();
    let branches = robin.project.branches(&reg).unwrap();
    let tall = branches
        .iter()
        .find(|branch| branch.name == "Tall")
        .unwrap()
        .id;
    let held = robin.project.log_len();
    robin.project.delete_branch(tall, &reg).unwrap();
    robin.sends(&mut shell, held);
    assert_says(&shell, "“Tall” was deleted by Robin.", "Taller");
}

#[test]
fn the_name_typed_for_a_deleted_view_stays() {
    let _serial = serial();
    let mut shell = part();
    shell.driver_msg("saveview");
    shell.key_in_field("view-rename", "x");
    let data = shell.tab_data().unwrap();
    let mut robin = Other::joins(&shell, Some("Robin"));
    robin.writes(&mut shell, |view, cb| {
        let document = view.owner_of(data).unwrap();
        let held = view.open_document(document).unwrap();
        let setup = held
            .data()
            .iter()
            .find_map(|data| view.open_data_by_id::<render_setup::RenderSetupModule>(*data));
        let setup = setup.expect("a view is saved");
        let id = setup.persistent.views()[0].id;
        setup.apply_persistent(render_setup::RenderSetupChange::Delete(id), cb);
    });
    let texts = shell.texts();
    assert!(
        texts.iter().any(|t| t == "“View 1” was deleted by Robin."),
        "{texts:#?}"
    );
}

#[test]
fn a_parameter_typed_into_a_deleted_part_stays() {
    let _serial = serial();
    let mut shell = part();
    shell.driver_msg("addparam:width=40");
    shell.driver_msg("editparam:width");
    shell.driver_msg("paramexpr:42.5");
    let mut robin = Other::joins(&shell, Some("Robin"));
    let change = delete_document(&shell);
    robin.writes(&mut shell, change);
    assert_says(&shell, "“Untitled 1” was deleted by Robin.", "width = 42.5");
}

#[test]
fn a_deletion_of_ones_own_is_not_blamed_on_who_writes_at_that_moment() {
    let _serial = serial();
    let mut shell = part();
    shell.driver_msg("rename:0");
    shell.driver_msg("renametext:Riser_plate");
    let delete = delete_step(&shell);
    let mut robin = Other::joins(&shell, Some("Robin"));
    let written = robin.keeps(add_folder("Racks"));
    shell.entries_arrive(&written);
    // An edit throws the replay of what Robin wrote away. A second later the next edit takes it in
    // along with itself.
    std::thread::sleep(Duration::from_millis(500));
    shell.change_project(add_folder("Shelves"));
    assert!(!holds(&shell, &written), "it waits");
    std::thread::sleep(Duration::from_millis(1100));
    shell.change_project(delete);
    assert!(holds(&shell, &written), "it came in with the deletion");
    assert!(!tells(&shell), "{:#?}", shell.texts());
}

/// Has a deletion of the first step by Robin ready to come in with the next message.
fn deletion_that_waits(shell: &mut ShellHarness) -> Vec<LogEntry> {
    let delete = delete_step(shell);
    let written = Other::joins(shell, Some("Robin")).keeps(delete);
    shell.entries_arrive(&written);
    std::thread::sleep(Duration::from_millis(500));
    assert!(!holds(shell, &written), "it waits");
    written
}

#[test]
fn a_name_given_up_as_the_deletion_lands_stays_away() {
    let _serial = serial();
    let mut shell = part();
    shell.driver_msg("rename:0");
    shell.driver_msg("renametext:Riser_plate");
    let deletion = deletion_that_waits(&mut shell);
    shell.msg("escape");
    assert!(holds(&shell, &deletion), "it came in with Esc");
    assert!(!tells(&shell), "{:#?}", shell.texts());
}

#[test]
fn the_last_letters_typed_as_the_deletion_lands_stay() {
    let _serial = serial();
    let mut shell = part();
    shell.driver_msg("rename:0");
    shell.driver_msg("renametext:Riser_plate");
    let deletion = deletion_that_waits(&mut shell);
    shell.driver_msg("renametext:Riser_plate_with_ribs");
    assert!(holds(&shell, &deletion), "it came in with the letters");
    assert_says(
        &shell,
        "“Sketch 1” was deleted by Robin.",
        "Riser plate with ribs",
    );
}

#[test]
fn an_older_notice_of_the_same_name_does_not_hide_a_deleted_document() {
    let _serial = serial();
    let mut shell = part();
    for message in ["docrename", "docname:Sketch_1", "doccommit"] {
        shell.msg(message);
    }
    shell.driver_msg("rename:0");
    shell.driver_msg("renametext:Riser_plate");
    let mut robin = Other::joins(&shell, Some("Robin"));
    let change = delete_step(&shell);
    robin.writes(&mut shell, change);
    assert_says(&shell, "“Sketch 1” was deleted by Robin.", "Riser plate");
    let change = delete_document(&shell);
    robin.writes(&mut shell, change);
    let banner = shell.file_banner();
    assert_eq!(banner, Some("Sketch 1 was deleted by another person."));
}

#[test]
fn a_deletion_in_another_window_is_said_once() {
    let _serial = serial();
    let mut shell = part();
    shell.msg("save");
    let mut second = shell.another_window();
    second.resize(1440.0, 900.0);
    second.msg("openproject:0");
    second.msg("opendoc:0");
    let change = delete_document(&second);
    second.change_project(change);
    second.msg("save");
    shell.change_project(add_folder("Racks"));
    shell.msg("docrename");
    shell.msg("docname:Desk_lamp_foot");
    shell.msg("save");
    let sentence = "“Untitled 1” was deleted in another window.";
    assert_says(&shell, sentence, "Desk lamp foot");
    assert_eq!(shell.file_banner(), None, "one notice says it");
}

#[test]
fn a_name_no_person_can_join_with_is_not_shown() {
    let _serial = serial();
    for name in ["R".repeat(2400), "Rob\nin".into(), "\u{202e}niboR".into()] {
        let mut shell = part();
        shell.driver_msg("rename:0");
        shell.driver_msg("renametext:Riser_plate");
        let mut other = Other::joins(&shell, Some(&name));
        let change = delete_step(&shell);
        other.writes(&mut shell, change);
        let sentence = "“Sketch 1” was deleted by another person.";
        assert_says(&shell, sentence, "Riser plate");
    }
}

#[test]
fn only_who_can_have_deleted_it_is_named() {
    let _serial = serial();
    // Kim only adds a folder at the same time, then deletes the step as well.
    for (both, who) in [(false, "Robin"), (true, "another person")] {
        let mut shell = part();
        shell.driver_msg("rename:0");
        shell.driver_msg("renametext:Riser_plate");
        let mut robin = Other::joins(&shell, Some("Robin"));
        let mut kim = Other::joins(&shell, Some("Kim"));
        let mut written = robin.keeps(delete_step(&shell));
        written.extend(if both {
            kim.keeps(delete_step(&shell))
        } else {
            kim.keeps(add_folder("Racks"))
        });
        arrive(&mut shell, &written);
        let sentence = format!("“Sketch 1” was deleted by {who}.");
        assert_says(&shell, &sentence, "Riser plate");
    }
}

#[test]
fn nobody_is_named_for_a_deletion_that_came_with_a_merge() {
    let _serial = serial();
    let mut shell = part();
    shell.driver_msg("rename:0");
    shell.driver_msg("renametext:Riser_plate");
    let mut robin = Other::joins(&shell, Some("Robin"));
    let held = robin.project.log_len();
    let (main, tall) = (robin.project.current_branch(), BranchId::new());
    let reg = modules::registry();
    robin.project.create_branch(tall, "Tall", &reg).unwrap();
    robin.project.switch_branch(tall);
    robin.keeps(delete_step(&shell));
    robin.project.switch_branch(main);
    robin.project.merge_branch(tall, main);
    robin.sends(&mut shell, held);
    assert_says(&shell, "“Sketch 1” was deleted.", "Riser plate");
}

#[test]
fn a_name_typed_while_editing_in_place_stays_when_the_placement_goes() {
    let _serial = serial();
    let mut shell = placed_parts();
    let host = shell.tab_data().unwrap();
    shell.workspace_msg("part:1");
    shell.click_text("Edit in place");
    shell.settle();
    assert!(shell.in_place().is_some());
    shell.driver_msg("rename:0");
    shell.driver_msg("renametext:Riser_plate");
    let mut robin = Other::joins(&shell, Some("Robin"));
    robin.writes(&mut shell, remove_instance(host, 1));
    let sentence = "“Untitled 1 (2)” was deleted by Robin.";
    assert_says(&shell, sentence, "Riser plate");
}

/// The lamp of the examples with its Plinth, which its Pedestal places, edited in place and a name
/// typed for the first step there. Gives the lamp too.
fn naming_inside_the_pedestal() -> (ShellHarness, DataId) {
    let mut shell = ShellHarness::first_launch();
    shell.resize(1440.0, 900.0);
    let project = shell.project_index("Examples");
    shell.msg(&format!("openproject:{project}"));
    shell.msg("opendoc:5");
    shell.settle();
    let lamp = shell.tab_data().unwrap();
    let pedestal = placed_as(&shell, lamp, "Pedestal");
    let plinth = placed_as(&shell, pedestal.1.source, "Plinth");
    let message = format!("partinplace:{}/{}", pedestal.0, plinth.0);
    shell.workspace_msg(&message);
    shell.settle();
    assert_eq!(shell.tab_data(), Some(plinth.1.source));
    shell.driver_msg("rename:0");
    shell.driver_msg("renametext:Riser_plate");
    (shell, lamp)
}

/// The instance of the document `name` that `host` places, with its index.
fn placed_as(shell: &ShellHarness, host: DataId, name: &str) -> (usize, Instance) {
    let view = shell.project_view().unwrap();
    let assembly = view.open_data_by_id::<AssemblyModule>(host).unwrap();
    let mut placed = assembly.persistent.instances().iter().enumerate();
    let found = placed.find(|(_, placed)| {
        let document = view.owner_of(placed.source).unwrap();
        view.open_document(document).unwrap().name() == name
    });
    let (index, instance) = found.expect("it is placed");
    (index, instance.clone())
}

/// Expects the notice to say that Robin deleted `name` once they make the change `change` makes of
/// the lamp and its Pedestal.
#[track_caller]
fn assert_ends<C: FnOnce(&ProjectView, &mut ChangeBuilder)>(
    change: impl FnOnce(&ShellHarness, DataId, (usize, Instance)) -> C,
    name: &str,
) {
    let (mut shell, lamp) = naming_inside_the_pedestal();
    let change = change(&shell, lamp, placed_as(&shell, lamp, "Pedestal"));
    Other::joins(&shell, Some("Robin")).writes(&mut shell, change);
    assert!(shell.in_place().is_none());
    let sentence = format!("“{name}” was deleted by Robin.");
    assert_says(&shell, &sentence, "Riser plate");
}

#[test]
fn a_name_typed_deep_in_an_assembly_stays_when_the_part_is_removed_there() {
    let _serial = serial();
    let change = |shell: &ShellHarness, _, (_, pedestal): (_, Instance)| {
        let (plinth, _) = placed_as(shell, pedestal.source, "Plinth");
        remove_instance(pedestal.source, plinth)
    };
    assert_ends(change, "Plinth");
}

#[test]
fn a_name_typed_deep_in_an_assembly_stays_when_the_assembly_around_it_is_removed() {
    let _serial = serial();
    let change = |_: &ShellHarness, lamp, (index, _)| remove_instance(lamp, index);
    assert_ends(change, "Pedestal");
}

#[test]
fn a_name_typed_deep_in_an_assembly_stays_when_the_document_around_it_is_deleted() {
    let _serial = serial();
    let change = |_: &ShellHarness, _, (_, pedestal): (_, Instance)| {
        move |view: &ProjectView, cb: &mut ChangeBuilder| {
            let document = view.owner_of(pedestal.source).unwrap();
            view.open_document(document).unwrap().delete(cb);
        }
    };
    assert_ends(change, "Pedestal");
}

#[test]
fn a_name_typed_deep_in_an_assembly_stays_when_another_one_takes_its_place() {
    let _serial = serial();
    let (mut shell, lamp) = naming_inside_the_pedestal();
    let (_, pedestal) = placed_as(&shell, lamp, "Pedestal");
    let mut robin = Other::joins(&shell, Some("Robin"));
    robin.writes(&mut shell, |view, cb| {
        let path = "/Stand".try_into().unwrap();
        let source = view.create_document::<AssemblyModule>(cb, path).primary;
        let lamp = view.open_data_by_id::<AssemblyModule>(lamp).unwrap();
        lamp.apply_persistent(AssemblyTransaction::RemoveInstance(pedestal.id), cb);
        let other = Instance { source, ..pedestal };
        lamp.apply_persistent(AssemblyTransaction::AddInstance(other), cb);
    });
    assert!(shell.in_place().is_none());
    assert_says(&shell, "“Pedestal” was replaced.", "Riser plate");
}

/// The part `Part 1` of an assembly, whose comment 1 was written before it moved to its own
/// document and so stays saved with the assembly.
fn part_moved_out() -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place-values");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle();
    for message in [
        "partopen:4",
        "commentwhole",
        "commenttext:Which bolts?",
        "commentpost",
    ] {
        shell.driver_msg(message);
        shell.settle();
    }
    let part = shell.tab_data();
    shell.msg("opendoc:1");
    shell.settle();
    for message in ["partowndoc:4", "partopen:4"] {
        shell.driver_msg(message);
        shell.settle();
    }
    assert_eq!(shell.tab_data(), part);
    shell
}

#[test]
fn a_comment_saved_beside_an_older_document_names_who_can_have_deleted_it() {
    let _serial = serial();
    // Dana deletes a step of the part itself at the same time, which leaves the comment alone.
    for (dana_writes, who) in [(false, "Robin"), (true, "another person")] {
        let mut shell = part_moved_out();
        shell.driver_msg("commentopen:1");
        shell.driver_msg("commenttext:M5");
        let mut written = Vec::new();
        if dana_writes {
            let mut dana = Other::joins(&shell, Some("Dana"));
            written.extend(dana.keeps(delete_step(&shell)));
        }
        let mut robin = Other::joins(&shell, Some("Robin"));
        written.extend(robin.keeps(delete_comment(&shell)));
        arrive(&mut shell, &written);
        assert_says(&shell, &format!("“Comment 1” was deleted by {who}."), "M5");
    }
}

#[test]
fn an_undo_inside_a_part_sends_no_folder_name_to_another_folder() {
    let _serial = serial();
    let mut shell = part();
    let data = shell.tab_data().unwrap();
    // "Shelves" was "Racks" once, and another folder has that name now.
    shell.change_project(add_folder("Racks"));
    shell.change_project(|view, cb| {
        view.move_folder(cb, &folder("Racks"), folder("Shelves"))
            .unwrap();
    });
    shell.change_project(add_folder("Racks"));
    let mut robin = Other::joins(&shell, Some("Robin"));
    let reg = modules::registry();
    let view = robin.project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    delete_step(&shell)(&view, &mut cb);
    let held = robin.project.log_len();
    robin.project.apply_changes_in(cb, data, &reg).unwrap();
    robin.sends(&mut shell, held);
    shell.msg("home");
    shell.click_text("Shelves");
    shell.key("F2");
    shell.msg("draft:Boards");
    assert_still_named(&shell);

    let held = robin.project.log_len();
    robin.project.undo_in(data);
    assert_eq!(robin.project.log_len(), held + 1, "it undoes the deletion");
    robin.keeps(|view, cb| view.delete_folder(cb, &folder("Shelves")));
    robin.sends(&mut shell, held);
    assert_says(&shell, "“Shelves” was deleted by Robin.", "Boards");
    assert_eq!(shell.page_draft(), None);
}

#[test]
fn a_tap_on_the_notice_reaches_no_row_of_the_drawer_under_it() {
    let _serial = serial();
    let mut shell = part();
    for name in ["depth", "width", "height", "wall", "lip", "gap"] {
        shell.driver_msg(&format!("addparam:{name}=20"));
    }
    shell.driver_msg("rename:0");
    shell.driver_msg("renametext:Riser_plate");
    let mut robin = Other::joins(&shell, Some("Robin"));
    let change = delete_step(&shell);
    robin.writes(&mut shell, change);
    shell.resize(390.0, 844.0);
    shell.msg("drawer");
    shell.settle();
    let typed = shell.text_bounds("Riser plate").expect("the notice shows");
    let taps = shell.tap_regions(typed, 4.0);
    assert!(taps.is_empty(), "{taps:?}");
}

#[test]
fn the_keys_of_the_tree_work_once_the_row_of_a_body_being_renamed_is_gone() {
    let _serial = serial();
    let mut shell = part();
    for message in ["add:extrude", "value:8", "accept"] {
        shell.driver_msg(message);
        shell.settle_builds();
    }
    shell.settle();
    assert!(shell.shows_text("Part 1"), "{:#?}", shell.texts());
    shell.driver_msg("partrename:0");
    shell.driver_msg("renametext:Riser_plate");
    assert!(!shell.shows_text("Part 1"), "a field is in its place");
    let mut robin = Other::joins(&shell, Some("Robin"));
    let data = shell.tab_data().unwrap();
    robin.writes(&mut shell, |view, cb| {
        let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
        let step_id = part.persistent.steps()[1].id;
        let suppressed = true;
        part.apply_persistent(
            ModelingTransaction::Suppress {
                step_id,
                suppressed,
            },
            cb,
        );
    });
    assert!(shell.shows_text("No parts yet"), "{:#?}", shell.texts());
    let steps = |shell: &ShellHarness| {
        let view = shell.project_view().unwrap();
        let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
        let steps = part.persistent.steps().iter();
        steps.map(|step| step.name.clone()).collect::<Vec<_>>()
    };

    shell.driver_msg("row:1");
    shell.key("F2");
    shell.driver_msg("renametext:Foot");
    shell.driver_msg("renamecommit");
    assert_eq!(steps(&shell), ["Sketch 1", "Foot"]);
    shell.driver_msg("row:1");
    shell.key("Delete");
    assert_eq!(steps(&shell), ["Sketch 1"]);
}
