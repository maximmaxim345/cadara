//! Work that stays out of a shared project moves into a copy beside it.
#![cfg(debug_driver)]

mod session_shells;

use cadara_lib::harness::ShellHarness;
use project::{Access, Project};
use session_shells::common::App;
use session_shells::{documents, dumped, use_service, Joining};
use std::path::Path;

fn said(shell: &ShellHarness) -> String {
    shell.shown_notice().unwrap_or_default()
}

fn is_connected(joining: &Joining) -> bool {
    joining.host.participants()[0].is_connected
}

/// The shell in the session of Robin's Shop, away from it with one part more.
fn drew_offline(test: &str) -> Joining {
    let mut joining = Joining::joined(test, "Shop", Access::Edit);
    // Its tab stays as the one of the new part goes.
    joining.shell.msg("opendoc:0");
    joining.shell.msg("home");
    joining.shell.msg("disconnect");
    joining.until("the guest to leave", |_, _, host| {
        !host.participants()[0].is_connected
    });
    joining.shell.msg("newdoc");
    joining.shell.msg("home");
    assert_eq!(documents(&joining.shell), 2);
    joining
}

/// The project in the folder `path` as the disk has it.
fn on_disk(path: &Path, robin: &App) -> Project {
    let log = std::fs::read(storage::layout::log_path(path)).unwrap();
    Project::from_bytes(&log, &robin.reg).unwrap()
}

fn parts_on_disk(path: &Path, robin: &App) -> usize {
    let view = on_disk(path, robin).create_view(&robin.reg).unwrap();
    let parts = view.documents().count();
    parts
}

fn refuse(joining: &mut Joining) {
    let who = joining.host.participants()[0].id;
    joining.host.set_access(who, Access::View);
    joining.shell.msg("reconnect");
}

#[test]
fn refused_work_moves_into_a_copy() {
    let mut joining = drew_offline("offline-refused");
    refuse(&mut joining);
    joining.until("the notice", |shell, _, _| {
        said(shell).contains("Shop (offline copy)")
    });
    let said = said(&joining.shell);
    assert!(said.contains("withdrew your editing access"), "{said}");
    assert_eq!(documents(&joining.shell), 1);
    joining.shell.msg("save");
    let (shop, copy) = (
        joining.shell.personal_project_folder("Shop"),
        joining.shell.personal_project_folder("Shop (offline copy)"),
    );
    assert_eq!(parts_on_disk(&shop, &joining.robin), 1);
    assert_eq!(parts_on_disk(&copy, &joining.robin), 2);
    // It belongs to no session.
    assert!(!storage::layout::join_state_path(&copy).exists());
    // The exchange goes on without it.
    joining.robin.draw("/Box");
    joining.until("the box", |shell, _, _| documents(shell) == 2);
    assert_eq!(joining.robin.parts().len(), 2);
    assert!(is_connected(&joining));
    // Nothing looks through the log again while nothing changes.
    let looks = |shell: &mut ShellHarness| {
        for _ in 0..20 {
            shell.poll();
        }
        let lines = shell.session_dump();
        let line = lines.into_iter().find(|line| line.contains("sync waiting"));
        line.unwrap()
    };
    let before = looks(&mut joining.shell);
    assert_eq!(looks(&mut joining.shell), before);
    let next = joining
        .shell
        .personal_project_folder("Shop (offline copy 2)");
    assert!(!next.exists());
}

