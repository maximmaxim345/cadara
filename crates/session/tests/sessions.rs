//! A host and a guest that share a project.
#![cfg(not(target_arch = "wasm32"))]

mod common;

use common::{person, App, Table, UNDER_LOAD};
use connection::NotJoined;
use joining::{Code, Refusal};
use project::{Access, AdmitError, BranchId, ProjectSource};
use session::{
    GuestNews, GuestSession, HostNews, HostSession, NotLetIn, NotStarted, Over, Relay, Stage,
    Waited,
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

#[test]
fn retrying_an_end_on_release_yields_to_another_window() {
    for another in [false, true] {
        let mut table = failed_end("release-end");
        // A second host may already hold the session without having written anything yet.
        let mut second = table.robin.another_window(None);
        let other = another.then(|| second.host_again());
        assert!(!other.as_ref().is_some_and(HostSession::is_elsewhere));
        table.host.release();
        drop(other);
        let resumed = second.host_again();
        assert!(!resumed.is_elsewhere());
        assert_eq!(resumed.runs(), another);
    }
}

#[test]
fn the_last_pump_after_a_failed_end_yields_to_another_window() {
    let mut table = failed_end("pump-end");
    let mut second = table.robin.another_window(None);
    let other = second.host_again();
    assert!(!other.is_elsewhere());
    // The clock can reach the next second before the usual check for another window.
    table.robin.pump_host(&mut table.host);
    assert!(table.host.is_elsewhere());
    table.host.release();
    drop(other);
    assert!(second.host_again().runs());
}

#[test]
fn the_store_left_after_release_yields_to_a_new_host() {
    let mut table = failed_end("released-end");
    table.host.release();
    assert!(table.host.not_stored().is_none());
    let mut second = table.robin.another_window(None);
    let mut other = second.host_again();
    assert!(!other.runs());
    other.replace_code();
    assert!(!other.is_elsewhere());
    // The original pump still has a store queued. It must leave the new host able to write.
    table.host.pump(None).unwrap();
    assert!(table.host.is_elsewhere());
    second.pump_host(&mut other);
    assert!(other.not_stored().is_none());
    assert!(!other.is_elsewhere());
    drop(other);
    assert!(second.host_again().runs());
}

#[test]
fn retrying_on_release_keeps_what_another_host_stored() {
    let mut table = failed_end("release-stale");
    let path = storage::layout::host_state_path(&table.robin.folder);
    let before = std::fs::read(&path).unwrap();
    let mut second = table.robin.another_window(None);
    let mut other = second.host_again();
    assert!(!other.is_elsewhere());
    other.replace_code();
    second.pump_host(&mut other);
    drop(other);
    let bytes = std::fs::read(&path).unwrap();
    assert!(bytes != before);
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
    // A new code lets it run again, but not those from before come back.
    table.host.replace_code();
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
    let mut second = robin.host_again();
    assert!(!second.is_elsewhere());
    second.replace_code();
    assert!(second.runs() && !second.is_elsewhere());
    // The first one answers nobody any more, and does not run it as well.
    std::thread::sleep(Duration::from_millis(1100));
    table.pump();
    assert!(table.host.is_elsewhere() && table.host.waits());
    table.host.replace_code();
    assert!(!table.host.runs());
}

#[test]
fn who_was_away_hears_later_that_the_session_ended() {
    let mut table = Table::joined("ended-away", Access::Edit);
    table.guest.disconnect();
    table.until("the guest to leave", |table| {
        !table.host.participants()[0].is_connected
    });
    let host = &mut table.host;
    table.robin.lend(|_, local| host.end(local.unwrap()));
    table.guest.connect();
    table.until("the end", |table| {
        matches!(table.guest.stage(), Stage::Over(Over::Ended))
    });
    assert_eq!(table.alex.parts().len(), 1);
}

#[test]
fn what_was_drawn_offline_is_named_once_the_session_is_over() {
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
    table.until("the end", |table| {
        matches!(table.guest.stage(), Stage::Over(Over::Ended))
    });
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
    while relay.recv(&mut [0; 2000]).is_err() {
        assert!(Instant::now() < end, "nobody asked the relay");
        table.pump();
        kim.pump_guest(&mut asks);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(matches!(table.guest.stage(), Stage::In));
}
