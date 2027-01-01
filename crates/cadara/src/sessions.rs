//! The live sessions of the open projects (`docs/specs/sessions.md`). Their boxes are in
//! [`crate::session_boxes`].
//!
//! A project this device hosts stays open while its session runs and hosts again when the app
//! starts. A project from the session of somebody else connects when it opens and goes with it.

use crate::branch_switch::parts;
use crate::offline_copy::Keeping;
use crate::sync_status::SyncStatus;
use crate::{App, Message};
use project::{Access, AdmitError, BranchId, ParticipantId, Project, ProjectSource, WriteRefusal};
use session::{
    Caller, Code, Device, DeviceFiles, GuestNews, GuestSession, HostNews, HostSession,
    HostedElsewhere, Name, NotLetIn, Over, Person, Request, ServiceAddress, Settings, Stage,
};
use std::cell::OnceCell;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use storage::fs::Hold;
use sync::{LinkError, Local, Peer, VersionMismatch};
use workspace::ReadOnly;

/// What somebody in a session may do (`docs/specs/sessions.md` section 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    ViewOnly,
    OwnBranch,
    SharedBranches,
}

/// Actions on the sessions of this device.
#[derive(Clone, Debug)]
pub enum SessionMessage {
    /// Uses these settings for every session that starts or connects from now on.
    Settings(Settings),
    /// Has the project at this path host a session, under this name of the user.
    Start(PathBuf, Name),
    End(PathBuf),
    ReplaceCode(PathBuf),
    /// Asks to join the session with this code under this name, over this signaling service in place
    /// of the one in the settings.
    Join(Code, Name, Option<ServiceAddress>),
    /// Gives up joining, or forgets why it failed.
    CancelJoin,
    /// Lets a person in, as the one with the same user id from before when told so.
    Admit(PathBuf, Caller, Role, bool),
    Decline(PathBuf, Caller),
    SetRole(PathBuf, ParticipantId, Role),
    Remove(PathBuf, ParticipantId),
    /// Ends the connection to the host of the project at this path until `Connect`.
    Disconnect(PathBuf),
    /// Connects to the host, or takes the session back from another window that no longer has it.
    Connect(PathBuf),
}

impl SessionMessage {
    /// The project whose session this changes as its host, for which this window has to host it.
    fn changes_hosted(&self) -> Option<&Path> {
        match self {
            Self::End(path)
            | Self::ReplaceCode(path)
            | Self::Admit(path, ..)
            | Self::Decline(path, _)
            | Self::SetRole(path, ..)
            | Self::Remove(path, _) => Some(path),
            Self::Settings(_)
            | Self::Start(..)
            | Self::Join(..)
            | Self::CancelJoin
            | Self::Disconnect(_)
            | Self::Connect(_) => None,
        }
    }
}

/// A branch made for a guest, who may write there once a crash can't take the branch any more.
struct OwnBranch {
    path: PathBuf,
    who: ParticipantId,
    branch: BranchId,
    /// The length of the log that holds the branch.
    log_len: usize,
}

/// An open project to host once this window read what others stored of it. Guests would else be
/// refused what the user wrote there.
#[derive(Default)]
pub struct Returning {
    /// Keeps the other windows from hosting it, from before this one reads.
    hold: Option<Hold>,
    /// What the user is called in the session they asked for, also where there was none.
    name: Option<Name>,
}

/// The connection settings in use.
struct Known {
    settings: Settings,
    /// Why those the user saved are not in use.
    unread: Option<String>,
}

/// The sessions of this device.
#[derive(Default)]
pub struct Sessions {
    /// There from the first session on.
    device: Option<Device>,
    /// Read for the first session or the box that shows them.
    known: OnceCell<Known>,
    /// By project folder, also those that ended while somebody may still come to hear so.
    hosts: BTreeMap<PathBuf, HostSession>,
    pub guests: BTreeMap<PathBuf, GuestSession>,
    /// The one that has no project yet.
    joining: Option<GuestSession>,
    /// The project of a session just joined, which shows once all of it arrived.
    arriving: Option<PathBuf>,
    own_branches: Vec<OwnBranch>,
    returning: BTreeMap<PathBuf, Returning>,
    /// Whose version doesn't fit, told once since they try again by themselves.
    unfit: HashSet<ParticipantId>,
    /// The work shared projects can't keep, on its way into copies.
    pub keeping: BTreeMap<PathBuf, Keeping>,
    pub statuses: BTreeMap<PathBuf, SyncStatus>,
}

impl Sessions {
    pub fn host(&self, path: &Path) -> Option<&HostSession> {
        self.hosts.get(path)
    }

    #[cfg(debug_driver)]
    pub fn has_message(&mut self, path: &Path) -> bool {
        let host = self.hosts.get_mut(path);
        host.is_some_and(HostSession::has_message)
    }

    /// The exchange with the others who have the project at `path`, `None` without a session.
    pub fn peer(&self, path: &Path) -> Option<&Peer> {
        let host = self.hosts.get(path).and_then(HostSession::peer);
        host.or_else(|| self.guests.get(path).map(|guest| guest.peer().0))
    }

    pub fn peer_mut(&mut self, path: &Path) -> Option<&mut Peer> {
        let host = self.hosts.get_mut(path).and_then(HostSession::peer_mut);
        host.or_else(|| self.guests.get_mut(path).map(GuestSession::peer_mut))
    }

