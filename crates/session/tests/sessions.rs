//! A host and a guest that share a project.
#![cfg(not(target_arch = "wasm32"))]

mod common;

use common::{person, App, Table, QUIET, UNDER_LOAD};
use connection::NotJoined;
use joining::{Code, Refusal};
use project::{
    Access, AdmitError, AttachmentId, BranchId, Change, ChangeBuilder, Project, ProjectSource,
    UserId,
};
use serde_json::json;
use session::{
    GuestNews, GuestSession, HostNews, HostSession, NotLetIn, NotStarted, Over, Person, Relay,
    Stage, Waited,
};
use std::time::{Duration, Instant};

/// What of Alex's project the host never said to have.
fn waited(table: &Table) -> Waited {
    table.guest.waited(table.alex.project()).unwrap()
}

fn is_away(table: &Table) -> bool {
    matches!(table.guest.stage(), Stage::Away(Some(_)))
}

#[test]
fn a_guest_gets_the_project_and_both_draw() {
    let mut table = Table::new("both-draw");
    let request = table.host.requests()[0].clone();
    let Stage::Waiting { code, host } = table.guest.stage() else {
        panic!("no request");
    };
    assert_eq!(
        (&request.code, request.person.name.as_str()),
        (code, "Alex")
    );
    assert_eq!(host.as_str(), "Robin");
    assert!(table.host.participants().is_empty());

    let id = table.admit(Access::Edit, false).unwrap();
    assert!(table.host.requests().is_empty());
    table.until("the project", |table| table.guest.has_arrived());
    assert_eq!(table.guest.title().unwrap().as_str(), "Workshop");
    assert_eq!(table.alex.project().uuid(), table.robin.project().uuid());
    assert_eq!(table.alex.project().access(), Access::Edit);
    let who = &table.host.participants()[0];
    assert_eq!((who.id, who.name.as_str()), (id, "Alex"));
    assert_eq!(who.code.as_ref(), Some(&request.code));
    assert!(who.is_connected && !who.is_removed);

    table.alex.draw("/Lid");
    table.robin.draw("/Box");
    table.until_alike();
    assert_eq!(table.robin.parts().len(), 3);
}

#[test]
fn a_viewer_becomes_an_editor_and_back() {
    let mut table = Table::joined("viewer", Access::View);
    let access = |table: &Table| table.alex.project().access();
    assert_eq!(access(&table), Access::View);
    let id = table.host.participants()[0].id;
    for now in [Access::Edit, Access::View] {
        table.host.set_access(id, now);
        table.until("the access", |table| access(table) == now);
        assert_eq!(table.host.participants()[0].access, now);
    }
}

#[test]
fn a_guest_with_a_branch_of_their_own_writes_there() {
    let mut table = Table::new("own-branch");
    let branch = BranchId::new();
    let project = table.robin.project.as_mut().unwrap();
    project
        .create_branch(branch, "Alex", &table.robin.reg)
        .unwrap();
    project.switch_branch(BranchId::main());
    table.robin.save();
    table.admit(Access::OwnBranch(branch), false).unwrap();
    table.until("the project", |table| table.guest.has_arrived());
    assert_eq!(table.alex.project().access(), Access::OwnBranch(branch));
}

#[test]
fn a_declined_guest_hears_so() {
    let mut table = Table::new("declined");
    let caller = table.host.requests()[0].caller;
    table.host.decline(caller);
    table.until("the answer", |table| {
        matches!(
            table.guest.stage(),
            Stage::NotJoined(NotJoined::Refused(Refusal::Declined))
        )
    });
    assert!(table.host.participants().is_empty());
}

#[test]
fn a_request_goes_with_its_guest() {
    let mut table = Table::new("withdrawn");
    table.guest.disconnect();
    table.until("the request to go", |table| {
        table.host.requests().is_empty()
    });
    assert!(matches!(table.guest.stage(), Stage::Away(None)));
    assert!(matches!(
        table.admit(Access::Edit, false),
        Err(NotLetIn::Gone(_))
    ));
}

