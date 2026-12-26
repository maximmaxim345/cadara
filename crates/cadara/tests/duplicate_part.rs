//! What a copy of a Part holds, and that later changes of the original never reach it
//! (`docs/specs/duplicate.md` sections 4, 6 and 8).
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use model_cache::ModelCache;
use model_mesh::mesh_cache::{MeshCache, SharedModel};
use modeling_module::ModelingModule;
use project::{DataId, DocumentId, ProjectView};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use workspace_kit::ui::install_user::{install_user, InstallUser};

fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A folder of its own under the temporary folder.
fn scratch(name: &str) -> PathBuf {
    let folder =
        std::env::temp_dir().join(format!("cadara-duplicate-{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(folder.join("project")).unwrap();
    folder
}

/// A 40 x 25 mm rectangle extruded `depth` mm, the Extrude in row 1.
fn plate(part: &mut WorkspaceHarness, depth: &str) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg(&format!("value:{depth}"));
    part.msg("accept");
}

/// A 4 x 4 pixel PNG.
fn picture(folder: &Path) -> PathBuf {
    let path = folder.join("picture.png");
    image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 80, 40, 255]))
        .save(&path)
        .unwrap();
    path
}

/// The project `name` of the shell as saved, viewed by the user of the install.
fn saved(shell: &mut ShellHarness, name: &str) -> (project::Project, ProjectView) {
    shell.msg("save");
    let reg = modules::registry();
    let folder = shell.personal_project_folder(name);
    let log = std::fs::read(storage::layout::log_path(&folder)).unwrap();
    let mut project = storage::files::deserialize_project(&log, &reg).unwrap();
    let new = InstallUser::new_random();
    let user = install_user(shell.projects_dir(), &new).unwrap().user;
    user.expect("the shell stored its user")
        .write_as(&mut project);
    let view = project.create_view(&reg).unwrap();
    (project, view)
}

fn document(view: &ProjectView, name: &str) -> DocumentId {
    view.documents()
        .find(|d| d.name() == name)
        .unwrap_or_else(|| panic!("no document {name}"))
        .id
}

fn primary(view: &ProjectView, name: &str) -> DataId {
    view.open_document(document(view, name)).unwrap().primary()
}

fn persistent(view: &ProjectView, data: DataId) -> Value {
    serde_json::to_value(
        view.open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent,
    )
    .unwrap()
}

fn user_state(view: &ProjectView, data: DataId) -> Value {
    serde_json::to_value(
        view.open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent_user,
    )
    .unwrap()
}

/// The faces the view picks, by name, and the triangles it draws of `data`.
fn mesh(view: &ProjectView, data: DataId) -> (String, String) {
    let view = Arc::new(view.clone());
    let cache = ModelCache::new(modules::kinds());
    let shown = cache.shown(&view, data).expect("the part builds");
    let mesh = cache
        .attached::<MeshCache>()
        .mesh(&SharedModel(Arc::clone(shown.model()), true));
    (
        format!("{:?}", mesh.faces),
        format!("{:?} {:?}", mesh.mesh.vertices, mesh.mesh.indices),
    )
}

/// The depth the first blind Extrude of `data` stores.
fn depth(view: &ProjectView, data: DataId) -> f64 {
    let data = view.open_data_by_id::<ModelingModule>(data).unwrap();
    data.persistent
        .steps()
        .iter()
        .find_map(|step| match &step.operation {
            modeling_module::operation::ModelingOperation::Extrude(extrude) => {
                match extrude.extent {
                    modeling_module::operation::extrude::ExtrudeExtent::Blind { depth } => {
                        Some(depth)
                    }
                    _ => None,
                }
            }
            _ => None,
        })
        .expect("a blind Extrude")
}