#[test]
fn work_that_never_arrived_before_the_end_moves_into_a_copy() {
    let mut joining = Joining::joined("offline-ended", "Shop", Access::Edit);
    joining.shell.msg("opendoc:0");
    joining.shell.msg("home");
    // Alex edits after the host's last read. Keep the connection open for the notice.
    joining.shell.msg("newdoc");
    joining.shell.msg("home");
    assert_eq!(documents(&joining.shell), 2);
    assert!(is_connected(&joining));
    assert_eq!(joining.robin.parts().len(), 1);
    let host = &mut joining.host;
    joining.robin.lend(|_, local| host.end(local.unwrap()));
    joining.until("the notice", |shell, _, _| {
        said(shell).contains("Shop (offline copy)")
    });
    let said = said(&joining.shell);
    assert!(said.contains("ended the session."), "{said}");
    assert!(said.contains("ask before you do it again"), "{said}");
    assert_eq!(documents(&joining.shell), 1);
    let copy = joining.shell.personal_project_folder("Shop (offline copy)");
    assert_eq!(parts_on_disk(&copy, &joining.robin), 2);
    // What is drawn from now on stays, also after a restart.
    joining.shell.msg("newdoc");
    joining.shell.msg("save");
    joining.shell.restart();
    joining.shell.msg("openproject:0");
    for _ in 0..20 {
        joining.shell.poll();
    }
    let next = joining
        .shell
        .personal_project_folder("Shop (offline copy 2)");
    assert!(!next.exists());
}

/// As after receiving an authenticated end (including from an older host) and quitting
/// before the offline copy was made. Absence alone is never evidence of an end.
fn recorded_end(joining: &mut Joining) {
    let host = &mut joining.host;
    joining.robin.lend(|_, local| host.end(local.unwrap()));
    let way = storage::layout::join_state_path(&joining.folder("Shop"));
    let mut file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&way).unwrap()).unwrap();
    file["over"] = "ended".into();
    std::fs::write(way, file.to_string()).unwrap();
}

/// Reopens the project after the end. Expects no copy.
fn ends_without_a_copy(joining: &mut Joining) {
    recorded_end(joining);
    use_service(&mut joining.shell, &joining.service);
    joining.shell.msg("openproject:0");
    joining.until("the end", |shell, _, _| dumped(shell, "Over(Ended)") == 1);
    for _ in 0..20 {
        joining.shell.poll();
    }
    let shop = joining.shell.personal_project_folder("Shop");
    assert_eq!(parts_on_disk(&shop, &joining.robin), 2);
    let copy = joining.shell.personal_project_folder("Shop (offline copy)");
    assert!(!copy.exists());
}

#[test]
fn what_the_host_drew_is_no_offline_work() {
    let mut joining = Joining::joined("offline-host", "Shop", Access::Edit);
    joining.shell.msg("opendoc:0");
    joining.shell.msg("home");
    let shop = joining.shell.personal_project_folder("Shop");
    let way = storage::layout::join_state_path(&shop);
    joining.until("what the host said", |_, _, _| {
        std::fs::read_to_string(&way).is_ok_and(|file| file.contains("told"))
    });
    let before = std::fs::read(&way).unwrap();
    joining.robin.draw("/Box");
    joining.until("the box", |shell, _, _| documents(shell) == 2);
    joining.shell.msg("save");
    joining.shell.restart();
    // As when the app ended before it wrote what the host said last.
    std::fs::write(&way, before).unwrap();
    ends_without_a_copy(&mut joining);
}

#[test]
fn what_the_host_took_right_before_the_app_ended_is_no_offline_work() {
    let mut joining = Joining::joined("offline-taken", "Shop", Access::Edit);
    let shop = joining.shell.personal_project_folder("Shop");
    let way = storage::layout::join_state_path(&shop);
    joining.until("what the host said", |_, _, _| {
        std::fs::read_to_string(&way).is_ok_and(|file| file.contains("told"))
    });
    joining.shell.msg("newdoc");
    joining.shell.msg("home");
    joining.until("the answer", |shell, robin, _| {
        robin.parts().len() == 2 && dumped(shell, "status \"Up to date\"") == 1
    });
    joining.shell.restart();
    ends_without_a_copy(&mut joining);
}

