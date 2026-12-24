//! A host and a guest that share a project.
#![cfg(not(target_arch = "wasm32"))]

mod common;

use common::{name, App, Table};
use connection::NotJoined;
use joining::{Code, Refusal};
use project::{Access, AdmitError, BranchId, ProjectSource};
use session::{GuestNews, GuestSession, HostNews, HostSession, NotLetIn, Over, Stage};
use std::time::Duration;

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
    let folder = table.robin.folder.clone();
    let started = HostSession::resume(&mut table.robin.device, &folder, name("Robin"));
    table.host = started.unwrap().unwrap();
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
fn the_last_changes_of_a_guest_are_in_when_the_session_ends() {
    let mut table = Table::joined("last-changes", Access::Edit);
    for part in 0..20 {
        table.alex.draw(&format!("/Lid {part}"));
    }
    table
        .guest_news
        .extend(table.alex.pump_guest(&mut table.guest));
    // Time for it to arrive, which the host does not look at before it ends the session.
    std::thread::sleep(Duration::from_millis(500));
    let host = &mut table.host;
    let news = table.robin.lend(|_, local| host.take_rest(local.unwrap()));
    assert!(news.iter().any(|one| matches!(one, HostNews::Received)));
    let host = &mut table.host;
    table.robin.lend(|_, local| host.end(local.unwrap()));
    assert_eq!(table.robin.parts().len(), 21);
    assert!(!table.host.runs());
    table.until("the end", |table| {
        matches!(table.guest.stage(), Stage::Over(Over::Ended))
    });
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
fn a_known_user_comes_in_again_only_as_the_same() {
    let mut table = Table::joined("again", Access::Edit);
    let before = table.host.participants()[0].id;
    // Alex lost the folder and joins with the code.
    let code = table.code();
    let mut other = App::new("again-other", "Alex", Some(&table.service));
    std::mem::swap(&mut table.alex, &mut other);
    let (me, reg) = (table.alex.me.clone(), &table.alex.reg);
    table.guest = GuestSession::join(&table.alex.device, code, me, reg);
    table.until("the request", |table| !table.host.requests().is_empty());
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
    let folder = table.robin.folder.clone();
    let device = common::device(Some(&table.service));
    table.robin.device = device;
    // The app of the host is gone for a while.
    let mut other = App::new("tries-other", "Robin", None);
    other.keep(project::Project::new());
    let project = other.project.as_ref().unwrap();
    let nobody = HostSession::start(&mut other.device, &other.folder, name("Robin"), project);
    table.host = nobody.unwrap();
    table.robin.restart();
    let end = std::time::Instant::now() + Duration::from_secs(20);
    while !is_away(&table) {
        assert!(std::time::Instant::now() < end, "{:?}", table.guest.stage());
        table.alex.pump_guest(&mut table.guest);
        std::thread::sleep(Duration::from_millis(5));
    }
    let resumed = HostSession::resume(&mut table.robin.device, &folder, name("Robin"));
    table.host = resumed.unwrap().unwrap();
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
