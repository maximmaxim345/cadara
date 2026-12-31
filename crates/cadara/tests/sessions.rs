//! The app in a live session with another device, as its host and as a guest.
#![cfg(debug_driver)]

mod session_shells;

use cadara_lib::harness::ShellHarness;
use project::{Access, AttachmentId, BranchId, ChangeBuilder, Project, ProjectSource, UserId};
use session::{Code, GuestSession, HostSession, NotJoined, Over, Refusal, Stage};
use session_shells::common::{App, Here, QUIET};
use session_shells::{
    documents, dumped, is_all_stored, is_reached, rename_project, until, use_service, Hosted,
    Joining,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use workspace_kit::ui::install_user::{install_user, InstallUser};

#[test]
fn the_host_lets_a_guest_in_and_both_draw() {
    let mut both = Hosted::new("shell-hosts");
    assert_eq!(dumped(&both.shell, "hosting runs=true"), 1);
    let Stage::Waiting { code, host } = both.guest.stage() else {
        panic!("no request");
    };
    assert_eq!(host.as_str(), "Robin");
    let request = format!("request 0 Alex code={}", code.as_str());
    assert_eq!(dumped(&both.shell, &request), 1);

    both.shell.msg("admit:0:view");
    both.until("the project", |_, _, guest| guest.has_arrived());
    assert_eq!(both.guest.title().unwrap().as_str(), "Workshop");
    assert_eq!(both.alex.parts().len(), 1);
    assert_eq!(both.alex.project().access(), Access::View);
    assert_eq!(dumped(&both.shell, "access=view connected=true"), 1);

    both.shell.msg("access:0:shared");
    both.until("the access", |_, alex, _| {
        alex.project().access() == Access::Edit
    });
    both.alex.draw("/Lid");
    both.until("the lid", |shell, _, _| documents(shell) == 2);
    both.shell.msg("newdoc");
    both.until("the other part", |_, alex, _| alex.parts().len() == 3);

    both.shell.msg("removeguest:0");
    both.until("the end of their access", |_, _, guest| {
        matches!(guest.stage(), Stage::Over(Over::Removed))
    });
    assert_eq!(dumped(&both.shell, "removed=true"), 1);
}

#[test]
fn a_host_who_changes_their_name_in_the_settings_is_called_so_by_the_next_guest() {
    let mut both = Hosted::new("shell-renames");
    both.shell.msg("settings");
    both.shell.msg("settingsname:Sam");
    both.shell.msg("settings:close");
    let code = Code::parse(&both.shell.session_code().unwrap()).unwrap();
    both.alex = App::new("shell-renames-kim", "Kim", Some(&both.service));
    let (me, reg) = (both.alex.me.clone(), &both.alex.reg);
    both.guest = GuestSession::join(&both.alex.device, code, me, reg);
    both.until("the request", |_, _, guest| {
        matches!(guest.stage(), Stage::Waiting { .. })
    });
    let Stage::Waiting { host, .. } = both.guest.stage() else {
        panic!("no request");
    };
    assert_eq!(host.as_str(), "Sam");
}

#[test]
fn a_declined_guest_and_an_ended_session_leave_nobody() {
    let mut both = Hosted::new("shell-declines");
    both.shell.msg("decline:0");
    both.until("the answer", |_, _, guest| {
        matches!(guest.stage(), Stage::NotJoined(_))
    });
    assert_eq!(dumped(&both.shell, "request"), 0);
    let code = both.shell.session_code();
    both.shell.msg("replacecode");
    assert_ne!(both.shell.session_code(), code);
    both.shell.msg("endsession");
    assert_eq!(dumped(&both.shell, "hosting"), 0);
    assert!(!both.shell.session_ticks());
    // An app started later never listens for this session.
    both.shell.restart();
    use_service(&mut both.shell, &both.service);
    both.shell.msg("openproject:0");
    assert!(!both.shell.session_ticks());
    assert_eq!(dumped(&both.shell, "service"), 0);
    let code = Code::parse(&code.unwrap()).unwrap();
    both.guest = both.alex.join(code);
    both.until("the end", |_, _, guest| {
        matches!(
            guest.stage(),
            Stage::NotJoined(NotJoined::Refused(Refusal::Absent))
        )
    });
}

#[test]
fn what_a_guest_sent_just_before_the_end_stays() {
    for end in ["endsession", "removeguest:0"] {
        let mut both = Hosted::joined("shell-last-change", "shared");
        // Until both said all they had to say, so what waits then is what Alex draws.
        let mut quiet = 0;
        while quiet < QUIET {
            both.alex.pump_guest(&mut both.guest);
            std::thread::sleep(Duration::from_millis(5));
            let waits = both.shell.session_has_message();
            quiet = if waits { 0 } else { quiet + 1 };
            both.shell.poll();
        }
        both.alex.draw("/Lid");
        // It travels while the shell does nothing.
        let until = Instant::now() + Duration::from_secs(40);
        while !both.shell.session_has_message() {
            assert!(Instant::now() < until, "nothing arrived");
            both.alex.pump_guest(&mut both.guest);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(documents(&both.shell), 1);
        both.shell.msg(end);
        both.until("the end", |shell, _, guest| {
            documents(shell) == 2 && matches!(guest.stage(), Stage::Over(_))
        });
        let waited = both.guest.waited(both.alex.project()).unwrap();
        assert_eq!(waited.missing, [], "{end}");
    }
}

#[test]
fn a_host_hears_once_that_the_version_of_a_guest_does_not_fit() {
    let service = Here::start();
    let mut shell = Hosted::workshop(&service);
    shell.msg("invite:Robin");
    until(&mut shell, "the service", || (), is_reached);
    let code = Code::parse(&shell.session_code().unwrap()).unwrap();
    let mut alex = App::new("shell-unfit", "Alex", Some(&service));
    // A build from before there were assemblies.
    alex.reg = project::ModuleRegistry::new();
    alex.reg.register::<modeling_module::ModelingModule>();
    let guest = alex.join(code);
    let mut hosted = Hosted {
        service,
        shell,
        alex,
        guest,
    };
    hosted.until("the request", |shell, _, _| {
        dumped(shell, "request 0 Alex") == 1
    });
    hosted.shell.msg("admit:0:view");
    let says = |shell: &ShellHarness| {
        let notice = shell.shown_notice().unwrap_or_default();
        notice.starts_with("Alex can't open Workshop yet") && notice.contains("older than yours")
    };
    hosted.until("the notice", |shell, _, _| says(shell));
    hosted.shell.close_banner();
    let away = |guest: &GuestSession| matches!(guest.stage(), Stage::Away(Some(_)));
    hosted.until("the guest", |_, _, guest| away(guest));
    hosted.guest.connect();
    hosted.until("the guest again", |_, _, guest| away(guest));
    for _ in 0..50 {
        hosted.shell.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!says(&hosted.shell), "told twice");
}

#[test]
fn a_second_window_hosts_only_after_the_first_one_closed() {
    let mut both = Hosted::joined("shell-two-windows", "shared");
    both.shell.msg("save");
    let mut second = both.shell.another_window();
    use_service(&mut second, &both.service);
    second.msg("openproject:0");
    second.msg("opendoc:0");
    second.poll();
    assert_eq!(dumped(&second, "elsewhere=true"), 1);
    for refused in ["endsession", "replacecode", "invite:Robin", "reconnect"] {
        second.msg(refused);
        if refused != "reconnect" {
            let banner = second.file_banner().unwrap_or_default();
            assert!(banner.contains("Another window"), "{refused}: {banner}");
        }
        second.dismiss_file_banner();
        second.poll();
        assert_eq!(dumped(&second, "hosting runs=true"), 1, "{refused}");
        assert_eq!(dumped(&second, "elsewhere=true"), 1, "{refused}");
    }

    // What the user draws in the first window, which the second one has not read.
    both.shell.msg("newdoc");
    both.until("the part", |_, alex, _| alex.parts().len() == 2);
    both.shell.quit();
    // Kept, since dropping it removes the folder both windows show.
    let _first = std::mem::replace(&mut both.shell, second);
    both.until("the guest", |shell, _, _| {
        dumped(shell, "connected=true") == 1
    });
    both.alex.draw("/Lid");
    both.until("the lid", |shell, alex, guest| {
        documents(shell) == 3 && is_all_stored(alex, guest)
    });
    let (peer, link) = both.guest.peer();
    let refused = link.and_then(|link| peer.refused_by(link));
    assert_eq!(refused.map_or(0, sync::Keys::count), 0);
}

#[test]
fn inviting_in_a_window_from_before_goes_on_with_what_the_first_one_stored() {
    let (mut both, second) = Hosted::beside_a_window("shell-invites-again", true);
    let _first = both.closes_for(second);
    assert_eq!(documents(&both.shell), 1);
    both.shell.msg("invite:Robin");
    both.goes_on(4);
}

#[cfg(unix)]
#[test]
fn nobody_hosts_before_what_another_window_stored_is_read() {
    use std::os::unix::fs::PermissionsExt;
    let (mut both, second) = Hosted::beside_a_window("shell-invites-unread", true);
    let _first = both.closes_for(second);
    let folder = both.shell.projects_dir().join("Workshop");
    let allow = |mode| {
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    // The write that finds out what is there fails.
    allow(0o500);
    both.shell.msg("invite:Robin");
    for _ in 0..20 {
        both.shell.poll();
        both.alex.pump_guest(&mut both.guest);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(both.shell.session_dump(), Vec::<String>::new());
    allow(0o700);
    both.goes_on(4);
}

#[test]
fn a_window_from_before_the_session_takes_it_over() {
    for opened in [true, false] {
        let (mut both, second) = Hosted::beside_a_window("shell-window-before", opened);
        let _first = both.closes_for(second);
        assert_eq!(both.shell.session_dump(), Vec::<String>::new());
        if opened {
            // With its next change this window learns of what the first one stored.
            both.shell.msg("newdoc");
            both.goes_on(5);
        } else {
            both.shell.msg("openproject:0");
            both.shell.msg("opendoc:0");
            both.goes_on(4);
        }
    }
}

#[test]
fn a_window_from_before_the_session_waits_while_the_first_one_hosts() {
    let (mut both, mut second) = Hosted::beside_a_window("shell-window-waits", false);
    second.msg("openproject:0");
    second.msg("opendoc:0");
    second.poll();
    assert_eq!(dumped(&second, "elsewhere=true"), 1);
    let _first = both.closes_for(second);
    both.goes_on(4);
}

#[test]
fn an_ended_session_keeps_no_copy_of_the_folder_from_hosting() {
    let mut both = Hosted::joined("shell-ended-copy", "shared");
    both.shell.msg("save");
    let root = both.shell.projects_dir().to_path_buf();
    let copy = root.join("A copy");
    std::fs::create_dir_all(&copy).unwrap();
    for file in ["project.log", "host.state"] {
        std::fs::copy(root.join("Workshop").join(file), copy.join(file)).unwrap();
    }
    let before = std::fs::read(copy.join("host.state")).unwrap();
    both.shell.msg("endsession");
    both.shell.quit();
    both.shell.restart();
    use_service(&mut both.shell, &both.service);
    assert!(
        !both.shell.session_ticks(),
        "a stale copy must not restore the session"
    );
    assert!(std::fs::read(copy.join("host.state")).unwrap() != before);
    both.shell.msg("openproject:0");
    both.shell.msg("opendoc:0");
    both.shell.msg("invite:Robin");
    assert_eq!(both.shell.file_banner(), None);
    assert_eq!(dumped(&both.shell, "hosting runs=true"), 1);
}

#[test]
fn a_copy_of_the_folder_does_not_take_the_session_over() {
    let mut both = Hosted::joined("shell-copied-folder", "shared");
    both.shell.msg("save");
    both.shell.quit();
    let root = both.shell.projects_dir().to_path_buf();
    // Listed before the original.
    let copy = root.join("A copy");
    std::fs::create_dir_all(&copy).unwrap();
    for file in ["project.log", "host.state"] {
        std::fs::copy(root.join("Workshop").join(file), copy.join(file)).unwrap();
    }
    let kept = std::fs::read(copy.join("host.state")).unwrap();
    both.shell.restart();
    use_service(&mut both.shell, &both.service);
    both.until("the guest", |_, _, guest| {
        matches!(guest.stage(), Stage::In)
    });
    assert_eq!(std::fs::read(copy.join("host.state")).unwrap(), kept);
    assert_ne!(
        std::fs::read(root.join("Workshop/host.state")).unwrap(),
        kept
    );
}

#[test]
fn inviting_again_waits_for_a_failed_end_to_be_stored() {
    let mut both = Hosted::joined("shell-reinvite-end", "shared");
    let folder = both.shell.projects_dir().join("Workshop");
    let old = both.shell.session_code().unwrap();
    let lock = std::fs::File::create(folder.join("host.lock")).unwrap();
    lock.lock().unwrap();
    both.shell.msg("endsession");
    assert_eq!(dumped(&both.shell, "stored=false"), 1);
    for action in ["invite:Robin", "replacecode"] {
        both.shell.msg(action);
        assert_eq!(dumped(&both.shell, "hosting runs=false code=false"), 1);
        assert_eq!(dumped(&both.shell, "returns=false"), 1);
        let banner = both.shell.file_banner().unwrap();
        assert!(banner.contains("before inviting anyone again"));
        both.shell.dismiss_file_banner();
    }
    drop(lock);
    both.until("the end to be saved", |shell, _, _| !shell.session_ticks());
    both.shell.msg("invite:Robin");
    both.until("a new code", |shell, _, _| shell.session_code().is_some());
    assert!(both.shell.session_code().unwrap() != old);
    assert_eq!(dumped(&both.shell, "person 0"), 0);
}

#[test]
fn closing_retries_a_removal_that_could_not_be_stored() {
    let mut both = Hosted::joined("shell-retry-removal", "shared");
    let folder = both.shell.projects_dir().join("Workshop");
    let lock = std::fs::File::create(folder.join("host.lock")).unwrap();
    lock.lock().unwrap();
    both.shell.msg("removeguest:0");
    assert_eq!(dumped(&both.shell, "stored=false"), 1);
    drop(lock);
    both.shell.quit();
    both.shell.restart();
    both.shell.msg("openproject:0");
    both.shell.msg("opendoc:0");
    assert_eq!(dumped(&both.shell, "removed=true"), 1);
}

#[test]
fn lowering_an_editor_stops_shared_writes_while_their_branch_waits() {
    let mut both = Hosted::joined("shell-lower-editor", "shared");
    both.shell.msg("save");
    // Another writer holds up the branch, but the host can still store access.
    let folder = both.shell.projects_dir().join("Workshop");
    let lock = std::fs::File::create(folder.join("project.lock")).unwrap();
    lock.lock().unwrap();
    both.shell.msg("access:0:own");
    assert_eq!(dumped(&both.shell, "access=view"), 1);
    // Alex hasn't heard yet and sends a change on Main.
    both.alex.draw("/Lid");
    both.until("the refusal", |_, alex, guest| {
        guest
            .waited(alex.project())
            .is_some_and(|work| !work.refused.is_empty())
    });
    assert_eq!(documents(&both.shell), 1);
    // A later choice still wins once the branch lands.
    both.shell.msg("access:0:view");
    drop(lock);
    both.shell.msg("save");
    both.until("the branch", |_, alex, _| {
        alex.project().branches(&alex.reg).unwrap().len() == 2
    });
    assert_eq!(dumped(&both.shell, "access=view"), 1);
    assert_eq!(both.alex.project().access(), Access::View);
}

#[test]
fn a_guest_gets_a_branch_of_their_own_only_once_it_is_stored() {
    let mut both = Hosted::joined("shell-branch-stored", "view");
    let folder = both.shell.projects_dir().join("Workshop");
    let away = both.shell.projects_dir().join(".away");
    both.shell.msg("save");
    // Nothing can be written there now.
    std::fs::rename(&folder, &away).unwrap();
    both.shell.msg("access:0:own");
    for _ in 0..20 {
        both.shell.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(dumped(&both.shell, "access=view"), 1);
    // A second press makes no second branch.
    both.shell.msg("access:0:own");
    std::fs::rename(&away, &folder).unwrap();
    both.until("the access", |shell, _, _| dumped(shell, "access=own") == 1);
    let branches = both.shell.branches();
    let alex = branches.iter().filter(|name| name.contains("Alex"));
    assert_eq!(alex.count(), 1, "{branches:?}");
}

#[test]
fn a_guest_with_a_branch_of_their_own_gets_one_with_their_name() {
    let mut both = Hosted::joined("shell-own-branch", "own");
    both.until("the branch", |_, alex, _| {
        let Access::OwnBranch(own) = alex.project().access() else {
            return false;
        };
        let branches = alex.project().branches(&alex.reg).unwrap();
        branches.iter().any(|branch| branch.id == own)
    });
    let project = both.alex.project();
    let Access::OwnBranch(own) = project.access() else {
        panic!("{:?}", project.access());
    };
    let branches = project.branches(&both.alex.reg).unwrap();
    let own = branches.iter().find(|branch| branch.id == own).unwrap();
    assert_eq!(own.name, "Alex");
}

#[test]
fn a_hosted_project_can_move_and_the_session_survives_a_restart() {
    let mut both = Hosted::joined("shell-restarts", "shared");
    both.shell.msg("home");
    rename_project(&mut both.shell, "Garage");
    let folder = both.shell.projects_dir().join("Garage");
    assert!(folder.join("host.state").exists());
    both.shell.msg("openproject:0");
    both.shell.msg("opendoc:0");
    both.alex.draw("/Lid");
    both.until("the lid", |shell, _, _| documents(shell) == 2);

    both.shell.quit();
    let end = Instant::now() + Duration::from_secs(20);
    while !matches!(both.guest.stage(), Stage::Away(Some(_))) {
        assert!(Instant::now() < end, "{:?}", both.guest.stage());
        both.alex.pump_guest(&mut both.guest);
        std::thread::sleep(Duration::from_millis(5));
    }
    both.alex.draw("/Knob");
    both.shell.restart();
    use_service(&mut both.shell, &both.service);
    both.shell.msg("openproject:0");
    both.shell.msg("opendoc:0");
    assert_eq!(dumped(&both.shell, "person 0 Alex"), 1);
    both.until("the knob", |shell, _, _| documents(shell) == 3);
}

#[test]
fn a_deleted_project_ends_its_session() {
    let mut both = Hosted::joined("shell-deletes", "shared");
    both.shell.msg("home");
    both.shell.msg("delproject:0");
    both.shell.msg("confirmdelproject");
    both.until("the end", |_, _, guest| {
        matches!(guest.stage(), Stage::Over(Over::Ended))
    });
    assert!(!both.shell.projects_dir().join("Workshop").exists());
    assert_eq!(both.alex.parts().len(), 1);
}

#[test]
fn no_copy_and_no_export_holds_the_files_of_a_session() {
    let mut both = Hosted::joined("shell-exports", "shared");
    let root = both.shell.projects_dir().to_path_buf();
    assert!(root.join("Workshop/host.state").exists());
    let archive = root.join("Workshop.cadara");
    both.shell
        .msg(&format!("exportproject:0:{}", archive.display()));
    both.shell.msg("copyproject:0");
    let archive = std::fs::read(archive).unwrap();
    let archive = zip::ZipArchive::new(std::io::Cursor::new(archive)).unwrap();
    let names = archive.file_names().map(|name| name.unwrap().into_owned());
    assert_eq!(names.collect::<Vec<_>>(), ["project.log"]);
    let mut states = Vec::new();
    let mut folders = vec![root];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|end| end == "state") {
                states.push(path);
            }
        }
    }
    states.retain(|path| !path.starts_with(both.shell.projects_dir().join(".library")));
    // Which files a project was given is no secret of a session.
    states.retain(|path| !path.ends_with(storage::layout::GIVEN));
    let hosted = both.shell.projects_dir().join("Workshop/host.state");
    assert_eq!(states, [hosted]);
}

#[test]
fn a_joined_project_opens_once_it_is_there_and_comes_back_after_a_restart() {
    let mut both = Joining::joined("shell-joins", "Work/shop: 2", Access::Edit);
    let request = both.host.participants()[0].name.clone();
    assert_eq!(request, "Alex B");
    let folder = both.folder("Work shop  2");
    assert!(folder.join("join.state").exists(), "{folder:?}");
    assert_eq!(dumped(&both.shell, "access Edit"), 1);
    both.until("the part", |shell, _, _| {
        dumped(shell, "sync waiting=0 refused=0") == 1
    });

    both.shell.msg("newdoc");
    both.until("the part of the shell", |_, robin, _| {
        robin.parts().len() == 2
    });

    // Offline work comes along after a restart.
    both.shell.msg("disconnect");
    both.until("the guest to leave", |_, _, host| {
        !host.participants()[0].is_connected
    });
    both.shell.msg("newdoc");
    both.shell.quit();
    both.shell.restart();
    use_service(&mut both.shell, &both.service);
    assert_eq!(both.shell.session_dump(), Vec::<String>::new());
    both.shell.msg("openproject:0");
    both.until("the offline part", |_, robin, _| robin.parts().len() == 3);
    assert_eq!(both.host.participants().len(), 1);

    // The same project, joined again with a code, stays one project.
    let host = &mut both.host;
    both.robin.lend(|_, local| host.end(local.unwrap()));
    both.until("the end", |shell, _, _| dumped(shell, "Over(Ended)") == 1);
}

#[test]
fn joining_again_goes_on_in_the_same_folder() {
    let mut both = Joining::joined("shell-joins-again", "Workshop", Access::View);
    let who = both.host.participants()[0].id;
    let host = &mut both.host;
    both.robin.lend(|_, local| host.remove(who, local.unwrap()));
    both.until("the end", |shell, _, _| dumped(shell, "Over(Removed)") == 1);
    let code = both.host.code().unwrap().text();
    both.shell.msg(&format!("join:{code}:Alex"));
    both.until("the request", |_, _, host| !host.requests().is_empty());
    let host = &mut both.host;
    let caller = host.requests()[0].caller;
    let again = both
        .robin
        .lend(|_, local| host.admit(caller, Access::Edit, true, "Workshop", local.unwrap()));
    again.unwrap();
    both.until("the project", |shell, _, _| {
        dumped(shell, "access Edit") == 1 && dumped(shell, "stage=In") == 1
    });
    assert!(both.folder("Workshop").exists());
    assert!(!both.folder("Workshop (2)").exists());
}

/// The host takes nothing written under a name it did not let somebody in under, and a guest may
/// call themselves something else meanwhile.
#[test]
fn a_guest_goes_on_under_the_name_they_joined_with() {
    let mut both = Joining::joined("shell-renames", "Workshop", Access::Edit);
    let folder = both.folder("Workshop");
    let names = |project: &Project| -> Vec<String> { project.user_names().into_values().collect() };
    both.shell.msg("settings");
    both.shell.msg("settingsname:Alexandra");
    both.shell.msg("settings:close");
    both.shell.msg("newdoc");
    both.until("the part", |_, robin, _| robin.parts().len() == 2);
    // Each start of the app begins a session of its own.
    both.shell.quit();
    both.shell.restart();
    use_service(&mut both.shell, &both.service);
    both.shell.msg("openproject:0");
    both.shell.msg("newdoc");
    both.until("the next part", |_, robin, _| robin.parts().len() == 3);
    both.until("its receipt", |shell, _, _| {
        dumped(shell, "sync waiting=0 refused=0") == 1
    });
    assert_eq!(names(both.robin.project()), ["Alex B"]);

    // A copy of an older build does not say the name.
    both.shell.quit();
    let way = storage::layout::join_state_path(&folder);
    let mut file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&way).unwrap()).unwrap();
    assert!(file.as_object_mut().unwrap().remove("name").is_some());
    std::fs::write(&way, serde_json::to_vec(&file).unwrap()).unwrap();
    both.shell.restart();
    use_service(&mut both.shell, &both.service);
    both.shell.msg("openproject:0");
    both.shell.msg("newdoc");
    both.until("one more part", |_, robin, _| robin.parts().len() == 4);

    // One that got it wrong hears it from the host.
    both.shell.quit();
    file["name"] = "Alexandra".into();
    std::fs::write(&way, serde_json::to_vec(&file).unwrap()).unwrap();
    both.shell.restart();
    use_service(&mut both.shell, &both.service);
    both.shell.msg("openproject:0");
    both.until("the way back", |shell, _, _| {
        dumped(shell, "stage=In") == 1 && dumped(shell, "arrived=true") == 1
    });
    both.shell.msg("newdoc");
    both.until("the last part", |_, robin, _| robin.parts().len() == 5);

    // Once the session is over, they write as who they are now.
    end_session(&mut both);
    both.shell.quit();
    both.shell.restart();
    use_service(&mut both.shell, &both.service);
    both.shell.msg("openproject:0");
    both.shell.msg("newdoc");
    both.shell.quit();
    let log = std::fs::read(storage::layout::log_path(&folder)).unwrap();
    let project = Project::from_bytes(&log, &modules::registry()).unwrap();
    assert_eq!(names(&project), ["Alexandra"]);
}

