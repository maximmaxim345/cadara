//! The app in a live session with a device next to it, as its host and as a guest.
#![allow(dead_code)]

#[path = "../../../session/tests/common/mod.rs"]
pub mod common;

use cadara_lib::harness::ShellHarness;
use common::{App, Here, UNDER_LOAD};
use modeling_module::persistent_data::Step;
use modeling_module::session_data::{Draft, DraftOrigin};
use modeling_module::shared_data::OthersDraft;
use modeling_module::ModelingModule;
use project::{Access, ChangeBuilder, DataId, LogKey, ProjectView};
use serde_json::{json, Value};
use session::{Code, GuestSession, HostSession, Stage};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A shell on its Projects page, which reaches the service.
pub fn shell(service: &Here) -> ShellHarness {
    let mut shell = empty_shell();
    use_service(&mut shell, service);
    shell
}

fn empty_shell() -> ShellHarness {
    // Each shell copies the same fixture. Writing it here would race with parallel copies.
    let projects = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/no-example");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell
}

pub fn use_service(shell: &mut ShellHarness, service: &Here) {
    shell.msg(&format!("signaling:{}", service.address().as_str()));
}

/// The lines of the session `dump` that hold `text`.
pub fn dumped(shell: &ShellHarness, text: &str) -> usize {
    let lines = shell.session_dump();
    lines.iter().filter(|line| line.contains(text)).count()
}

/// Whether the session the shown project hosts can be found.
pub fn is_reached(shell: &ShellHarness) -> bool {
    dumped(shell, "service Internet Reached") == 1
}

pub fn rename_project(shell: &mut ShellHarness, name: &str) {
    shell.msg("renameproject:0");
    shell.msg(&format!("draft:{name}"));
    shell.msg("submitdraft");
}

