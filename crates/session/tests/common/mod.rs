//! Devices that hold sessions with each other, all within this one.
#![cfg(not(target_arch = "wasm32"))]
#![allow(dead_code)]

use connection::{Network, ServiceAddress};
use joining::{Caller, Code, Name, Person};
use modeling_module::ModelingModule;
use project::{
    Access, AttachmentId, Change, ChangeBuilder, ModuleRegistry, Project, ProjectSource, UserId,
};
use session::{
    Device, DeviceFiles, GuestNews, GuestSession, HostNews, HostSession, NotJoined, Refusal,
    ServiceState, Settings, Stage,
};
use signaling::{Limits, Options, Service};
use std::collections::BTreeSet;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use storage::files::Autosave;
use sync::Local;
use uuid::Uuid;

/// Longer than anything in a test takes, also on a busy machine.
const PATIENCE: Duration = Duration::from_secs(40);

/// How many pumps in a row bring nothing once two devices have nothing more to say.
pub const QUIET: u32 = 40;

/// Why a join fails when the machine is so busy that a deadline passes, or that the guest asks
/// before the service knows the session. Joining again helps, as it does for a user.
pub const UNDER_LOAD: [NotJoined; 6] = [
    NotJoined::NoService,
    NotJoined::NoWay { nearby: false },
    NotJoined::NoWay { nearby: true },
    NotJoined::Refused(Refusal::Absent),
    NotJoined::Refused(Refusal::Lost),
    NotJoined::Refused(Refusal::Broken),
];

/// A signaling service on a free port of this device, until it is dropped.
pub struct Here {
    pub at: SocketAddr,
    _runtime: tokio::runtime::Runtime,
}

impl Here {
    pub fn start() -> Self {
        Self::on((Ipv4Addr::LOCALHOST, 0).into())
    }

    pub fn on(listen: SocketAddr) -> Self {
        let mut runtime = tokio::runtime::Builder::new_multi_thread();
        let runtime = runtime.worker_threads(1).enable_all().build().unwrap();
        let options = Options {
            listen,
            stun: None,
            behind_proxy: false,
            refuse_pages: false,
            limits: Limits::default(),
        };
        let service = runtime.block_on(Service::bind(options)).unwrap();
        let at = service.address().unwrap();
        runtime.spawn(service.run());
        Self {
            at,
            _runtime: runtime,
        }
    }

    pub fn address(&self) -> ServiceAddress {
        ServiceAddress::parse(&format!("ws://{}", self.at)).unwrap()
    }
}

pub fn name(text: &str) -> Name {
    Name::try_from(text.to_owned()).unwrap()
}

/// The user called `text` on every device.
pub fn person(text: &str) -> Person {
    Person {
        user: Uuid::from_u128(u128::from(text.as_bytes()[0])),
        name: name(text),
    }
}

/// The app of one user, with the folder of one project.
pub struct App {
    pub me: Person,
    pub root: PathBuf,
    pub folder: PathBuf,
    pub device: Device,
    pub reg: ModuleRegistry,
    pub project: Option<Project>,
    saved: Option<Autosave>,
    /// Whether [`App::save`] writes.
    pub disk_works: bool,
    /// What [`Self::join`] joined with last.
    joins: Option<Code>,
    /// The copy from an earlier session, which goes on once the host is known.
    copy: Option<Project>,
}

impl App {
    /// `test` is a name no other test has.
    pub fn new(test: &str, who: &str, service: Option<&Here>) -> Self {
        let scratch = Path::new(env!("CARGO_TARGET_TMPDIR"));
        // Saving stores added files in the projects folder of the process, which is the user's own
        // unless named, as a shell beside this one did.
        if std::env::var_os("CADARA_PROJECTS_DIR").is_none() {
            std::env::set_var("CADARA_PROJECTS_DIR", scratch.join("session-projects"));
        }
        let root = scratch.join(format!("{test}-{who}"));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("Personal").join("Workshop");
        std::fs::create_dir_all(&folder).unwrap();
        Self {
            me: person(who),
            device: device(&root, service),
            root,
            folder,
            reg: modules::registry(),
            project: None,
            saved: None,
            disk_works: true,
            joins: None,
            copy: None,
        }
    }