#[test]
fn the_copy_holds_every_accepted_step_its_view_and_the_same_files() {
    let _serial = serial();
    let folder = scratch("part");
    let mut part = WorkspaceHarness::part();
    plate(&mut part, "10");
    part.msg("addparam:height=12 mm");
    part.msg("edit:1");
    part.msg("value:height");
    part.msg("accept");
    plate(&mut part, "3");
    part.msg("suppress:3");
    part.msg(&format!("image:{}", picture(&folder).display()));
    workspace_kit::background::finish();
    part.settle();
    part.msg("plane:xz");
    part.msg("accept");
    part.msg("partrename:0");
    part.msg("renametext:Plate");
    part.msg("renamecommit");
    part.save(&folder.join("project"));

    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.add_project_folder(&folder.join("project"), "Workshop");
    // The harness of a part is another user, whose sections and hidden parts the shell doesn't show.
    shell.msg("opendoc:0");
    shell.settle();
    shell.workspace_msg("section:xy");
    shell.workspace_msg("section:ok");
    shell.workspace_msg("parthide:0");
    shell.msg("home");
    let attachments_before = saved(&mut shell, "Workshop").0.attachment_ids();
    shell.msg("duplicaterow:0");
    let (project, view) = saved(&mut shell, "Workshop");

    let (original, copy) = (
        primary(&view, "Untitled 1"),
        primary(&view, "Untitled 1 (2)"),
    );
    assert_ne!(original, copy);
    assert_eq!(persistent(&view, copy), persistent(&view, original));
    assert_eq!(user_state(&view, copy), user_state(&view, original));
    let shown = user_state(&view, copy);
    assert_eq!(shown["sections"].as_array().map(Vec::len), Some(1));
    assert_eq!(shown["hidden_parts"].as_array().map(Vec::len), Some(1));
    assert_eq!(project.attachment_ids(), attachments_before);
    assert_eq!(project.attachment_ids().len(), 1, "the picture once");
    assert_eq!(mesh(&view, copy), mesh(&view, original));
}

#[test]
fn a_copy_of_an_imported_step_file_names_the_same_file() {
    let _serial = serial();
    let folder = scratch("step");
    let mut part = WorkspaceHarness::part();
    plate(&mut part, "10");
    let step = folder.join("plate.step");
    part.msg(&format!("export:step:{}", step.display()));
    part.finish_export();

    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell.import_step(&step);
    shell.settle();
    shell.msg("home");
    shell.msg("duplicaterow:0");
    let name = shell_project(&shell);
    let (project, view) = saved(&mut shell, &name);

    assert_eq!(project.attachment_ids().len(), 1);
    let (original, copy) = (primary(&view, "plate"), primary(&view, "plate (2)"));
    assert_eq!(persistent(&view, copy), persistent(&view, original));
    assert_eq!(mesh(&view, copy), mesh(&view, original));
}

/// The name of the only project in Personal.
fn shell_project(shell: &ShellHarness) -> String {
    let personal = storage::layout::collection_dir(shell.projects_dir(), storage::layout::PERSONAL);
    std::fs::read_dir(personal)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .find(|name| name != "Examples" && !name.starts_with('.'))
        .expect("a project of its own")
}

#[test]
fn undoing_and_deleting_the_original_leaves_the_copy_as_it_was_made() {
    let _serial = serial();
    let folder = scratch("undo");
    let mut part = WorkspaceHarness::part();
    plate(&mut part, "5");
    part.save(&folder.join("project"));
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.add_project_folder(&folder.join("project"), "Workshop");
    shell.msg("opendoc:0");
    shell.workspace_msg("edit:1");
    shell.workspace_msg("value:8");
    shell.workspace_msg("accept");
    let view = saved(&mut shell, "Workshop").1;
    let made = mesh(&view, primary(&view, "Untitled 1"));
    shell.msg("home");
    shell.msg("duplicaterow:0");

    shell.msg("opendoc:0");
    shell.msg("undo");
    let view = saved(&mut shell, "Workshop").1;
    assert!((depth(&view, primary(&view, "Untitled 1")) - 5.0).abs() < 1e-9);
    shell.msg("home");
    shell.msg("deldoc:0");
    shell.msg("confirmdel");

    let view = saved(&mut shell, "Workshop").1;
    assert!(view.documents().all(|d| d.name() != "Untitled 1"));
    let copy = primary(&view, "Untitled 1 (2)");
    assert!((depth(&view, copy) - 8.0).abs() < 1e-9);
    shell.restart();
    let view = saved(&mut shell, "Workshop").1;
    assert_eq!(mesh(&view, primary(&view, "Untitled 1 (2)")), made);
}