    /// The projects of all sessions.
    pub fn projects(&self) -> impl Iterator<Item = PathBuf> + '_ {
        self.hosts.keys().chain(self.guests.keys()).cloned()
    }

    pub fn guest(&self, path: &Path) -> Option<&GuestSession> {
        self.guests.get(path)
    }

    /// The projects whose session runs in this window.
    pub fn hosted(&self) -> impl Iterator<Item = PathBuf> + '_ {
        let hosts = self.hosts.iter();
        let running = hosts.filter(|(_, host)| host.runs() && !host.is_elsewhere());
        running.map(|(path, _)| path.clone())
    }

    /// The projects from a session of somebody else that goes on.
    pub fn taking_part(&self) -> impl Iterator<Item = PathBuf> + '_ {
        let guests = self.guests.iter();
        let still = guests
            .filter(|(_, guest)| !matches!(guest.stage(), Stage::Over(_) | Stage::NotJoined(_)));
        still.map(|(path, _)| path.clone())
    }

    pub const fn joining(&self) -> Option<&GuestSession> {
        self.joining.as_ref()
    }

    /// The project of a session just joined, while it arrives.
    pub fn arriving(&self) -> Option<&Path> {
        self.arriving.as_deref()
    }

    /// Lets the project that arrives go on without showing it at the end.
    pub fn show_no_arrival(&mut self) {
        self.arriving = None;
    }

    /// Forgets why joining failed.
    pub fn forget_not_joined(&mut self) {
        let failed = |guest: &mut GuestSession| matches!(guest.stage(), Stage::NotJoined(_));
        self.joining.take_if(failed);
    }

    /// Everybody who waits to be let into a project hosted here, with its path.
    pub fn requests(&self) -> impl Iterator<Item = (&Path, &Request)> {
        let hosts = self.hosts.iter();
        hosts.flat_map(|(path, host)| host.requests().iter().map(|one| (path.as_path(), one)))
    }

    /// Whether the session the user asked for in the project at `path` is about to start.
    pub fn starts(&self, path: &Path) -> bool {
        let returning = self.returning.get(path);
        returning.is_some_and(|returning| returning.name.is_some())
    }

    /// Gives up the session the user asked for in the project at `path`, unless it runs.
    pub fn cancel_start(&mut self, path: &Path) {
        if let Some(returning) = self.returning.get_mut(path) {
            returning.name = None;
        }
    }

    /// Whether this window is about to host the project at `path`.
    pub fn returns(&self, path: &Path) -> bool {
        self.returning.contains_key(path)
    }

    /// Whether any session has something to do as time passes.
    pub fn any(&self) -> bool {
        let mut hosts = self.hosts.values();
        self.joining.is_some()
            || !self.returning.is_empty()
            || hosts.any(|host| !host.is_elsewhere() || host.waits())
            || self.guests.values().any(GuestSession::can_connect)
            || self.keeping.values().any(Keeping::waits)
    }

    /// Whether the project at `path` is a copy of one this window hosts already.
    fn hosts_another(&self, path: &Path, project: uuid::Uuid) -> bool {
        let mut hosts = self.hosts.iter();
        hosts.any(|(hosted, host)| hosted != path && host.project() == project)
    }

    /// Whether this window hosts the project at `path`.
    fn hosts_now(&self, path: &Path) -> bool {
        let host = self.hosts.get(path);
        host.is_some_and(|host| host.runs() && !host.is_elsewhere())
    }

    /// Whether this window goes on with the session of the project at `path`, or waits to.
    fn knows(&self, path: &Path) -> bool {
        self.hosts.contains_key(path) || self.returning.contains_key(path)
    }

    /// Whether the project at `path` stays open for its session.
    pub fn holds(&self, path: &Path) -> bool {
        self.hosts_now(path)
            || self.arriving.as_deref() == Some(path)
            || self
                .guests
                .get(path)
                .is_some_and(|guest| matches!(guest.stage(), Stage::In))
    }

    /// Drops the sessions of the project at `path`, which come back when it opens again.
    pub fn leave(&mut self, path: &Path) {
        self.hosts.remove(path);
        let guest = self.guests.remove(path);
        // One whose folder is gone has nothing to come back to.
        if let Some(mut guest) = guest.filter(|_| storage::fs::store().exists(path)) {
            guest.disconnect();
        }
        self.returning.remove(path);
        self.keeping.remove(path);
        self.statuses.remove(path);
        self.own_branches.retain(|own| own.path != path);
        self.arriving.take_if(|arriving| arriving == path);
    }

    /// Follows the project folder at `from` to `to`.
    pub fn move_to(&mut self, from: &Path, to: &Path) {
        if let Some(mut host) = self.hosts.remove(from) {
            host.move_to(to.to_path_buf());
            self.hosts.insert(to.to_path_buf(), host);
        }
        if let Some(mut guest) = self.guests.remove(from) {
            guest.move_to(to.to_path_buf());
            self.guests.insert(to.to_path_buf(), guest);
        }
        for own in &mut self.own_branches {
            if own.path == from {
                own.path = to.to_path_buf();
            }
        }
        if let Some(returning) = self.returning.remove(from) {
            self.returning.insert(to.to_path_buf(), returning);
        }
        if let Some(keeping) = self.keeping.remove(from) {
            self.keeping.insert(to.to_path_buf(), keeping);
        }
        if self.arriving.as_deref() == Some(from) {
            self.arriving = Some(to.to_path_buf());
        }
    }

    pub fn settings(&self) -> Settings {
        self.known().settings.clone()
    }

    pub fn paused_message(&self) -> &'static str {
        use crate::session_boxes::words;
        if self.settings_unread().is_some() {
            words::sessions_connection_unchecked()
        } else if self
            .known()
            .settings
            .relay
            .as_ref()
            .is_some_and(session::Relay::needs_address)
        {
            words::sessions_relay_invalid()
        } else {
            words::sessions_relay_paused()
        }
    }

    /// Why the connection settings the user saved are not in use.
    pub fn settings_unread(&self) -> Option<&str> {
        self.known().unread.as_deref()
    }

    fn known(&self) -> &Known {
        self.known.get_or_init(|| {
            let stored = Settings::stored(&storage::layout::projects_root());
            let (mut settings, unread) = match stored {
                Ok(settings) => (settings, None),
                Err(e) => {
                    log::error!("reading the connection settings failed: {e}");
                    // The unreadable settings may have turned off both ways to find a session.
                    let settings = Settings::default();
                    // A returning guest can have a service of its own. Block that too.
                    #[cfg(target_arch = "wasm32")]
                    let settings = Settings {
                        relay: Some(session::Relay::invalid()),
                        ..settings
                    };
                    (settings, Some(e.to_string()))
                }
            };
            settings.local_network &= !stays_here();
            Known { settings, unread }
        })
    }

    /// What all sessions share, made for the first one.
    pub(crate) fn device(&mut self) -> std::io::Result<&mut Device> {
        if self.device.is_none() {
            let settings = self.settings();
            let wake = std::sync::Arc::new(workspace_kit::background::wake);
            let root = storage::layout::projects_root();
            #[cfg(not(target_arch = "wasm32"))]
            let device = if stays_here() {
                Device::within_this_device(wake, root, settings)
            } else {
                Device::new(wake, root, settings)
            };
            #[cfg(target_arch = "wasm32")]
            let device = Device::new(wake, root, settings);
            self.device = Some(device?);
        }
        Ok(self.device.as_mut().expect("it was just made"))
    }

    /// Says goodbye to everybody as the window closes, which takes a few seconds at most.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn finish(&mut self) {
        for host in self.hosts.values_mut() {
            if host.not_stored().is_some() {
                host.release();
            }
        }
        self.hosts.clear();
        self.guests.clear();
        self.joining = None;
        if let Some(device) = self.device.take() {
            device.finish();
        }
    }
}