    pub const fn user(&self) -> UserId {
        UserId::from_uuid(self.me.user)
    }

    pub fn project(&self) -> &Project {
        self.project.as_ref().unwrap()
    }

    /// Has `project` as the one of the folder.
    pub fn keep(&mut self, mut project: Project) {
        project.set_user(self.user(), None);
        storage::files::create_project_folder(&self.folder, &project, &self.reg).unwrap();
        self.saved = Some(Autosave::new(self.folder.clone(), &project, |_, _| {
            Ok(vec![])
        }));
        self.project = Some(project);
    }

    pub fn save(&mut self) {
        let (Some(project), Some(saved)) = (&self.project, &mut self.saved) else {
            return;
        };
        if self.disk_works {
            let view = Arc::new(project.create_view(&self.reg).unwrap());
            saved.flush(project, &view, &self.reg).unwrap();
        }
    }

    /// Makes a part called `path`.
    pub fn draw(&mut self, path: &str) {
        let project = self.project.as_mut().unwrap();
        let view = project.create_view(&self.reg).unwrap();
        let mut changes = ChangeBuilder::from(&view);
        let path = path.to_owned().try_into().unwrap();
        let _ = view.create_document::<ModelingModule>(&mut changes, path);
        project.apply_changes(changes, &self.reg).unwrap();
        self.save();
    }

    /// Names a file in the project that this app does not have.
    pub fn name_file(&mut self, file: AttachmentId) {
        let project = self.project.as_mut().unwrap();
        let view = project.create_view(&self.reg).unwrap();
        let mut changes = ChangeBuilder::from(&view);
        changes.push(Change::AddAttachment(file));
        project.apply_changes(changes, &self.reg).unwrap();
        self.save();
    }

    /// Another project of this user, which holds a file of `bytes`.
    pub fn other_project(&self, bytes: &[u8]) -> AttachmentId {
        let file = AttachmentId::of(bytes);
        storage::layout::store_attachment(&self.root, file, bytes).unwrap();
        let mut other = Project::new();
        other.set_user(self.user(), None);
        let mut changes = ChangeBuilder::from(&other);
        changes.add_attachment(bytes.to_vec());
        other.apply_changes(changes, &self.reg).unwrap();
        let folder = self.root.join("Another project");
        storage::files::create_project_folder(&folder, &other, &self.reg).unwrap();
        file
    }

    /// Names `file` in an entry that says `user` added it.
    pub fn name_file_as(&mut self, user: UserId, file: AttachmentId) {
        let project = self.project.as_mut().unwrap();
        let mut forged = project.fork_replica(user);
        let mut changes = ChangeBuilder::from(&forged);
        changes.push(Change::AddAttachment(file));
        forged.apply_changes(changes, &self.reg).unwrap();
        project.receive(&forged.missing_in(project), &self.reg);
        self.save();
    }

    /// The parts of the project.
    pub fn parts(&self) -> BTreeSet<String> {
        let Some(project) = &self.project else {
            return BTreeSet::new();
        };
        let view = project.create_view(&self.reg).unwrap();
        let documents = view.documents();
        documents
            .map(|document| format!("{:?}", document.path()))
            .collect()
    }

    /// Lends the project to `call`, then stores what it changed.
    pub fn lend<T>(&mut self, call: impl FnOnce(&mut Device, Option<&mut Local>) -> T) -> T {
        let loading = BTreeSet::new();
        let mut files = DeviceFiles::new(&self.root, &loading);
        let mut local = match (&mut self.project, &mut self.saved) {
            (Some(project), Some(saved)) => Some(Local {
                stored: saved.stored(project),
                project,
                reg: &self.reg,
                files: &mut files,
            }),
            _ => None,
        };
        let result = call(&mut self.device, local.as_mut());
        self.save();
        result
    }

