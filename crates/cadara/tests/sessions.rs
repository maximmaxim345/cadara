//! The app in a live session with another device, as its host and as a guest.
#![cfg(debug_driver)]

#[path = "../../session/tests/common/mod.rs"]
mod common;

use cadara_lib::harness::ShellHarness;
use common::{App, Here, QUIET};
use project::{Access, BranchId, ProjectSource};
use session::{Code, GuestSession, HostSession, NotJoined, Over, Refusal, Stage};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A shell on its Projects page, which reaches the service.
fn shell(service: &Here) -> ShellHarness {
    // A folder with something in it gets no example project.
    let projects = Path::new(env!("CARGO_TARGET_TMPDIR")).join("no-example");
    std::fs::create_dir_all(&projects).unwrap();
    std::fs::write(projects.join("notes.txt"), "").unwrap();
    let mut shell = ShellHarness::with_projects(&projects);
    use_service(&mut shell, service);
    shell
}

fn use_service(shell: &mut ShellHarness, service: &Here) {
    shell.msg(&format!("signaling:{}", service.address().as_str()));
}

/// The lines of the session `dump` that hold `text`.
fn dumped(shell: &ShellHarness, text: &str) -> usize {
    let lines = shell.session_dump();
    lines.iter().filter(|line| line.contains(text)).count()
}

/// Whether the session the shown project hosts can be found.
fn is_reached(shell: &ShellHarness) -> bool {
    dumped(shell, "service Internet Reached") == 1
}

fn rename_project(shell: &mut ShellHarness, name: &str) {
    shell.msg("renameproject:0");
    shell.msg(&format!("draft:{name}"));
    shell.msg("submitdraft");
}