/// Whether a test or debug session keeps every connection within this device.
fn stays_here() -> bool {
    cfg!(debug_driver) && std::env::var_os("CADARA_SESSIONS_HERE").is_some()
}

/// A name for the folder of a project its host calls `title`.
fn folder_name(title: &str) -> String {
    let kept = title.chars().map(|c| match c {
        '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*' => ' ',
        c if c.is_control() => ' ',
        c => c,
    });
    let kept: String = kept.collect();
    let kept = kept.trim_matches(|c: char| c.is_whitespace() || c == '.');
    if storage::layout::valid_name(kept) {
        kept.to_owned()
    } else {
        "Project".to_owned()
    }
}

/// `name`, numbered when a branch of `taken` has it.
fn free_branch_name(name: &str, taken: &[project::Branch]) -> String {
    let is_taken = |name: &str| {
        let name = name.to_lowercase();
        taken
            .iter()
            .any(|branch| branch.name.to_lowercase() == name)
    };
    let mut free = name.to_owned();
    let mut n = 2;
    while is_taken(&free) {
        free = format!("{name} ({n})");
        n += 1;
    }
    free
}

impl App {
    pub(crate) fn update_sessions(&mut self, message: SessionMessage) -> iced::Task<Message> {
        let mut task = iced::Task::none();
        self.boxes.act();
        let hosted = message.changes_hosted();
        let hosted = hosted.and_then(|path| self.sessions.hosts.get(path));
        if hosted.is_some_and(HostSession::is_elsewhere) {
            self.refuse(HostedElsewhere.to_string());
            return task;
        }
        let result = match message {
            SessionMessage::Settings(settings) => {
                // In the browser the box already waited for the storage transaction.
                #[cfg(not(target_arch = "wasm32"))]
                let stored = settings.store(&storage::layout::projects_root());
                self.set_session_settings(settings);
                #[cfg(target_arch = "wasm32")]
                {
                    Ok(())
                }
                #[cfg(not(target_arch = "wasm32"))]
                stored.map_err(|e| {
                    format!(
                        "The connection settings could not be stored. They count until Hinagata quits. {e}."
                    )
                })
            }
            SessionMessage::Start(path, name) => self.start_session(&path, name),
            SessionMessage::End(path) => {
                task = self.end_session(&path);
                Ok(())
            }
            SessionMessage::ReplaceCode(path) => match self.sessions.hosts.get_mut(&path) {
                Some(host) if host.runs() => {
                    host.replace_code();
                    Ok(())
                }
                Some(_) => self.start_session(&path, self.known_person().name),
                None => Ok(()),
            },
            SessionMessage::Join(code, name, service) => self.join_session(code, name, service),
            SessionMessage::CancelJoin => {
                self.sessions.joining = None;
                Ok(())
            }
            SessionMessage::Admit(path, caller, role, the_same) => {
                self.admit(&path, caller, role, the_same)
            }
            SessionMessage::Decline(path, caller) => {
                if let Some(host) = self.sessions.hosts.get_mut(&path) {
                    host.decline(caller);
                }
                Ok(())
            }
            SessionMessage::SetRole(path, who, role) => self.set_role(&path, who, role),
            SessionMessage::Remove(path, who) => {
                task = self.remove_from_session(&path, who);
                Ok(())
            }
            SessionMessage::Disconnect(path) => {
                if let Some(guest) = self.sessions.guests.get_mut(&path) {
                    guest.disconnect();
                }
                Ok(())
            }
            SessionMessage::Connect(path) => {
                if let Some(guest) = self.sessions.guests.get_mut(&path) {
                    guest.connect();
                }
                let host = self.sessions.hosts.get(&path);
                if host.is_some_and(HostSession::is_elsewhere) {
                    self.sessions.returning.entry(path.clone()).or_default();
                    self.host_once_read(&path);
                }
                Ok(())
            }
        };
        if let Err(e) = result {
            self.refuse(e);
        }
        task
    }

    /// Says why what the user just asked for did not happen, in the box they asked it in, and also
    /// when they dismissed the same error before.
    pub(crate) fn refuse(&mut self, why: String) {
        if self.boxes.is_open() {
            self.boxes.say(why);
            return;
        }
        self.file_error
            .take_if(|(shown, dismissed, _)| *dismissed && *shown == why);
        self.report_file_error(why);
    }

    fn set_session_settings(&mut self, settings: Settings) {
        #[cfg(target_arch = "wasm32")]
        if self
            .file_error
            .as_ref()
            .is_some_and(|(text, _, _)| text == self.sessions.paused_message())
        {
            self.end_messages_on(&crate::project_io::ErrorOn::Notice);
        }
        self.sessions.known = OnceCell::from(Known {
            settings: settings.clone(),
            unread: None,
        });
        let Sessions { device, hosts, .. } = &mut self.sessions;
        if let Some(device) = device {
            device.settings = settings;
            for host in hosts.values_mut() {
                host.listen(device);
            }
        }
    }

    /// Calls the user `name` from now on, in the changes they write and the sessions they host too.
    pub(crate) fn call_user(
        &mut self,
        name: &Name,
    ) -> Result<(), workspace_kit::ui::install_user::InstallUserError> {
        let root = storage::layout::projects_root();
        let renamed = self.user.user().name.as_deref() != Some(name.as_str());
        let stored = self.user.set_name(&root, name.as_str().to_owned());
        if renamed && self.user.stored() {
            self.write_as_user();
        }
        if renamed {
            for host in self.sessions.hosts.values_mut() {
                host.rename(name.clone());
            }
        }
        stored
    }

    /// The person this device is in a session, called `name` from now on.
    fn person(&mut self, name: Name) -> Result<Person, String> {
        if let Err(e) = self.call_user(&name) {
            log::error!("storing the name of the user failed: {e}");
        }
        // The next start would be somebody else, who can't come back.
        if !self.user.stored() {
            return Err("A session needs to know you again later, but the user of this install could not be stored.".into());
        }
        Ok(Person {
            user: self.user.user().id.uuid(),
            name,
        })
    }