/// The project of `folder` on disk.
fn stored(folder: &Path) -> Project {
    let log = std::fs::read(storage::layout::log_path(folder)).unwrap();
    Project::from_bytes(&log, &modules::registry()).unwrap()
}

/// The files the project of `folder` was given, as an app that opens it knows them.
fn given(folder: &Path) -> BTreeSet<AttachmentId> {
    let mut project = stored(folder);
    let root = folder.parent().unwrap();
    storage::beside::read(root, folder, &mut project, &modules::registry());
    project.given().clone()
}

/// The folders of all projects of `shell`.
fn projects(shell: &ShellHarness) -> BTreeSet<PathBuf> {
    let entries = std::fs::read_dir(shell.projects_dir()).unwrap();
    let paths = entries.map(|entry| entry.unwrap().path());
    paths
        .filter(|path| storage::layout::log_path(path).exists())
        .collect()
}

/// The user `shell` writes projects as.
fn stored_user(shell: &ShellHarness) -> UserId {
    let new = InstallUser::new_random();
    let user = install_user(shell.projects_dir(), &new).unwrap().user;
    user.unwrap().id
}

/// A guest whose host names a file of another project of theirs, in an entry that says the guest
/// added it. The guest's app started again since and has the project open.
fn planted(test: &str) -> (Joining, AttachmentId, PathBuf) {
    let mut both = Joining::joined(test, "Workshop", Access::Edit);
    let secret = b"of another project".to_vec();
    let file = AttachmentId::of(&secret);
    storage::layout::store_attachment(both.shell.projects_dir(), file, &secret).unwrap();
    let reg = modules::registry();
    let folder = both.folder("Workshop");
    let user = stored_user(&both.shell);
    let mut other = Project::new();
    other.set_user(user, None);
    let mut changes = ChangeBuilder::from(&other);
    changes.add_attachment(secret);
    other.apply_changes(changes, &reg).unwrap();
    // In a collection, so the tests find only the shared project beside it.
    let collection = both.shell.projects_dir().join("Another collection");
    std::fs::create_dir_all(&collection).unwrap();
    storage::files::create_project_folder(&collection.join("Secret"), &other, &reg).unwrap();
    both.robin.name_file_as(user, file);
    both.until("the change", |_, _, _| {
        stored(&folder).attachment_ids().contains(&file)
    });
    both.shell.quit();
    both.shell.restart();
    both.shell.msg("openproject:0");
    (both, file, folder)
}

