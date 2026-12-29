//! The session of a project of this device.

use crate::{read_state, Device, ReadStateError, RequestCode};
use connection::{HostEvent, Hosting, ServiceState, Store, Stored};
use joining::{Caller, Code, Host, HostState, HostStep, Name, NotAdmitted, Person, Via, MAX_NAME};
use project::{Access, Admission, AdmitError, ParticipantId, Project, ProjectSource, UserId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use storage::fs::{Hold, Revision};
use storage::layout::now_secs;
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
    session: S,
    /// What [`Admission::to_bytes`] gives, in base64.
    admission: String,
    /// The request codes people were admitted with, by participant.
    codes: BTreeMap<Uuid, RequestCode>,
}

/// A failed write that `Hosting` still has queued.
enum Retry {
    Failed(String),
    /// Release saved it, but a later pump can still try the queued write.
    #[cfg(not(target_arch = "wasm32"))]
    SavedOnRelease,
}

/// What the file holds beside the state of `joining`, and how its last write went.
struct Kept {
    folder: PathBuf,
    project: Uuid,
    user: Uuid,
    admission: Vec<u8>,
    codes: BTreeMap<Uuid, RequestCode>,
    written: u64,
    /// The file as this window last read or wrote it, `None` before there is one.
    base: Option<Revision>,
    /// The first file, while a browser finds out whether another tab made one.
    creating: Option<Vec<u8>>,
    /// Whether a write of this window went through.
    wrote: bool,
    /// Another window wrote the file since this one did.
    replaced: bool,
    /// Told once the browser stored the file, which began then.
    writing: Option<(Sender<io::Result<()>>, Instant)>,
    retry: Option<Retry>,
}

impl Kept {
    /// Writes the file unless another window did meanwhile.
    fn write(&mut self, session: &HostState) -> io::Result<()> {
        self.written += 1;
        let file = File {
            version: VERSION,
            project: self.project,
            user: self.user,
            folder: self.folder.clone(),
            written: self.written,
            session,
            admission: data_encoding::BASE64.encode(&self.admission),
            codes: self.codes.clone(),
        };
        let bytes = serde_json::to_vec(&file)?;
        let Some(base) = self.base else {
            return self.create(bytes);
        };
        let path = storage::layout::host_state_path(&self.folder);
        let written = storage::fs::store().write_guarded(&path, &bytes, Some(base), None);
        if !written.map_err(io::Error::other)? {
            return Err(self.refused());
        }
        self.base = Some(Revision::of(&bytes));
        Ok(())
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
        self.wrote |= result.is_ok();
        self.retry = result.as_ref().err().map(|e| Retry::Failed(e.to_string()));
    }

    /// Says that the browser stored the file, once it stored everything. A write that failed stays
    /// under way there until it worked.
    fn finish(&mut self) {
        if self.writing.is_none() {
            return;
        }
        let created = self.creating.take().map(|bytes| self.create(bytes));
        let result = created.unwrap_or(Ok(()));
        if result.is_ok() && (self.creating.is_some() || storage::fs::store().busy()) {
            return;
        }
        self.note(&result);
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
    /// Returns [`NotStarted`] when another window hosts it, or what it keeps does not serialize.
    pub fn start(
        device: &mut Device,
        folder: &Path,
        me: Person,
        project: &Project,
    ) -> Result<Self, NotStarted> {
        let left = storage::fs::store().read(&storage::layout::host_state_path(folder));
        let kept = Kept {
            folder: folder.to_path_buf(),
            project: project.uuid(),
            user: me.user,
            admission: Admission::new(project).to_bytes()?,
            codes: BTreeMap::new(),
            written: 0,
            base: left.ok().as_deref().map(Revision::of),
            creating: None,
            wrote: false,
            replaced: false,
            writing: None,
            retry: None,
        };
        let session = Self::run(device, Host::new(me.name, now_secs()), kept, None);
        if session.is_elsewhere() {
            return Err(HostedElsewhere.into());
        }
        Ok(session)
    }

    /// Goes on with the session `me` hosted for the project in the folder `folder`, or `None` when
    /// there is none, or one of another install, whose folder was copied here. It also answers
    /// those who still come to one that ended.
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
        let admission = data_encoding::BASE64.decode(file.admission.as_bytes());
        let kept = Kept {
            folder: folder.to_path_buf(),
            project: file.project,
            user: file.user,
            admission: admission.map_err(|_| ReadStateError::Damaged)?,
            codes: file.codes,
            written: file.written,
            base: Some(base),
            creating: None,
            wrote: false,
            replaced: false,
            writing: None,
            retry: None,
        };
        let host = Host::with(file.session, me.name, now_secs());
        Ok(Some(Self::run(device, host, kept, hold)))
    }