    /// The person this device was in its last session.
    pub(crate) fn known_person(&self) -> Person {
        let user = self.user.user();
        let name = user.name.clone().and_then(|name| Name::try_from(name).ok());
        Person {
            user: user.id.uuid(),
            name: name.unwrap_or_else(|| {
                Name::try_from("Somebody".to_owned()).expect("the word is a name")
            }),
        }
    }

    fn start_session(&mut self, path: &Path, name: Name) -> Result<(), String> {
        if !self.ensure_open(path) {
            return Ok(());
        }
        let joined = self.sessions.guests.get(path);
        if joined.is_some_and(|guest| !matches!(guest.stage(), Stage::Over(_))) {
            return Err("This project is part of the session of somebody else. Only its host can invite people.".into());
        }
        let refusal = self.project_of(path).and_then(|(p, _)| p.write_refusal());
        if let Some(refusal) = refusal {
            return Err(refusal.to_string());
        }
        // Reading the old file again would bring back the code and guests of the ended session.
        let ended = self
            .sessions
            .hosts
            .get(path)
            .filter(|host| !host.runs() && !host.is_elsewhere());
        if let Some(why) = ended.and_then(HostSession::not_stored) {
            return Err(crate::session_boxes::words::sessions_end_not_stored(why));
        }
        self.person(name.clone())?;
        if self.sessions.hosts_now(path) {
            if let Some(host) = self.sessions.hosts.get_mut(path) {
                host.rename(name);
            }
            return Ok(());
        }
        let returning = self.sessions.returning.entry(path.to_path_buf());
        returning.or_default().name = Some(name);
        self.host_once_read(path);
        Ok(())
    }

    /// Hosts the open project at `path`, which is in `returning`, once this window keeps the
    /// others from it and read what they stored. Until then it stays there, and the app calls
    /// this again.
    fn host_once_read(&mut self, path: &Path) {
        let Some(returning) = self.sessions.returning.get(path) else {
            return;
        };
        let is_new = returning.hold.is_none();
        let project = self.project_of(path).map(|(project, _)| project.uuid());
        // It is read as it opens.
        let Some(project) = project else {
            let returning = self.sessions.returning.remove(path);
            self.sessions.hosts.remove(path);
            self.host_again(path, returning.and_then(|returning| returning.hold));
            return;
        };
        if self.sessions.hosts_now(path) {
            self.sessions.returning.remove(path);
            return;
        }
        if is_new {
            let hold = match self.sessions.device() {
                Ok(device) => device.hold(project),
                Err(e) => {
                    self.sessions.returning.remove(path);
                    return self.refuse(e.to_string());
                }
            };
            if hold.is_none() {
                let returning = self.sessions.returning.remove(path);
                self.wait_to_host(path);
                if returning.is_some_and(|returning| returning.name.is_some()) {
                    self.refuse(HostedElsewhere.to_string());
                }
                return;
            }
            if let Some(returning) = self.sessions.returning.get_mut(path) {
                returning.hold = hold;
            }
            if let Some((_, _, autosave)) = self.open_project_mut(path) {
                autosave.check_stored();
            }
            // It tells of an error itself, and tries again.
            let _ = self.flush_autosave();
        }
        let has_read = self
            .open_project_mut(path)
            .is_none_or(|(_, _, autosave)| autosave.has_checked());
        if !has_read {
            return;
        }
        let Some(returning) = self.sessions.returning.remove(path) else {
            return;
        };
        self.sessions.hosts.remove(path);
        self.host_again(path, returning.hold);
        if let Some(name) = returning.name {
            if let Err(e) = self.run_session(path, name) {
                self.refuse(e);
            }
        }
    }

    /// Has the session of the open project at `path`, which this window read, run under `name`,
    /// a new one when it has none.
    fn run_session(&mut self, path: &Path, name: Name) -> Result<(), String> {
        if let Some(host) = self.sessions.hosts.get_mut(path) {
            host.rename(name);
            return if host.is_elsewhere() {
                Err(HostedElsewhere.to_string())
            } else {
                Ok(())
            };
        }
        let me = self.known_person();
        let device = self.sessions.device().map_err(|e| e.to_string())?;
        let project = if self.autosave.as_ref().is_some_and(|a| a.path() == path) {
            &self.project
        } else {
            let mut open = self.open_projects.iter();
            &open
                .find(|open| open.autosave.path() == path)
                .ok_or("The project is not open.")?
                .project
        };
        let host = HostSession::start(device, path, me, project).map_err(|e| e.to_string())?;
        self.sessions.hosts.insert(path.to_path_buf(), host);
        Ok(())
    }

    /// Waits for the window that hosts the open project at `path` to close.
    fn wait_to_host(&mut self, path: &Path) {
        self.sessions.hosts.remove(path);
        self.host_again(path, None);
        // It closed in this moment, so what it stored is still to be read.
        if self.sessions.hosts_now(path) {
            self.sessions.hosts.remove(path);
            let returning = Returning::default();
            self.sessions
                .returning
                .insert(path.to_path_buf(), returning);
        }
    }

    /// Keeps other windows from hosting the project at `path`, which is about to be read, when it
    /// has a session this window doesn't know of. The answer is for [`App::host_opened`].
    pub(crate) fn hold_session(&mut self, path: &Path) -> Option<Returning> {
        if self.sessions.knows(path) {
            return None;
        }
        let project = HostSession::project_in(path)?;
        let hold = self.sessions.device().ok()?.hold(project);
        Some(Returning { hold, name: None })
    }

    /// Goes on with the session of the project at `path`, which was read with what
    /// [`App::hold_session`] gave.
    pub(crate) fn host_opened(&mut self, path: &Path, session: Returning) {
        if session.hold.is_some() {
            self.host_again(path, session.hold);
        } else {
            self.wait_to_host(path);
        }
    }

    /// Goes on with a session another window began in the open project at `path`, once the app
    /// gets to it.
    pub(crate) fn look_for_session(&mut self, path: &Path) {
        if !self.sessions.knows(path) && HostSession::project_in(path).is_some() {
            self.sessions
                .returning
                .insert(path.to_path_buf(), Returning::default());
        }
    }

    /// Goes on with the sessions this device hosts, as the app starts.
    pub(crate) fn resume_hosting(&mut self) {
        let store = storage::fs::store();
        let listed = self.home_listing.projects.iter();
        let mut hosted: Vec<PathBuf> = listed
            .map(|project| project.path.clone())
            .filter(|path| store.exists(&storage::layout::host_state_path(path)))
            .collect();
        #[cfg(target_arch = "wasm32")]
        if self.file_error.is_none() && self.sessions.settings().needs_relay_password() {
            self.tell(self.sessions.paused_message().into());
        }
        // Of a project and copies of its folder the first one goes on.
        hosted.sort_by_cached_key(|path| (!HostSession::was_in(path), path.clone()));
        for path in hosted {
            self.host_again(&path, None);
        }
    }