/// Exports the project `number` of the list, and gives the files the archive holds and what the
/// app says.
fn exported(shell: &mut ShellHarness, number: usize) -> (PathBuf, Vec<AttachmentId>, String) {
    let target = shell.projects_dir().join(format!("export{number}.cadara"));
    let _ = std::fs::remove_file(&target);
    shell.msg(&format!("exportproject:{number}:{}", target.display()));
    let archive = std::fs::read(&target).unwrap();
    let archive = storage::files::unarchive_project(&archive).unwrap();
    let files = archive.attachments.iter().map(|(id, _)| *id).collect();
    let notice = shell.file_banner().unwrap_or_default().to_string();
    shell.close_banner();
    (target, files, notice)
}

/// The host's app names a file the guest has for another project. Whoever gets a copy of the shared
/// project from the guest does not get it either, and neither does an import of that.
#[test]
fn a_file_of_another_project_stays_out_of_exports_and_copies() {
    let (mut both, file, folder) = planted("shell-foreign");
    let (target, files, notice) = exported(&mut both.shell, 0);
    assert!(files.is_empty());
    assert_eq!(
        notice,
        "Project exported without 1 file that somebody else added or another project uses. Add it \
         again yourself to include it."
    );

    both.shell.msg("copyproject:0");
    let before = projects(&both.shell);
    let copy = before.iter().find(|path| **path != folder).unwrap();
    assert!(stored(copy).attachment_ids().contains(&file));
    assert!(!given(copy).contains(&file));

    both.shell.import_archive(&target);
    let imported = |shell: &ShellHarness| projects(shell).difference(&before).next().cloned();
    both.until("the import", |shell, _, _| imported(shell).is_some());
    let new = imported(&both.shell).unwrap();
    assert!(stored(&new).attachment_ids().contains(&file));
    assert!(!given(&new).contains(&file));
    both.shell.quit();
    both.shell.restart();
    for number in 0..3 {
        let (_, files, _) = exported(&mut both.shell, number);
        assert!(files.is_empty(), "{number}");
    }
}