#[test]
fn work_of_a_user_this_install_lost_moves_into_the_copy_too() {
    let mut joining = drew_offline("offline-user");
    joining.shell.msg("save");
    let user = storage::layout::library_dir(joining.shell.projects_dir()).join("user.json");
    let known = std::fs::read(&user).unwrap();
    let (shop, copy) = (
        joining.shell.personal_project_folder("Shop"),
        joining.shell.personal_project_folder("Shop (offline copy)"),
    );
    recorded_end(&mut joining);

    // The app starts without knowing its user and draws as one nobody will know later.
    std::fs::remove_file(&user).unwrap();
    std::fs::create_dir(&user).unwrap();
    joining.shell.restart();
    use_service(&mut joining.shell, &joining.service);
    joining.shell.msg("openproject:0");
    joining.shell.msg("newdoc");
    joining.until("the end", |shell, _, _| dumped(shell, "Over(Ended)") == 1);
    for _ in 0..20 {
        joining.shell.poll();
    }
    assert!(!copy.exists(), "nobody knows yet whose work it is");

    std::fs::remove_dir(&user).unwrap();
    std::fs::write(&user, known).unwrap();
    joining.until("the copy", |_, _, _| copy.exists());
    joining.shell.msg("save");
    assert_eq!(parts_on_disk(&copy, &joining.robin), 3);
    assert_eq!(parts_on_disk(&shop, &joining.robin), 1);
}

#[test]
fn work_only_a_lost_user_did_moves_into_a_copy_too() {
    let mut joining = Joining::joined("offline-user-only", "Shop", Access::Edit);
    joining.shell.msg("disconnect");
    joining.until("the guest to leave", |_, _, host| {
        !host.participants()[0].is_connected
    });
    joining.shell.msg("save");
    let user = storage::layout::library_dir(joining.shell.projects_dir()).join("user.json");
    let known = std::fs::read(&user).unwrap();

    std::fs::remove_file(&user).unwrap();
    std::fs::create_dir(&user).unwrap();
    joining.shell.restart();
    use_service(&mut joining.shell, &joining.service);
    joining.shell.msg("openproject:0");
    joining.shell.msg("newdoc");
    // The host doesn't answer meanwhile.
    for _ in 0..20 {
        joining.shell.poll();
    }
    joining.shell.msg("save");

    std::fs::remove_dir(&user).unwrap();
    std::fs::write(&user, known).unwrap();
    recorded_end(&mut joining);
    joining.shell.restart();
    use_service(&mut joining.shell, &joining.service);
    joining.shell.msg("openproject:0");
    let copy = joining.shell.personal_project_folder("Shop (offline copy)");
    joining.until("the copy", |_, _, _| copy.exists());
    joining.shell.msg("save");
    let shop = joining.shell.personal_project_folder("Shop");
    assert_eq!(parts_on_disk(&copy, &joining.robin), 2);
    assert_eq!(parts_on_disk(&shop, &joining.robin), 1);
}

#[test]
fn work_after_the_install_got_a_new_user_does_not_hide_the_old() {
    let mut joining = drew_offline("offline-new-user");
    joining.shell.msg("save");
    let user = storage::layout::library_dir(joining.shell.projects_dir()).join("user.json");
    recorded_end(&mut joining);
    std::fs::write(&user, "not json").unwrap();
    joining.shell.restart();
    use_service(&mut joining.shell, &joining.service);
    joining.shell.msg("openproject:0");
    let copy = joining.shell.personal_project_folder("Shop (offline copy)");
    joining.until("the copy", |_, _, _| copy.exists());
    assert_eq!(parts_on_disk(&copy, &joining.robin), 2);
}

#[cfg(unix)]
#[test]
fn work_waits_in_the_project_until_its_copy_is_written() {
    use std::os::unix::fs::PermissionsExt;
    let mut joining = drew_offline("offline-disk");
    let shop = joining.shell.personal_project_folder("Shop");
    let allow = |mode| {
        let mode = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(shop.parent().unwrap(), mode).unwrap();
    };
    allow(0o555);
    refuse(&mut joining);
    joining.until("the banner", |shell, _, _| {
        said(shell).contains("could not be saved as a copy")
    });
    assert_eq!(documents(&joining.shell), 2);
    joining.until("the status", |shell, _, _| {
        dumped(shell, "status \"Saved on this device, 1 change waiting\"") == 1
    });
    // It waits longer after each failure, a minute at most.
    for pause in [5, 10, 20, 40, 60, 60] {
        let waited = joining.shell.end_offline_copy_pause(&shop);
        assert_eq!(waited, Some(std::time::Duration::from_secs(pause)));
        joining.shell.poll();
    }
    joining.shell.end_offline_copy_pause(&shop);
    allow(0o755);
    joining.until("the notice", |shell, _, _| {
        said(shell).contains("separate project Shop (offline copy)")
    });
    assert_eq!(documents(&joining.shell), 1);
}

