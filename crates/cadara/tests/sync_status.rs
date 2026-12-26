//! Where the changes of a project in a session stand, on its card and in the title box.
#![cfg(debug_driver)]

mod session_shells;

use cadara_lib::harness::ShellHarness;
use project::Access;
use session_shells::{documents, dumped, rename_project, until, Joining};

const ONE_WAITS: &str = "Saved on this device, 1 change waiting";

fn leave(joining: &mut Joining) {
    joining.shell.msg("disconnect");
    joining.until("the guest to leave", |_, _, host| {
        !host.participants()[0].is_connected
    });
}

fn is(shell: &ShellHarness, status: &str) -> bool {
    dumped(shell, &format!("status {status:?}")) == 1
}

#[test]
fn a_guest_reads_where_their_changes_stand() {
    let mut joining = Joining::joined("sync-status", "Shop", Access::Edit);
    joining.until("the exchange", |shell, _, _| is(shell, "Up to date"));
    assert_eq!(dumped(&joining.shell, "Connected to Robin"), 1);

    leave(&mut joining);
    assert!(
        is(&joining.shell, "Offline"),
        "{:?}",
        joining.shell.session_dump()
    );
    assert_eq!(dumped(&joining.shell, "Not connected to Robin"), 1);
    joining.shell.msg("newdoc");
    assert!(
        is(&joining.shell, ONE_WAITS),
        "{:?}",
        joining.shell.session_dump()
    );
    assert_eq!(dumped(&joining.shell, "Waiting: | Created Untitled"), 1);
    assert!(joining.shell.shows_text(ONE_WAITS));
    joining.shell.msg("home");
    joining.shell.msg("nav:0");
    assert!(joining.shell.shows_text(ONE_WAITS));

    joining.shell.msg("openproject:0");
    joining.shell.msg("reconnect");
    joining.until("the exchange", |shell, robin, _| {
        is(shell, "Up to date") && robin.parts().len() == 2
    });
}

#[test]
fn changes_wait_across_a_restart() {
    let mut joining = Joining::joined("sync-status-restart", "Shop", Access::Edit);
    joining.until("the exchange", |shell, _, _| is(shell, "Up to date"));
    leave(&mut joining);
    joining.shell.msg("newdoc");
    joining.shell.msg("save");
    // Nobody answers after it.
    let host = joining.host;
    drop(host);
    let mut shell = joining.shell;
    shell.restart();
    shell.msg("openproject:0");
    until(
        &mut shell,
        "the status",
        || {},
        |shell| is(shell, ONE_WAITS),
    );
    shell.msg("opendoc:0");
    assert_eq!(documents(&shell), 2);
}

#[test]
fn what_only_the_user_sees_does_not_wait() {
    let mut joining = Joining::joined("sync-status-view", "Shop", Access::View);
    joining.until("the exchange", |shell, _, _| is(shell, "Up to date"));
    leave(&mut joining);
    joining.shell.msg("opendoc:0");
    joining.shell.msg("home");
    joining.shell.msg("save");
    assert!(
        is(&joining.shell, "Offline"),
        "{:?}",
        joining.shell.session_dump()
    );
}

#[test]
fn a_host_is_up_to_date_and_a_project_without_a_session_has_no_status() {
    let service = session_shells::common::Here::start();
    let mut shell = session_shells::shell(&service);
    shell.msg("newproject:Personal");
    rename_project(&mut shell, "Shop");
    assert_eq!(dumped(&shell, "status"), 0);
    shell.msg("invite:Robin");
    until(
        &mut shell,
        "the session",
        || {},
        |shell| is(shell, "Up to date"),
    );
    assert_eq!(dumped(&shell, "Nobody is connected"), 1);
    shell.msg("endsession");
    until(
        &mut shell,
        "its end",
        || {},
        |shell| dumped(shell, "status") == 0,
    );
}