/// A project the user worked on with a second device before apps kept a list of its files. Its
/// export stays a whole backup, but for a file another project names too.
#[test]
fn an_older_project_from_a_second_device_exports_its_files() {
    let mut shell = ShellHarness::new();
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    let folder = shell.project_folder().to_path_buf();
    shell.quit();
    let root = shell.projects_dir().to_path_buf();
    let reg = modules::registry();
    let mut there = stored(&folder);
    there.set_user(UserId::new(), None);
    let mut changes = ChangeBuilder::from(&there);
    let files: Vec<_> = ["one", "two"]
        .map(|file| changes.add_attachment(file.into()))
        .into();
    there.apply_changes(changes, &reg).unwrap();
    storage::files::write_project(&storage::layout::log_path(&folder), &there, &reg).unwrap();
    for (id, file) in files.iter().zip(["one", "two"]) {
        storage::layout::store_attachment(&root, *id, file.as_bytes()).unwrap();
    }
    for name in [storage::layout::GIVEN, storage::layout::GIVEN_LOCK] {
        std::fs::remove_file(folder.join(name)).unwrap();
    }
    let sorted: BTreeSet<_> = files.iter().copied().collect();
    let mut export = || {
        shell.restart();
        let (_, files, notice) = exported(&mut shell, 0);
        shell.quit();
        (files.into_iter().collect::<BTreeSet<_>>(), notice)
    };
    assert_eq!(export(), (sorted, String::new()));

    // The list was made since.
    for name in [storage::layout::GIVEN, storage::layout::GIVEN_LOCK] {
        std::fs::remove_file(folder.join(name)).unwrap();
    }
    let mut other = Project::new();
    let mut changes = ChangeBuilder::from(&other);
    for file in ["one", "two"] {
        changes.add_attachment(file.into());
    }
    other.apply_changes(changes, &reg).unwrap();
    storage::files::create_project_folder(&root.join("Z other"), &other, &reg).unwrap();
    let (held, notice) = export();
    assert!(held.is_empty());
    assert_eq!(
        notice,
        "Project exported without 2 files that somebody else added or another project uses. Add \
         them again yourself to include them."
    );
    std::fs::remove_file(storage::layout::attachment_path(&root, files[0])).unwrap();
    let (held, notice) = export();
    assert!(held.is_empty());
    assert_eq!(
        notice,
        "Project exported without 1 missing attachment. It also lacks 1 file that somebody \
         else added or another project uses. Add it again yourself to include it."
    );
}