    /// Goes on with the session the project at `path` hosts, if it does. An open project was read
    /// while `hold` kept other windows from hosting it.
    fn host_again(&mut self, path: &Path, hold: Option<Hold>) {
        let me = self.known_person();
        let resumed = match self.sessions.device() {
            Ok(device) => HostSession::resume(device, path, me, hold).map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        match resumed {
            Ok(Some(host)) if self.sessions.hosts_another(path, host.project()) => {
                log::warn!("{} is a copy of a project hosted here", path.display());
            }
            Ok(Some(host)) if host.is_elsewhere() => {
                self.sessions.hosts.insert(path.to_path_buf(), host);
            }
            Ok(Some(host)) => {
                self.sessions.hosts.insert(path.to_path_buf(), host);
                // Its people can only work with it once it opens.
                if !self.ensure_open(path) {
                    self.sessions.hosts.remove(path);
                }
            }
            Ok(None) => {}
            Err(e) => self.say_session_unreadable(path, &e),
        }
    }

    /// Goes back to the session the open project at `path` is from, if it is from one.
    pub(crate) fn join_again(&mut self, path: &Path) {
        if self.sessions.guests.contains_key(path) {
            self.write_as_admitted(path);
            return;
        }
        match GuestSession::resume(path, self.known_person(), &self.reg) {
            Ok(Some(guest)) => {
                if let Some((project, _, _)) = self.open_project_mut(path) {
                    guest.restore_access(project);
                }
                self.sessions.guests.insert(path.to_path_buf(), guest);
                self.write_as_admitted(path);
            }
            Ok(None) => {}
            Err(e) => self.say_session_unreadable(path, &e.to_string()),
        }
    }

    /// Has the project at `path` write under the name its host let the user in under, while it is
    /// in a session. The host takes no work under another one, also when the user goes by another
    /// name since.
    pub(crate) fn write_as_admitted(&mut self, path: &Path) {
        let Some(guest) = self.sessions.guests.get(path) else {
            return;
        };
        if matches!(guest.stage(), Stage::Over(_)) {
            return;
        }
        let name = guest.name().map(|name| name.as_str().to_owned());
        let Some((project, _, _)) = self.open_project_mut(path) else {
            return;
        };
        let user = project.user();
        let last = project.user_names().remove(&user);
        // A copy of an older build does not say it until the host does, but mostly wrote under it
        // last.
        if let Some(name) = name.or_else(|| last.clone()) {
            if last.is_some_and(|last| last != name) {
                // The host takes nothing more of a session that began under the other one.
                project.reset_session();
            }
            project.set_user(user, Some(name));
        }
    }

    fn say_session_unreadable(&mut self, path: &Path, error: &str) {
        log::error!("going on with a session failed: {error}");
        let name = workspace_kit::ui::library::project_name(path);
        self.report_file_error(format!(
            "The session of {name} could not go on. The project is as it was. {error}"
        ));
    }

    fn join_session(
        &mut self,
        code: Code,
        name: Name,
        service: Option<ServiceAddress>,
    ) -> Result<(), String> {
        let me = self.person(name)?;
        let device = self.sessions.device().map_err(|e| e.to_string())?;
        let guest = GuestSession::join(device, code, me, &self.reg);
        let guest = match service {
            Some(service) => guest.over(service),
            None => guest,
        };
        self.sessions.arriving = None;
        self.sessions.joining = Some(guest);
        Ok(())
    }

    /// Lends the open project at `path` to `call`, `None` when it is not open.
    fn lend<T>(&mut self, path: &Path, call: impl FnOnce(&mut Local) -> T) -> Option<T> {
        let root = storage::layout::projects_root();
        let mut files = DeviceFiles::new(&root, &self.loading_attachments);
        let (project, _, autosave) = parts(
            &mut self.project,
            &mut self.project_view,
            &mut self.autosave,
            &mut self.open_projects,
            path,
        )?;
        let stored = autosave.stored(project);
        Some(call(&mut Local {
            project,
            reg: &self.reg,
            files: &mut files,
            stored,
        }))
    }

    /// Hands every session what the project changed and takes what arrived, without waiting for a
    /// network. The app calls it after every message.
    pub(crate) fn pump_sessions(&mut self) {
        let returning: Vec<_> = self.sessions.returning.keys().cloned().collect();
        for path in returning {
            self.host_once_read(&path);
        }
        self.grant_own_branches();
        self.share_drafts();
        let hosts: Vec<_> = self.sessions.hosts.keys().cloned().collect();
        for path in hosts {
            self.pump_host(&path);
        }
        let guests: Vec<_> = self.sessions.guests.keys().cloned().collect();
        for path in guests {
            self.pump_guest(&path);
            self.keep_offline_work(&path);
        }
        self.pump_joining();
        self.show_arrived();
        self.update_sync_status();
    }

    fn pump_host(&mut self, path: &Path) {
        let Some(mut host) = self.sessions.hosts.remove(path) else {
            return;
        };
        if host.is_elsewhere() {
            let free = host.is_free();
            self.sessions.hosts.insert(path.to_path_buf(), host);
            if free {
                self.sessions
                    .returning
                    .entry(path.to_path_buf())
                    .or_default();
                self.host_once_read(path);
            }
            return;
        }
        let pumped = self.lend(path, |local| host.pump(Some(local)));
        let pumped = pumped.unwrap_or_else(|| {
            host.release();
            host.pump(None)
        });
        match pumped {
            Ok(news) => {
                for news in news {
                    self.take_host_news(path, &host, news);
                }
            }
            Err(e) => {
                self.say_session_unreadable(path, &e.to_string());
                return;
            }
        }
        if host.is_elsewhere() && !host.waits() {
            self.say_session_taken(path);
        }
        if host.is_needed() || host.is_elsewhere() {
            self.sessions.hosts.insert(path.to_path_buf(), host);
        }
    }

    fn take_host_news(&mut self, path: &Path, host: &HostSession, news: HostNews) {
        let name = workspace_kit::ui::library::project_name(path);
        match news {
            HostNews::FileNotStored(error) => self.say_file_not_stored(&error),
            HostNews::Ended(who, error) => {
                log::warn!("the exchange with {who:?} over {name} ended: {error}");
                if let LinkError::Versions(why) | LinkError::Refused(Some(why)) = error {
                    let all = host.participants();
                    let guest = all.iter().find(|one| one.id == who);
                    if let Some(guest) = guest.filter(|_| self.sessions.unfit.insert(who)) {
                        self.tell(unfit(&guest.name, &name, why));
                    }
                }
            }
            HostNews::CodeChanged => {
                // What was copied is the old code.
                self.boxes.copy.clear();
                self.tell(format!("The session of {name} has a new code, since somebody else uses the old one. People who are in stay."));
            }
            HostNews::CodeClosed => {
                self.boxes.copy.clear();
                self.tell(format!("The code of the session of {name} was closed after many wrong tries. Replace it under Session\u{2026} in the project's menu to let others join."));
            }
            HostNews::FilesFull => {
                self.tell(crate::session_boxes::words::sessions_files_full(name));
            }
            HostNews::UnsavedChanged => self.others_drafts.note_news(path),
            // The replay of what arrives looks for itself.
            HostNews::Received => {}
        }
    }

    /// Tells the user something about a session, on whichever page they are.
    pub(crate) fn tell(&mut self, text: String) {
        self.report_error_on(text, crate::project_io::ErrorOn::Notice);
    }

    fn say_session_taken(&mut self, path: &Path) {
        let name = workspace_kit::ui::library::project_name(path);
        self.tell(format!("Another Hinagata window took over the session for {name}. Open Session\u{2026} in the project's menu to move it back."));
    }

    fn say_file_not_stored(&mut self, error: &std::io::Error) {
        self.report_file_error(format!(
            "A file from the session could not be stored, retrying. {error}."
        ));
    }

    fn pump_guest(&mut self, path: &Path) {
        // Its project closed, so it goes too.
        let Some(user) = self.project_of(path).map(|(project, _)| project.user()) else {
            self.sessions.leave(path);
            return;
        };
        if let Some(guest) = self.sessions.guests.get_mut(path) {
            guest.writes_as(user);
        }
        let guest = self.sessions.guests.get(path);
        if !guest.is_some_and(GuestSession::can_connect) || self.sessions.device().is_err() {
            return;
        }
        let (Some(mut guest), Some(device)) = (
            self.sessions.guests.remove(path),
            self.sessions.device.take(),
        ) else {
            return;
        };
        let access = |app: &Self| app.project_of(path).map(|(project, _)| project.access());
        let before = access(self);
        let was_elsewhere = matches!(guest.stage(), Stage::Elsewhere);
        let called = guest.name().cloned();
        let news = self.lend(path, |local| guest.pump(&device, Some(local)));
        self.sessions.device = Some(device);
        let over = match guest.stage() {
            Stage::Over(over) => Some(*over),
            _ => None,
        };
        let is_taken = !was_elsewhere && matches!(guest.stage(), Stage::Elsewhere);
        let host = guest.host().map_or("The host", Name::as_str).to_owned();
        let is_renamed = guest.name() != called.as_ref();
        self.sessions.guests.insert(path.to_path_buf(), guest);
        if is_renamed {
            self.write_as_admitted(path);
        }
        for news in news.into_iter().flatten() {
            self.take_guest_news(path, &news);
        }
        let arrives = self.sessions.arriving.as_deref() == Some(path);
        let name = workspace_kit::ui::library::project_name(path);
        if is_taken {
            self.say_session_taken(path);
        } else if let Some(over) = over {
            // What they write from now on is theirs alone.
            self.write_as_user();
            let what = match over {
                Over::Ended => format!("{host} ended the session of {name}."),
                Over::Removed => format!("{host} ended your access to {name}."),
            };
            let copy = if arrives {
                self.sessions.arriving = None;
                "Not all of it arrived."
            } else {
                "Your copy stays on this device."
            };
            self.tell(format!("{what} {copy}"));
        } else if !arrives && access(self) != before {
            // What it is on arrival is said there.
            if let Some(text) = self.access_text(path) {
                self.tell(text);
            }
        }
    }

    fn take_guest_news(&mut self, path: &Path, news: &GuestNews) {
        match news {
            GuestNews::FileNotStored(error) => self.say_file_not_stored(error),
            GuestNews::WayNotStored(error) => {
                let name = workspace_kit::ui::library::project_name(path);
                self.report_file_error(format!(
                    "The way back to the session of {name} could not be stored, retrying. Until it is, this project leaves the session when Hinagata quits. {error}."
                ));
            }
            GuestNews::UnsavedChanged => self.others_drafts.note_news(path),
            _ => {}
        }
    }

    fn pump_joining(&mut self) {
        let Sessions {
            device: Some(device),
            joining: Some(guest),
            ..
        } = &mut self.sessions
        else {
            return;
        };
        let had_failed = matches!(guest.stage(), Stage::NotJoined(_));
        let news = guest.pump(device, None);
        if let Stage::NotJoined(why) = guest.stage() {
            // The Join box shows why itself.
            if !had_failed && !self.boxes.shows_joining() {
                let why = crate::session_boxes::not_joined(*why, guest, &device.settings);
                self.report_file_error(why);
            }
            return;
        }
        let shared = news.into_iter().find_map(|news| match news {
            GuestNews::Shared { project, root } => Some((project, root)),
            _ => None,
        });
        let Some((project, root)) = shared else {
            return;
        };
        let guest = self.sessions.joining.take();
        let mut guest = guest.expect("it was just pumped");
        let title = guest.title().map_or("", Name::as_str).to_owned();
        match self.folder_for(&guest, project, root, &title) {
            Ok(path) => {
                guest.keep_in(path.clone());
                self.sessions.guests.insert(path.clone(), guest);
                self.write_as_admitted(&path);
                self.sessions.arriving = Some(path);
            }
            Err(e) => {
                let why = format!("Joining {title} failed. {e}");
                if self.boxes.shows_joining() {
                    self.boxes.say(why);
                } else {
                    self.report_file_error(why);
                }
            }
        }
    }

    /// The open project of a session just joined: the one this device has from that host, else a
    /// new one called `title`. A copy from another host stays as it is and is told nothing.
    fn folder_for(
        &mut self,
        guest: &GuestSession,
        project: uuid::Uuid,
        root: uuid::Uuid,
        title: &str,
    ) -> Result<PathBuf, String> {
        let mut listed = self.home_listing.projects.iter();
        let same = listed.find(|listed| guest.has_copy_in(&listed.path, project));
        if let Some(path) = same.map(|same| same.path.clone()) {
            let host = self.sessions.hosts.get(&path);
            if host.is_some_and(HostSession::runs) {
                return Err(
                    "This device hosts a session for its copy of the project. End that one first."
                        .into(),
                );
            }
            if !self.ensure_open(&path) {
                return Err("The copy this device has of it does not open.".into());
            }
            return Ok(path);
        }
        let mut made = Project::for_guest(project, root, self.user.user().id);
        self.user.write_as(&mut made);
        made.defer_arrivals(true);
        let path = storage::layout::free_project_path(
            &storage::layout::projects_root(),
            &folder_name(title),
        );
        storage::files::create_project_folder(&path, &made, &self.reg)
            .map_err(|e| e.to_string())?;
        let view = made.create_view(&self.reg).map_err(|e| e.to_string())?;
        let autosave =
            storage::files::Autosave::new(path.clone(), &made, crate::workspaces::shell_drafts)
                .on_threads();
        self.open_projects.push(crate::project_io::OpenProject {
            project: made,
            view: std::sync::Arc::new(view),
            cache: self.builds.model_cache(),
            autosave,
            compared: false,
        });
        self.rescan();
        Ok(path)
    }

    /// Shows the project of a session just joined once all of it arrived, on the branch the guest
    /// may edit.
    fn show_arrived(&mut self) {
        let Some(path) = self.sessions.arriving.clone() else {
            return;
        };
        let Some(guest) = self.sessions.guests.get(&path) else {
            self.sessions.arriving = None;
            return;
        };
        if !guest.has_arrived() || self.arrives_at(&path) {
            return;
        }
        let project = self.project_of(&path).map(|(project, _)| project);
        let own = project.and_then(|project| match project.access() {
            Access::OwnBranch(own) => Some((own, project.branches(&self.reg).ok()?)),
            _ => None,
        });
        if let Some((own, branches)) = own {
            // The host passes a branch on once it is stored, shortly after it let the guest in.
            if !branches.iter().any(|branch| branch.id == own) {
                return;
            }
            self.switch_branch_of(&path, own);
        }
        self.sessions.arriving = None;
        if self.boxes.shows_joining() {
            self.boxes.close();
        }
        self.open_project_file(&path);
        if let Some(text) = self.access_text(&path) {
            self.tell(text);
        }
    }

    fn admit(
        &mut self,
        path: &Path,
        caller: Caller,
        role: Role,
        the_same: bool,
    ) -> Result<(), String> {
        let Some(mut host) = self.sessions.hosts.remove(path) else {
            return Ok(());
        };
        let title = workspace_kit::ui::library::project_name(path);
        // Not on a branch of their own before it exists, which is made only for who got in.
        let access = match role {
            Role::SharedBranches => Access::Edit,
            Role::ViewOnly | Role::OwnBranch => Access::View,
        };
        let admitted = self.lend(path, |local| {
            host.admit(caller, access, the_same, &title, local)
        });
        self.sessions.hosts.insert(path.to_path_buf(), host);
        let who = match admitted {
            Some(Ok(who)) => who,
            Some(Err(NotLetIn::Refused(e))) => {
                let before = self.called_before(path, &e);
                let asks = before.is_some_and(|name| self.boxes.ask_whether_same(caller, name));
                return if asks { Ok(()) } else { Err(e.to_string()) };
            }
            Some(Err(e)) => return Err(e.to_string()),
            None => return Err("The project is not open.".into()),
        };
        if role == Role::OwnBranch {
            self.set_role(path, who, role)?;
        }
        Ok(())
    }

    /// What the person was called whose user id kept somebody from being let in, when the host may
    /// say that they are the same.
    fn called_before(&self, path: &Path, refused: &AdmitError) -> Option<String> {
        let who = match refused {
            AdmitError::Taken(who) | AdmitError::Removed(who) => who,
            AdmitError::Wrote { name } => {
                let name = name.clone().and_then(|name| Name::try_from(name).ok());
                let name = name.map(|name| name.as_str().to_owned());
                return Some(name.unwrap_or_else(|| "Somebody".into()));
            }
            AdmitError::Host | AdmitError::Nobody => return None,
        };
        let people = self.sessions.host(path)?.participants();
        let person = people.into_iter().find(|person| person.id == *who);
        person.map(|person| person.name)
    }

    fn set_role(&mut self, path: &Path, who: ParticipantId, role: Role) -> Result<(), String> {
        let host = self.sessions.hosts.get(path);
        let people = host.map_or_default(HostSession::participants);
        let Some(person) = people.into_iter().find(|person| person.id == who) else {
            return Ok(());
        };
        let own = &mut self.sessions.own_branches;
        let access = match role {
            Role::ViewOnly => Access::View,
            Role::SharedBranches => Access::Edit,
            Role::OwnBranch => {
                let is_made = own.iter().any(|own| own.path == path && own.who == who);
                let has = match person.access {
                    Access::OwnBranch(branch) => self.has_branch(path, branch),
                    _ => false,
                };
                if !is_made && !has {
                    let made = self.branch_for(path, who, &person.name)?;
                    // A slow or failed save must not leave Main open to this editor.
                    if person.access == Access::Edit {
                        if let Some(host) = self.sessions.hosts.get_mut(path) {
                            host.set_access(who, Access::View);
                        }
                    }
                    self.sessions.own_branches.push(made);
                    // It tells of an error itself, and tries again.
                    let _ = self.flush_autosave();
                    self.grant_own_branches();
                }
                return Ok(());
            }
        };
        own.retain(|own| own.path != path || own.who != who);
        if let Some(host) = self.sessions.hosts.get_mut(path) {
            host.set_access(who, access);
        }
        Ok(())
    }

    fn has_branch(&self, path: &Path, branch: BranchId) -> bool {
        let project = self.project_of(path).map(|(project, _)| project);
        let branches = project.and_then(|project| project.branches(&self.reg).ok());
        branches.is_some_and(|branches| branches.iter().any(|one| one.id == branch))
    }

    /// Lets guests write on the branches made for them, once those are stored. A guest else had
    /// the right to a branch a crash took.
    fn grant_own_branches(&mut self) {
        for own in std::mem::take(&mut self.sessions.own_branches) {
            match self.lend(&own.path, |local| local.stored >= own.log_len) {
                Some(true) => {
                    if let Some(host) = self.sessions.hosts.get_mut(&own.path) {
                        host.set_access(own.who, Access::OwnBranch(own.branch));
                    }
                }
                Some(false) => self.sessions.own_branches.push(own),
                None => {}
            }
        }
    }

    /// Makes a branch for `who`, called `name`, from the open one of the project at `path`, which
    /// stays open.
    fn branch_for(
        &mut self,
        path: &Path,
        who: ParticipantId,
        name: &str,
    ) -> Result<OwnBranch, String> {
        let (project, view, _) = parts(
            &mut self.project,
            &mut self.project_view,
            &mut self.autosave,
            &mut self.open_projects,
            path,
        )
        .ok_or("The project is not open.")?;
        let taken = project.branches(&self.reg).map_err(|e| e.to_string())?;
        let (branch, open) = (BranchId::new(), project.current_branch());
        let made = project.create_branch(branch, &free_branch_name(name, &taken), &self.reg);
        project.open_branch(open);
        let changed = project.create_view(&self.reg).map_err(|e| e.to_string())?;
        *view = std::sync::Arc::new(changed);
        made.map_err(|e| e.to_string())?;
        Ok(OwnBranch {
            path: path.to_path_buf(),
            who,
            branch,
            log_len: project.log_len(),
        })
    }

    /// Reads, replays and stores all that guests sent, so that they hear it is stored before the
    /// session ends for them.
    fn take_rest(&mut self, path: &Path) -> iced::Task<Message> {
        let Some(mut host) = self.sessions.hosts.remove(path) else {
            return iced::Task::none();
        };
        let news = self.lend(path, |local| host.take_rest(local));
        for news in news.into_iter().flatten() {
            self.take_host_news(path, &host, news);
        }
        self.sessions.hosts.insert(path.to_path_buf(), host);
        let task = self.finish_arrivals(path);
        let _ = self.flush_autosave();
        task
    }

    fn remove_from_session(&mut self, path: &Path, who: ParticipantId) -> iced::Task<Message> {
        let task = self.take_rest(path);
        if let Some(mut host) = self.sessions.hosts.remove(path) {
            self.lend(path, |local| host.remove(who, local));
            self.sessions.hosts.insert(path.to_path_buf(), host);
        }
        task
    }

    fn end_session(&mut self, path: &Path) -> iced::Task<Message> {
        self.sessions.returning.remove(path);
        let task = self.take_rest(path);
        if let Some(mut host) = self.sessions.hosts.remove(path) {
            if self.lend(path, |local| host.end(local)).is_none() {
                host.shutdown();
            }
            self.sessions.hosts.insert(path.to_path_buf(), host);
        }
        task
    }

    /// Notes that another tab of the browser wrote what the project at `path` keeps of the session
    /// it hosts.
    pub(crate) fn note_host_state_replaced(&mut self, path: &Path) {
        if let Some(host) = self.sessions.hosts.get_mut(path) {
            host.note_replaced();
        }
    }

    /// Ends what a project that was just deleted from `path` had to do with sessions.
    pub(crate) fn end_deleted_session(&mut self, path: &Path) {
        if let Some(mut host) = self.sessions.hosts.remove(path) {
            // Who is connected hears it at once. Its file went with the folder.
            if self.lend(path, |local| host.end(local)).is_none() {
                host.shutdown();
            }
        }
        self.sessions.leave(path);
    }

    /// Tells everybody what the last write stored and leaves, as the window closes.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn leave_sessions(&mut self) {
        self.pump_sessions();
        for guest in self.sessions.guests.values_mut() {
            // Writes what the host said last.
            guest.disconnect();
        }
        self.sessions.finish();
    }

