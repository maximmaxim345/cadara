//! One user per install (`docs/specs/saved-format.md` section 14.10): the user id and display
//! name kept outside every project, the sessions that record them, and user state resolved as
//! every `local` change first, then the viewer's own.

use modeling_module::body::{BodyId, PartId};
use modeling_module::persistent_user_data::{PersistentUserData, SavedView, UserChange};
use modeling_module::ModelingModule;
use std::path::{Path, PathBuf};
use storage::files::{deserialize_project, serialize_project};
use storage::layout::library_dir;
use uuid::Uuid;
use workspace_kit::ui::install_user::{install_user, CurrentUser, InstallUser};
use workspace_kit::ui::library::{load_state, open_state};

fn fresh_root() -> PathBuf {
    let root = std::env::temp_dir().join(format!("cadara-user-{}", Uuid::new_v4()));
    std::fs::create_dir_all(library_dir(&root)).unwrap();
    root
}

/// The user of the install at `root`, made when it has none.
fn install(root: &Path) -> InstallUser {
    install_user(root, &InstallUser::new_random())
        .unwrap()
        .user
        .expect("a disk knows right away")
}

fn registry() -> project::ModuleRegistry {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    reg
}

fn camera(yaw: f32) -> SavedView {
    SavedView {
        target: [0.0, 0.0, 0.0],
        yaw,
        pitch: 0.5,
        roll: 0.0,
        distance: 10.0,
        orthographic: false,
        window: None,
        face_view: false,
    }
}

fn part(n: u128) -> PartId {
    PartId::Body(BodyId {
        step: Uuid::from_u128(n),
        seed: None,
        index: 0,
    })
}

fn set(project: &mut project::Project, reg: &project::ModuleRegistry, changes: Vec<UserChange>) {
    let view = project.create_view(reg).unwrap();
    let data = view.open_data_by_type::<ModelingModule>().next().unwrap();
    let mut cb = project::ChangeBuilder::from(&data);
    for change in changes {
        data.apply_persistent_user(change, &mut cb);
    }
    project.apply_user_state(cb, reg).unwrap();
}

fn user_state(project: &project::Project, reg: &project::ModuleRegistry) -> PersistentUserData {
    let view = project.create_view(reg).unwrap();
    let state = view
        .open_data_by_type::<ModelingModule>()
        .next()
        .unwrap()
        .persistent_user
        .clone();
    state
}