/// Nothing the user can do waits for the list of the files their project was given.
#[test]
fn a_damaged_list_of_files_blocks_nothing_and_gives_nothing_away() {
    let (mut both, file, folder) = planted("shell-damaged-list");
    let list = storage::layout::given_path(&folder);
    both.shell.quit();
    for text in [
        "{\"version\":1,\"pro",
        "",
        "{\"version\":2,\"project\":\"x\"}",
    ] {
        std::fs::write(&list, text).unwrap();
        both.shell.restart();
        use_service(&mut both.shell, &both.service);
        both.shell.msg("openproject:0");
        let before = stored(&folder).log_len();
        both.shell.msg("newdoc");
        both.shell.msg("save");
        assert!(stored(&folder).log_len() > before, "{text}");
        assert_eq!(both.shell.file_banner(), None, "{text}");
        let (_, files, _) = exported(&mut both.shell, 0);
        assert!(!files.contains(&file), "{text}");
        both.until("the way back", |shell, _, _| dumped(shell, "stage=In") == 1);
        assert!(!given(&folder).contains(&file), "{text}");
        both.shell.msg("copyproject:0");
        let mut copies = projects(&both.shell);
        assert!(copies.remove(&folder) && copies.len() == 1, "{text}");
        both.shell.quit();
        // The next round opens the first project of the list.
        std::fs::remove_dir_all(copies.first().unwrap()).unwrap();
    }
    assert!(both.robin.project().attachment(file).is_none());
}