#[test]
fn an_open_dialog_stays_open_as_refused_work_goes() {
    let mut joining = drew_offline("offline-draft");
    joining.shell.msg("opendoc:0");
    joining.shell.workspace_msg("add:sketch");
    let draft = |shell: &ShellHarness| {
        let lines = shell.dump();
        lines
            .into_iter()
            .find(|line| line.starts_with("debug dump draft:"))
    };
    let before = draft(&joining.shell).unwrap();
    assert!(before.contains("Some"), "{before}");
    refuse(&mut joining);
    joining.until("the notice", |shell, _, _| {
        said(shell).contains("Shop (offline copy)")
    });
    assert_eq!(draft(&joining.shell).as_deref(), Some(before.as_str()));
    assert_eq!(dumped(&joining.shell, "stage=In"), 1);
}

#[test]
fn removal_survives_a_restart_before_the_viewer_file_is_written() {
    let mut joining = drew_offline("offline-removed-crash");
    joining.shell.msg("save");
    let shop = joining.shell.personal_project_folder("Shop");
    let viewer = storage::layout::viewer_path(&shop);
    let editor = std::fs::read(&viewer).unwrap();
    let log = storage::layout::log_path(&shop);
    let pending = std::fs::read(&log).unwrap();
    let who = joining.host.participants()[0].id;
    joining
        .robin
        .lend(|_, local| joining.host.remove(who, local.unwrap()));
    joining.shell.msg("reconnect");
    joining.until("the copy", |shell, _, _| {
        said(shell).contains("Shop (offline copy)")
    });
    joining.shell.msg("save");
    joining.shell.restart();
    // The copy and removal reached disk, but the shorter log and new grant did not.
    std::fs::write(&log, pending).unwrap();
    std::fs::write(&viewer, editor).unwrap();
    let index = joining.shell.project_index("Shop");
    joining.shell.msg(&format!("openproject:{index}"));
    assert_eq!(dumped(&joining.shell, "Over(Removed)"), 1);
    assert_eq!(dumped(&joining.shell, "access View"), 1);
    joining.until("the verified copy", |shell, _, _| documents(shell) == 1);
    joining.shell.msg("newdoc");
    assert_eq!(documents(&joining.shell), 1);
    assert!(!joining
        .shell
        .personal_project_folder("Shop (offline copy 2)")
        .exists());
    let copy = joining.shell.personal_project_folder("Shop (offline copy)");
    assert_eq!(parts_on_disk(&copy, &joining.robin), 2);
}

/// Robin builds on the guest's first edit. The guest makes another one offline.
fn draw_before_and_after_disconnect(joining: &mut Joining) {
    joining.shell.msg("newdoc");
    joining.shell.msg("home");
    joining.until("the accepted part", |_, robin, _| robin.parts().len() == 2);
    joining.robin.draw("/Dependent");
    joining.until("the host's part", |shell, _, _| documents(shell) == 3);
    joining.shell.msg("disconnect");
    joining.until("the guest to leave", |_, _, host| {
        !host.participants()[0].is_connected
    });
    joining.shell.msg("newdoc");
    joining.shell.msg("home");
    joining.shell.msg("save");
    joining.shell.restart();
}

