//! The session of a project of this device.

use crate::{read_state, Device, GuestSession, ReadStateError, RequestCode};
use connection::{HostEvent, Hosting, ServiceState, Store, Stored};
use joining::{
    Caller, Code, Host, HostState, HostStep, Inquiry, Name, NotAdmitted, Person, Receipt, Return,
    Via, MAX_NAME,
};
use project::{
    Access, Admission, AdmitError, AttachmentId, LogKey, LogPayload, ParticipantId, Project,
    ProjectSource, SessionId, UserId,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use storage::fs::{record_host_end, Hold, Revision};
use storage::layout::{now_secs, END_MARKER};
use sync::{Channel, Disconnected, Event, LinkError, LinkId, Local, Peer, Transport};
use uuid::Uuid;
use web_time::{Duration, Instant};

/// The signaling service of the settings, and the one this device has itself.
const INTERNET: Via = Via(0);
#[cfg(not(target_arch = "wasm32"))]
const NEARBY: Via = Via(1);

/// Version of the file of a host.
const VERSION: u32 = 1;

/// How long a browser may take to store what a session changed before that counts as failing.
const SLOW: Duration = Duration::from_secs(5);

/// The longest the app stands still for what still arrived before a session ends.
const LAST_PUMPS: Duration = Duration::from_secs(1);

/// How long a window waits before it looks again whether the one that hosts is gone.
const LOOK_AGAIN: Duration = Duration::from_secs(1);

/// The file a host keeps beside the project.
#[derive(Serialize, Deserialize)]
struct File<S> {
    version: u32,
    project: Uuid,
    /// The user of the install that hosts. Another one does not go on with the session.
    user: Uuid,
    /// Where the project was, which tells it from a copy of its folder.
    folder: PathBuf,
    /// Moves with every write, so each one finds out whether another window wrote since.
    written: u64,
    /// The last end recorded in the projects root when this session started.
    #[serde(default)]
    generation: Option<Uuid>,
    session: S,
    /// What [`Admission::to_bytes`] gives, in base64.
    admission: String,
    /// The request codes people were admitted with, by participant.
    codes: BTreeMap<Uuid, RequestCode>,
    /// What [`Peer::withheld`] gives. It outlasts the session, as the files stay named.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    withheld: BTreeSet<AttachmentId>,
}

/// A restored project folder can contain a copy of the active file from before End.
/// Keep just one random value per project outside the folder, never sent to any service.
fn generation(path: &Path) -> io::Result<Option<Uuid>> {
    match storage::fs::store().read(path) {
        Ok(bytes) => Uuid::from_slice(&bytes).map(Some).map_err(io::Error::other),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// A new session has no state to retire until its first guarded write succeeds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ownership {
    Starting,
    Resuming,
    Confirmed(Revision),
}

/// What the file holds beside the state of `joining`, and how its last write went.
struct Kept {
    folder: PathBuf,
    project: Uuid,
    user: Uuid,
    generation: Option<Uuid>,
    /// A failed end must retry this write too, even if the project file was locked.
    ending: Option<PathBuf>,
    admission: Vec<u8>,
    codes: BTreeMap<Uuid, RequestCode>,
    withheld: BTreeSet<AttachmentId>,
    written: u64,
    /// The file as this window last read or wrote it, `None` before there is one.
    base: Option<Revision>,
    /// The first file, while a browser finds out whether another tab made one.
    creating: Option<Vec<u8>>,
    ownership: Ownership,
    /// Another window wrote the file since this one did.
    replaced: bool,
    /// Told once the browser stored the file, which began then.
    writing: Option<(Sender<io::Result<()>>, Instant)>,
    retry: Option<String>,
}

impl Kept {
    /// A disconnected host can still talk directly to its guests after a
    /// takeover. An End notice would make them give up on the new host.
    fn can_notify(&self, marker: &Path) -> io::Result<bool> {
        let Ownership::Confirmed(confirmed) = self.ownership else {
            return Ok(false);
        };
        if self.replaced || generation(marker)? != self.generation {
            return Ok(false);
        }
        let host = storage::layout::host_state_path(&self.folder);
        #[cfg(not(target_arch = "wasm32"))]
        {
            // The project may just have been moved to the trash under our hold.
            if !storage::fs::store().exists(&self.folder) {
                return Ok(true);
            }
            storage::fs::take_host_write(&host, self.base.unwrap_or(confirmed))
        }
        #[cfg(target_arch = "wasm32")]
        {
            // The mirror can already hold our next write. Until it lands
            // only the last confirmed revision can speak for this tab.
            Ok(storage::fs::has_host_notice(confirmed)
                || (self.writing.is_some()
                    && !storage::fs::store().unsettled(&host)
                    && self.base.is_some_and(|base| {
                        storage::fs::take_host_write(&host, base).unwrap_or(false)
                    })))
        }
    }

    /// Invalidate copies before waiting for a previous browser write or the project lock.
    fn mark_end(&mut self) -> io::Result<()> {
        let Some(path) = &self.ending else {
            return Ok(());
        };
        let host = storage::layout::host_state_path(&self.folder);
        let base = if storage::fs::store().exists(&self.folder) {
            self.base
        } else {
            None
        };
        record_host_end(path, self.generation, &host, base)?;
        self.ending = None;
        Ok(())
    }

    /// Writes the file unless another window did meanwhile.
    fn write(&mut self, session: &HostState) -> io::Result<()> {
        let marked = self.mark_end();
        self.written = self.written.wrapping_add(1);
        let file = File {
            version: VERSION,
            project: self.project,
            user: self.user,
            folder: self.folder.clone(),
            written: self.written,
            generation: self.generation,
            session,
            admission: data_encoding::BASE64.encode(&self.admission),
            codes: self.codes.clone(),
            withheld: self.withheld.clone(),
        };
        let bytes = serde_json::to_vec(&file)?;
        // The browser checks the end marker in the same transaction, also
        // for the first write, where it requires the file to be absent.
        #[cfg(not(target_arch = "wasm32"))]
        if self.base.is_none() {
            return self.create(bytes).and(marked);
        }
        let path = storage::layout::host_state_path(&self.folder);
        let written = storage::fs::store().write_guarded(&path, &bytes, self.base, None);
        if !written.map_err(io::Error::other)? {
            return Err(self.refused());
        }
        self.base = Some(Revision::of(&bytes));
        marked
    }

    /// Writes `bytes` as the first file, unless another window made one.
    fn create(&mut self, bytes: Vec<u8>) -> io::Result<()> {
        let path = storage::layout::host_state_path(&self.folder);
        match storage::fs::store().create_file(&path, &bytes, None)? {
            Some(held) if held == bytes => self.base = Some(Revision::of(&bytes)),
            Some(_) => return Err(self.refused()),
            None => self.creating = Some(bytes),
        }
        Ok(())
    }

    fn refused(&mut self) -> io::Error {
        self.replaced = true;
        io::Error::other("Another window hosts the session.")
    }

    fn store(&mut self, session: &HostState) -> Stored {
        match self.write(session) {
            Ok(()) if self.creating.is_some() || storage::fs::store().busy() => {
                let (written, later) = channel();
                self.writing = Some((written, Instant::now()));
                Stored::Later(later)
            }
            result => {
                self.note(&result);
                Stored::Now(result)
            }
        }
    }

    fn note(&mut self, result: &io::Result<()>) {
        if result.is_ok() {
            self.ownership = Ownership::Confirmed(self.base.expect("the first write has finished"));
        }
        self.retry = result.as_ref().err().map(ToString::to_string);
    }

    /// Says that the browser stored the file, once it stored everything. A write that failed stays
    /// under way there until it worked.
    fn finish(&mut self, running: bool) {
        if self.writing.is_none() || self.replaced {
            return;
        }
        let created = self.creating.take().map(|bytes| self.create(bytes));
        let result = created.unwrap_or(Ok(()));
        if result.is_ok() && (self.creating.is_some() || storage::fs::store().busy()) {
            return;
        }
        // A successful write can already be obsolete when this tab wakes.
        // An end has no network work to release and checks the owner itself.
        let result = result.and_then(|()| {
            let base = self.base.expect("the first write has finished");
            self.ownership = Ownership::Confirmed(base);
            if running {
                let path = storage::layout::host_state_path(&self.folder);
                if !storage::fs::take_host_write(&path, base)? {
                    return Err(self.refused());
                }
            }
            Ok(())
        });
        self.retry = result.as_ref().err().map(ToString::to_string);
        if let Some((written, _)) = self.writing.take() {
            let _ = written.send(result);
        }
    }
}

/// The file in the folder `folder` with its revision, `None` when there is none.
fn read(folder: &Path) -> Result<Option<(File<HostState>, Revision)>, ReadStateError> {
    let path = storage::layout::host_state_path(folder);
    if !storage::fs::store().exists(&path) {
        return Ok(None);
    }
    let bytes = storage::fs::store().read(&path)?;
    Ok(Some((read_state(&bytes, VERSION)?, Revision::of(&bytes))))
}

fn lock(kept: &Mutex<Kept>) -> MutexGuard<'_, Kept> {
    kept.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Somebody who asks to be let in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub caller: Caller,
    /// The code their screen shows too.
    pub code: RequestCode,
    pub person: Person,
}

/// Somebody the host let in, still or no longer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Participant {
    pub id: ParticipantId,
    pub name: String,
    /// The code of the request they came in with.
    pub code: Option<RequestCode>,
    pub access: Access,
    pub is_removed: bool,
    /// Whether they come back by themselves. After the end of the session they ask again, with a
    /// new code.
    pub can_return: bool,
    pub is_connected: bool,
}