/// The guest lost their way back and joins once more with a code, and their list is damaged.
#[test]
fn a_guest_with_a_damaged_list_joins_again() {
    let (mut both, file, folder) = planted("shell-damaged-join");
    std::fs::write(storage::layout::given_path(&folder), "").unwrap();
    use_service(&mut both.shell, &both.service);
    let code = both.host.code().unwrap().text();
    both.ask(&format!("join:{code}:Alex_B"));
    let host = &mut both.host;
    let caller = host.requests()[0].caller;
    let again = both
        .robin
        .lend(|_, local| host.admit(caller, Access::Edit, true, "Workshop", local.unwrap()));
    again.unwrap();
    both.until("the project", |shell, _, _| {
        dumped(shell, "stage=In") == 1 && dumped(shell, "arrived=true") == 1
    });
    assert_eq!(projects(&both.shell), [folder.clone()].into());
    assert!(!given(&folder).contains(&file));
    assert!(both.robin.project().attachment(file).is_none());
}

/// Everything in the folder of a project, by path.
fn all_files(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(all_files(&path));
        } else {
            found.insert(path.clone(), std::fs::read(&path).unwrap());
        }
    }
    found
}

fn end_session(both: &mut Joining) {
    let host = &mut both.host;
    both.robin.lend(|_, local| host.end(local.unwrap()));
    both.until("the end", |shell, _, _| dumped(shell, "Over(Ended)") == 1);
}