#[test]
fn a_removed_editor_without_a_summary_keeps_offline_work_after_restart() {
    let mut joining = Joining::joined("offline-removed-end", "Shop", Access::Edit);
    draw_before_and_after_disconnect(&mut joining);
    let shop = joining.shell.personal_project_folder("Shop");
    let design = |project: &Project| {
        project
            .log()
            .iter()
            .filter(|entry| entry.changes_the_design())
            .map(project::LogEntry::key)
            .collect::<std::collections::BTreeSet<_>>()
    };
    let accepted = design(joining.robin.project());
    let with_offline = design(&on_disk(&shop, &joining.robin));
    assert!(with_offline.is_superset(&accepted) && with_offline != accepted);
    let way = storage::layout::join_state_path(&shop);
    let mut file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&way).unwrap()).unwrap();
    file.as_object_mut().unwrap().remove("told").unwrap();
    std::fs::write(&way, serde_json::to_vec(&file).unwrap()).unwrap();

    let who = joining.host.participants()[0].id;
    joining
        .robin
        .lend(|_, local| joining.host.remove(who, local.unwrap()));
    joining.robin.pump_host(&mut joining.host);
    drop(joining.host);
    joining.host = joining.robin.host_with_old_pass();
    joining.robin.until_found(&mut joining.host);
    use_service(&mut joining.shell, &joining.service);
    joining.shell.msg("openproject:0");
    joining.until("the copy", |shell, _, _| {
        assert_eq!(dumped(shell, "Over(Ended)"), 0);
        said(shell).contains("Shop (offline copy)")
    });
    let notice = said(&joining.shell);
    assert!(notice.contains("ended your access"), "{notice}");
    assert!(notice.contains("may have reached the host"), "{notice}");
    joining.shell.msg("save");
    joining.shell.restart();
    let index = joining.shell.project_index("Shop");
    joining.shell.msg(&format!("openproject:{index}"));
    assert_eq!(dumped(&joining.shell, "Over(Removed)"), 1);
    assert_eq!(dumped(&joining.shell, "access View"), 1);
    assert_eq!(documents(&joining.shell), 3);
    let copy = joining.shell.personal_project_folder("Shop (offline copy)");
    assert_eq!(design(&on_disk(&shop, &joining.robin)), accepted);
    assert_eq!(design(&on_disk(&copy, &joining.robin)), with_offline);
    assert_eq!(parts_on_disk(&copy, &joining.robin), 4);
}

#[test]
fn the_copy_notice_allows_for_a_lost_receipt_of_a_stored_edit() {
    let mut joining = Joining::joined("offline-lost-receipt", "Shop", Access::Edit);
    let shop = joining.shell.personal_project_folder("Shop");
    let way = storage::layout::join_state_path(&shop);
    joining.until("the summary", |_, _, _| {
        std::fs::read_to_string(&way).is_ok_and(|file| file.contains("told"))
    });
    let earlier = std::fs::read(&way).unwrap();
    joining.shell.msg("newdoc");
    joining.shell.msg("home");
    joining.until("the accepted part", |_, robin, _| robin.parts().len() == 2);
    joining.shell.msg("save");
    joining.shell.restart();
    // The guest kept only the summary from before the host stored the part.
    std::fs::write(&way, earlier).unwrap();
    recorded_end(&mut joining);
    use_service(&mut joining.shell, &joining.service);
    joining.shell.msg("openproject:0");
    joining.until("the copy", |shell, _, _| {
        said(shell).contains("Shop (offline copy)")
    });
    let notice = said(&joining.shell);
    assert!(notice.contains("may have reached the host"), "{notice}");
    assert!(!notice.contains("did not change"), "{notice}");
    let copy = joining.shell.personal_project_folder("Shop (offline copy)");
    assert_eq!(parts_on_disk(&copy, &joining.robin), 2);
    assert_eq!(joining.robin.parts().len(), 2);
}

#[test]
fn a_lost_receipt_never_takes_another_writers_work_into_the_copy() {
    let mut joining = Joining::joined("offline-dependency", "Shop", Access::Edit);
    let shop = joining.shell.personal_project_folder("Shop");
    let way = storage::layout::join_state_path(&shop);
    joining.until("the summary", |_, _, _| {
        std::fs::read_to_string(&way).is_ok_and(|file| file.contains("told"))
    });
    let earlier = std::fs::read(&way).unwrap();
    draw_before_and_after_disconnect(&mut joining);
    std::fs::write(&way, earlier).unwrap();
    recorded_end(&mut joining);
    use_service(&mut joining.shell, &joining.service);
    joining.shell.msg("openproject:0");
    joining.until("the copy", |shell, _, _| {
        said(shell).contains("Shop (offline copy)")
    });
    assert_eq!(documents(&joining.shell), 3);
    let copy = joining.shell.personal_project_folder("Shop (offline copy)");
    assert_eq!(parts_on_disk(&copy, &joining.robin), 4);
}