    /// Greys what writes in the tabs of projects whose host lets this device only read, or only
    /// write on another branch.
    pub(crate) fn sync_read_only(&mut self) {
        for index in 0..self.tabs.len() {
            // A tab in History has a reason of its own.
            if self.tabs[index].history.is_some() {
                continue;
            }
            let why = self.reads_only(&self.tabs[index].path);
            let tab = &mut self.tabs[index];
            let host = tab.host.as_mut().map(|host| &mut host.workspace);
            for workspace in std::iter::once(&mut tab.workspace).chain(host) {
                if workspace.read_only() != why.as_ref() {
                    workspace.set_read_only(why.clone());
                }
            }
        }
    }

    /// Why the open project at `path` takes no change on its open branch from the user, with the
    /// name of the host who decided so.
    pub(crate) fn refusal(&self, path: &Path) -> Option<String> {
        let refusal = self.project_of(path)?.0.write_refusal()?;
        let host = self.sessions.guest(path).and_then(GuestSession::host);
        Some(match host {
            Some(host) if refusal == WriteRefusal::ViewOnly => {
                format!("{} gave you view only access.", host.as_str())
            }
            _ => refusal.to_string(),
        })
    }

    /// Why everything that writes is grey in the open project at `path`.
    pub(crate) fn reads_only(&self, path: &Path) -> Option<ReadOnly> {
        let short = match self.project_of(path)?.0.write_refusal()? {
            WriteRefusal::ViewOnly => "View only access",
            WriteRefusal::OtherBranch => "Not your branch",
            // Whoever may edit hears of it with the edit.
            WriteRefusal::SharedByBranches
            | WriteRefusal::ClocksUsedUp
            | WriteRefusal::NestedTooDeep => return None,
        };
        Some(ReadOnly {
            text: self.refusal(path)?.into(),
            short,
        })
    }

    /// Runs `Poll` as long as sessions have something to do as time passes.
    pub(crate) fn session_ticks(&self) -> Option<iced::Subscription<Message>> {
        let every = if self.boxes.settles() {
            iced::time::Duration::from_millis(50)
        } else if self.sessions.any() {
            iced::time::Duration::from_secs(1)
        } else {
            return None;
        };
        Some(iced::time::every(every).map(|_| Message::Poll))
    }
}

/// What a host reads when the app of `guest` can't open the project `name`.
fn unfit(guest: &str, name: &str, why: VersionMismatch) -> String {
    match why {
        VersionMismatch::OursIsOlder => format!(
            "{guest} can't open {name} yet, since their Hinagata is newer than yours. Update Hinagata to let them in."
        ),
        VersionMismatch::TheirsIsOlder => format!(
            "{guest} can't open {name} yet, since their Hinagata is older than yours. They need to update it first."
        ),
        VersionMismatch::BothDiffer => format!(
            "{guest} can't open {name} yet, since your versions of Hinagata differ. Both of you need to update."
        ),
    }
}