    pub fn pump_host(&mut self, session: &mut HostSession) -> Vec<HostNews> {
        self.lend(|_, local| session.pump(local)).unwrap()
    }

    /// Pumps the host until the service knows its session, so a guest finds it.
    pub fn until_found(&mut self, session: &mut HostSession) {
        let end = Instant::now() + PATIENCE;
        while !session
            .services()
            .any(|(_, state)| state == ServiceState::Reached)
        {
            assert!(Instant::now() < end, "the service never answered");
            self.pump_host(session);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Joins with `code`. [`Self::pump_guest`] joins again when it fails [`UNDER_LOAD`].
    pub fn join(&mut self, code: Code) -> GuestSession {
        self.joins = Some(code.clone());
        GuestSession::join(&self.device, code, self.me.clone(), &self.reg)
    }

    /// Closes the project until the host of the next session shares it.
    pub fn close_copy(&mut self) {
        self.copy = self.project.take();
    }

    /// Pumps the guest, which takes the project once it comes, as the app does.
    pub fn pump_guest(&mut self, session: &mut GuestSession) -> Vec<GuestNews> {
        let failed = matches!(session.stage(), Stage::NotJoined(why) if UNDER_LOAD.contains(why));
        if let Some(code) = self.joins.clone().filter(|_| failed) {
            *session = self.join(code);
        }
        let news = self.lend(|device, local| session.pump(device, local));
        for one in &news {
            if let GuestNews::Shared { project, root } = one {
                if let Some(copy) = self.copy.take() {
                    assert!(session.has_copy_in(&self.folder, copy.uuid()));
                    self.project = Some(copy);
                } else {
                    self.keep(Project::for_guest(*project, *root, self.user()));
                }
                session.keep_in(self.folder.clone());
            }
        }
        news
    }

    /// The session the project of the folder hosts, as another window finds it.
    pub fn host_again(&mut self) -> HostSession {
        let resumed = HostSession::resume(&mut self.device, &self.folder, self.me.clone(), None);
        resumed.unwrap().unwrap()
    }

    /// Reopens a project saved before passes recorded removal.
    pub fn host_with_old_pass(&mut self) -> HostSession {
        let path = storage::layout::host_state_path(&self.folder);
        let mut file: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        file["session"]["known"][0]
            .as_object_mut()
            .unwrap()
            .remove("removed")
            .unwrap();
        std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
        self.restart();
        self.host_again()
    }

    /// Another window on the same folder, which has not opened the project yet.
    pub fn another_window(&self, service: Option<&Here>) -> Self {
        Self {
            me: self.me.clone(),
            root: self.root.clone(),
            folder: self.folder.clone(),
            device: device(&self.root, service),
            reg: modules::registry(),
            project: None,
            saved: None,
            disk_works: true,
            joins: None,
            copy: None,
        }
    }

    /// Opens the project again as after a restart, without another save.
    pub fn restart(&mut self) {
        let log = std::fs::read(storage::layout::log_path(&self.folder)).unwrap();
        let mut project = Project::from_bytes(&log, &self.reg).unwrap();
        project.set_user(self.user(), None);
        storage::beside::read(&self.root, &self.folder, &mut project, &self.reg);
        let saved = Autosave::opened(
            self.folder.clone(),
            &project,
            |_, _| Ok(vec![]),
            &log,
            false,
        );
        self.saved = Some(saved);
        self.project = Some(project);
    }
}

pub fn device(root: &Path, service: Option<&Here>) -> Device {
    let network = Network::within_this_device(Arc::new(|| ())).unwrap();
    let settings = Settings {
        service: service.map(Here::address),
        ..Settings::default()
    };
    Device::on(network, root.to_path_buf(), settings)
}

/// A host with one guest.
pub struct Table {
    pub service: Here,
    pub robin: App,
    pub host: HostSession,
    pub alex: App,
    pub guest: GuestSession,
    pub host_news: Vec<HostNews>,
    pub guest_news: Vec<GuestNews>,
    /// Who asked first.
    pub asked: Option<Caller>,
}

impl Table {
    /// Robin hosts a project with one part, and Alex asks to be let in.
    pub fn new(test: &str) -> Self {
        Self::with_guest_relay(test, None)
    }

    pub fn with_guest_relay(test: &str, relay: Option<session::Relay>) -> Self {
        let service = Here::start();
        let mut robin = App::new(test, "Robin", Some(&service));
        robin.keep(Project::new());
        robin.draw("/Plate");
        let project = robin.project.as_ref().unwrap();
        let folder = robin.folder.clone();
        let mut host =
            HostSession::start(&mut robin.device, &folder, person("Robin"), project).unwrap();
        robin.until_found(&mut host);
        let mut alex = App::new(test, "Alex", Some(&service));
        alex.device.settings.relay = relay;
        let guest = alex.join(host.code().unwrap().clone());
        let mut table = Self {
            service,
            robin,
            host,
            alex,
            guest,
            host_news: Vec::new(),
            guest_news: Vec::new(),
            asked: None,
        };
        table.until("the request", |table| {
            table.host.requests().len() == 1 && matches!(table.guest.stage(), Stage::Waiting { .. })
        });
        table.asked = Some(table.host.requests()[0].caller);
        table
    }

    /// One where Alex was let in and has the project.
    pub fn joined(test: &str, access: Access) -> Self {
        let mut table = Self::new(test);
        table.admit(access, false).unwrap();
        table.until("the project", |table| table.guest.has_arrived());
        table
    }

    pub fn admit(
        &mut self,
        access: Access,
        the_same: bool,
    ) -> Result<project::ParticipantId, session::NotLetIn> {
        let host = &mut self.host;
        let first = host.requests().first().map(|request| request.caller);
        let caller = first.or(self.asked).unwrap();
        self.robin
            .lend(|_, local| host.admit(caller, access, the_same, "Workshop", local.unwrap()))
    }

    /// Ends the window of the host. Nobody hosts until the test has another one do it.
    pub fn close_host(&mut self) {
        let test = self.robin.root.file_name().unwrap().to_string_lossy();
        let mut other = App::new(&test, "nobody", None);
        other.keep(Project::new());
        let project = other.project.as_ref().unwrap();
        let nobody = HostSession::start(&mut other.device, &other.folder, person("N"), project);
        self.host = nobody.unwrap();
    }

    /// Has Alex draw `path`, which arrives at the host without anybody reading it.
    pub fn send_unread(&mut self, path: &str) {
        // Until both said all they had to say, so what waits then is what Alex drew.
        let mut quiet = 0;
        while quiet < QUIET {
            self.guest_news
                .extend(self.alex.pump_guest(&mut self.guest));
            std::thread::sleep(Duration::from_millis(5));
            quiet = if self.host.has_message() {
                0
            } else {
                quiet + 1
            };
            self.host_news.extend(self.robin.pump_host(&mut self.host));
        }
        self.alex.draw(path);
        let end = Instant::now() + PATIENCE;
        while !self.host.has_message() {
            assert!(Instant::now() < end, "nothing arrived");
            self.guest_news
                .extend(self.alex.pump_guest(&mut self.guest));
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn code(&self) -> Code {
        self.host.code().unwrap().clone()
    }

    /// Pumps both once.
    pub fn pump(&mut self) {
        self.host_news.extend(self.robin.pump_host(&mut self.host));
        self.guest_news
            .extend(self.alex.pump_guest(&mut self.guest));
    }

    /// Pumps both until `done`.
    pub fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let end = Instant::now() + PATIENCE;
        while !done(self) {
            assert!(
                Instant::now() < end,
                "waited in vain: {what}, {:?}, {:?}, {:?}",
                self.guest.stage(),
                self.host_news,
                self.guest_news
            );
            self.pump();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn until_alike(&mut self) {
        self.until("the same parts", |table| {
            table.robin.parts() == table.alex.parts()
        });
    }
}