#[test]
fn a_copy_from_the_title_menu_keeps_the_camera_and_leaves_the_draft_behind() {
    let _serial = serial();
    let folder = scratch("draft");
    let mut part = WorkspaceHarness::part();
    plate(&mut part, "5");
    part.save(&folder.join("project"));
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.add_project_folder(&folder.join("project"), "Workshop");
    let view = saved(&mut shell, "Workshop").1;
    let opened = user_state(&view, primary(&view, "Untitled 1"))["view"].clone();
    shell.msg("opendoc:0");
    shell.settle_drawn();
    shell.workspace_msg("view:top");
    shell.workspace_msg("edit:1");
    shell.workspace_msg("value:7");
    shell.settle_drawn();
    let draft = draft_lines(&shell);
    assert!(
        draft.iter().any(|line| line.contains("Depth=7")),
        "{draft:?}"
    );

    shell.msg("duplicate");
    assert_eq!(shell.tab_count(), 2);
    assert!(
        shell
            .document_dump()
            .starts_with("debug dump document: \"Untitled 1 (2)\""),
        "{}",
        shell.document_dump()
    );
    assert!(shell.document_dump().ends_with("duplicated true"));
    assert_eq!(
        shell.shown_notice().as_deref(),
        Some("Only accepted changes were copied.")
    );
    assert!(
        draft_lines(&shell).contains(&"debug dump draft: None tool=Select sketch=None".to_string()),
        "the copy opens without the draft"
    );

    let view = saved(&mut shell, "Workshop").1;
    let (original, copy) = (
        primary(&view, "Untitled 1"),
        primary(&view, "Untitled 1 (2)"),
    );
    assert!((depth(&view, copy) - 5.0).abs() < 1e-9);
    let moved = user_state(&view, original)["view"].clone();
    assert_ne!(moved, opened, "the camera moved");
    assert_eq!(user_state(&view, copy)["view"], moved);

    shell.msg("tab:1");
    assert_eq!(draft_lines(&shell), draft, "the original keeps its draft");
}

#[test]
fn a_copy_from_the_title_menu_of_a_part_without_a_thumbnail_renders_its_own() {
    let _serial = serial();
    let folder = scratch("thumbnail");
    let mut part = WorkspaceHarness::part();
    plate(&mut part, "5");
    part.save(&folder.join("project"));
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.add_project_folder(&folder.join("project"), "Workshop");
    shell.msg("opendoc:0");
    shell.workspace_msg("edit:1");
    shell.workspace_msg("value:8");
    shell.workspace_msg("accept");
    assert!(!shell.has_thumbnail("Untitled 1"));

    shell.msg("duplicate");
    shell.render_thumbnails();
    assert!(shell.has_thumbnail("Untitled 1 (2)"));
}

/// The lines of the dump of the tab on screen that name its open step and its values.
fn draft_lines(shell: &ShellHarness) -> Vec<String> {
    shell
        .dump()
        .into_iter()
        .filter(|line| {
            line.starts_with("debug dump draft:") || line.starts_with("debug dump value handle:")
        })
        .collect()
}

/// Makes the folder `path` read only until dropped.
#[cfg(unix)]
struct ReadOnly(PathBuf);

#[cfg(unix)]
impl ReadOnly {
    fn new(path: PathBuf) -> Self {
        Self::set(&path, true);
        Self(path)
    }

    fn set(path: &Path, readonly: bool) {
        let mut permissions = std::fs::metadata(path).unwrap().permissions();
        permissions.set_readonly(readonly);
        std::fs::set_permissions(path, permissions).unwrap();
    }
}

#[cfg(unix)]
impl Drop for ReadOnly {
    fn drop(&mut self) {
        Self::set(&self.0, false);
    }
}

/// Autosaves until `done`, since a save runs on a thread of its own, for at most a few seconds.
#[cfg(unix)]
fn saved_until(shell: &mut ShellHarness, done: impl Fn(&ShellHarness) -> bool) {
    for _ in 0..40 {
        shell.autosave();
        if done(shell) {
            return;
        }
    }
}

// A read only folder still takes new files on Windows.
#[cfg(unix)]
#[test]
fn a_copy_made_while_writes_fail_is_written_once_they_succeed() {
    let _serial = serial();
    let folder = scratch("writes");
    let mut part = WorkspaceHarness::part();
    plate(&mut part, "5");
    part.save(&folder.join("project"));
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.add_project_folder(&folder.join("project"), "Workshop");
    shell.msg("opendoc:0");

    let readonly = ReadOnly::new(shell.personal_project_folder("Workshop"));
    shell.msg("duplicate");
    shell.workspace_msg("addparam:width=12 mm");
    saved_until(&mut shell, |shell| shell.shown_notice().is_some());
    let banner = shell.shown_notice().unwrap_or_default();
    assert!(banner.starts_with("Autosave failed, retrying."), "{banner}");
    assert!(
        shell.document_dump().contains("\"Untitled 1 (2)\""),
        "the copy's tab stays"
    );
    shell.msg("tab:0");
    assert_eq!(shell.shown_notice(), Some(banner));

    drop(readonly);
    saved_until(&mut shell, |shell| shell.shown_notice().is_none());
    assert_eq!(shell.shown_notice(), None);
    shell.restart();
    let view = saved(&mut shell, "Workshop").1;
    let copy = persistent(&view, primary(&view, "Untitled 1 (2)"));
    assert!(
        copy.to_string().contains("\"width\""),
        "the edit was written: {copy}"
    );
    let original = persistent(&view, primary(&view, "Untitled 1"));
    assert!(!original.to_string().contains("\"width\""));
}