#[test]
fn what_a_guest_draws_offline_comes_with_the_next_connection() {
    let mut table = Table::joined("offline", Access::Edit);
    table.guest.disconnect();
    let away = |table: &Table| !table.host.participants()[0].is_connected;
    table.until("the guest to leave", away);
    table.alex.draw("/Lid");
    table.robin.draw("/Box");
    for _ in 0..50 {
        table.pump();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(matches!(table.guest.stage(), Stage::Away(None)));
    assert_eq!(table.robin.parts().len(), 2);

    table.guest.connect();
    table.until_alike();
    assert_eq!(table.robin.parts().len(), 3);
    assert_eq!(table.host.participants().len(), 1);
}

#[test]
fn only_what_is_stored_is_passed_on() {
    let mut table = Table::joined("stored", Access::Edit);
    table.robin.disk_works = false;
    table.robin.draw("/Box");
    for _ in 0..100 {
        table.pump();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(table.alex.parts().len(), 1);
    table.robin.disk_works = true;
    table.robin.save();
    table.until_alike();
}

#[test]
fn both_go_on_after_a_restart() {
    let mut table = Table::joined("restart", Access::Edit);
    let code = table.code();
    let participants = table.host.participants();
    // Both apps end, the host's first.
    table.close_host();
    table.host = table.robin.host_again();
    table.robin.restart();
    let folder = table.alex.folder.clone();
    let project = GuestSession::project_in(&folder);
    assert_eq!(project, Some(table.alex.project().uuid()));
    table.alex.restart();
    let resumed = GuestSession::resume(&folder, table.alex.me.clone(), &table.alex.reg);
    table.guest = resumed.unwrap().unwrap();
    assert_eq!(table.guest.host().unwrap().as_str(), "Robin");
    assert_eq!(table.guest.code(), participants[0].code.as_ref());

    assert_eq!(table.host.code().unwrap(), &code);
    table.alex.draw("/Lid");
    table.until_alike();
    table.until("the connection", |table| {
        table.host.participants()[0].is_connected
    });
    assert_eq!(table.host.participants(), participants);
}

/// The settings of Kim name no service, so nothing else tells the two of each other.
#[test]
fn a_guest_joins_and_comes_back_over_the_service_of_the_host() {
    let mut table = Table::new("hosts-service");
    let theirs = table.service.address();
    table.alex = App::new("hosts-service", "Kim", None);
    let asks = |table: &Table| {
        let mut requests = table.host.requests().iter();
        let request = requests.find(|request| request.person.name.as_str() == "Kim")?;
        Some(request.caller)
    };
    let failed = |table: &Table| match table.guest.stage() {
        Stage::NotJoined(why) => UNDER_LOAD.contains(why),
        _ => false,
    };
    let mut tries = 0..5;
    let caller = loop {
        assert!(tries.next().is_some(), "{:?}", table.guest.stage());
        let (kim, code) = (&table.alex, table.code());
        let guest = GuestSession::join(&kim.device, code, kim.me.clone(), &kim.reg);
        assert_eq!(guest.service(), None);
        table.guest = guest.over(theirs.clone());
        table.until("the request", |table| {
            asks(table).is_some() || failed(table)
        });
        if let Some(caller) = asks(&table) {
            break caller;
        }
    };
    let host = &mut table.host;
    let admitted = table
        .robin
        .lend(|_, local| host.admit(caller, Access::Edit, false, "Workshop", local.unwrap()));
    admitted.unwrap();
    table.until("the project", |table| table.guest.has_arrived());

    table.alex.restart();
    let me = table.alex.me.clone();
    let resumed = GuestSession::resume(&table.alex.folder, me, &table.alex.reg);
    table.guest = resumed.unwrap().unwrap();
    assert_eq!(table.guest.service(), Some(&theirs));
    table.until("the way back", |table| {
        matches!(table.guest.stage(), Stage::In)
    });
}

#[test]
fn a_removed_guest_keeps_the_project_and_stays_out() {
    let mut table = Table::joined("removed", Access::Edit);
    let id = table.host.participants()[0].id;
    let host = &mut table.host;
    table.robin.lend(|_, local| host.remove(id, local.unwrap()));
    table.until("the answer", |table| {
        matches!(table.guest.stage(), Stage::Over(Over::Removed))
    });
    assert!(table.host.participants()[0].is_removed);
    assert_eq!(table.alex.parts().len(), 1);
    // Also after a restart, and nobody tries again.
    let me = table.alex.me.clone();
    let resumed = GuestSession::resume(&table.alex.folder, me, &table.alex.reg);
    table.guest = resumed.unwrap().unwrap();
    table.guest.connect();
    table.pump();
    assert!(matches!(table.guest.stage(), Stage::Over(Over::Removed)));
}

#[test]
fn releasing_a_project_retries_failed_access_before_the_next_pump() {
    for remove in [false, true] {
        let mut table = Table::joined("release-access", Access::Edit);
        let who = table.host.participants()[0].id;
        let lock = std::fs::File::create(table.robin.folder.join("host.lock")).unwrap();
        lock.lock().unwrap();
        if remove {
            table
                .robin
                .lend(|_, local| table.host.remove(who, local.unwrap()));
        } else {
            table.host.set_access(who, Access::View);
        }
        table.robin.pump_host(&mut table.host);
        assert!(table.host.not_stored().is_some());
        drop(lock);
        // No intervening pump, even on a machine that took a second to get here.
        table.host.release();
        table.close_host();
        table.robin.restart();
        table.host = table.robin.host_again();
        table.robin.pump_host(&mut table.host);
        let person = &table.host.participants()[0];
        assert_eq!(person.id, who);
        assert_eq!(person.access, Access::View);
        assert_eq!(person.is_removed, remove);
    }
}

fn failed_end(test: &str) -> Table {
    let mut table = Table::joined(test, Access::Edit);
    let lock = std::fs::File::create(table.robin.folder.join("host.lock")).unwrap();
    lock.lock().unwrap();
    table.robin.lend(|_, local| table.host.end(local.unwrap()));
    table.robin.pump_host(&mut table.host);
    assert!(table.host.not_stored().is_some());
    table
}

fn resume(app: &mut App) -> Option<HostSession> {
    HostSession::resume(&mut app.device, &app.folder, app.me.clone(), None).unwrap()
}

fn start(app: &mut App) -> HostSession {
    HostSession::start(
        &mut app.device,
        &app.folder,
        app.me.clone(),
        app.project.as_ref().unwrap(),
    )
    .unwrap()
}

#[test]
fn ending_before_the_first_save_leaves_another_start_alone() {
    let mut app = App::new("early-end", "Robin", None);
    app.keep(project::Project::new());
    app.draw("/Lid");
    // Both started from an empty folder. Different lock directories stand in for two tabs.
    let mut other = App::new("early-end-other", "Robin", None);
    other.folder.clone_from(&app.folder);
    other.restart();
    let mut losing = start(&mut app);
    let mut winner = start(&mut other);
    winner.pump(None).unwrap();
    let code = winner.code().unwrap().clone();
    losing.shutdown();
    assert!(!losing.is_needed());
    drop(winner);
    assert_eq!(resume(&mut app).unwrap().code(), Some(&code));
}

#[test]
fn an_inactive_file_repairs_a_failed_later_end_only_once() {
    let mut app = App::new("later-end", "Robin", None);
    app.keep(project::Project::new());
    app.draw("/Lid");
    let mut first = start(&mut app);
    first.pump(None).unwrap();
    first.shutdown();
    let root = app.folder.parent().unwrap().parent().unwrap();
    let marker = storage::layout::hosting_path(root, app.project().uuid())
        .with_extension(storage::layout::END_MARKER);
    let previous = std::fs::read(&marker).unwrap();
    let mut second = start(&mut app);
    second.pump(None).unwrap();
    let path = storage::layout::host_state_path(&app.folder);
    let active = std::fs::read(&path).unwrap();
    let lock = std::fs::File::create(marker.with_extension("lock")).unwrap();
    lock.lock().unwrap();
    second.shutdown();
    assert!(second.not_stored().is_some());
    assert_eq!(std::fs::read(&marker).unwrap(), previous);
    assert!(HostSession::project_in(&app.folder).is_none());
    drop(second);
    drop(lock);

    app.restart();
    assert!(resume(&mut app).is_none());
    let repaired = std::fs::read(&marker).unwrap();
    assert_ne!(repaired, previous);
    assert!(resume(&mut app).is_none());
    assert_eq!(std::fs::read(&marker).unwrap(), repaired);
    std::fs::write(path, active).unwrap();
    assert!(resume(&mut app).is_none());
    assert_eq!(std::fs::read(&marker).unwrap(), repaired);
}

#[test]
fn a_confirmed_host_cannot_end_the_session_another_tab_resumed() {
    let mut app = App::new("resumed-elsewhere", "Robin", None);
    app.keep(project::Project::new());
    app.draw("/Lid");
    let mut old = start(&mut app);
    old.pump(None).unwrap();
    // In a browser the new tab takes over without a file lock. The old
    // tab is disconnected, so it never hears Replaced from the service.
    let mut current = HostSession::resume(
        &mut app.device,
        &app.folder,
        app.me.clone(),
        Some(storage::fs::Hold::default()),
    )
    .unwrap()
    .unwrap();
    current.pump(None).unwrap();
    let code = current.code().unwrap().clone();
    let path = storage::layout::host_state_path(&app.folder);
    let active = std::fs::read(&path).unwrap();
    let root = app.folder.parent().unwrap().parent().unwrap();
    let marker = storage::layout::hosting_path(root, old.project())
        .with_extension(storage::layout::END_MARKER);
    old.shutdown();
    assert!(!old.runs() && old.is_elsewhere());
    assert!(std::fs::read(&path).unwrap() == active);
    assert!(!marker.exists());
    drop(current);
    app.restart();
    assert_eq!(app.parts().len(), 1);
    assert_eq!(resume(&mut app).unwrap().code(), Some(&code));
}

#[test]
fn a_stale_window_cannot_end_or_restore_a_session_after_another_window_ended_it() {
    let mut app = App::new("stale-end", "Robin", None);
    app.keep(project::Project::new());
    let mut first = start(&mut app);
    first.pump(None).unwrap();
    // In a browser both tabs can hold the project and read the same active file.
    let mut stale = || {
        HostSession::resume(
            &mut app.device,
            &app.folder,
            app.me.clone(),
            Some(storage::fs::Hold::default()),
        )
        .unwrap()
        .unwrap()
    };
    let mut saving = stale();
    let mut ending = stale();
    first.shutdown();
    let path = storage::layout::host_state_path(&app.folder);
    let ended = std::fs::read(&path).unwrap();
    saving.pump(None).unwrap();
    assert!(saving.is_elsewhere());
    assert!(std::fs::read(&path).unwrap() == ended);
    assert!(resume(&mut app).is_none());

    let mut next = start(&mut app);
    next.pump(None).unwrap();
    let current = std::fs::read(&path).unwrap();
    app.draw("/Lid");
    ending.shutdown();
    assert!(ending.is_elsewhere());
    assert!(std::fs::read(&path).unwrap() == current);
    drop(next);
    app.restart();
    assert_eq!(app.parts().len(), 1);
    assert!(resume(&mut app).unwrap().runs());
}

#[test]
fn an_older_end_also_retires_an_active_backup() {
    let mut table = Table::joined("older-end", Access::Edit);
    table.close_host();
    let path = storage::layout::host_state_path(&table.robin.folder);
    let mut file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    file.as_object_mut().unwrap().remove("generation");
    file["session"]
        .as_object_mut()
        .unwrap()
        .remove("invite_claim");
    let active = file.to_string();
    let session = &mut file["session"];
    session["running"] = false.into();
    session["known"][0]["ended"] = u64::MAX.into();
    session["old"] = serde_json::json!([{"code":session["code"].take(), "until": u64::MAX}]);
    std::fs::write(&path, file.to_string()).unwrap();
    assert!(resume(&mut table.robin).is_none());
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["session"]["old"], serde_json::json!([]));
    assert_eq!(saved["session"]["known"], serde_json::json!([]));
    assert_eq!(saved["admission"], "");
    std::fs::write(&path, active).unwrap();
    table.robin.restart();
    assert!(resume(&mut table.robin).is_none());
}

#[test]
fn even_a_failed_end_stops_before_a_restart_or_a_second_window() {
    for release in [false, true] {
        let mut table = failed_end("release-end");
        assert!(table.host.is_needed(), "retry only the local write");
        table.host.listen(&mut table.robin.device);
        assert!(table.host.services().next().is_none());
        assert!(!table.host.participants()[0].is_connected);
        if release {
            table.host.release();
            assert!(table.host.not_stored().is_none());
        }
        // A crash before any retry leaves an active project file.
        table.close_host();
        let mut second = table.robin.another_window(Some(&table.service));
        assert!(resume(&mut second).is_none());
        assert!(resume(&mut table.robin).is_none());
        let path = storage::layout::host_state_path(&second.folder);
        let file: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(file["session"]["running"], false);
        assert_eq!(file["session"]["known"], serde_json::json!([]));
        assert_eq!(file["admission"], "");
        assert!(file["codes"].as_object().unwrap().is_empty());
    }
}

#[test]
fn a_failed_end_cannot_overwrite_a_newer_file() {
    let mut table = failed_end("release-stale");
    let path = storage::layout::host_state_path(&table.robin.folder);
    // As on a system without locks, another window already wrote a new revision.
    // The stale retry must yield to the revision of the new file.
    let mut file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    file["written"] = 1000.into();
    std::fs::write(&path, file.to_string()).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    table.host.release();
    assert!(std::fs::read(&path).unwrap() == bytes);
    table.robin.pump_host(&mut table.host);
    assert!(table.host.is_elsewhere());
}

#[test]
fn a_role_lowered_or_removed_offline_survives_both_restarts() {
    for remove in [false, true] {
        let mut table = Table::joined("restart-access", Access::Edit);
        table.guest.disconnect();
        table.until("the guest to leave", |table| {
            !table.host.participants()[0].is_connected
        });
        table.alex.draw("/Offline");
        let offline = table.alex.parts();
        let who = table.host.participants()[0].id;
        if remove {
            table
                .robin
                .lend(|_, local| table.host.remove(who, local.unwrap()));
        } else {
            table.host.set_access(who, Access::View);
        }
        table.robin.pump_host(&mut table.host);
        assert!(table.host.not_stored().is_none());
        table.close_host();
        table.robin.restart();
        table.host = table.robin.host_again();
        table.robin.draw("/New");
        let shared = table.robin.parts();
        table.alex.restart();
        table.guest =
            GuestSession::resume(&table.alex.folder, table.alex.me.clone(), &table.alex.reg)
                .unwrap()
                .unwrap();
        table.until("the offline edit to be refused", |table| {
            !waited(table).refused.is_empty()
        });
        let person = &table.host.participants()[0];
        assert_eq!(person.id, who);
        assert_eq!(person.is_removed, remove);
        assert_eq!(person.can_return, !remove);
        assert_eq!(person.access, Access::View);
        assert_eq!(table.alex.project().access(), Access::View);
        if remove {
            assert_eq!(table.alex.parts(), offline);
        } else {
            let both = offline.union(&shared).cloned().collect();
            table.until("the viewer to see the new part", |table| {
                table.alex.parts() == both
            });
        }
        assert_eq!(table.robin.parts(), shared);
        table.alex.restart();
        assert_eq!(table.alex.project().access(), Access::View);
    }
}

#[test]
fn the_last_changes_of_a_guest_are_in_when_the_session_ends() {
    let mut table = Table::joined("last-changes", Access::Edit);
    // The host does not look at it before it ends the session.
    table.send_unread("/Lid");
    let host = &mut table.host;
    let news = table.robin.lend(|_, local| host.take_rest(local.unwrap()));
    assert!(news.iter().any(|one| matches!(one, HostNews::Received)));
    let host = &mut table.host;
    table.robin.lend(|_, local| host.end(local.unwrap()));
    assert_eq!(table.robin.parts().len(), 2);
    assert!(!table.host.runs());
    table.until("the end", |table| {
        matches!(table.guest.stage(), Stage::Over(Over::Ended))
    });
    assert_eq!(waited(&table).missing, []);
    assert!(!table.host.participants()[0].can_return);
    // A queued Replace command cannot reopen an ended session.
    table.host.replace_code();
    assert!(!table.host.runs());
    assert!(!table.host.participants()[0].can_return);
}

#[test]
fn what_arrives_as_a_session_ends_is_told_to_nobody() {
    for removes in [false, true] {
        let mut table = Table::joined("too-late", Access::Edit);
        let id = table.host.participants()[0].id;
        table.send_unread("/Lid");
        let host = &mut table.host;
        table.robin.lend(|_, local| {
            let local = local.unwrap();
            if removes {
                host.remove(id, local);
            } else {
                host.end(local);
            }
        });
        table.until("the end", |table| {
            matches!(table.guest.stage(), Stage::Over(_))
        });
        assert_eq!(table.robin.parts().len(), 1);
        // No file of the host has it, so the guest still does.
        assert_ne!(waited(&table).missing, [], "{removes}");
    }
}

#[test]
fn an_ended_session_keeps_no_other_window_from_running_it() {
    let mut table = Table::joined("ended-lock", Access::Edit);
    let mut robin = table.robin.another_window(None);
    robin.restart();
    let host = &mut table.host;
    table.robin.lend(|_, local| host.end(local.unwrap()));
    table.robin.pump_host(host);
    assert!(!host.is_needed());
    assert!(resume(&mut robin).is_none());
    let mut second = start(&mut robin);
    assert!(second.runs() && !second.is_elsewhere());
    robin.pump_host(&mut second);
    let code = second.code().unwrap().clone();
    assert!(second.participants().is_empty());
    // The first window no longer has a listener or a write that can disturb the second.
    table.host.replace_code();
    table.pump();
    assert!(!table.host.runs());
    drop(second);
    assert_eq!(robin.host_again().code(), Some(&code));
}

#[test]
fn who_was_away_finds_no_host_after_the_end() {
    let mut table = Table::joined("ended-away", Access::Edit);
    table.guest.disconnect();
    table.until("the guest to leave", |table| {
        !table.host.participants()[0].is_connected
    });
    let host = &mut table.host;
    table.robin.lend(|_, local| host.end(local.unwrap()));
    table.guest.connect();
    table.until("no host", is_away);
    assert!(
        table.guest.can_connect(),
        "absence is not an authenticated end"
    );
    assert_eq!(table.alex.parts().len(), 1);
}

#[test]
fn what_was_drawn_offline_stays_when_the_end_notice_was_missed() {
    let mut table = Table::joined("offline-ended", Access::Edit);
    table.until("all to be stored", |table| {
        let (peer, link) = table.guest.peer();
        peer.waiting(link.unwrap(), table.alex.project()).is_empty()
    });
    table.guest.disconnect();
    assert_eq!(waited(&table), Waited::default());
    table.until("the guest to leave", |table| {
        !table.host.participants()[0].is_connected
    });
    let before = table.alex.project().log_len();
    table.alex.draw("/Lid");
    let drawn = table.alex.project().log()[before..].iter();
    let mut drawn: Vec<_> = drawn.map(project::LogEntry::key).collect();
    drawn.sort_unstable();
    assert_eq!(waited(&table).missing, drawn);
    // Also in an app started later.
    table.alex.restart();
    let resumed = GuestSession::resume(&table.alex.folder, table.alex.me.clone(), &table.alex.reg);
    table.guest = resumed.unwrap().unwrap();
    assert_eq!(waited(&table).missing, drawn);
    let host = &mut table.host;
    table.robin.lend(|_, local| host.end(local.unwrap()));
    table.guest.connect();
    table.until("no host", is_away);
    assert!(
        table.guest.can_connect(),
        "absence is not an authenticated end"
    );
    assert_eq!(waited(&table).missing, drawn);
}

#[test]
fn what_the_host_has_of_the_own_changes_is_written_at_once() {
    let mut table = Table::joined("told-own", Access::Edit);
    let path = storage::layout::join_state_path(&table.alex.folder);
    let file = || std::fs::read_to_string(&path).unwrap();
    table.until("the first word", |_| file().contains("told"));
    let before = file();
    table.robin.draw("/Box");
    table.until_alike();
    // It can wait, since the changes of others come again.
    assert_eq!(file(), before);
    table.alex.draw("/Lid");
    table.until_alike();
    table.until("the answer", |table| waited(table) == Waited::default());
    let after = file();
    assert_ne!(after, before);
    table.robin.draw("/Knob");
    table.until_alike();
    assert_eq!(file(), after);
    table.guest.disconnect();
    assert_ne!(file(), after);
}

#[test]
fn what_was_drawn_as_the_user_before_still_waits() {
    let mut table = Table::joined("lost-user", Access::Edit);
    table.until("the first word", |table| waited(table) == Waited::default());
    table.guest.disconnect();
    table.alex.draw("/Lid");
    let before = waited(&table).missing;
    assert!(!before.is_empty());
    // The user of the install was lost, so the next start goes on as another one.
    table.alex.me = person("Zoe");
    table.alex.restart();
    let resumed = GuestSession::resume(&table.alex.folder, table.alex.me.clone(), &table.alex.reg);
    table.guest = resumed.unwrap().unwrap();
    assert_eq!(waited(&table).missing, before);
    table.guest.writes_as(table.alex.user());
    table.alex.draw("/Knob");
    let both = waited(&table).missing;
    assert!(both.len() > before.len());
    // It was lost once more.
    table.alex.me = person("Kim");
    table.alex.restart();
    let resumed = GuestSession::resume(&table.alex.folder, table.alex.me.clone(), &table.alex.reg);
    table.guest = resumed.unwrap().unwrap();
    assert_eq!(waited(&table).missing, both);
}

#[test]
fn a_damaged_note_of_what_the_host_has_leaves_the_way_back() {
    let mut table = Table::joined("damaged-told", Access::Edit);
    table.until("all to be stored", |table| {
        waited(table) == Waited::default()
    });
    table.guest.disconnect();
    let path = storage::layout::join_state_path(&table.alex.folder);
    let mut file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    // Runs of clocks out of order.
    let session = uuid::Uuid::new_v4().to_string();
    file["told"]["stored"] = serde_json::json!({ session: [[5, 9], [1, 2]] });
    std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
    let resumed = GuestSession::resume(&table.alex.folder, table.alex.me.clone(), &table.alex.reg);
    table.guest = resumed.unwrap().unwrap();
    assert_eq!(table.guest.waited(table.alex.project()), None);
    table.until("the guest to come back", |table| {
        let waited = table.guest.waited(table.alex.project());
        matches!(table.guest.stage(), Stage::In) && waited == Some(Waited::default())
    });
}

#[test]
fn a_known_user_comes_in_again_only_as_the_same() {
    let mut table = Table::joined("again", Access::Edit);
    let before = table.host.participants()[0].id;
    // Alex lost the folder and joins with the code.
    let code = table.code();
    let mut other = App::new("again-other", "Alex", Some(&table.service));
    std::mem::swap(&mut table.alex, &mut other);
    table.guest = table.alex.join(code);
    table.until("the request", |table| {
        table.host.requests().len() == 1 && matches!(table.guest.stage(), Stage::Waiting { .. })
    });
    assert!(matches!(
        table.admit(Access::Edit, false),
        Err(NotLetIn::Refused(AdmitError::Taken(_)))
    ));
    assert_eq!(table.host.requests().len(), 1);
    let id = table.admit(Access::View, true).unwrap();
    assert_ne!(id, before);
    table.until("the project", |table| table.guest.has_arrived());
    let participants = table.host.participants();
    assert_eq!(participants.len(), 1);
    assert_eq!(participants[0].id, id);
}

#[test]
fn a_guest_tries_again_until_the_host_is_back() {
    let mut table = Table::joined("tries", Access::Edit);
    // The app of the host is gone for a while.
    table.close_host();
    table.robin = table.robin.another_window(Some(&table.service));
    table.robin.restart();
    let end = std::time::Instant::now() + Duration::from_secs(20);
    while !is_away(&table) {
        assert!(std::time::Instant::now() < end, "{:?}", table.guest.stage());
        table.alex.pump_guest(&mut table.guest);
        std::thread::sleep(Duration::from_millis(5));
    }
    table.host = table.robin.host_again();
    table.robin.draw("/Box");
    table.until_alike();
}

#[test]
fn the_same_guest_in_two_windows_is_in_the_newer_one() {
    let mut table = Table::joined("two-windows", Access::Edit);
    let me = table.alex.me.clone();
    let folder = table.alex.folder.clone();
    let newer = GuestSession::resume(&folder, me, &table.alex.reg);
    let mut older = std::mem::replace(&mut table.guest, newer.unwrap().unwrap());
    table.until("the newer one", |table| {
        matches!(table.guest.stage(), Stage::In)
    });
    let end = std::time::Instant::now() + Duration::from_secs(20);
    while !matches!(older.stage(), Stage::Elsewhere) {
        assert!(std::time::Instant::now() < end, "{:?}", older.stage());
        table.pump();
        table.alex.pump_guest(&mut older);
        std::thread::sleep(Duration::from_millis(5));
    }
    // It leaves the newer one alone.
    for _ in 0..300 {
        table.pump();
        table.alex.pump_guest(&mut older);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(matches!(older.stage(), Stage::Elsewhere));
    assert!(matches!(table.guest.stage(), Stage::In));
}

#[test]
fn a_request_code_kept_by_an_older_build_shows_with_a_dash() {
    for kept in ["\"7KP W2M\"", "\"7KP-W2M\""] {
        let code: session::RequestCode = serde_json::from_str(kept).unwrap();
        assert_eq!(code.as_str(), "7KP-W2M");
        assert_eq!(serde_json::to_string(&code).unwrap(), "\"7KP-W2M\"");
    }
}

#[test]
fn a_new_code_keeps_who_is_in() {
    let mut table = Table::joined("new-code", Access::Edit);
    let old = table.code();
    table.host.replace_code();
    assert_ne!(table.code(), old);
    table.robin.draw("/Box");
    table.until_alike();
    table.guest.disconnect();
    table.close_host();
    table.robin.restart();
    table.host = table.robin.host_again();
    table.guest.connect();
    table.until("the guest to return", |table| {
        matches!(table.guest.stage(), Stage::In)
    });
    assert_eq!(table.host.participants()[0].access, Access::Edit);
    let (me, reg) = (table.alex.me.clone(), &table.alex.reg);
    let kept = std::mem::replace(
        &mut table.guest,
        GuestSession::join(&table.alex.device, old, me, reg),
    );
    table.until("no session", |table| {
        matches!(table.guest.stage(), Stage::NotJoined(_))
    });
    drop(kept);
}

#[test]
fn a_code_of_nobody_finds_no_session() {
    let service = common::Here::start();
    let mut alex = App::new("nobody", "Alex", Some(&service));
    let code: Code = Code::parse("BCDF-GHJK").unwrap();
    let mut guest = GuestSession::join(&alex.device, code, alex.me.clone(), &alex.reg);
    let end = std::time::Instant::now() + Duration::from_secs(20);
    while !matches!(
        guest.stage(),
        Stage::NotJoined(NotJoined::Refused(Refusal::Absent))
    ) {
        assert!(std::time::Instant::now() < end, "{:?}", guest.stage());
        assert!(!alex
            .pump_guest(&mut guest)
            .iter()
            .any(|news| matches!(news, GuestNews::Shared { .. })));
        std::thread::sleep(Duration::from_millis(5));
    }
    // Nothing is left of it on the device.
    assert!(!storage::layout::join_state_path(&alex.folder).exists());
}

/// Pumps the table and the window `other` of its host until `done`.
fn until_other(
    table: &mut Table,
    (robin, host): (&mut App, &mut HostSession),
    done: impl Fn(&Table, &HostSession) -> bool,
) {
    let end = std::time::Instant::now() + Duration::from_secs(40);
    while !done(table, host) {
        assert!(std::time::Instant::now() < end, "{:?}", table.guest.stage());
        table.pump();
        robin.pump_host(host);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn only_one_window_hosts_and_the_other_takes_over_once_it_is_gone() {
    let mut table = Table::new("two-hosts");
    // This window reaches no service, so nobody tells the two of each other.
    let mut robin = table.robin.another_window(None);
    let mut second = robin.host_again();
    assert!(second.is_elsewhere() && second.waits());
    let id = table.admit(Access::Edit, false).unwrap();
    table.until("the project", |table| table.guest.has_arrived());
    let stored = std::fs::read(table.robin.folder.join("host.state")).unwrap();

    // Whatever happens in the second one, it writes nothing.
    second.replace_code();
    second.move_to(robin.folder.clone());
    robin.pump_host(&mut second);
    std::thread::sleep(Duration::from_millis(1100));
    assert!(!second.is_free());
    robin.restart();
    let project = robin.project.as_ref().unwrap();
    let started = HostSession::start(&mut robin.device, &robin.folder, person("Robin"), project);
    assert!(matches!(started, Err(NotStarted::Elsewhere(_))));
    let now = std::fs::read(table.robin.folder.join("host.state")).unwrap();
    assert_eq!(stored, now);

    table.host.set_access(id, Access::View);
    table.pump();
    table.close_host();
    std::thread::sleep(Duration::from_millis(1100));
    assert!(second.is_free());
    drop(second);
    let mut robin = table.robin.another_window(Some(&table.service));
    robin.restart();
    table.robin = robin;
    table.host = table.robin.host_again();
    assert!(!table.host.is_elsewhere());
    table.until("the guest", |table| {
        let people = table.host.participants();
        people.first().is_some_and(|alex| alex.is_connected)
    });
    let people = table.host.participants();
    assert_eq!((people[0].id, people[0].access), (id, Access::View));
}

fn change_host_revision(table: &Table) {
    let path = storage::layout::host_state_path(&table.robin.folder);
    let mut file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    file["written"] = 1000.into();
    std::fs::write(&path, file.to_string()).unwrap();
}

#[test]
fn a_stale_window_cannot_revoke_a_pending_admission() {
    let mut table = Table::new("stale-pending");
    // The guest is waiting for the admission write, with no direct connection.
    let id = table.admit(Access::View, false).unwrap();
    change_host_revision(&table);
    table
        .robin
        .lend(|_, local| table.host.remove(id, local.unwrap()));
    table.until("the guest to lose the host", |table| {
        matches!(table.guest.stage(), Stage::NotJoined(_))
    });
    assert!(table.host.is_elsewhere());
    assert!(
        matches!(
            table.guest.stage(),
            Stage::NotJoined(NotJoined::Refused(Refusal::Broken))
        ),
        "{:?}",
        table.guest.stage()
    );
}

#[test]
fn replacing_a_guest_in_a_stale_window_does_not_remove_them() {
    let mut table = Table::joined("stale-replacement", Access::Edit);
    let mut next = App::new("other-replacement", "Alex", Some(&table.service));
    let mut newer = next.join(table.code());
    std::mem::swap(&mut table.alex, &mut next);
    std::mem::swap(&mut table.guest, &mut newer);
    table.until("the second request", |table| {
        !table.host.requests().is_empty()
    });
    change_host_revision(&table);
    table.admit(Access::View, true).unwrap();
    table.alex = next;
    table.guest = newer;
    table.until("the old host to leave", |table| {
        assert!(!matches!(table.guest.stage(), Stage::Over(_)));
        is_away(table)
    });
    assert!(table.host.is_elsewhere());
    assert_eq!(table.alex.project().access(), Access::Edit);
}

#[test]
fn a_window_whose_file_another_one_wrote_leaves_the_session() {
    let mut table = Table::joined("outdated-host", Access::Edit);
    // As on a file system without locks, where both think that they host.
    let path = table.robin.folder.join("host.state");
    let mut file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    file["written"] = 1000.into();
    std::fs::write(&path, file.to_string()).unwrap();
    let stored = std::fs::read(&path).unwrap();
    table.host.replace_code();
    let host = &mut table.host;
    table.robin.pump_host(host);
    assert!(table.host.is_elsewhere());
    assert!(
        !table.host.is_free(),
        "it had the session, so it waits for the user"
    );
    assert_eq!(std::fs::read(&path).unwrap(), stored);
    assert!(!table.host.participants()[0].is_connected);
    table.until("the guest to leave", is_away);
}

#[test]
fn a_read_failure_pauses_exchange_but_keeps_the_end_to_retry() {
    let mut table = Table::joined("unreadable-owner", Access::Edit);
    table.send_unread("/Lid");
    let path = storage::layout::host_state_path(&table.robin.folder);
    let aside = path.with_extension("aside");
    // Make reads and writes fail, even when running as root.
    std::fs::rename(&path, &aside).unwrap();
    std::fs::create_dir(&path).unwrap();
    let news = table.robin.lend(|_, local| {
        let local = local.unwrap();
        let news = table.host.take_rest(local);
        table.host.end(local);
        news
    });
    assert!(!news.iter().any(|e| matches!(e, HostNews::Received)));
    assert_eq!(table.robin.parts().len(), 1);
    assert!(!table.host.is_elsewhere());
    assert!(!table.host.runs());
    assert!(table.host.not_stored().is_some());
    assert!(!table.host.participants()[0].is_connected);

    std::fs::remove_dir(&path).unwrap();
    std::fs::rename(&aside, &path).unwrap();
    table.host.release();
    assert!(table.host.not_stored().is_none());
    table.close_host();
    table.robin.restart();
    assert!(resume(&mut table.robin).is_none());
}

#[test]
fn a_disconnected_host_cannot_exchange_after_the_new_host_ends_or_removes() {
    for remove in [false, true] {
        let mut table = Table::joined("stale-exchange", Access::Edit);
        let id = table.host.participants()[0].id;
        table.robin.device.settings.service = None;
        table.host.listen(&mut table.robin.device);
        table.send_unread("/Lid");

        // As in two browser tabs, both can hold the folder. Neither has a
        // signaling line, so the first hears nothing of the takeover.
        let mut newer = HostSession::resume(
            &mut table.robin.device,
            &table.robin.folder,
            table.robin.me.clone(),
            Some(storage::fs::Hold::default()),
        )
        .unwrap()
        .unwrap();
        table.robin.pump_host(&mut newer);
        if remove {
            table
                .robin
                .lend(|_, local| newer.remove(id, local.unwrap()));
            table.robin.pump_host(&mut newer);
            assert!(newer.participants()[0].is_removed);
        } else {
            newer.shutdown();
        }
        assert!(table.host.participants()[0].is_connected);
        table.robin.draw("/Private");
        let news = if remove {
            table
                .robin
                .lend(|_, local| table.host.take_rest(local.unwrap()))
        } else {
            table.robin.pump_host(&mut table.host)
        };
        assert!(!news.iter().any(|e| matches!(e, HostNews::Received)));
        assert!(table.host.is_elsewhere());
        assert!(!table.host.participants()[0].is_connected);
        table.until("the guest to leave", is_away);
        assert_eq!(table.robin.parts().len(), 2);
        assert_eq!(table.alex.parts().len(), 2);
        assert!(!waited(&table).missing.is_empty());
    }
}

#[test]
fn ending_in_a_disconnected_host_leaves_its_direct_guest_to_the_new_host() {
    let mut table = Table::joined("stale-farewell", Access::Edit);
    table.robin.device.settings.service = None;
    table.host.listen(&mut table.robin.device);
    let mut robin = App::new("stale-farewell-other", "Robin", Some(&table.service));
    robin.folder.clone_from(&table.robin.folder);
    robin.restart();
    let mut newer = robin.host_again();
    robin.until_found(&mut newer);
    assert!(table.host.participants()[0].is_connected);
    table.host.shutdown();
    assert!(!table.host.runs());
    until_other(&mut table, (&mut robin, &mut newer), |table, newer| {
        assert!(!matches!(table.guest.stage(), Stage::Over(Over::Ended)));
        matches!(table.guest.stage(), Stage::In) && newer.participants()[0].is_connected
    });
    table.alex.draw("/Lid");
    until_other(&mut table, (&mut robin, &mut newer), |table, _| {
        table.guest.peer().1.is_some_and(|link| {
            table
                .guest
                .peer()
                .0
                .waiting(link, table.alex.project())
                .is_empty()
        })
    });
    assert_eq!(robin.parts().len(), 2);
}

#[test]
fn a_host_replaced_at_the_service_lets_its_guests_go() {
    let mut table = Table::joined("host-replaced", Access::Edit);
    // The same folder with another projects root, so with a lock of its own.
    let mut robin = App::new("host-replaced-other", "Robin", Some(&table.service));
    robin.folder.clone_from(&table.robin.folder);
    robin.restart();
    let mut newer = robin.host_again();
    until_other(&mut table, (&mut robin, &mut newer), |table, _| {
        table.host.is_elsewhere()
    });
    assert_eq!(table.host.services().count(), 0);
    until_other(&mut table, (&mut robin, &mut newer), |table, newer| {
        let people = newer.participants();
        matches!(table.guest.stage(), Stage::In) && people.iter().any(|one| one.is_connected)
    });
    table.alex.draw("/Lid");
    until_other(&mut table, (&mut robin, &mut newer), |table, _| {
        table.guest.peer().1.is_some_and(|link| {
            let (peer, _) = table.guest.peer();
            peer.waiting(link, table.alex.project()).is_empty()
        })
    });
    assert_eq!(robin.parts().len(), 2);
}

#[test]
fn another_install_does_not_go_on_with_a_copied_session() {
    let mut table = Table::joined("copied-session", Access::Edit);
    table.close_host();
    let folder = table.robin.folder.clone();
    let device = &mut table.robin.device;
    assert!(HostSession::was_in(&folder));
    let resumed = HostSession::resume(device, &folder, person("Kim"), None);
    assert!(resumed.unwrap().is_none());
    // One it starts takes the place of the copied one.
    let project = table.robin.project.as_ref().unwrap();
    table.host = HostSession::start(device, &folder, person("Kim"), project).unwrap();
    table.robin.pump_host(&mut table.host);
    assert!(!table.host.is_elsewhere());
    let robins = HostSession::resume(&mut table.robin.device, &folder, person("Robin"), None);
    assert!(robins.unwrap().is_none());
}

#[test]
#[cfg(unix)]
fn only_this_account_reads_what_a_session_keeps() {
    use std::os::unix::fs::PermissionsExt;
    let table = Table::joined("private-files", Access::Edit);
    for path in [
        table.robin.folder.join("host.state"),
        table.alex.folder.join("join.state"),
    ] {
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{}", path.display());
    }
}

#[test]
fn a_guest_whose_way_back_is_not_stored_hears_so_once_and_tries_again() {
    let mut table = Table::joined("way-back", Access::Edit);
    let missing = table.alex.folder.join("not-there");
    table.guest.keep_in(missing.clone());
    for _ in 0..20 {
        table.pump();
    }
    let told = |news: &&GuestNews| matches!(news, GuestNews::WayNotStored(_));
    assert_eq!(table.guest_news.iter().filter(told).count(), 1);
    std::fs::create_dir_all(&missing).unwrap();
    table.until("the file", |_| missing.join("join.state").exists());
    assert_eq!(table.guest_news.iter().filter(told).count(), 1);
}

#[test]
fn a_guest_uses_only_the_relay_still_set_at_approval() {
    let probe = || {
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.set_nonblocking(true).unwrap();
        let address = format!("turn:{}", socket.local_addr().unwrap());
        (socket, Relay::new(&address, "alex", "unused").unwrap())
    };
    for replace in [false, true] {
        let (old, first) = probe();
        let (new, second) = probe();
        let mut table = Table::with_guest_relay("pending-relay", Some(first));
        table.alex.device.settings.relay = replace.then_some(second);
        table.admit(Access::View, false).unwrap();
        table.until("the project", |table| table.guest.has_arrived());
        let heard = |socket: &std::net::UdpSocket| socket.recv_from(&mut [0; 2048]).is_ok();
        assert!(!heard(&old), "the guest contacted the old relay");
        assert_eq!(heard(&new), replace);
    }
}

#[test]
fn a_relay_set_while_a_session_runs_serves_who_comes_then() {
    let mut table = Table::joined("late-relay", Access::Edit);
    let relay = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    relay.set_nonblocking(true).unwrap();
    let address = format!("turn:{}", relay.local_addr().unwrap());
    let settings = &mut table.robin.device.settings;
    settings.relay = Some(Relay::new(&address, "alex", "secret").unwrap());
    table.host.listen(&mut table.robin.device);
    table.robin.until_found(&mut table.host);

    // Only the host has a relay, so whoever asks there is it.
    let mut kim = App::new("late-relay", "Kim", Some(&table.service));
    let code = table.host.code().unwrap().clone();
    let mut asks = GuestSession::join(&kim.device, code, kim.me.clone(), &kim.reg);
    let end = Instant::now() + Duration::from_secs(40);
    while !matches!(asks.stage(), Stage::Waiting { .. }) {
        assert!(Instant::now() < end, "Kim did not ask");
        table.pump();
        kim.pump_guest(&mut asks);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        relay.recv(&mut [0; 2000]).unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    table.admit(Access::View, false).unwrap();
    while relay.recv(&mut [0; 2000]).is_err() {
        assert!(Instant::now() < end, "nobody asked the relay");
        table.pump();
        kim.pump_guest(&mut asks);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(matches!(table.guest.stage(), Stage::In));
}

#[test]
fn ending_one_project_leaves_the_other_on_the_same_device() {
    let mut table = Table::joined("end-one", Access::Edit);
    let mut second = App::new("end-other", "Robin", None);
    second.keep(project::Project::new());
    let folder = second.folder.clone();
    let mut host = HostSession::start(
        &mut table.robin.device,
        &folder,
        person("Robin"),
        second.project(),
    )
    .unwrap();
    second.until_found(&mut host);
    let code = host.code().unwrap().clone();
    table.host.shutdown();
    table.pump();
    assert!(!table.host.is_needed());
    let mut kim = App::new("end-one", "Kim", Some(&table.service));
    let mut guest = kim.join(code);
    let end = Instant::now() + Duration::from_secs(40);
    while host.requests().is_empty() {
        assert!(Instant::now() < end);
        table.pump();
        second.pump_host(&mut host);
        kim.pump_guest(&mut guest);
    }
    assert!(table.host.services().next().is_none());
    assert!(table.host.requests().is_empty());
}

#[test]
fn an_old_pass_waits_for_current_admission_and_fresh_receipts_after_restart() {
    let mut table = Table::joined("old-removal", Access::Edit);
    table.send_unread("/Stored");
    table
        .robin
        .lend(|_, local| table.host.take_rest(local.unwrap()));
    // The host stored the edit but Alex never got the acknowledgement.
    table.guest.disconnect();
    assert!(!waited(&table).missing.is_empty());
    table.until("the guest to leave", |table| {
        !table.host.participants()[0].is_connected
    });
    assert_eq!(table.robin.parts().len(), 2);
    let id = table.host.participants()[0].id;
    table.host.release();
    table
        .robin
        .lend(|_, local| table.host.remove(id, local.unwrap()));
    table.robin.pump_host(&mut table.host);
    table.close_host();
    table.host = table.robin.host_with_old_pass();

    let before = table.alex.project().log_len();
    let project = table.alex.project.as_mut().unwrap();
    for _ in 0..joining::MAX_RECEIPTS {
        project.reset_session();
        project.start_session().unwrap();
    }
    table.alex.draw("/Offline");
    let mut offline: Vec<_> = table.alex.project().log()[before..]
        .iter()
        .map(project::LogEntry::key)
        .collect();
    offline.sort_unstable();
    table.alex.restart();
    let resume = |alex: &App| {
        GuestSession::resume(&alex.folder, alex.me.clone(), &alex.reg)
            .unwrap()
            .unwrap()
    };
    table.guest = resume(&table.alex);
    let end = Instant::now() + Duration::from_secs(15);
    while !matches!(
        table.guest.stage(),
        Stage::Away(Some(session::Trouble::Host(NotJoined::Refused(
            Refusal::Busy
        ))))
    ) {
        assert!(Instant::now() < end, "no answer while closed");
        table.host.pump(None).unwrap();
        table.alex.pump_guest(&mut table.guest);
        assert!(table.guest.peer().1.is_none());
        std::thread::sleep(Duration::from_millis(5));
    }
    table.guest.connect();
    table.until("receipts without a connection", |table| {
        assert!(!table.host.participants().iter().any(|who| who.is_connected));
        assert!(table.guest.peer().1.is_none());
        matches!(table.guest.stage(), Stage::Over(Over::Removed))
    });
    let expected = Waited {
        refused: offline,
        ..Waited::default()
    };
    assert_eq!(waited(&table), expected);
    assert_eq!(table.robin.parts().len(), 2);
    assert_eq!(table.alex.parts().len(), 3);
    table.alex.restart();
    table.guest = resume(&table.alex);
    assert_eq!(table.alex.project().access(), Access::View);
    assert_eq!(waited(&table), expected);
}

#[test]
fn a_receipt_inquiry_reveals_only_what_the_host_has_of_that_writer() {
    use connection::{GuestEvent, Network, Visiting};
    use joining::{Inquiry, Receipt, Way};

    let mut table = Table::joined("receipt-privacy", Access::Edit);
    table.alex.draw("/Stored");
    table.until_alike();
    let stored = table.alex.project().log().last().unwrap().key();
    table.robin.disk_works = false;
    table.alex.draw("/Held");
    table.until("the second edit", |table| table.robin.parts().len() == 3);
    let held = table.alex.project().log().last().unwrap().key();
    table.guest.disconnect();
    let who = table.host.participants()[0].id;
    table
        .robin
        .lend(|_, local| table.host.remove(who, local.unwrap()));
    let path = storage::layout::join_state_path(&table.alex.folder);
    let file: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let pass = serde_json::from_value(file["pass"].clone()).unwrap();
    let other = table.robin.project().log()[0].key();
    let missing = project::LogKey {
        lamport: u64::MAX,
        ..stored
    };
    let keys = [other, missing, stored, held].map(|key| (key.lamport, key.session.uuid()));
    let way = Way::Receipts(pass, Inquiry(keys.to_vec()));
    let network = Network::within_this_device(std::sync::Arc::new(|| ())).unwrap();
    let mut guest = Visiting::new(
        network,
        Some(table.service.address()),
        None,
        None,
        way,
        table.alex.me.clone(),
    );
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        table.robin.pump_host(&mut table.host);
        let events = guest.pump(storage::layout::now_secs());
        assert!(guest.connection().is_none());
        if !events.is_empty() {
            assert_eq!(
                events,
                [GuestEvent::Receipts(vec![
                    Receipt::Refused,
                    Receipt::Refused,
                    Receipt::Stored,
                    Receipt::Held
                ])]
            );
            break;
        }
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn removal_interrupted_by_the_end_keeps_earlier_receipts() {
    let mut table = Table::joined("removed-partial", Access::Edit);
    table.alex.draw("/Accepted");
    table.until_alike();
    table.robin.draw("/Dependent");
    table.until_alike();
    table.until("the receipt", |table| waited(table) == Waited::default());
    table.guest.disconnect();
    table.until("the guest to leave", |table| {
        !table.host.participants()[0].is_connected
    });
    let project = table.alex.project.as_mut().unwrap();
    for _ in 0..joining::MAX_RECEIPTS {
        project.reset_session();
        project.start_session().unwrap();
    }
    table.alex.draw("/Offline");
    let offline = waited(&table).missing;
    let id = table.host.participants()[0].id;
    table
        .robin
        .lend(|_, local| table.host.remove(id, local.unwrap()));
    table.guest.connect();
    table.until("the newest batch only", |table| {
        assert!(table.guest.peer().1.is_none());
        waited(table).refused.len() == joining::MAX_RECEIPTS
    });
    let (missing, refused) = offline.split_at(offline.len() - joining::MAX_RECEIPTS);
    let expected = Waited {
        missing: missing.to_vec(),
        refused: refused.to_vec(),
        ..Waited::default()
    };
    assert_eq!(waited(&table), expected);
    table.robin.lend(|_, local| table.host.end(local.unwrap()));
    table.until("the end", |table| {
        matches!(table.guest.stage(), Stage::Over(_))
    });
    assert_eq!(waited(&table), expected);
    assert!(matches!(table.guest.stage(), Stage::Over(Over::Removed)));
    table.alex.restart();
    table.guest = GuestSession::resume(&table.alex.folder, table.alex.me.clone(), &table.alex.reg)
        .unwrap()
        .unwrap();
    assert_eq!(waited(&table), expected);
}

#[test]
fn removal_after_replacement_reaches_the_old_guest_without_receipts() {
    let mut table = Table::joined("removed-replaced", Access::Edit);
    table.guest.disconnect();
    table.until("the guest to leave", |table| {
        !table.host.participants()[0].is_connected
    });
    table.alex.draw("/Offline");
    let offline = waited(&table);
    assert!(!offline.missing.is_empty());
    let mut next = App::new("removed-replacement", "Alex", Some(&table.service));
    let mut newer = next.join(table.code());
    std::mem::swap(&mut table.alex, &mut next);
    std::mem::swap(&mut table.guest, &mut newer);
    table.until("the new request", |table| !table.host.requests().is_empty());
    table.admit(Access::Edit, true).unwrap();
    table.until("the new guest", |table| table.guest.has_arrived());
    table.alex.draw("/Private");
    table.until_alike();
    table.guest.disconnect();
    std::mem::swap(&mut table.alex, &mut next);
    table.guest = newer;
    table.guest.connect();
    table.until("an answer to the old pass", |table| {
        assert!(table.guest.peer().1.is_none());
        matches!(table.guest.stage(), Stage::Over(_)) || is_away(table)
    });
    assert!(
        matches!(table.guest.stage(), Stage::Over(Over::Removed)),
        "{:?}",
        table.guest.stage()
    );
    assert_eq!(table.alex.project().access(), Access::View);
    assert_eq!(waited(&table), offline);
    assert_eq!(table.alex.parts().len(), 2);
    assert_ne!(table.alex.parts(), table.robin.parts());
}

#[test]
fn removal_survives_failed_viewer_and_final_receipt_writes() {
    let mut table = Table::joined("removed-write", Access::Edit);
    table.guest.disconnect();
    table.until("the guest to leave", |table| {
        !table.host.participants()[0].is_connected
    });
    table.alex.draw("/Offline");
    let offline = waited(&table).missing;
    assert!(!offline.is_empty());
    let id = table.host.participants()[0].id;
    table
        .robin
        .lend(|_, local| table.host.remove(id, local.unwrap()));
    // Autosave cannot record the downgrade, but the removal itself reaches join.state.
    table.alex.disk_works = false;
    table.guest.connect();
    table.until("removal", |table| {
        table.alex.project().access() == Access::View
    });
    // Fail the next atomic write without touching the previous file.
    table.guest.move_to(table.alex.folder.join("missing"));
    table.until("the final answer", |table| {
        matches!(table.guest.stage(), Stage::Over(Over::Removed))
    });
    assert!(table
        .guest_news
        .iter()
        .any(|news| matches!(news, GuestNews::WayNotStored(_))));
    assert!(table.guest.can_connect(), "the failed write needs a retry");
    assert_eq!(waited(&table).refused, offline);
    table.alex.restart();
    assert_eq!(table.alex.project().access(), Access::Edit);
    table.guest = GuestSession::resume(&table.alex.folder, table.alex.me.clone(), &table.alex.reg)
        .unwrap()
        .unwrap();
    table
        .guest
        .restore_access(table.alex.project.as_mut().unwrap());
    assert_eq!(table.alex.project().access(), Access::View);
    assert_eq!(waited(&table).missing, offline);
    table.alex.disk_works = true;
    table.until("the answer again", |table| {
        assert!(table.guest.peer().1.is_none());
        matches!(table.guest.stage(), Stage::Over(Over::Removed))
    });
    assert_eq!(waited(&table).refused, offline);
    assert_eq!(table.alex.parts().len(), 2);
    assert_eq!(table.robin.parts().len(), 1);
}

#[test]
fn a_way_back_over_an_unencrypted_service_on_the_internet_is_not_taken() {
    let mut table = Table::joined("unencrypted-way", Access::Edit);
    table.guest.disconnect();
    let path = storage::layout::join_state_path(&table.alex.folder);
    let mut file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let mut resume = |address: &str, over: Option<&str>| {
        file["service"] = address.into();
        file["over"] = over.into();
        std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
        GuestSession::resume(&table.alex.folder, table.alex.me.clone(), &table.alex.reg)
    };
    let Err(error) = resume("ws://example.org/", None) else {
        panic!("it would send the room of the pass unencrypted");
    };
    let text =
        "An address that starts with ws:// only works on your local network. Enter one that \
                starts with wss://.";
    assert_eq!(error.to_string(), text);
    // Nobody is looked for in a session that is over, and its copy opens as before.
    let over = resume("ws://example.org/", Some("ended")).unwrap().unwrap();
    assert!(matches!(over.stage(), Stage::Over(Over::Ended)));
    let kept = resume("ws://192.168.1.7:8900/", None).unwrap().unwrap();
    assert_eq!(kept.service().unwrap().as_str(), "ws://192.168.1.7:8900/");
}

/// Ends the session, starts the next one from the same folder and has Alex ask there.
fn next_session(table: &mut Table) {
    end_session(table);
    ask_again(table);
}

/// Robin ends the session and starts another.
fn end_session(table: &mut Table) {
    let host = &mut table.host;
    table.robin.lend(|_, local| host.end(local.unwrap()));
    table.until("the end", |table| {
        matches!(table.guest.stage(), Stage::Over(Over::Ended)) && !table.host.is_needed()
    });
    // The window of the host closes too.
    table.close_host();
    let folder = table.robin.folder.clone();
    let robin = &mut table.robin;
    let project = robin.project.as_ref().unwrap();
    let host = HostSession::start(&mut robin.device, &folder, robin.me.clone(), project);
    table.host = host.unwrap();
    table.robin.until_found(&mut table.host);
}

fn ask_again(table: &mut Table) {
    let code = table.code();
    table.guest = table.alex.join(code);
    table.until("the request", |table| !table.host.requests().is_empty());
}

#[test]
fn a_copy_belongs_to_its_host_through_restarts_and_sessions() {
    let mut table = Table::joined("host-id", Access::Edit);
    let (folder, project) = (table.alex.folder.clone(), table.alex.project().uuid());
    assert!(table.guest.has_copy_in(&folder, project));
    assert!(!table.guest.has_copy_in(&folder, uuid::Uuid::new_v4()));

    // The host's app starts again, and the guest asks with the code once more.
    table.close_host();
    table.host = table.robin.host_again();
    ask_again(&mut table);
    table.admit(Access::Edit, true).unwrap();
    table.until("the project", |table| table.guest.has_arrived());
    assert!(table.guest.has_copy_in(&folder, project));

    next_session(&mut table);
    let other = GuestSession::resume(&folder, table.alex.me.clone(), &table.alex.reg);
    table.admit(Access::Edit, true).unwrap();
    let before = other.unwrap().unwrap();
    assert!(before.has_copy_in(&folder, project), "it is on disk");
    table.until("the project", |table| table.guest.has_arrived());
    assert!(table.guest.has_copy_in(&folder, project));
}

/// Another host of the same project, such as somebody who was in the session once.
#[test]
fn a_copy_is_not_the_one_of_another_host() {
    let mut table = Table::joined("other-host-id", Access::Edit);
    let (folder, project) = (table.alex.folder.clone(), table.alex.project().uuid());
    let copy = std::fs::read(storage::layout::log_path(&table.robin.folder)).unwrap();
    table.close_host();
    // Even with the folder of the first host, but not as its user.
    table.robin.me = person("Mallory");
    let mallory = &mut table.robin;
    let (theirs, me) = (mallory.folder.clone(), mallory.me.clone());
    let opened = Project::from_bytes(&copy, &mallory.reg).unwrap();
    let host = HostSession::start(&mut mallory.device, &theirs, me, &opened).unwrap();
    table.host = host;
    table.robin.until_found(&mut table.host);
    ask_again(&mut table);
    table.alex.project = None;
    table.alex.folder = folder.with_file_name("Workshop (2)");
    table.admit(Access::Edit, false).unwrap();
    table.until("the project", |table| table.guest.has_arrived());
    assert_eq!(table.alex.project().uuid(), project);
    assert!(!table.guest.has_copy_in(&folder, project));
    assert!(table.guest.has_copy_in(&table.alex.folder, project));
}

/// A copy from before hosts proved who they are.
#[test]
fn an_older_copy_learns_its_host_when_it_comes_back_with_its_pass() {
    let mut table = Table::joined("old-host-id", Access::Edit);
    let (folder, project) = (table.alex.folder.clone(), table.alex.project().uuid());
    table.guest.disconnect();
    let path = storage::layout::join_state_path(&folder);
    let mut file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(file.as_object_mut().unwrap().remove("host_id").is_some());
    std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
    // Until then nobody gets it, and neither does somebody who says nothing of who they are.
    assert!(!table.guest.has_copy_in(&folder, project));
    let resumed = GuestSession::resume(&folder, table.alex.me.clone(), &table.alex.reg);
    table.guest = resumed.unwrap().unwrap();
    assert!(!table.guest.has_copy_in(&folder, project));
    table.until("the guest to come back", |table| {
        matches!(table.guest.stage(), Stage::In)
    });
    assert!(table.guest.has_copy_in(&folder, project));
}

/// Pumps until nobody has more to say.
fn until_quiet(table: &mut Table) {
    for _ in 0..QUIET {
        table.pump();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Alex names a file they do not have, which Robin has for another project. Robin's app reads it
/// for the project after a restart, and still nobody gets it, in this session and the next.
#[test]
fn a_file_of_another_project_stays_with_its_device() {
    let mut table = Table::joined("foreign-file", Access::Edit);
    let secret = b"of another project".to_vec();
    let file = table.robin.other_project(&secret);
    table.alex.name_file(file);
    table.until("the change", |table| {
        table.robin.project().attachment_ids().contains(&file)
    });
    assert!(!table.robin.project().is_given(file));
    assert!(table.robin.project().attachment(file).is_none());

    let open = |table: &mut Table| {
        let project = table.robin.project.as_mut().unwrap();
        project.insert_attachment(file, secret.clone()).unwrap();
    };
    let stays = |table: &mut Table| {
        table.until("the way back", |table| {
            table.host.participants().iter().any(|who| who.is_connected)
                && table.guest.has_arrived()
        });
        until_quiet(table);
        assert!(!table.robin.project().is_given(file));
        assert!(table.alex.project().attachment(file).is_none());
        let path = storage::layout::attachment_path(&table.alex.root, file);
        assert!(!path.exists());
    };
    table.close_host();
    table.robin.restart();
    open(&mut table);
    table.host = table.robin.host_again();
    stays(&mut table);

    next_session(&mut table);
    open(&mut table);
    table.admit(Access::Edit, true).unwrap();
    stays(&mut table);
}

/// Robin's app names a file Alex has for another project. Alex joins once more with a code, in the
/// same session and in the next one, and goes on in the copy they have.
#[test]
fn a_file_of_a_guest_stays_with_them_when_they_join_again() {
    let mut table = Table::joined("guest-file", Access::Edit);
    let secret = b"of another project of Alex".to_vec();
    let file = table.alex.other_project(&secret);
    table.robin.name_file(file);
    table.until("the change", |table| {
        table.alex.project().attachment_ids().contains(&file)
    });
    for next in [false, true] {
        // Alex's app starts again and reads the files the project names.
        table.guest.disconnect();
        table.alex.restart();
        let project = table.alex.project.as_mut().unwrap();
        project.insert_attachment(file, secret.clone()).unwrap();
        if next {
            let me = table.alex.me.clone();
            let back = GuestSession::resume(&table.alex.folder, me, &table.alex.reg);
            table.guest = back.unwrap().unwrap();
            table.until("the way back", |table| {
                matches!(table.guest.stage(), Stage::In)
            });
            end_session(&mut table);
        }
        table.alex.close_copy();
        ask_again(&mut table);
        table.admit(Access::Edit, true).unwrap();
        table.until("the project", |table| table.guest.has_arrived());
        until_quiet(&mut table);
        assert!(!table.alex.project().is_given(file), "{next}");
        assert!(table.robin.project().attachment(file).is_none(), "{next}");
    }
}

/// Alex's app names a file Robin has for another project. Robin saves a copy of the project and
/// hosts that.
#[test]
fn a_file_of_the_host_stays_with_them_in_a_copy() {
    let mut table = Table::joined("host-copy", Access::Edit);
    let secret = b"of another project of Robin".to_vec();
    let file = table.robin.other_project(&secret);
    table.alex.name_file(file);
    table.until("the change", |table| {
        table.robin.project().attachment_ids().contains(&file)
    });
    let robin = &mut table.robin;
    let from = robin.folder.clone();
    let copy = robin.project().editable_copy();
    robin.folder = from.with_file_name("Copy");
    robin.keep(copy);
    robin.restart();
    let opened = robin.project.as_mut().unwrap();
    opened.insert_attachment(file, secret).unwrap();
    let folder = robin.folder.clone();
    table.close_host();
    let robin = &mut table.robin;
    let project = robin.project.as_ref().unwrap();
    let host = HostSession::start(&mut robin.device, &folder, robin.me.clone(), project);
    table.host = host.unwrap();
    table.robin.until_found(&mut table.host);
    table.alex.project = None;
    table.alex.folder = from.with_file_name("Copy");
    ask_again(&mut table);
    table.admit(Access::View, true).unwrap();
    table.until("the project", |table| table.guest.has_arrived());
    until_quiet(&mut table);
    assert!(table.alex.project().attachment_ids().contains(&file));
    assert!(table.alex.project().attachment(file).is_none());
}

/// The next start of an app may not find the list out again.
#[test]
fn an_older_project_gets_its_list_before_others_write_into_it() {
    let mut table = Table::joined("host-older", Access::Edit);
    let robin = &mut table.robin;
    let copy = robin.project().editable_copy();
    robin.folder = robin.folder.with_file_name("Older");
    robin.keep(copy);
    for name in [storage::layout::GIVEN, storage::layout::GIVEN_LOCK] {
        std::fs::remove_file(robin.folder.join(name)).unwrap();
    }
    // Somebody else's in the log, as from a second device of Robin.
    let file = AttachmentId::of(b"of Robin's other device");
    let mut there = robin.project().fork_replica(UserId::new());
    let mut changes = ChangeBuilder::from(&there);
    changes.push(Change::AddAttachment(file));
    there.apply_changes(changes, &robin.reg).unwrap();
    let sent = there.missing_in(robin.project());
    let project = robin.project.as_mut().unwrap();
    project.receive(&sent, &robin.reg);
    project.note_given([file]);
    let folder = robin.folder.clone();
    table.close_host();
    let robin = &mut table.robin;
    let project = robin.project.as_ref().unwrap();
    let host = HostSession::start(&mut robin.device, &folder, robin.me.clone(), project);
    table.host = host.unwrap();
    let list = std::fs::read(storage::layout::given_path(&folder)).unwrap();
    let list = project::GivenFiles::from_bytes(&list).unwrap();
    assert!(list.files().contains(&file));
}

/// Alex has the copy open in two windows. The host names a file while the newer one is in, and Alex
/// goes back to the older one, which never saw that.
#[test]
fn a_file_named_in_another_window_stays_with_its_device() {
    let mut table = Table::joined("two-windows", Access::Edit);
    let secret = b"of another project of Alex".to_vec();
    let file = table.alex.other_project(&secret);
    let (me, folder) = (table.alex.me.clone(), table.alex.folder.clone());
    let newer = GuestSession::resume(&folder, me, &table.alex.reg);
    let mut older = std::mem::replace(&mut table.guest, newer.unwrap().unwrap());
    table.until("the newer one", |table| {
        matches!(table.guest.stage(), Stage::In)
    });
    for _ in 0..QUIET {
        table.pump();
        table.alex.pump_guest(&mut older);
        std::thread::sleep(Duration::from_millis(5));
    }
    table.robin.name_file(file);
    table.until("the change", |table| {
        table.alex.project().attachment_ids().contains(&file)
    });
    table.guest.disconnect();
    // The app of the older window took the log of the newer one in and reads its files.
    let alex = table.alex.project.as_mut().unwrap();
    alex.insert_attachment(file, secret).unwrap();
    table.guest = older;
    table.guest.connect();
    table.until("the older one", |table| {
        matches!(table.guest.stage(), Stage::In)
    });
    until_quiet(&mut table);
    assert!(!table.alex.project().is_given(file));
    assert!(table.robin.project().attachment(file).is_none());
}

/// Alex's project names a file of another project of theirs in an entry that says Alex added it.
fn plant(table: &mut Table, secret: &[u8]) -> AttachmentId {
    let file = table.alex.other_project(secret);
    let user = table.alex.user();
    table.robin.name_file_as(user, file);
    file
}

/// The list of what the project was given can't be written, is damaged, or was never made, as the
/// app was updated since. Everybody goes on, and the file of Alex stays with them after their app
/// starts again.
#[test]
fn a_project_without_its_list_gives_no_file_away() {
    for how in ["written", "read", "made"] {
        let mut table = Table::joined(&format!("list-{how}"), Access::Edit);
        let folder = table.alex.folder.clone();
        let list = storage::layout::given_path(&folder);
        if how == "written" {
            // Stands for a full disk: a file can't take the place of a folder.
            std::fs::remove_file(&list).unwrap();
            std::fs::create_dir_all(list.join("in the way")).unwrap();
        }
        let secret = b"of another project of Alex".to_vec();
        let file = plant(&mut table, &secret);
        table.until("the change", |table| {
            table.alex.project().attachment_ids().contains(&file)
        });
        table.guest.disconnect();
        match how {
            "read" => std::fs::write(&list, "{\"version\":1,\"pro").unwrap(),
            "made" => {
                for name in [storage::layout::GIVEN, storage::layout::GIVEN_LOCK] {
                    std::fs::remove_file(folder.join(name)).unwrap();
                }
            }
            _ => {}
        }
        table.alex.restart();
        let project = table.alex.project.as_mut().unwrap();
        project.insert_attachment(file, secret).unwrap();
        let me = table.alex.me.clone();
        let back = GuestSession::resume(&folder, me, &table.alex.reg);
        table.guest = back.unwrap().unwrap();
        table.until("the way back", |table| {
            matches!(table.guest.stage(), Stage::In)
        });
        table.robin.draw("/Gear");
        table.until_alike();
        until_quiet(&mut table);
        assert!(!table.alex.project().is_given(file), "{how}");
        assert!(table.robin.project().attachment(file).is_none(), "{how}");
    }
}

/// Robin hosts since before the update. Alex gave a file and is away when Kim comes.
#[test]
fn an_updated_host_passes_on_what_guests_gave() {
    let mut table = Table::joined("host-updated", Access::Edit);
    let gift = b"of Alex".to_vec();
    let file = AttachmentId::of(&gift);
    let alex = table.alex.project.as_mut().unwrap();
    let mut changes = ChangeBuilder::from(&*alex);
    changes.add_attachment(gift);
    alex.apply_changes(changes, &table.alex.reg).unwrap();
    table.alex.save();
    table.until("the file", |table| {
        table.robin.project().attachment(file).is_some()
    });
    table.guest.disconnect();
    table.close_host();
    for name in [storage::layout::GIVEN, storage::layout::GIVEN_LOCK] {
        std::fs::remove_file(table.robin.folder.join(name)).unwrap();
    }
    table.robin.restart();
    assert!(table.robin.project().is_given(file));
}

/// A guest whose file says another name than the one they were let in under, or none, hears the
/// right one as they come back.
#[test]
fn a_host_says_under_which_name_a_guest_writes() {
    let mut table = Table::joined("said-name", Access::Edit);
    let host_file = storage::layout::host_state_path(&table.robin.folder);
    let guest_file = storage::layout::join_state_path(&table.alex.folder);
    let edit = |path: &std::path::Path, change: &dyn Fn(&mut serde_json::Value)| {
        let mut file = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        change(&mut file);
        std::fs::write(path, serde_json::to_vec(&file).unwrap()).unwrap();
    };
    let admitted = table.alex.me.name.clone();
    for (says, older_host) in [(Some("Sam"), false), (None, true)] {
        table.guest.disconnect();
        edit(&guest_file, &|file| file["name"] = json!(says));
        if older_host {
            table.close_host();
            edit(&host_file, &|file| {
                let known = file["session"]["known"][0].as_object_mut().unwrap();
                assert!(known.remove("name").is_some());
            });
            table.robin.restart();
            table.host = table.robin.host_again();
        }
        table.alex.restart();
        let me = person("Somebody else");
        let me = Person {
            user: table.alex.me.user,
            ..me
        };
        let back = GuestSession::resume(&table.alex.folder, me, &table.alex.reg);
        table.guest = back.unwrap().unwrap();
        assert_ne!(table.guest.name(), Some(&admitted));
        table.until("the way back", |table| {
            matches!(table.guest.stage(), Stage::In)
        });
        assert_eq!(table.guest.name(), Some(&admitted));
    }
}

#[test]
fn a_host_hears_once_that_its_guests_added_all_the_files_it_takes() {
    let mut table = Table::joined("files-full", Access::Edit);
    let peer = table.host.peer_mut().unwrap();
    peer.take_files_up_to(10_000);
    for n in 0..3 {
        let project = table.alex.project.as_mut().unwrap();
        let view = project.create_view(&table.alex.reg).unwrap();
        let mut changes = ChangeBuilder::from(&view);
        changes.add_attachment(vec![n; 5_000]);
        project.apply_changes(changes, &table.alex.reg).unwrap();
        table.alex.save();
    }
    let told = |news: &&HostNews| matches!(news, HostNews::FilesFull);
    table.until("the notice", |table| {
        table.host_news.iter().any(|n| told(&n))
    });
    until_quiet(&mut table);
    assert_eq!(table.host_news.iter().filter(told).count(), 1);
}

/// The project of `app` as it is on its disk.
fn on_disk(app: &App) -> Project {
    let log = std::fs::read(storage::layout::log_path(&app.folder)).unwrap();
    Project::from_bytes(&log, &app.reg).unwrap()
}

fn log_of(project: &Project) -> std::collections::BTreeSet<project::LogKey> {
    project.log().iter().map(project::LogEntry::key).collect()
}

/// Starts `app` again, which reads the files of its project that are on its disk.
fn start_again(app: &mut App) {
    app.restart();
    let project = app.project.as_mut().unwrap();
    for file in project.attachment_ids() {
        let path = storage::layout::attachment_path(&app.root, file);
        if let Ok(stored) = std::fs::read(path) {
            let bytes = storage::layout::stored_attachment(&stored).unwrap();
            project.insert_attachment(file, bytes).unwrap();
        }
    }
}

/// Whether `app` has `file` in its project and on its disk, which agree.
fn has(app: &App, file: AttachmentId) -> bool {
    let project = app.project();
    assert!(project.attachment_ids().contains(&file));
    let here = project.attachment(file).is_some();
    assert_eq!(!project.missing_attachments().contains(&file), here);
    let path = storage::layout::attachment_path(&app.root, file);
    assert_eq!(path.exists(), here);
    here
}

/// Robin's project has a second branch, work somebody took back, a file and one that Robin's device
/// lost. Alex joins as a viewer. Then Robin removes Alex if `removes`, and later finds the file.
fn a_viewer_and_a_lost_file(test: &str, removes: bool) {
    let mut table = Table::new(test);
    let robin = &mut table.robin;
    let branch = BranchId::new();
    let project = robin.project.as_mut().unwrap();
    project.create_branch(branch, "Idea", &robin.reg).unwrap();
    robin.draw("/Lid");
    robin
        .project
        .as_mut()
        .unwrap()
        .switch_branch(BranchId::main());
    robin.draw("/Box");
    robin.draw("/Mistake");
    robin.project.as_mut().unwrap().undo();
    let mut changes = ChangeBuilder::from(robin.project());
    let bytes = b"a file Robin has";
    let present = changes.add_attachment(bytes.to_vec());
    storage::layout::store_attachment(&robin.root, present, bytes).unwrap();
    let project = robin.project.as_mut().unwrap();
    project.apply_changes(changes, &robin.reg).unwrap();
    let lost = AttachmentId::of(b"a file Robin lost");
    robin.name_file(lost);
    assert_eq!((has(robin, present), has(robin, lost)), (true, false));

    // All of it arrives, and what the host lacks too is marked missing.
    table.admit(Access::View, false).unwrap();
    table.until("the project", |table| table.guest.has_arrived());
    until_quiet(&mut table);
    let (robin, alex) = (&table.robin, &table.alex);
    assert_eq!(alex.project().access(), Access::View);
    let joined = log_of(alex.project());
    assert_eq!(joined, log_of(robin.project()));
    assert_eq!(joined, log_of(&on_disk(alex)));
    let branches = |app: &App| {
        let branches = app.project().branches(&app.reg).unwrap();
        let names = branches.into_iter().map(|branch| branch.name);
        names.collect::<Vec<_>>()
    };
    assert_eq!(branches(alex), branches(robin));
    assert_eq!(branches(alex).len(), 2);
    let mut idea = on_disk(alex);
    idea.switch_branch(branch);
    let documents = |project: &Project| {
        let view = project.create_view(&alex.reg).unwrap();
        view.documents().count()
    };
    assert_eq!((documents(&idea), alex.parts().len()), (2, 2));
    assert_eq!((has(alex, present), has(alex, lost)), (true, false));

    if removes {
        let id = table.host.participants()[0].id;
        let host = &mut table.host;
        table.robin.lend(|_, local| host.remove(id, local.unwrap()));
        table.until("the answer", |table| {
            matches!(table.guest.stage(), Stage::Over(Over::Removed))
        });
    }
    // The file is back when Robin's app starts the next time. Alex's starts again too.
    table.close_host();
    let robin = &mut table.robin;
    storage::layout::store_attachment(&robin.root, lost, b"a file Robin lost").unwrap();
    start_again(robin);
    robin.draw("/Later");
    table.host = table.robin.host_again();
    start_again(&mut table.alex);
    let me = table.alex.me.clone();
    let resumed = GuestSession::resume(&table.alex.folder, me, &table.alex.reg);
    table.guest = resumed.unwrap().unwrap();
    table.guest.connect();
    if removes {
        let robin = &mut table.robin;
        robin.until_found(&mut table.host);
        until_quiet(&mut table);
        assert!(matches!(table.guest.stage(), Stage::Over(Over::Removed)));
    } else {
        table.until("the file", |table| {
            table.alex.project().missing_attachments().is_empty()
        });
        table.until_alike();
    }
    let (robin, alex) = (&table.robin, &table.alex);
    assert_eq!((has(alex, present), has(alex, lost)), (true, !removes));
    let now = log_of(alex.project());
    assert_eq!(now, log_of(&on_disk(alex)));
    assert_eq!(now == joined, removes);
    assert_eq!(now == log_of(robin.project()), !removes);
}

#[test]
fn a_viewer_gets_every_branch_and_a_lost_file_once_it_is_back() {
    a_viewer_and_a_lost_file("viewer-stays", false);
}

#[test]
fn a_removed_viewer_keeps_what_arrived_and_gets_nothing_more() {
    a_viewer_and_a_lost_file("viewer-removed", true);
}