/// Runs the shell and `other`, which gives what to print when it fails, until `done`.
pub fn until<S: std::fmt::Debug>(
    shell: &mut ShellHarness,
    what: &str,
    mut other: impl FnMut() -> S,
    mut done: impl FnMut(&ShellHarness) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        shell.poll();
        let state = other();
        if done(shell) {
            return;
        }
        assert!(
            Instant::now() < end,
            "waited in vain: {what}, {state:?}, {:?}, {:?}",
            shell.session_dump(),
            shell.file_banner()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The shell hosts the project Workshop with one part, and Alex asked to be let in.
pub struct Hosted {
    pub service: Here,
    pub shell: ShellHarness,
    pub alex: App,
    pub guest: GuestSession,
}

impl Hosted {
    pub fn new(test: &str) -> Self {
        let service = Here::start();
        let shell = Self::workshop(&service);
        Self::invite(test, service, shell)
    }

    /// A shell that shows the project Workshop with one part.
    pub fn workshop(service: &Here) -> ShellHarness {
        let mut shell = shell(service);
        shell.msg("newproject:Personal");
        rename_project(&mut shell, "Workshop");
        shell.msg("newdoc");
        shell
    }

    /// One where another window was there before the session, and showed the project if `opened`.
    /// Alex may edit.
    pub fn beside_a_window(test: &str, opened: bool) -> (Self, ShellHarness) {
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
    pub fn closes_for(&mut self, second: ShellHarness) -> ShellHarness {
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
    pub fn goes_on(&mut self, parts: usize) {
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

    pub fn invite(test: &str, service: Here, mut shell: ShellHarness) -> Self {
        shell.msg("invite:Robin");
        until(&mut shell, "the service", || (), is_reached);
        let code = Code::parse(&shell.session_code().unwrap()).unwrap();
        let mut alex = App::new(test, "Alex", Some(&service));
        let guest = alex.join(code);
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
    pub fn joined(test: &str, role: &str) -> Self {
        let mut hosted = Self::new(test);
        hosted.shell.msg(&format!("admit:0:{role}"));
        hosted.until("the project", |_, _, guest| guest.has_arrived());
        hosted
    }

    /// Waits until the shell has everything Alex wrote.
    pub fn arrived(&mut self) {
        self.until("the work of Alex", |_, alex, guest| {
            is_all_stored(alex, guest)
        });
    }

    /// Alex commits what `plan` makes of the view in the undo history of `scope`.
    pub fn alex_writes(
        &mut self,
        scope: DataId,
        plan: impl FnOnce(&ProjectView, &mut ChangeBuilder),
    ) {
        let project = self.alex.project.as_mut().unwrap();
        let view = project.create_view(&self.alex.reg).unwrap();
        let mut changes = ChangeBuilder::from(&view);
        plan(&view, &mut changes);
        project
            .apply_changes_in(changes, scope, &self.alex.reg)
            .unwrap();
        self.alex.save();
        self.arrived();
    }

    /// Alex opens a draft of a coil in `part`, which a tab of the shell shows.
    pub fn alex_drafts_a_coil(&mut self, part: DataId) {
        let value = draft_value(&self.alex, part, &coil(), None);
        let peer = self.guest.peer_mut();
        peer.set_unsaved(part.uuid(), &value).unwrap();
        self.until("the draft", |shell, _, _| {
            dumped(shell, "draft 0 Alex") == 1
        });
    }

    pub fn until(&mut self, what: &str, done: impl Fn(&ShellHarness, &App, &GuestSession) -> bool) {
        let (alex, guest) = (&mut self.alex, &mut self.guest);
        let both = std::cell::RefCell::new((alex, guest));
        until(
            &mut self.shell,
            what,
            || {
                let (alex, guest) = &mut *both.borrow_mut();
                alex.pump_guest(guest);
                format!("{:?}", guest.stage())
            },
            |shell| {
                let (alex, guest) = &*both.borrow();
                done(shell, alex, guest)
            },
        );
    }
}

/// How many documents the project on screen holds.
pub fn documents(shell: &ShellHarness) -> usize {
    shell
        .project_view()
        .map_or(0, |view| view.documents().count())
}

/// Whether the host said that it stored all of the project of `alex`.
pub fn is_all_stored(alex: &App, guest: &GuestSession) -> bool {
    let (peer, link) = guest.peer();
    link.is_some_and(|link| peer.waiting(link, alex.project()).is_empty())
}

/// Opens the dialog of a coil in the shell.
pub fn open_coil(shell: &mut ShellHarness) {
    shell.workspace_msg("add:coil");
    shell.workspace_msg("axis:z");
}

/// The coil the dialog of the shell makes, as a new step of its own.
pub fn coil() -> Step {
    let mut shell = ShellHarness::new();
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    open_coil(&mut shell);
    let view = shell.project_view().unwrap();
    let part = view.documents().next().unwrap().primary();
    let part = view.open_data_by_id::<ModelingModule>(part).unwrap();
    part.session_data.draft.clone().unwrap().item
}

/// What an app sends of a new step of `part`.
pub fn draft_value(app: &App, part: DataId, step: &Step, accepted: Option<LogKey>) -> Value {
    let draft = Draft {
        item: step.clone(),
        origin: DraftOrigin::New(None),
        preview: true,
        history: vec![],
        redo: vec![],
    };
    let view = app.project().create_view(&app.reg).unwrap();
    let mut value = json!({
        "by": "Alex",
        "branch": app.project().current_branch(),
        "module": view.module_of(part),
        "draft": OthersDraft::from(&draft),
    });
    if let Some(key) = accepted {
        value["accepted"] = json!(key);
    }
    value
}

/// Robin hosts a project called `title`, and the shell asks to be let in.
pub struct Joining<S = Here> {
    pub service: S,
    pub robin: App,
    pub host: HostSession,
    pub shell: ShellHarness,
}

fn hosting(test: &str, service: Option<&Here>) -> (App, HostSession) {
    let mut robin = App::new(test, "Robin", service);
    robin.device.settings.local_network = service.is_none();
    robin.keep(project::Project::new());
    robin.draw("/Plate");
    let project = robin.project.as_ref().unwrap();
    let mut host =
        HostSession::start(&mut robin.device, &robin.folder, robin.me.clone(), project).unwrap();
    robin.until_found(&mut host);
    (robin, host)
}

impl Joining<()> {
    /// Neither side has an internet service and the guest has yet to ask.
    pub fn nearby(test: &str) -> Self {
        let (robin, host) = hosting(test, None);
        let mut shell = empty_shell();
        shell.msg("signaling:");
        shell.msg("localnetwork:on");
        Self {
            service: (),
            robin,
            host,
            shell,
        }
    }
}

impl Joining {
    pub fn new(test: &str) -> Self {
        let service = Here::start();
        let (robin, host) = hosting(test, Some(&service));
        let shell = shell(&service);
        let code = host.code().unwrap().text();
        let mut joining = Self {
            service,
            robin,
            host,
            shell,
        };
        joining.ask(&format!("join:{code}:Alex_B"));
        joining
    }

    /// Sends the message `join` until the host has the request, again whenever it fails
    /// [`UNDER_LOAD`]. The service may not know a new code yet when it is used.
    pub fn ask(&mut self, join: &str) {
        let failed = |shell: &ShellHarness| {
            let is = |why| dumped(shell, &format!("stage=NotJoined({why:?})")) == 1;
            UNDER_LOAD.into_iter().any(is)
        };
        loop {
            self.shell.msg(join);
            self.until("the request", |shell, _, host| {
                let asks = host.requests().len() == 1 && dumped(shell, "stage=waiting") == 1;
                asks || failed(shell)
            });
            if !failed(&self.shell) {
                return;
            }
            self.shell.close_banner();
        }
    }

    pub fn joined(test: &str, title: &str, access: Access) -> Self {
        let mut joining = Self::new(test);
        joining.admit(title, access);
        joining.until("the project", |shell, _, _| {
            dumped(shell, "arrived=true") == 1
        });
        joining
    }
}

impl<S> Joining<S> {
    pub fn admit(&mut self, title: &str, access: Access) {
        let host = &mut self.host;
        let caller = host.requests()[0].caller;
        let admitted = self
            .robin
            .lend(|_, local| host.admit(caller, access, false, title, local.unwrap()));
        admitted.unwrap();
    }

    pub fn until(&mut self, what: &str, done: impl Fn(&ShellHarness, &App, &HostSession) -> bool) {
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

    pub fn folder(&self, name: &str) -> PathBuf {
        self.shell.projects_dir().join(name)
    }
}