/// Robin starts the next session after one that ended, and the shell asks with its code.
fn next_session(both: &mut Joining) {
    both.robin.pump_host(&mut both.host);
    both.host = HostSession::start(
        &mut both.robin.device,
        &both.robin.folder,
        both.robin.me.clone(),
        both.robin.project.as_ref().unwrap(),
    )
    .unwrap();
    both.robin.until_found(&mut both.host);
    let code = both.host.code().unwrap().text();
    both.ask(&format!("join:{code}:Alex"));
    let host = &mut both.host;
    let caller = host.requests()[0].caller;
    let again = both
        .robin
        .lend(|_, local| host.admit(caller, Access::Edit, true, "Workshop", local.unwrap()));
    again.unwrap();
    both.until("the project", |shell, _, _| {
        dumped(shell, "stage=In") == 1 && dumped(shell, "arrived=true") == 1
    });
}

#[test]
fn the_next_session_of_a_host_goes_on_in_the_same_folder() {
    let mut both = Joining::joined("shell-next-session", "Workshop", Access::Edit);
    end_session(&mut both);
    next_session(&mut both);
    assert!(!both.folder("Workshop (2)").exists());
}

/// One from before hosts proved who they are, whose session ended since. It can't tell whether the
/// next host is the same.
#[test]
fn a_copy_that_does_not_know_its_host_stays_as_it_is() {
    let mut both = Joining::joined("shell-old-copy", "Workshop", Access::Edit);
    end_session(&mut both);
    both.shell.quit();
    let way = storage::layout::join_state_path(&both.folder("Workshop"));
    let mut file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&way).unwrap()).unwrap();
    assert!(file.as_object_mut().unwrap().remove("host_id").is_some());
    std::fs::write(&way, serde_json::to_vec(&file).unwrap()).unwrap();
    both.shell.restart();
    use_service(&mut both.shell, &both.service);
    let before = std::fs::read(&way).unwrap();
    next_session(&mut both);
    assert!(both.folder("Workshop (2)").exists());
    assert_eq!(std::fs::read(&way).unwrap(), before);
    // From now on it goes on in the new one.
    end_session(&mut both);
    next_session(&mut both);
    assert!(!both.folder("Workshop (3)").exists());
}