/// One of the ways guests come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    /// The signaling service of the settings.
    Internet,
    /// This device, for others on the local network.
    LocalNetwork,
}

/// What a host's user has to hear at once. The rest is read from the session.
#[derive(Debug)]
pub enum HostNews {
    /// Somebody else uses the first half of the code, so there is a new one.
    CodeChanged,
    /// The code was closed after many tries with a wrong ending.
    CodeClosed,
    /// The project received entries, so it may have changed.
    Received,
    /// What others show without saving it changed.
    UnsavedChanged,
    /// A file of a guest could not be stored. It is tried again.
    FileNotStored(io::Error),
    /// The exchange with this participant ended for another reason than a lost connection.
    Ended(ParticipantId, LinkError),
}

/// Why a guest was not let in.
#[derive(Debug, thiserror::Error)]
pub enum NotLetIn {
    #[error(transparent)]
    Gone(#[from] NotAdmitted),
    #[error(transparent)]
    Refused(#[from] AdmitError),
    #[error("Who is in the session could not be stored: {0}")]
    Format(#[from] project::ToBytesError),
}

/// Error of a change to a session another window hosts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("Another window of Hinagata hosts the session of this project, or of a copy of it. Change it there, or close that window to go on here.")]
pub struct HostedElsewhere;

/// Why a session did not start.
#[derive(Debug, thiserror::Error)]
pub enum NotStarted {
    #[error(transparent)]
    Elsewhere(#[from] HostedElsewhere),
    #[error("The last end of this session could not be read: {0}")]
    LastEnd(#[from] io::Error),
    #[error("The session could not be stored: {0}")]
    Format(#[from] project::ToBytesError),
}

/// Why this window does not host its session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Elsewhere {
    /// Another window hosted it when this one wanted to.
    Held,
    /// Another window wrote the file after this one read it, and this one never did.
    Outdated,
    /// Another window took it over from this one.
    Taken,
}

/// What an exchange takes of what arrived.
#[derive(Clone, Copy)]
enum Reads {
    All,
    Nothing,
}

/// A connection that leaves what arrived unread.
struct Unread<'a>(&'a mut dyn Transport);

impl Transport for Unread<'_> {
    fn ready(&mut self) -> bool {
        self.0.ready()
    }

    fn send(&mut self, channel: Channel, frame: Vec<u8>) -> Result<(), Disconnected> {
        self.0.send(channel, frame)
    }

    fn receive(&mut self) -> Result<Option<(Channel, Vec<u8>)>, Disconnected> {
        Ok(None)
    }
}

/// The session of a project of this device, running or ended a while ago.
pub struct HostSession {
    hosting: Hosting,
    kept: Arc<Mutex<Kept>>,
    /// There while the project is lent.
    peer: Option<Peer>,
    /// Who is connected, with the exchange once the project is there.
    connected: BTreeMap<Uuid, Option<LinkId>>,
    requests: Vec<Request>,
    services: BTreeMap<Via, ServiceState>,
    /// Held as long as this window hosts one that runs, so no other one does.
    hold: Option<Hold>,
    /// What it holds.
    lock: PathBuf,
    elsewhere: Option<Elsewhere>,
    looked: Instant,
    since: Instant,
    #[cfg(not(target_arch = "wasm32"))]
    nearby: Option<Arc<connection::Nearby>>,
}

impl HostSession {
    /// Starts a session of `me` for the project in the folder `folder`, in place of one
    /// [`HostSession::resume`] did not go on with.
    ///
    /// # Errors
    /// Returns [`NotStarted`] when another window hosts it, its last end cannot be read,
    /// or what it keeps does not serialize.
    pub fn start(
        device: &mut Device,
        folder: &Path,
        me: Person,
        project: &Project,
    ) -> Result<Self, NotStarted> {
        let left = storage::fs::store().read(&storage::layout::host_state_path(folder));
        let before = left.as_ref().ok().and_then(|left| {
            let file: File<HostState> = read_state(left, VERSION).ok()?;
            (file.project == project.uuid()).then_some(file)
        });
        // Also of a session somebody else hosted.
        let mut withheld = GuestSession::withheld_in(folder, project.uuid());
        withheld.extend(before.iter().flat_map(|file| &file.withheld));
        // Guests of an earlier session know this host again.
        let before = before
            .filter(|file| file.user == me.user)
            .and_then(|file| file.session.key().cloned());
        let kept = Kept {
            folder: folder.to_path_buf(),
            project: project.uuid(),
            user: me.user,
            generation: generation(
                &storage::layout::hosting_path(&device.root, project.uuid())
                    .with_extension(END_MARKER),
            )?,
            ending: None,
            admission: Admission::new(project).to_bytes()?,
            codes: BTreeMap::new(),
            withheld,
            written: 0,
            base: left.ok().as_deref().map(Revision::of),
            creating: None,
            ownership: Ownership::Starting,
            replaced: false,
            writing: None,
            retry: None,
        };
        let host = match before {
            Some(key) => Host::known_by(key, me.name, now_secs()),
            None => Host::new(me.name, now_secs()),
        };
        let session = Self::run(device, host, kept, None);
        if session.is_elsewhere() {
            return Err(HostedElsewhere.into());
        }
        Ok(session)
    }

    /// Goes on with the session `me` hosted for the project in the folder `folder`, or `None` when
    /// there is none, or one of another install, whose folder was copied here. An ended session
    /// never reaches a service, even from a backup of this folder.
    ///
    /// While another window hosts it this one is [`HostSession::is_elsewhere`]. For a project
    /// that is open already the caller passes what [`Device::hold`] gave it before it read what
    /// other windows stored. Guests would else be refused what the user wrote there.
    ///
    /// # Errors
    /// Returns [`ReadStateError`] for a file that does not read.
    pub fn resume(
        device: &mut Device,
        folder: &Path,
        me: Person,
        hold: Option<Hold>,
    ) -> Result<Option<Self>, ReadStateError> {
        let Some((file, base)) = read(folder)? else {
            return Ok(None);
        };
        if file.user != me.user {
            return Ok(None);
        }
        let place = storage::layout::hosting_path(&device.root, file.project);
        let marker = place.with_extension(END_MARKER);
        let last = generation(&marker)?;
        let is_unknown = file.session.key().is_none();
        let mut host = Host::with(file.session, me.name, now_secs());
        if !host.runs() || file.generation != last {
            // An older host had no marker, or the inactive file landed but the
            // marker did not. Only the original folder can finish that end.
            if !host.runs() && file.generation == last && file.folder == folder {
                if let Some(_hold) = hold.or_else(|| device.hold(file.project)) {
                    if read(folder)?.is_some_and(|(_, current)| current == base) {
                        let path = storage::layout::host_state_path(folder);
                        record_host_end(&marker, last, &path, Some(base))?;
                    }
                }
            }
            // Leave a guarded, inert record. Deleting it would let a stale guarded writer
            // recreate an active session, since a missing file accepts any revision.
            if host.runs() || !file.admission.is_empty() || !file.codes.is_empty() {
                host.end();
                let clean = File {
                    version: VERSION,
                    project: file.project,
                    user: file.user,
                    folder: file.folder,
                    written: file.written.wrapping_add(1),
                    generation: file.generation,
                    session: host.state(),
                    admission: String::new(),
                    codes: BTreeMap::new(),
                    withheld: file.withheld,
                };
                let bytes = serde_json::to_vec(&clean).map_err(|_| ReadStateError::Damaged)?;
                let path = storage::layout::host_state_path(folder);
                storage::fs::store()
                    .write_guarded(&path, &bytes, Some(base), None)
                    .map_err(io::Error::other)?;
            }
            return Ok(None);
        }
        let admission = data_encoding::BASE64.decode(file.admission.as_bytes());
        let kept = Kept {
            folder: folder.to_path_buf(),
            project: file.project,
            user: file.user,
            generation: file.generation,
            ending: None,
            admission: admission.map_err(|_| ReadStateError::Damaged)?,
            codes: file.codes,
            withheld: file.withheld,
            written: file.written,
            base: Some(base),
            creating: None,
            ownership: Ownership::Resuming,
            replaced: false,
            writing: None,
            retry: None,
        };
        // A legacy pass may lack the removal flag. Recover it before answering
        // any introductions, even while the project is closed.
        let project = Project::new().as_project(kept.project);
        if let Ok(admission) =
            Admission::from_bytes(&kept.admission, &project, &project::ModuleRegistry::new())
        {
            for (id, who) in admission.participants() {
                // Nothing is listening yet. The next normal write keeps the change.
                if who.is_removed() {
                    host.remove(id.uuid());
                }
                if let Ok(name) = Name::try_from(who.name.clone()) {
                    host.was_called(id.uuid(), name);
                }
            }
        }
        let mut session = Self::run(device, host, kept, hold);
        if is_unknown && !session.is_elsewhere() {
            // Guests keep the new key, so it has to last.
            session.hosting.change(|_| vec![HostStep::Store]);
        }
        Ok(Some(session))
    }

    /// The project whose session the folder `folder` keeps.
    #[must_use]
    pub fn project_in(folder: &Path) -> Option<Uuid> {
        read(folder)
            .ok()
            .flatten()
            .filter(|(file, _)| file.session.runs())
            .map(|(file, _)| file.project)
    }

    /// Whether the folder `folder` had its session at this place already, so it is no copy of
    /// another one.
    #[must_use]
    pub fn was_in(folder: &Path) -> bool {
        read(folder).is_ok_and(|read| read.is_some_and(|(file, _)| file.folder == folder))
    }

    fn run(device: &mut Device, host: Host, kept: Kept, hold: Option<Hold>) -> Self {
        let place = storage::layout::hosting_path(&device.root, kept.project);
        let hold = hold.or_else(|| device.hold(kept.project));
        let kept = Arc::new(Mutex::new(kept));
        let keep = Arc::clone(&kept);
        let store: Store = Box::new(move |session| lock(&keep).store(session));
        let (network, relay) = (device.network.clone(), device.settings.relay.clone());
        let mut session = Self {
            hosting: Hosting::new(host, network, relay, store),
            kept,
            peer: None,
            connected: BTreeMap::new(),
            requests: Vec::new(),
            services: BTreeMap::new(),
            elsewhere: hold.is_none().then_some(Elsewhere::Held),
            hold,
            lock: place,
            looked: Instant::now(),
            since: Instant::now(),
            #[cfg(not(target_arch = "wasm32"))]
            nearby: None,
        };
        session.listen(device);
        session
    }

    /// Waits for guests where the settings of `device` say, also after they changed. Who is
    /// connected stays on the way they came.
    pub fn listen(&mut self, device: &mut Device) {
        if self.is_elsewhere() || !self.runs() {
            return;
        }
        self.hosting.use_relay(device.settings.relay.clone());
        self.services.clear();
        match &device.settings.service {
            Some(address) if !device.settings.needs_relay_password() => {
                self.hosting.listen(INTERNET, address.clone());
            }
            _ => self.hosting.leave(INTERNET),
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.nearby = device.nearby();
            match &self.nearby {
                Some(nearby) => {
                    let address = nearby.address().clone();
                    self.hosting.listen_nearby(NEARBY, address, nearby.name());
                }
                None => self.hosting.leave(NEARBY),
            }
        }
    }

    /// Whether it runs, or ended.
    #[must_use]
    pub const fn runs(&self) -> bool {
        self.hosting.host().runs()
    }

    /// Remains only for local retries while an end is being stored.
    #[must_use]
    pub fn is_needed(&self) -> bool {
        self.runs() || self.hosting.storing()
    }

    /// Whether another window has the session. This one does nothing then, so the caller refuses
    /// changes to it with [`HostedElsewhere`].
    #[must_use]
    pub const fn is_elsewhere(&self) -> bool {
        self.elsewhere.is_some()
    }

    /// Whether the window that has the session may be gone by itself, for which the caller asks
    /// [`HostSession::is_free`] from time to time.
    #[must_use]
    pub const fn waits(&self) -> bool {
        matches!(self.elsewhere, Some(Elsewhere::Held | Elsewhere::Outdated))
    }

    /// Whether this window may host the session after another one did. The caller then reads what
    /// that one stored of the project, drops this and calls [`HostSession::resume`].
    pub fn is_free(&mut self) -> bool {
        match self.elsewhere {
            Some(Elsewhere::Outdated) => true,
            Some(Elsewhere::Held) if self.looked.elapsed() >= LOOK_AGAIN => {
                self.looked = Instant::now();
                storage::fs::store().hold(&self.lock).is_some()
            }
            _ => false,
        }
    }

    /// Notes that a browser did not store the file, since another tab had written it.
    pub fn note_replaced(&mut self) {
        let mut kept = lock(&self.kept);
        // Else it is told of a write whose result is known.
        kept.replaced |= kept.writing.is_some();
    }

    /// Leaves the session to the window that has it. Its guests look for that one.
    fn leave_to(&mut self, elsewhere: Elsewhere) {
        self.hosting.stop();
        self.leave_all();
        self.requests.clear();
        self.services.clear();
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.nearby = None;
        }
        self.hold = None;
        self.elsewhere = Some(elsewhere);
    }

    /// The project the session is about.
    #[must_use]
    pub fn project(&self) -> Uuid {
        lock(&self.kept).project
    }

    #[must_use]
    pub const fn code(&self) -> Option<&Code> {
        self.hosting.host().code()
    }

    #[must_use]
    pub fn requests(&self) -> &[Request] {
        &self.requests
    }

    /// How it stands with the ways guests come, once that is known.
    pub fn services(&self) -> impl Iterator<Item = (Service, ServiceState)> + '_ {
        self.services.iter().map(|(via, state)| {
            let service = if *via == INTERNET {
                Service::Internet
            } else {
                Service::LocalNetwork
            };
            (service, *state)
        })
    }

    /// Why nothing goes on, while what changed can't be stored.
    #[must_use]
    pub fn not_stored(&self) -> Option<String> {
        let kept = lock(&self.kept);
        let slow = kept.writing.as_ref();
        let slow = slow.filter(|(_, since)| !self.runs() || since.elapsed() >= SLOW);
        let slow = slow.map(|_| "The browser did not store it yet.".to_owned());
        kept.retry.clone().or(slow)
    }

    /// Everybody who was let in, without those who came back as somebody new. Nobody while the
    /// project was not lent yet.
    #[must_use]
    pub fn participants(&self) -> Vec<Participant> {
        let admission = self.peer.as_ref().and_then(Peer::admission);
        let known = admission.map(Admission::participants);
        let kept = lock(&self.kept);
        let known = known.into_iter().flatten();
        let still = known.filter(|(_, who)| !who.is_replaced());
        still
            .map(|(id, who)| Participant {
                id,
                name: who.name.clone(),
                code: kept.codes.get(&id.uuid()).cloned(),
                access: who.access(),
                is_removed: who.is_removed(),
                can_return: !who.is_removed() && self.hosting.host().lets_back(id.uuid()),
                is_connected: self.connected.contains_key(&id.uuid()),
            })
            .collect()
    }

    /// What the exchange with everybody goes over, such as to show what they draw.
    #[must_use]
    pub const fn peer(&self) -> Option<&Peer> {
        self.peer.as_ref()
    }

    /// Like [`HostSession::peer`], to show others what is drawn here.
    pub const fn peer_mut(&mut self) -> Option<&mut Peer> {
        self.peer.as_mut()
    }

    /// Follows the project folder to `folder`, where it moved with everything in it.
    pub fn move_to(&mut self, folder: PathBuf) {
        lock(&self.kept).folder = folder;
        self.hosting.change(|_| vec![HostStep::Store]);
    }

    /// Calls the host `name` from now on, which guests see when they connect.
    pub fn rename(&mut self, name: Name) {
        self.hosting.change(|host| {
            host.rename(name);
            Vec::new()
        });
    }

    /// Lets go of the project, which the caller closes. Nobody is connected then until it is lent
    /// again. On desktop, retries a failed write once unless another window hosts the project.
    pub fn release(&mut self) {
        if self.peer.is_some() {
            self.hosting.change(Host::disconnect_all);
        }
        self.leave_all();
        #[cfg(not(target_arch = "wasm32"))]
        if self.peer.is_some() && !self.is_elsewhere() {
            self.retry_on_release();
        }
        self.peer = None;
    }

    /// The last pump can be in the same second as a failed write, before the next retry.
    #[cfg(not(target_arch = "wasm32"))]
    fn retry_on_release(&self) {
        if self.hold.is_none() {
            return;
        }
        let mut kept = lock(&self.kept);
        if kept.retry.is_none() || kept.replaced || kept.writing.is_some() {
            return;
        }
        let result = kept.write(self.hosting.host().state());
        kept.note(&result);
        drop(kept);
        if let Err(error) = result {
            log::error!("storing a session on close failed: {error}");
        }
    }

    /// Takes the project of the session.
    ///
    /// # Errors
    /// Returns [`ReadStateError`] when who was let in does not read, or is of another project.
    fn attach(&mut self, local: &Local) -> Result<(), ReadStateError> {
        if self.peer.is_none() {
            let bytes = lock(&self.kept).admission.clone();
            // Like the outer file, this record holds secrets which a JSON error can repeat.
            let admission = Admission::from_bytes(&bytes, local.project, local.reg).map_err(
                |error| match error {
                    project::ReadBesideError::Body(project::FromBytesError::Json(_)) => {
                        ReadStateError::Damaged
                    }
                    other => other.into(),
                },
            )?;
            let mut peer = Peer::new(local.reg);
            peer.host(admission);
            peer.withhold(lock(&self.kept).withheld.iter().copied());
            self.peer = Some(peer);
        }
        Ok(())
    }

    /// Does what there is to do. The caller calls it when the [`Device`] wakes it, when the project
    /// changed or was stored, and about once a second. It lends the project while the session runs.
    ///
    /// # Errors
    /// Returns [`ReadStateError`] when the session can't go on with this project.
    pub fn pump(&mut self, mut local: Option<&mut Local>) -> Result<Vec<HostNews>, ReadStateError> {
        let mut news = Vec::new();
        if self.is_elsewhere() {
            return Ok(news);
        }
        // The last pump after End only flushes the write. Keep the final
        // participant list and any retry until the project is released.
        if self.runs() {
            if let Some(local) = local.as_deref() {
                self.attach(local)?;
            } else if self.peer.is_some() {
                self.release();
            }
        }
        lock(&self.kept).finish(self.runs());
        if self.look_for_another() {
            return Ok(news);
        }
        // First, since what follows may end a connection.
        self.exchange(local.as_deref_mut(), Reads::All, &mut news);
        if self.is_elsewhere() {
            return Ok(news);
        }
        let events = {
            let admission = self.peer.as_ref().and_then(Peer::admission);
            self.hosting.pump_with(now_secs(), |id, user, keys| {
                let who =
                    admission.and_then(|record| record.participant(ParticipantId::from_uuid(id)));
                let Some(who) = who.filter(|who| who.user.uuid() == user && !who.is_replaced())
                else {
                    return Return::Retry;
                };
                let Some(project) = local.as_deref() else {
                    return Return::Retry;
                };
                match (who.is_removed(), keys) {
                    (false, None) => Return::Admit,
                    (true, None) => Return::Removed,
                    (true, Some(keys)) => Return::Receipts(receipts(project, who.user, keys)),
                    (false, Some(_)) => Return::Retry,
                }
            })
        };
        if !self.is_needed() {
            self.hold = None;
        }
        for event in events {
            self.take(event, &mut news);
        }
        if !self.look_for_another() {
            self.exchange(local, Reads::All, &mut news);
        }
        Ok(news)
    }

    /// Leaves the session to another window once that wrote the file. Returns whether another one
    /// has it.
    fn look_for_another(&mut self) -> bool {
        let (replaced, wrote) = {
            let kept = lock(&self.kept);
            (
                kept.replaced,
                matches!(kept.ownership, Ownership::Confirmed(_)),
            )
        };
        if replaced && !self.is_elsewhere() {
            self.leave_to(if wrote || !self.runs() {
                Elsewhere::Taken
            } else {
                Elsewhere::Outdated
            });
        }
        self.is_elsewhere()
    }

    fn take(&mut self, event: HostEvent, news: &mut Vec<HostNews>) {
        match event {
            HostEvent::Asks {
                caller,
                code,
                person,
            } => {
                let code = RequestCode(code.text());
                self.requests.push(Request {
                    caller,
                    code,
                    person,
                });
            }
            HostEvent::Withdrawn(caller) => {
                self.requests.retain(|request| request.caller != caller);
            }
            HostEvent::Connected { participant, .. } => {
                self.leave(participant);
                self.connected.insert(participant, None);
            }
            HostEvent::Disconnected { participant } => self.leave(participant),
            HostEvent::Service { via, state } => {
                self.services.insert(via, state);
            }
            HostEvent::CodeChanged => news.push(HostNews::CodeChanged),
            HostEvent::CodeClosed => news.push(HostNews::CodeClosed),
            HostEvent::Elsewhere => self.leave_to(Elsewhere::Taken),
            HostEvent::NotStored(error) => log::error!("storing a session failed: {error}"),
        }
    }

    fn leave_all(&mut self) {
        while let Some(participant) = self.connected.keys().next().copied() {
            self.leave(participant);
        }
    }

    fn leave(&mut self, participant: Uuid) {
        if let Some(Some(link)) = self.connected.remove(&participant) {
            if let Some(peer) = &mut self.peer {
                peer.disconnect(link);
            }
        }
    }

    /// A direct link survives losing the service, including its takeover
    /// notice. Check the owner even when this window has no write pending.
    fn can_exchange(&mut self) -> bool {
        if self.connected.is_empty() {
            return false;
        }
        let kept = lock(&self.kept);
        match kept.can_notify(&self.lock.with_extension(END_MARKER)) {
            // A deleted project can still send End, but no more edits.
            Ok(true) => return storage::fs::store().exists(&kept.folder),
            // A read failure pauses the exchange. Keep the hold and any
            // pending End so a later pump can still write it.
            Err(_) => return false,
            Ok(false) => {}
        }
        #[cfg(target_arch = "wasm32")]
        if !kept.replaced {
            drop(kept);
            // The notice may be gone because our own write is in flight,
            // or another tab's transaction may still abort. Pause both
            // directions until a guarded write settles the question.
            if !self.hosting.storing() {
                self.hosting.change(|_| vec![HostStep::Store]);
            }
            return false;
        }
        drop(kept);
        self.leave_to(Elsewhere::Taken);
        false
    }

    /// Moves what everybody who is connected wrote, without waiting.
    /// Returns false if the caller must not drain any more messages.
    fn exchange(
        &mut self,
        local: Option<&mut Local>,
        reads: Reads,
        news: &mut Vec<HostNews>,
    ) -> bool {
        if !self.can_exchange() {
            return false;
        }
        let (Some(local), Some(peer)) = (local, &mut self.peer) else {
            return false;
        };
        let now = u64::try_from(self.since.elapsed().as_millis()).unwrap_or(u64::MAX);
        let mut over = Vec::new();
        for (participant, place) in &mut self.connected {
            let Some(connection) = self.hosting.connection(*participant) else {
                continue;
            };
            let who = ParticipantId::from_uuid(*participant);
            let link = *place.get_or_insert_with(|| {
                let link = peer.connect();
                peer.share_with(link, who);
                link
            });
            let mut unread = Unread(connection);
            let connection: &mut dyn Transport = match reads {
                Reads::All => unread.0,
                Reads::Nothing => &mut unread,
            };
            for event in peer.pump(link, connection, Some(local), now) {
                news.push(match event {
                    Event::Received(_) => HostNews::Received,
                    Event::UnsavedChanged => HostNews::UnsavedChanged,
                    Event::FileNotStored(_, error) => HostNews::FileNotStored(error),
                    // `hosting` tells a lost connection too, once it read the last message.
                    Event::Ended(LinkError::Disconnected(Disconnected))
                    | Event::Agreed
                    | Event::Shared { .. }
                    | Event::Granted { .. }
                    | Event::Refused => continue,
                    Event::Ended(error) => {
                        over.push(*participant);
                        HostNews::Ended(who, error)
                    }
                });
            }
        }
        if self.hosting.host().runs() && lock(&self.kept).withheld != *peer.withheld() {
            // Before the project is stored with the entries that name them.
            let withheld = peer.withheld().clone();
            lock(&self.kept).withheld = withheld;
            self.hosting.change(|_| vec![HostStep::Store]);
        }
        for participant in over {
            self.hosting.disconnect(participant);
            self.leave(participant);
        }
        true
    }

    /// Takes all that arrived, for a second at most, before the session ends for somebody or
    /// everybody. The caller then has the project replay and store it and ends the session, which
    /// tells them that their last changes are stored.
    pub fn take_rest(&mut self, local: &mut Local) -> Vec<HostNews> {
        let mut news = Vec::new();
        let start = Instant::now();
        while start.elapsed() < LAST_PUMPS {
            if !self.exchange(Some(local), Reads::All, &mut news) || !self.has_message() {
                break;
            }
        }
        news
    }

    /// Whether something a guest sent was not read yet.
    pub fn has_message(&mut self) -> bool {
        let mut connected = self.connected.keys();
        connected.any(|who| {
            let connection = self.hosting.connection(*who);
            connection.is_some_and(|connection| connection.has_message())
        })
    }

    /// Lets the person `caller` is from in, who may do what `access` says. They get the
    /// project under the name `title`.
    ///
    /// Somebody whose user id is known already comes in only as `the_same`, once the host's user
    /// said that they are. Then the access they had before ends.
    ///
    /// # Errors
    /// Returns [`NotLetIn`] and lets nobody in.
    ///
    /// # Panics
    /// Panics when `local` is of another project than the session.
    pub fn admit(
        &mut self,
        caller: Caller,
        access: Access,
        the_same: bool,
        title: &str,
        local: &Local,
    ) -> Result<ParticipantId, NotLetIn> {
        if !self.runs() {
            return Err(NotAdmitted::Gone.into());
        }
        self.attach(local)
            .expect("the session was pumped with this project");
        let mut requests = self.requests.iter();
        let request = requests.find(|request| request.caller == caller);
        let request = request.ok_or(NotAdmitted::Gone)?.clone();
        let admission = self.peer.as_mut().and_then(Peer::admission_mut);
        let admission = admission.expect("a host has one");
        let mut changed = admission.clone();
        let (user, name) = (
            UserId::from_uuid(request.person.user),
            request.person.name.as_str().to_owned(),
        );
        let id = if the_same {
            changed.replace(local.project, user, name, access)?
        } else {
            changed.admit(local.project, user, name, access)?
        };
        let bytes = changed.to_bytes()?;
        self.hosting
            .admit(request.caller, id.uuid(), as_name(title))?;
        let before = admission
            .participants()
            .filter(|(_, who)| who.user == user && !who.is_replaced());
        let before: Vec<_> = before.map(|(id, _)| id.uuid()).collect();
        *admission = changed;
        {
            let mut kept = lock(&self.kept);
            kept.admission = bytes;
            kept.codes.insert(id.uuid(), request.code);
            for old in &before {
                kept.codes.remove(old);
            }
        }
        for old in before {
            // The old pass still needs a final answer, even after a restart.
            self.guard_revocation(old);
            self.hosting.change(|host| host.retire(old));
        }
        self.requests.retain(|other| other.caller != request.caller);
        Ok(id)
    }

    /// Even a guest who hasn't opened a direct connection could still
    /// be waiting for approval. A stale refusal would end their session
    /// with the new host. Close silently until the guarded write succeeds.
    fn guard_revocation(&mut self, participant: Uuid) {
        if !lock(&self.kept)
            .can_notify(&self.lock.with_extension(END_MARKER))
            .unwrap_or(false)
        {
            self.hosting
                .change(|host| host.disconnect_participant(participant));
        }
    }

    /// Does not let the person `caller` is from in.
    pub fn decline(&mut self, caller: Caller) {
        self.requests.retain(|request| request.caller != caller);
        self.hosting.decline(caller);
    }

    /// Changes who may write what. The caller queues a store with the matching pass state.
    fn change_admission(&mut self, change: impl FnOnce(&mut Admission)) {
        if !self.runs() {
            return;
        }
        let Some(admission) = self.peer.as_mut().and_then(Peer::admission_mut) else {
            return;
        };
        change(admission);
        match admission.to_bytes() {
            Ok(bytes) => lock(&self.kept).admission = bytes,
            Err(e) => log::error!("storing who is in a session failed: {e}"),
        }
    }

    /// Changes what `who` may write from now on.
    pub fn set_access(&mut self, who: ParticipantId, access: Access) {
        self.change_admission(|admission| admission.set_access(who, access));
        self.hosting.change(|_| vec![HostStep::Store]);
    }

    /// Ends the access of `who`, whose changes that arrived stay, best after
    /// [`HostSession::take_rest`]. It reads nothing more, since what arrives now would be told as
    /// held before any file has it.
    pub fn remove(&mut self, who: ParticipantId, local: &mut Local) -> Vec<HostNews> {
        // Remove can precede the first pump after reopening a project.
        // Even if the admission is unreadable, still close the connections.
        if let Err(error) = self.attach(local) {
            log::error!("reading who is in a session failed: {error}");
        }
        let mut news = Vec::new();
        self.exchange(Some(local), Reads::Nothing, &mut news);
        if self.is_elsewhere() {
            return news;
        }
        self.guard_revocation(who.uuid());
        self.change_admission(|admission| admission.remove(who));
        self.hosting.change(|host| host.remove(who.uuid()));
        news
    }

    /// Replaces the invitation of a running session. After End use [`Self::start`].
    pub fn replace_code(&mut self) {
        if self.runs() && !self.is_elsewhere() {
            self.hosting.change(Host::new_code);
        }
    }

    /// Ends the session for everyone, best after [`HostSession::take_rest`], and like
    /// [`HostSession::remove`] reads nothing more. Only connected guests can hear the notice.
    pub fn end(&mut self, local: &mut Local) -> Vec<HostNews> {
        let mut news = Vec::new();
        self.exchange(Some(local), Reads::Nothing, &mut news);
        self.shutdown();
        news
    }

    /// Ends even when the project is no longer available to lend.
    pub fn shutdown(&mut self) {
        if self.is_elsewhere() || !self.runs() {
            return;
        }
        let marker = self.lock.with_extension(END_MARKER);
        let notify = lock(&self.kept).can_notify(&marker).unwrap_or(false);
        self.hosting.change(|host| {
            let mut steps = host.end();
            if !notify {
                // Hosting drops all connections either way. The guarded
                // writes still decide whether this window can retire the file.
                steps.retain(|step| matches!(step, HostStep::Store));
            }
            steps
        });
        self.leave_all();
        self.requests.clear();
        self.services.clear();
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.nearby = None;
        }
        let mut kept = lock(&self.kept);
        kept.codes.clear();
        kept.admission.clear();
        // A new session may still lose its first write. The queued end runs
        // after that result, and only the winner may advance the marker.
        if kept.ownership == Ownership::Starting && kept.writing.is_none() {
            kept.retry = None;
            self.hosting.stop();
            self.hold = None;
            return;
        }
        // An in-flight host write can still lose, even with the same bytes
        // as a competing resume. Other project saves need not hold up End.
        kept.ending = Some(marker);
        let store = storage::fs::store();
        let exists = store.exists(&kept.folder);
        let settled = matches!(kept.ownership, Ownership::Confirmed(_))
            && (!exists || !store.unsettled(&storage::layout::host_state_path(&kept.folder)));
        if !kept.replaced && (kept.writing.is_none() || settled) {
            let _ = kept.mark_end();
        }
        drop(kept);
        if exists {
            // Do not wait for the next app tick to replace the active file.
            let _ = self.pump(None);
        }
    }
}