    /// The project whose session the folder `folder` keeps.
    #[must_use]
    pub fn project_in(folder: &Path) -> Option<Uuid> {
        read(folder).ok().flatten().map(|(file, _)| file.project)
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
        let runs = host.runs();
        let mut session = Self {
            hosting: Hosting::new(host, network, relay, store),
            kept,
            peer: None,
            connected: BTreeMap::new(),
            requests: Vec::new(),
            services: BTreeMap::new(),
            elsewhere: hold.is_none().then_some(Elsewhere::Held),
            hold: hold.filter(|_| runs),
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
        if self.is_elsewhere() {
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

    /// Whether anybody may still come, also to hear that it ended. One nobody needs any more is
    /// dropped with its file ([`HostSession::forget`]).
    #[must_use]
    pub const fn is_needed(&self) -> bool {
        self.hosting.host().is_needed()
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
        let slow = slow.filter(|(_, since)| since.elapsed() >= SLOW);
        let slow = slow.map(|_| "The browser did not store it yet.".to_owned());
        match &kept.retry {
            Some(Retry::Failed(why)) => Some(why.clone()),
            _ => slow,
        }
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
        for participant in self.connected.keys() {
            self.hosting.disconnect(*participant);
        }
        self.leave_all();
        #[cfg(not(target_arch = "wasm32"))]
        if self.peer.is_some() && !self.is_elsewhere() {
            self.retry_on_release();
        }
        self.peer = None;
    }

    /// End let go of the hold. A retry can come before the next check for another window.
    #[cfg(not(target_arch = "wasm32"))]
    fn hold_for_retry(&self) -> Result<Option<Hold>, HostedElsewhere> {
        if self.hold.is_some() || lock(&self.kept).retry.is_none() {
            return Ok(None);
        }
        storage::fs::store()
            .hold(&self.lock)
            .map(Some)
            .ok_or(HostedElsewhere)
    }

    /// The last pump can be in the same second as a failed write, before the next retry.
    #[cfg(not(target_arch = "wasm32"))]
    fn retry_on_release(&self) {
        let Ok(_hold) = self.hold_for_retry() else {
            return;
        };
        let mut kept = lock(&self.kept);
        if !matches!(kept.retry, Some(Retry::Failed(_))) || kept.replaced || kept.writing.is_some()
        {
            return;
        }
        let result = kept.write(self.hosting.host().state());
        kept.note(&result);
        match result {
            Ok(()) => kept.retry = Some(Retry::SavedOnRelease),
            Err(error) => log::error!("storing a session on close failed: {error}"),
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
        if let Some(local) = local.as_deref() {
            self.attach(local)?;
        }
        if self.look_for_another() {
            return Ok(news);
        }
        lock(&self.kept).finish();
        // First, since what follows may end a connection.
        self.exchange(local.as_deref_mut(), Reads::All, &mut news);
        let events = {
            #[cfg(not(target_arch = "wasm32"))]
            let Ok(_hold) = self.hold_for_retry() else {
                self.leave_to(Elsewhere::Held);
                return Ok(news);
            };
            self.hosting.pump(now_secs())
        };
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
            (kept.replaced, kept.wrote)
        };
        if replaced && !self.is_elsewhere() {
            self.leave_to(if wrote {
                Elsewhere::Taken
            } else {
                Elsewhere::Outdated
            });
        }
        // One that ended keeps nobody out, so another window may have it run again.
        if !self.is_elsewhere() && !self.runs() && self.looked.elapsed() >= LOOK_AGAIN {
            self.looked = Instant::now();
            if storage::fs::store().hold(&self.lock).is_none() {
                self.leave_to(Elsewhere::Held);
            }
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

    /// Moves what everybody who is connected wrote, without waiting.
    fn exchange(&mut self, local: Option<&mut Local>, reads: Reads, news: &mut Vec<HostNews>) {
        let (Some(local), Some(peer)) = (local, &mut self.peer) else {
            return;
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
        for participant in over {
            self.hosting.disconnect(participant);
            self.leave(participant);
        }
    }

    /// Takes all that arrived, for a second at most, before the session ends for somebody or
    /// everybody. The caller then has the project replay and store it and ends the session, which
    /// tells them that their last changes are stored.
    pub fn take_rest(&mut self, local: &mut Local) -> Vec<HostNews> {
        let mut news = Vec::new();
        let start = Instant::now();
        while start.elapsed() < LAST_PUMPS {
            self.exchange(Some(local), Reads::All, &mut news);
            if !self.has_message() {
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
        let before = admission.participants().filter(|(_, who)| who.user == user);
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
            self.hosting.change(|host| host.forget(old));
        }
        self.requests.retain(|other| other.caller != request.caller);
        Ok(id)
    }

    /// Does not let the person `caller` is from in.
    pub fn decline(&mut self, caller: Caller) {
        self.requests.retain(|request| request.caller != caller);
        self.hosting.decline(caller);
    }

    /// Changes who may write what, and stores that.
    fn change_admission(&mut self, change: impl FnOnce(&mut Admission)) {
        let Some(admission) = self.peer.as_mut().and_then(Peer::admission_mut) else {
            return;
        };
        change(admission);
        match admission.to_bytes() {
            Ok(bytes) => lock(&self.kept).admission = bytes,
            Err(e) => log::error!("storing who is in a session failed: {e}"),
        }
        self.hosting.change(|_| vec![HostStep::Store]);
    }

    /// Changes what `who` may write from now on.
    pub fn set_access(&mut self, who: ParticipantId, access: Access) {
        self.change_admission(|admission| admission.set_access(who, access));
    }

    /// Ends the access of `who`, whose changes that arrived stay, best after
    /// [`HostSession::take_rest`]. It reads nothing more, since what arrives now would be told as
    /// held before any file has it.
    pub fn remove(&mut self, who: ParticipantId, local: &mut Local) -> Vec<HostNews> {
        let mut news = Vec::new();
        self.exchange(Some(local), Reads::Nothing, &mut news);
        self.change_admission(|admission| admission.remove(who));
        self.hosting.change(|host| host.remove(who.uuid()));
        news
    }

    /// Makes a new code in place of the one there is, and has an ended session run again unless
    /// another window does.
    pub fn replace_code(&mut self) {
        if !self.is_elsewhere() && !self.runs() {
            self.hold = storage::fs::store().hold(&self.lock);
            if self.hold.is_none() {
                self.leave_to(Elsewhere::Held);
            }
        }
        if !self.is_elsewhere() {
            self.hosting.change(Host::new_code);
        }
    }

    /// Ends the session for everyone, best after [`HostSession::take_rest`], and like
    /// [`HostSession::remove`] reads nothing more. Those who were away hear so when they come back.
    pub fn end(&mut self, local: &mut Local) -> Vec<HostNews> {
        let mut news = Vec::new();
        self.exchange(Some(local), Reads::Nothing, &mut news);
        self.requests.clear();
        self.hosting.change(Host::end);
        self.hold = None;
        news
    }

    /// Removes what the project folder kept of the session.
    pub fn forget(self) {
        let path = storage::layout::host_state_path(&lock(&self.kept).folder);
        if let Err(e) = storage::fs::store().remove_file(&path) {
            log::error!("removing what an ended session kept failed: {e}");
        }
    }
}

/// The name of a project as it stands in a message, shortened when it is too long for one.
fn as_name(title: &str) -> Name {
    let short: String = title.chars().take(MAX_NAME).collect();
    Name::try_from(short)
        .or_else(|_| Name::try_from("Project".to_owned()))
        .expect("the word is a name")
}