/// Mallory was in the session once, so they know the id of the project and its root. They host
/// under that id with nothing of the project, and the shell joins with a code they gave out.
#[test]
fn a_session_of_another_host_does_not_get_the_copy_of_the_first() {
    let mut both = Joining::joined("shell-other-host", "Workshop", Access::Edit);
    // What only this device has.
    both.shell.msg("newdoc");
    both.shell.msg("save");
    both.until("the part", |_, robin, _| robin.parts().len() == 2);
    let folder = both.folder("Workshop");
    let (uuid, root) = (both.robin.project().uuid(), both.robin.project().root());
    end_session(&mut both);
    let before = all_files(&folder);

    let mut mallory = App::new("shell-other-host", "Mallory", Some(&both.service));
    let mut empty = Project::for_guest(uuid, root, mallory.user());
    empty.set_access(Access::Edit);
    mallory.keep(empty);
    let (place, me) = (mallory.folder.clone(), mallory.me.clone());
    let project = mallory.project.as_ref().unwrap();
    let host = HostSession::start(&mut mallory.device, &place, me, project).unwrap();
    both.robin = mallory;
    both.host = host;
    both.robin.until_found(&mut both.host);
    let code = both.host.code().unwrap().text();
    both.ask(&format!("join:{code}:Alex"));
    both.admit("Chair", Access::Edit);
    both.until("the project", |shell, _, host| {
        dumped(shell, "stage=In") == 1
            && dumped(shell, "arrived=true") == 1
            && host.participants()[0].is_connected
    });
    for _ in 0..QUIET {
        both.shell.poll();
        both.robin.pump_host(&mut both.host);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(both.folder("Chair").exists());
    assert!(all_files(&folder) == before, "the first copy was touched");
    assert!(both.robin.parts().is_empty(), "Mallory got parts of it");
}

#[test]
fn a_guest_opens_the_project_on_the_branch_they_may_edit() {
    let mut both = Joining::new("shell-own");
    let branch = BranchId::new();
    let project = both.robin.project.as_mut().unwrap();
    project
        .create_branch(branch, "Alex", &both.robin.reg)
        .unwrap();
    project.switch_branch(BranchId::main());
    both.robin.save();
    both.admit("Workshop", Access::OwnBranch(branch));
    both.until("the project", |shell, _, _| {
        dumped(shell, "arrived=true") == 1
    });
    let arrived = "You can edit the branch Alex. Only someone who can edit another branch can merge your work into it.";
    assert_eq!(both.shell.file_banner(), Some(arrived));
    both.shell.msg("newdoc");
    assert_eq!(both.shell.file_banner(), None, "it ends with its page");
    let on_branch = |app: &App| {
        let mut copy = app.project().fork_replica(app.user());
        copy.switch_branch(branch);
        let view = copy.create_view(&app.reg).unwrap();
        view.documents().count()
    };
    both.until("the new part", |_, robin, _| on_branch(robin) == 2);
    assert_eq!(both.robin.parts().len(), 1);
    assert_eq!(both.robin.project().uuid(), both.shell.project().uuid());
}

#[test]
fn the_tools_of_a_viewer_say_who_gave_them_view_only_access() {
    let mut both = Joining::joined("shell-viewer", "Workshop", Access::View);
    both.shell.msg("opendoc:0");
    let why = "Robin gave you view only access.";
    assert_eq!(both.shell.reads_only(), Some(why.into()));
    both.shell.workspace_msg("addparam");
    assert_eq!(both.shell.notice(), Some(why.into()));
    // History keeps its own reason, and the present has the one of the host again.
    both.shell.msg("history");
    let history = "Leave History to edit this document.";
    assert_eq!(both.shell.reads_only(), Some(history.into()));
    both.shell.msg("present");
    assert_eq!(both.shell.reads_only(), Some(why.into()));

    let who = both.host.participants()[0].id;
    both.host.set_access(who, Access::Edit);
    both.until("the access", |shell, _, _| {
        dumped(shell, "access Edit") == 1
    });
    assert_eq!(both.shell.reads_only(), None);
}

#[test]
fn the_page_of_a_project_somebody_only_views_changes_nothing_and_names_the_host() {
    let mut both = Joining::joined("shell-viewer-page", "Workshop", Access::View);
    let why = "Robin gave you view only access.";
    let (entries, parts) = (both.shell.log_len(), documents(&both.shell));
    for writes in ["newdoc", "newfolder:Bolts"] {
        both.shell.dismiss_file_banner();
        both.shell.msg(writes);
        assert_eq!(both.shell.file_banner(), Some(why), "{writes}");
    }
    assert_eq!(both.shell.log_len(), entries);
    assert_eq!(documents(&both.shell), parts);
}

#[test]
fn a_project_this_device_hosts_is_not_joined_as_well() {
    let mut both = Joining::joined("shell-hosts-and-joins", "Workshop", Access::Edit);
    let host = &mut both.host;
    both.robin.lend(|_, local| host.end(local.unwrap()));
    both.until("the end", |shell, _, _| dumped(shell, "Over(Ended)") == 1);
    both.shell.msg("invite:Alex");
    assert_eq!(dumped(&both.shell, "hosting runs=true"), 1);
    both.shell.dismiss_file_banner();

    both.robin.pump_host(&mut both.host);
    both.host = HostSession::start(
        &mut both.robin.device,
        &both.robin.folder,
        both.robin.me.clone(),
        both.robin.project.as_ref().unwrap(),
    )
    .unwrap();
    both.robin.until_found(&mut both.host);
    let code = both.host.code().unwrap().text();
    both.ask(&format!("join:{code}:Alex"));
    let host = &mut both.host;
    let caller = host.requests()[0].caller;
    let again = both
        .robin
        .lend(|_, local| host.admit(caller, Access::Edit, true, "Workshop", local.unwrap()));
    again.unwrap();
    both.until("the refusal", |shell, _, _| shell.file_banner().is_some());
    let banner = both.shell.file_banner().unwrap();
    assert!(banner.contains("End that one first"), "{banner}");
    assert_eq!(dumped(&both.shell, "hosting runs=true"), 1);
    assert_eq!(dumped(&both.shell, "stage=In"), 0);
}

#[test]
fn a_session_that_is_over_asks_for_no_more_time() {
    let mut both = Joining::joined("shell-over", "Workshop", Access::Edit);
    assert!(both.shell.session_ticks());
    let host = &mut both.host;
    both.robin.lend(|_, local| host.end(local.unwrap()));
    both.until("the end", |shell, _, _| dumped(shell, "Over(Ended)") == 1);
    assert!(!both.shell.session_ticks());
    both.shell.quit();
    both.shell.restart();
    both.shell.msg("openproject:0");
    assert_eq!(dumped(&both.shell, "Over(Ended)"), 1);
    assert!(!both.shell.session_ticks());
}

#[test]
fn a_joined_project_can_not_host_a_session() {
    let mut both = Joining::joined("shell-guest-hosts", "Workshop", Access::Edit);
    both.shell.msg("invite:Alex");
    assert!(both.shell.file_banner().unwrap().contains("Only its host"));
    assert!(!both.folder("Workshop").join("host.state").exists());
}

static LOG: Mutex<String> = Mutex::new(String::new());

struct Everything;

impl log::Log for Everything {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        let line = format!("{} {}\n", record.target(), record.args());
        LOG.lock().unwrap().push_str(&line);
    }

    fn flush(&self) {}
}

#[test]
fn neither_the_code_nor_a_secret_reaches_the_log_of_the_app() {
    // Another test of this program may have started before.
    let _ = log::set_logger(&Everything);
    log::set_max_level(log::LevelFilter::Trace);
    let mut both = Hosted::joined("shell-log", "shared");
    let code = both.shell.session_code().unwrap();
    for line in both.shell.session_dump() {
        log::error!("{line}");
    }
    let relay = "relay:turn:127.0.0.1:9:alex:relay-password";
    both.shell.msg(relay);
    both.shell.quit();
    both.shell.restart();
    use_service(&mut both.shell, &both.service);
    both.shell.msg("openproject:0");
    both.shell.msg("opendoc:0");
    both.alex.draw("/Lid");
    both.until("the lid", |shell, _, _| documents(shell) == 2);

    let state = both.shell.projects_dir().join("Workshop/host.state");
    let state: serde_json::Value = serde_json::from_slice(&std::fs::read(state).unwrap()).unwrap();
    let mut secrets = vec![
        code.clone(),
        code.replace('-', ""),
        "relay-password".to_owned(),
        state["admission"].as_str().unwrap().to_owned(),
    ];
    let mut values = vec![&state["session"]];
    while let Some(value) = values.pop() {
        match value {
            serde_json::Value::String(text) if text.len() > 3 => secrets.push(text.clone()),
            serde_json::Value::Array(items) => values.extend(items),
            serde_json::Value::Object(fields) => {
                // The name of a guest is no secret.
                let fields = fields.iter().filter(|(field, _)| *field != "name");
                values.extend(fields.map(|(_, value)| value));
            }
            _ => {}
        }
    }
    let log = LOG.lock().unwrap();
    assert!(log.contains("person 0 Alex"));
    for secret in &secrets {
        let line = log.lines().find(|line| line.contains(secret.as_str()));
        assert_eq!(line, None, "{secret} is in the log");
    }
}