/// Only the intersection of the inquiry and the authenticated writer's entries.
/// A key of somebody else gets the very same answer as one we never saw.
fn receipts(local: &Local, user: UserId, keys: &Inquiry) -> Vec<Receipt> {
    let log = local.project.log();
    let entries = || log.iter().chain(local.project.waiting());
    let own: HashSet<_> = entries()
        .filter_map(|entry| match entry.payload() {
            LogPayload::NewSession { user: writer, .. } if *writer == user => {
                Some(entry.key().session)
            }
            _ => None,
        })
        .collect();
    let keys = keys.0.iter().map(|&(lamport, session)| LogKey {
        lamport,
        session: SessionId::from_uuid(session),
    });
    let mut answers: HashMap<_, _> = keys.clone().map(|key| (key, Receipt::Refused)).collect();
    for (index, entry) in entries().enumerate() {
        let key = entry.key();
        if let Some(answer) = answers.get_mut(&key).filter(|_| own.contains(&key.session)) {
            *answer = if index < local.stored.min(log.len()) {
                Receipt::Stored
            } else {
                Receipt::Held
            };
        }
    }
    keys.map(|key| answers[&key]).collect()
}

/// The name of a project as it stands in a message, shortened when it is too long for one.
fn as_name(title: &str) -> Name {
    let short: String = title.chars().take(MAX_NAME).collect();
    Name::try_from(short)
        .or_else(|_| Name::try_from("Project".to_owned()))
        .expect("the word is a name")
}