/// Runs the shell and `other` until `done`.
fn until(
    shell: &mut ShellHarness,
    what: &str,
    mut other: impl FnMut(),
    mut done: impl FnMut(&ShellHarness) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        shell.poll();
        other();
        if done(shell) {
            return;
        }
        assert!(
            Instant::now() < end,
            "waited in vain: {what}, {:?}, {:?}",
            shell.session_dump(),
            shell.file_banner()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The shell hosts the project Workshop with one part, and Alex asked to be let in.
struct Hosted {
    service: Here,
    shell: ShellHarness,
    alex: App,
    guest: GuestSession,
}

impl Hosted {
    fn new(test: &str) -> Self {
        let service = Here::start();
        let shell = Self::workshop(&service);
        Self::invite(test, service, shell)
    }

    /// A shell that shows the project Workshop with one part.
    fn workshop(service: &Here) -> ShellHarness {
        let mut shell = shell(service);
        shell.msg("newproject:Personal");
        rename_project(&mut shell, "Workshop");
        shell.msg("newdoc");
        shell
    }

    /// One where another window was there before the session, and showed the project if `opened`.
    /// Alex may edit.
    fn beside_a_window(test: &str, opened: bool) -> (Self, ShellHarness) {
        let service = Here::start();
        let mut shell = Self::workshop(&service);
        shell.msg("save");
        let mut second = shell.another_window();
        use_service(&mut second, &service);
        if opened {
            second.msg("openproject:0");
            second.msg("opendoc:0");
            second.poll();
        }
        let mut hosted = Self::invite(test, service, shell);
        hosted.shell.msg("admit:0:shared");
        hosted.until("the project", |_, _, guest| guest.has_arrived());
        (hosted, second)
    }

    /// Robin draws a part, Alex a lid on what is there then, and the first window closes. Gives
    /// that one, which has to stay as long as its folder is needed.
    fn closes_for(&mut self, second: ShellHarness) -> ShellHarness {
        self.shell.msg("newdoc");
        self.until("the part", |_, alex, _| alex.parts().len() == 2);
        self.alex.draw("/Lid");
        self.until("the lid", |shell, alex, guest| {
            documents(shell) == 3 && is_all_stored(alex, guest)
        });
        self.shell.quit();
        std::mem::replace(&mut self.shell, second)
    }

    /// Alex comes back, and what they draw is stored with nothing refused.
    fn goes_on(&mut self, parts: usize) {
        self.until("the guest", |shell, _, _| {
            dumped(shell, "connected=true") == 1
        });
        self.alex.draw("/Knob");
        self.until("the knob", |shell, alex, guest| {
            documents(shell) == parts && is_all_stored(alex, guest)
        });
        let (peer, link) = self.guest.peer();
        let refused = link.and_then(|link| peer.refused_by(link));
        assert_eq!(refused.map_or(0, sync::Keys::count), 0);
    }

    fn invite(test: &str, service: Here, mut shell: ShellHarness) -> Self {
        shell.msg("invite:Robin");
        until(&mut shell, "the service", || (), is_reached);
        let code = Code::parse(&shell.session_code().unwrap()).unwrap();
        let alex = App::new(test, "Alex", Some(&service));
        let guest = GuestSession::join(&alex.device, code, alex.me.clone(), &alex.reg);
        let mut hosted = Self {
            service,
            shell,
            alex,
            guest,
        };
        hosted.until("the request", |shell, _, guest| {
            dumped(shell, "request 0 Alex") == 1 && matches!(guest.stage(), Stage::Waiting { .. })
        });
        hosted
    }

    /// One where Alex was let in with `role` and has the project.
    fn joined(test: &str, role: &str) -> Self {
        let mut hosted = Self::new(test);
        hosted.shell.msg(&format!("admit:0:{role}"));
        hosted.until("the project", |_, _, guest| guest.has_arrived());
        hosted
    }

    fn until(&mut self, what: &str, done: impl Fn(&ShellHarness, &App, &GuestSession) -> bool) {
        let (alex, guest) = (&mut self.alex, &mut self.guest);
        let both = std::cell::RefCell::new((alex, guest));
        until(
            &mut self.shell,
            what,
            || {
                let (alex, guest) = &mut *both.borrow_mut();
                alex.pump_guest(guest);
            },
            |shell| {
                let (alex, guest) = &*both.borrow();
                done(shell, alex, guest)
            },
        );
    }
}

/// How many documents the project on screen holds.
fn documents(shell: &ShellHarness) -> usize {
    shell
        .project_view()
        .map_or(0, |view| view.documents().count())
}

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
    assert_eq!(dumped(&both.shell, "hosting runs=false code=false"), 1);
    // Who still has the code hears that it is no longer valid, also from an app started later.
    both.shell.restart();
    use_service(&mut both.shell, &both.service);
    both.shell.msg("openproject:0");
    until(&mut both.shell, "the service", || (), is_reached);
    let code = Code::parse(&code.unwrap()).unwrap();
    let (me, reg) = (both.alex.me.clone(), &both.alex.reg);
    both.guest = GuestSession::join(&both.alex.device, code, me, reg);
    both.until("the end", |_, _, guest| {
        matches!(
            guest.stage(),
            Stage::NotJoined(NotJoined::Refused(Refusal::Ended))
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
        assert_eq!(both.guest.waited(), Some(&[][..]), "{end}");
    }
}

/// Whether the host said that it stored all of the project of `alex`.
fn is_all_stored(alex: &App, guest: &GuestSession) -> bool {
    let (peer, link) = guest.peer();
    link.is_some_and(|link| peer.waiting(link, alex.project()).is_empty())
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
    both.shell.msg("endsession");
    let root = both.shell.projects_dir().to_path_buf();
    let copy = root.join("A copy");
    std::fs::create_dir_all(&copy).unwrap();
    for file in ["project.log", "host.state"] {
        std::fs::copy(root.join("Workshop").join(file), copy.join(file)).unwrap();
    }
    both.shell.quit();
    both.shell.restart();
    use_service(&mut both.shell, &both.service);
    let before = std::fs::read(copy.join("host.state")).unwrap();
    for project in 0..2 {
        both.shell.msg("home");
        both.shell.msg(&format!("openproject:{project}"));
        both.shell.msg("opendoc:0");
        // The original knows of its ended session, which the copy only has the file of.
        if both.shell.session_dump().is_empty() {
            both.shell.msg("invite:Robin");
            assert_eq!(both.shell.file_banner(), None);
            assert_eq!(dumped(&both.shell, "hosting runs=true"), 1);
        }
    }
    assert_ne!(std::fs::read(copy.join("host.state")).unwrap(), before);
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
    let hosted = both.shell.projects_dir().join("Workshop/host.state");
    assert_eq!(states, [hosted]);
}

/// Robin hosts a project called `title`, and the shell asks to be let in.
struct Joining {
    service: Here,
    robin: App,
    host: HostSession,
    shell: ShellHarness,
}

impl Joining {
    fn new(test: &str) -> Self {
        let service = Here::start();
        let mut robin = App::new(test, "Robin", Some(&service));
        robin.keep(project::Project::new());
        robin.draw("/Plate");
        let folder = robin.folder.clone();
        let project = robin.project.as_ref().unwrap();
        let mut host =
            HostSession::start(&mut robin.device, &folder, robin.me.clone(), project).unwrap();
        let mut shell = shell(&service);
        robin.until_found(&mut host);
        let code = host.code().unwrap().text().replace(' ', "_");
        shell.msg(&format!("join:{code}:Alex_B"));
        let mut joining = Self {
            service,
            robin,
            host,
            shell,
        };
        joining.until("the request", |shell, _, host| {
            !host.requests().is_empty() && dumped(shell, "stage=waiting") == 1
        });
        joining
    }

    fn joined(test: &str, title: &str, access: Access) -> Self {
        let mut joining = Self::new(test);
        joining.admit(title, access);
        joining.until("the project", |shell, _, _| {
            dumped(shell, "arrived=true") == 1
        });
        joining
    }

    fn admit(&mut self, title: &str, access: Access) {
        let host = &mut self.host;
        let caller = host.requests()[0].caller;
        let admitted = self
            .robin
            .lend(|_, local| host.admit(caller, access, false, title, local.unwrap()));
        admitted.unwrap();
    }

    fn until(&mut self, what: &str, done: impl Fn(&ShellHarness, &App, &HostSession) -> bool) {
        let both = std::cell::RefCell::new((&mut self.robin, &mut self.host));
        until(
            &mut self.shell,
            what,
            || {
                let (robin, host) = &mut *both.borrow_mut();
                robin.pump_host(host);
            },
            |shell| {
                let (robin, host) = &*both.borrow();
                done(shell, robin, host)
            },
        );
    }

    fn folder(&self, name: &str) -> PathBuf {
        self.shell.projects_dir().join(name)
    }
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
    let code = both.host.code().unwrap().text().replace(' ', "_");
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
    both.shell.msg("newdoc");
    assert_eq!(both.shell.file_banner(), None);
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
    let history = "Viewing history. Back to present to edit.";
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

    both.host.replace_code();
    let code = both.host.code().unwrap().text().replace(' ', "_");
    let host = &mut both.host;
    both.robin.until_found(host);
    both.shell.msg(&format!("join:{code}:Alex"));
    both.until("the request", |_, _, host| !host.requests().is_empty());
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
        code.replace(' ', ""),
        "relay-password".to_owned(),
        state["admission"].as_str().unwrap().to_owned(),
    ];
    let mut values = vec![&state["session"]];
    while let Some(value) = values.pop() {
        match value {
            serde_json::Value::String(text) if text.len() > 3 => secrets.push(text.clone()),
            serde_json::Value::Array(items) => values.extend(items),
            serde_json::Value::Object(fields) => values.extend(fields.values()),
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