/// A project file as a build of format version 1 wrote it: a part with a camera and a hidden
/// part, all written as `local`.
fn version_1_file(reg: &project::ModuleRegistry) -> Vec<u8> {
    let mut project = project::Project::new();
    project.write_as_version_1(true);
    let view = project.create_view(reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let _ = view.create_document::<ModelingModule>(&mut cb, "/Part".try_into().unwrap());
    project.apply_changes(cb, reg).unwrap();
    set(
        &mut project,
        reg,
        vec![
            UserChange::SetView(camera(1.0)),
            UserChange::SetPartHidden(part(1), true),
        ],
    );
    let bytes = serialize_project(&project, reg).unwrap();
    let mut body: serde_json::Value =
        serde_json::from_slice(&project::format::decode(&bytes).unwrap()).unwrap();
    body["branch"] = serde_json::json!(project::BranchId::main());
    let mut old = project::format::encode(&serde_json::to_vec(&body).unwrap());
    old[6..8].copy_from_slice(&1u16.to_le_bytes());
    old
}

/// `bytes` opened by the install `user`, as the app opens a project.
fn open_as(bytes: &[u8], user: &InstallUser, reg: &project::ModuleRegistry) -> project::Project {
    let mut project = deserialize_project(bytes, reg).unwrap();
    user.write_as(&mut project);
    project
}

fn user(n: u128, name: &str) -> InstallUser {
    InstallUser {
        id: project::UserId::from_uuid(Uuid::from_u128(n)),
        name: Some(name.into()),
    }
}

#[test]
fn an_install_makes_its_user_once_in_its_own_file() {
    let root = fresh_root();
    let settings = r#"{"show_constraints": true, "touch_density": true}"#;
    std::fs::write(library_dir(&root).join("state.json"), settings).unwrap();

    let first = install(&root);
    let again = install(&root);

    assert_eq!(first, again);
    assert_ne!(first.id, project::UserId::local());
    assert_eq!(first.name, None);
    let json: serde_json::Value =
        serde_json::from_slice(&std::fs::read(library_dir(&root).join("user.json")).unwrap())
            .unwrap();
    assert_eq!(json, serde_json::json!({ "id": first.id }));
    assert_eq!(
        std::fs::read_to_string(library_dir(&root).join("state.json")).unwrap(),
        settings,
        "the settings stay as they were"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

/// Builds from 2026-11-30 to 2026-12-05 save `state.json` with only the fields they know, and
/// any build may reset an unreadable one: none of that touches the user.
#[test]
fn rewriting_or_resetting_the_settings_leaves_the_user_alone() {
    let root = fresh_root();
    let first = install(&root);
    let state = library_dir(&root).join("state.json");
    std::fs::write(&state, r#"{"recent": [], "show_constraints": true}"#).unwrap();
    assert_eq!(install(&root), first);
    std::fs::write(&state, serde_json::to_vec(&load_state(&root)).unwrap()).unwrap();
    assert_eq!(install(&root), first);
    std::fs::write(&state, "not json").unwrap();
    let (_, reset) = open_state(&root);
    assert!(reset.is_some());
    assert_eq!(install(&root), first);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_file_without_a_user_is_kept_aside_and_a_deleted_one_makes_a_new_user() {
    let root = fresh_root();
    let file = library_dir(&root).join("user.json");
    let kept = |name: &str| std::fs::read_to_string(library_dir(&root).join(name)).unwrap();
    std::fs::write(&file, r#"{"name": "no id"}"#).unwrap();
    let first = install(&root);
    assert_eq!(kept("user.unreadable.json"), r#"{"name": "no id"}"#);
    assert_eq!(install(&root), first);

    // `local`, as whom older builds wrote, is nobody's own id.
    let local = serde_json::json!({ "id": project::UserId::local(), "name": "Robin" }).to_string();
    std::fs::write(&file, &local).unwrap();
    let second = install(&root);
    assert_ne!(second.id, project::UserId::local());
    assert_eq!(kept("user.unreadable-2.json"), local);
    assert_eq!(kept("user.unreadable.json"), r#"{"name": "no id"}"#);
    assert_eq!(install(&root), second);

    std::fs::remove_file(&file).unwrap();
    assert_ne!(install(&root), second);
    std::fs::remove_dir_all(&root).unwrap();
}

/// A folder in the file's place reads with an error other than a missing file.
#[test]
fn a_new_name_stays_with_the_user() {
    let root = fresh_root();
    let id = install(&root).id;
    let mut user = CurrentUser::default();
    // Named before the install knows its user, and once more after.
    for name in ["Robin", "Robin B"] {
        user.set_name(&root, name.to_owned()).unwrap();
        user.store(&root, std::time::Instant::now()).unwrap();
        assert_eq!(user.user().id, id);
        let next = install(&root);
        assert_eq!((next.id, next.name.as_deref()), (id, Some(name)));
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_user_file_that_does_not_open_stays_and_makes_no_new_user() {
    let root = fresh_root();
    let blocked = library_dir(&root).join("user.json");
    std::fs::create_dir(&blocked).unwrap();
    assert!(install_user(&root, &InstallUser::new_random()).is_err());
    assert!(blocked.is_dir());
    let files = std::fs::read_dir(library_dir(&root)).unwrap().count();
    assert_eq!(files, 1, "nothing is stored or kept beside it");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn windows_starting_at_once_all_write_as_the_user_one_of_them_stored() {
    for found in [None, Some("not json")] {
        for _ in 0..50 {
            let root = fresh_root();
            if let Some(found) = found {
                std::fs::write(library_dir(&root).join("user.json"), found).unwrap();
            }
            let start = std::sync::Barrier::new(6);
            let windows: Vec<_> = std::thread::scope(|scope| {
                let windows: Vec<_> = (0..6)
                    .map(|_| {
                        scope.spawn(|| {
                            start.wait();
                            let mut user = CurrentUser::default();
                            // Six windows may hold the lock of an unusable file for longer than
                            // one waits, and the app tries again.
                            while user.store(&root, std::time::Instant::now()).is_err() {}
                            let mut project = project::Project::new();
                            user.write_as(&mut project);
                            (project.user(), user.take_reset())
                        })
                    })
                    .collect();
                windows.into_iter().map(|w| w.join().unwrap()).collect()
            });
            let stored = install(&root).id;
            assert!(windows.iter().all(|(user, _)| *user == stored));
            let told = windows.iter().filter(|(_, reset)| reset.is_some()).count();
            assert_eq!(told, usize::from(found.is_some()), "one window tells");
            std::fs::remove_dir_all(&root).unwrap();
        }
    }
}

#[test]
fn a_session_of_an_install_records_its_user_and_display_name() {
    let reg = registry();
    let robin = user(7, "Robin");
    let mut project = open_as(&version_1_file(&reg), &robin, &reg);
    set(&mut project, &reg, vec![UserChange::SetView(camera(2.0))]);
    let body: serde_json::Value = serde_json::from_slice(
        &project::format::decode(&serialize_project(&project, &reg).unwrap()).unwrap(),
    )
    .unwrap();
    let started: Vec<_> = body["log"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["payload"].get("NewSession"))
        .collect();
    assert_eq!(started.len(), 2);
    assert_eq!(
        started[0]["user"],
        serde_json::json!(project::UserId::local())
    );
    assert_eq!(started[1]["user"], serde_json::json!(robin.id));
    assert_eq!(started[1]["name"], "Robin");
}

#[test]
fn a_user_who_upgrades_keeps_the_camera_and_hidden_parts_of_the_old_build() {
    let reg = registry();
    let old = version_1_file(&reg);
    let robin = user(7, "Robin");

    let mut project = open_as(&old, &robin, &reg);
    let state = user_state(&project, &reg);
    assert_eq!(state.view, Some(camera(1.0)));
    assert!(state.hidden_parts.contains(&part(1)));

    set(&mut project, &reg, vec![UserChange::SetView(camera(2.0))]);
    let saved = serialize_project(&project, &reg).unwrap();
    let reopened = open_as(&saved, &robin, &reg);
    let state = user_state(&reopened, &reg);
    assert_eq!(
        state.view,
        Some(camera(2.0)),
        "the own camera on top of the old one"
    );
    assert!(state.hidden_parts.contains(&part(1)));

    let other = open_as(&saved, &user(8, "Sam"), &reg);
    let state = user_state(&other, &reg);
    assert_eq!(
        state.view,
        Some(camera(1.0)),
        "another user starts from the old camera"
    );
    assert!(state.hidden_parts.contains(&part(1)));

    // A project that showed one user's state shows another's once the user changes.
    assert_eq!(user_state(&project, &reg).view, Some(camera(2.0)));
    user(8, "Sam").write_as(&mut project);
    assert_eq!(user_state(&project, &reg).view, Some(camera(1.0)));
    assert_eq!(project.create_view(&reg).unwrap().user(), user(8, "Sam").id);
}

#[test]
fn two_installs_that_merge_each_keep_their_own_user_state() {
    let reg = registry();
    let old = version_1_file(&reg);
    let (robin, sam) = (user(7, "Robin"), user(8, "Sam"));

    let mut a = open_as(&old, &robin, &reg);
    set(
        &mut a,
        &reg,
        vec![
            UserChange::SetView(camera(2.0)),
            UserChange::SetPartHidden(part(1), false),
        ],
    );
    let mut b = open_as(&old, &sam, &reg);
    set(
        &mut b,
        &reg,
        vec![
            UserChange::SetView(camera(3.0)),
            UserChange::SetPartHidden(part(2), true),
        ],
    );

    let copy_of_a = a.fork_replica(a.user());
    a.merge_remote(&b, &reg).unwrap();
    b.merge_remote(&copy_of_a, &reg).unwrap();
    let sorted = |p: &project::Project| {
        let mut log: Vec<String> = p
            .log()
            .iter()
            .map(|e| serde_json::to_string(e).unwrap())
            .collect();
        log.sort();
        log
    };
    assert_eq!(
        sorted(&a),
        sorted(&b),
        "both installs hold the same entries"
    );

    let state = user_state(&a, &reg);
    assert_eq!(state.view, Some(camera(2.0)));
    assert!(!state.hidden_parts.contains(&part(1)));
    assert!(!state.hidden_parts.contains(&part(2)));
    let state = user_state(&b, &reg);
    assert_eq!(state.view, Some(camera(3.0)));
    assert!(state.hidden_parts.contains(&part(1)));
    assert!(state.hidden_parts.contains(&part(2)));
}

#[cfg(debug_driver)]
#[test]
fn the_shell_writes_a_project_it_opens_again_as_the_user_of_the_install() {
    let mut shell = cadara_lib::harness::ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("save");
    shell.restart();
    shell.resize(1280.0, 800.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.msg("docrename");
    shell.msg("docname:Bracket");
    shell.msg("doccommit");
    shell.msg("save");

    let root = shell.projects_dir().to_path_buf();
    let users = writers(&saved_log(&root.join("New project")));
    assert_eq!(users.len(), 2, "each start of the shell writes one session");
    assert!(users.iter().all(|user| *user == install(&root).id));
}

/// The log of the project folder `folder`.
fn saved_log(folder: &Path) -> Vec<serde_json::Value> {
    let stored = std::fs::read(storage::layout::log_path(folder)).unwrap();
    let mut body: serde_json::Value =
        serde_json::from_slice(&project::format::decode(&stored).unwrap()).unwrap();
    serde_json::from_value(body["log"].take()).unwrap()
}

/// The users of the sessions in `log`, oldest first.
fn writers(log: &[serde_json::Value]) -> Vec<project::UserId> {
    log.iter()
        .filter_map(|entry| entry["payload"].get("NewSession"))
        .map(|started| serde_json::from_value(started["user"].clone()).unwrap())
        .collect()
}

fn user_states(log: &[serde_json::Value]) -> usize {
    log.iter()
        .filter(|entry| entry["payload"].get("UserState").is_some())
        .count()
}

/// The shell on a projects folder whose user file does not open, with a section in an empty
/// Part of a new project, and that project's folder.
#[cfg(debug_driver)]
fn shell_without_a_stored_user() -> (cadara_lib::harness::ShellHarness, PathBuf) {
    let projects = fresh_root();
    std::fs::create_dir(library_dir(&projects).join("user.json")).unwrap();
    let mut shell = cadara_lib::harness::ShellHarness::with_projects(&projects);
    std::fs::remove_dir_all(&projects).unwrap();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.workspace_msg("section");
    shell.workspace_msg("section:xy");
    shell.workspace_msg("section:ok");
    shell.msg("save");
    let project = shell.projects_dir().join("New project");
    (shell, project)
}

#[cfg(debug_driver)]
fn sections(shell: &cadara_lib::harness::ShellHarness) -> usize {
    let view = shell.project_view().expect("a project is open");
    let data = view.open_data_by_type::<ModelingModule>().next();
    data.expect("the project holds a Part")
        .persistent_user
        .sections
        .len()
}

#[cfg(debug_driver)]
#[test]
fn a_user_that_is_not_stored_shows_an_error_and_holds_user_state_back_until_it_is() {
    let (mut shell, project) = shell_without_a_stored_user();
    let error = shell.file_banner().expect("an error shows").to_string();
    assert!(
        error.contains("Keep the app open while it retries"),
        "{error}"
    );
    assert_eq!(sections(&shell), 1, "the section shows meanwhile");
    let log = saved_log(&project);
    assert!(
        log.iter()
            .any(|entry| entry.to_string().contains("CreateDocument")),
        "the model is saved"
    );
    assert_eq!(user_states(&log), 0, "{log:?}");
    assert!(!writers(&log).contains(&project::UserId::local()));

    let blocked = library_dir(shell.projects_dir()).join("user.json");
    std::fs::remove_dir(&blocked).unwrap();
    shell.msg("save");
    assert_eq!(shell.file_banner(), None);
    let log = saved_log(&project);
    assert!(user_states(&log) > 0);
    let stored = install(shell.projects_dir()).id;
    assert_eq!(writers(&log), [stored], "the user stayed the same");
    shell.restart();
    shell.resize(1280.0, 800.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    assert_eq!(sections(&shell), 1);
}

#[cfg(debug_driver)]
#[test]
fn held_user_state_goes_to_the_user_another_window_stored() {
    let (mut shell, project) = shell_without_a_stored_user();
    let file = library_dir(shell.projects_dir()).join("user.json");
    std::fs::remove_dir(&file).unwrap();
    let robin = user(7, "Robin");
    std::fs::write(&file, serde_json::to_vec(&robin).unwrap()).unwrap();
    shell.msg("save");
    assert_eq!(sections(&shell), 1);
    let log = saved_log(&project);
    let writers = writers(&log);
    assert_eq!(writers.len(), 2);
    assert_eq!(writers[1], robin.id);
    let started = log
        .iter()
        .find(|entry| entry["payload"]["NewSession"]["user"] == serde_json::json!(robin.id))
        .unwrap();
    let states: Vec<_> = log
        .iter()
        .filter(|entry| entry["payload"].get("UserState").is_some())
        .collect();
    assert!(!states.is_empty());
    assert!(states
        .iter()
        .all(|entry| entry["session"] == started["session"]));
}

#[cfg(debug_driver)]
#[test]
fn a_blocked_user_file_is_tried_again_without_a_save() {
    let (mut shell, _) = shell_without_a_stored_user();
    std::fs::remove_dir(library_dir(shell.projects_dir()).join("user.json")).unwrap();
    let start = std::time::Instant::now();
    while shell.file_banner().is_some() {
        assert!(start.elapsed().as_secs() < 10, "nothing tried again");
        std::thread::sleep(std::time::Duration::from_millis(20));
        shell.settle();
    }
    assert!(library_dir(shell.projects_dir())
        .join("user.json")
        .is_file());
}

/// Makes `folder` read only, or writable again.
#[cfg(all(debug_driver, unix))]
fn set_read_only(folder: &Path, read_only: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mode = if read_only { 0o555 } else { 0o755 };
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// Neither the project nor a copy beside it can be written, and nor can the user file.
#[cfg(all(debug_driver, unix))]
#[test]
fn a_failed_save_shows_instead_of_the_user_file_and_keeps_the_window_open() {
    let (mut shell, project) = shell_without_a_stored_user();
    let projects = shell.projects_dir().to_path_buf();
    shell.msg("docrename");
    shell.msg("docname:Bracket");
    shell.msg("doccommit");
    set_read_only(&project, true);
    set_read_only(&projects, true);
    let closed = [shell.close_window()];
    let first = shell.file_banner().map(str::to_string);
    shell.msg("save");
    let again = shell.file_banner().map(str::to_string);
    shell.dismiss_file_banner();
    shell.msg("save");
    let dismissed = shell.file_banner().map(str::to_string);
    let closed = [closed[0], shell.close_window()];
    set_read_only(&project, false);
    set_read_only(&projects, false);

    let first = first.expect("the failed save shows");
    assert!(first.contains("Autosave failed"), "{first}");
    assert_eq!(again, Some(first), "the user file does not replace it");
    assert_eq!(dismissed, None, "it stays dismissed");
    assert_eq!(closed, [false, true], "closing again closes");
    shell.msg("save");
    assert_eq!(shell.file_banner(), None, "the user file was told of once");
}

#[cfg(debug_driver)]
#[test]
fn a_replaced_user_file_is_told_of_once_after_what_shows_already() {
    let projects = fresh_root();
    std::fs::write(library_dir(&projects).join("user.json"), "not json").unwrap();
    std::fs::write(library_dir(&projects).join("state.json"), "not json").unwrap();
    let mut shell = cadara_lib::harness::ShellHarness::with_projects(&projects);
    std::fs::remove_dir_all(&projects).unwrap();
    let banner = shell.file_banner().expect("the reset settings show");
    assert!(banner.contains("state.unreadable.json"), "{banner}");
    shell.dismiss_file_banner();
    let banner = shell.file_banner().expect("the replaced user shows");
    assert!(banner.contains("user.unreadable.json"), "{banner}");
    shell.dismiss_file_banner();
    assert_eq!(shell.file_banner(), None);
}

/// The harness of a workspace writes even its first document as the user the shell would.
#[test]
fn the_harness_writes_its_first_document_as_the_user_of_its_install() {
    let part = cadara_lib::harness::WorkspaceHarness::part();
    let root = storage::layout::projects_root();
    let folder = root.join("Project");
    part.save(&folder);
    assert_eq!(writers(&saved_log(&folder)), [install(&root).id]);
}
