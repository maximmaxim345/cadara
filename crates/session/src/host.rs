//! The session of a project of this device.

use crate::{read_state, Device, ReadStateError, RequestCode};
use connection::{HostEvent, Hosting, ServiceState, Store, Stored};
use joining::{Caller, Code, Host, HostState, HostStep, Name, NotAdmitted, Person, Via, MAX_NAME};
use project::{Access, Admission, AdmitError, ParticipantId, Project, UserId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use storage::layout::now_secs;
use sync::{Disconnected, Event, LinkError, LinkId, Local, Peer};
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

/// The file a host keeps beside the project.
#[derive(Serialize, Deserialize)]
struct File<S> {
    version: u32,
    session: S,
    /// What [`Admission::to_bytes`] gives, in base64.
    admission: String,
    /// The request codes people were admitted with, by participant.
    codes: BTreeMap<Uuid, RequestCode>,
}

/// What the file holds beside the state of `joining`, and how its last write went.
struct Kept {
    folder: PathBuf,
    admission: Vec<u8>,
    codes: BTreeMap<Uuid, RequestCode>,
    /// Told once the browser stored the file, which began then.
    writing: Option<(Sender<io::Result<()>>, Instant)>,
    failure: Option<String>,
}

impl Kept {
    fn write(&self, session: &HostState) -> io::Result<()> {
        let file = File {
            version: VERSION,
            session,
            admission: data_encoding::BASE64.encode(&self.admission),
            codes: self.codes.clone(),
        };
        let path = storage::layout::host_state_path(&self.folder);
        storage::fs::store().write_atomic(&path, &serde_json::to_vec(&file)?)
    }

    fn store(&mut self, session: &HostState) -> Stored {
        match self.write(session) {
            Ok(()) if storage::fs::store().busy() => {
                let (written, later) = channel();
                self.writing = Some((written, Instant::now()));
                Stored::Later(later)
            }
            result => {
                self.failure = result.as_ref().err().map(ToString::to_string);
                Stored::Now(result)
            }
        }
    }

    /// Says that the browser stored the file, once it stored everything. A write that failed stays
    /// under way there until it worked.
    fn finish(&mut self) {
        if self.writing.is_some() && !storage::fs::store().busy() {
            if let Some((written, _)) = self.writing.take() {
                let _ = written.send(Ok(()));
            }
            self.failure = None;
        }
    }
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
    elsewhere: bool,
    since: Instant,
    #[cfg(not(target_arch = "wasm32"))]
    nearby: Option<Arc<connection::Nearby>>,
}

impl HostSession {
    /// Starts a session for the project in the folder `folder`. The host is called `name`.
    ///
    /// # Errors
    /// Returns the [`project::ToBytesError`] of what it keeps.
    pub fn start(
        device: &mut Device,
        folder: &Path,
        name: Name,
        project: &Project,
    ) -> Result<Self, project::ToBytesError> {
        let kept = Kept {
            folder: folder.to_path_buf(),
            admission: Admission::new(project).to_bytes()?,
            codes: BTreeMap::new(),
            writing: None,
            failure: None,
        };
        Ok(Self::run(device, Host::new(name, now_secs()), kept))
    }

    /// Goes on with the session the project in the folder `folder` had, or `None` when it had none.
    /// It also answers those who still come to one that ended.
    ///
    /// # Errors
    /// Returns [`ReadStateError`] for a file that does not read.
    pub fn resume(
        device: &mut Device,
        folder: &Path,
        name: Name,
    ) -> Result<Option<Self>, ReadStateError> {
        let path = storage::layout::host_state_path(folder);
        if !storage::fs::store().exists(&path) {
            return Ok(None);
        }
        let bytes = storage::fs::store().read(&path)?;
        let file: File<HostState> = read_state(&bytes, VERSION)?;
        let admission = data_encoding::BASE64.decode(file.admission.as_bytes());
        let kept = Kept {
            folder: folder.to_path_buf(),
            admission: admission.map_err(|_| ReadStateError::Damaged)?,
            codes: file.codes,
            writing: None,
            failure: None,
        };
        let host = Host::with(file.session, name, now_secs());
        Ok(Some(Self::run(device, host, kept)))
    }

    fn run(device: &mut Device, host: Host, kept: Kept) -> Self {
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
            elsewhere: false,
            since: Instant::now(),
            #[cfg(not(target_arch = "wasm32"))]
            nearby: None,
        };
        session.listen(device);
        session
    }

    /// Waits for guests where the settings of `device` say, also after they changed.
    pub fn listen(&mut self, device: &mut Device) {
        self.services.clear();
        match &device.settings.service {
            Some(address) => self.hosting.listen(INTERNET, address.clone()),
            None => self.hosting.leave(INTERNET),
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

    /// Whether another window has the session now. This one does nothing any more.
    #[must_use]
    pub const fn is_elsewhere(&self) -> bool {
        self.elsewhere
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
        kept.failure.clone().or(slow)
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
    }

    /// Lets go of the project, which the caller closes. Nobody is connected then until it is lent
    /// again.
    pub fn release(&mut self) {
        for participant in self.connected.keys() {
            self.hosting.disconnect(*participant);
        }
        self.leave_all();
        self.peer = None;
    }

    /// Takes the project of the session.
    ///
    /// # Errors
    /// Returns [`ReadStateError`] when who was let in does not read, or is of another project.
    fn attach(&mut self, local: &Local) -> Result<(), ReadStateError> {
        if self.peer.is_none() {
            let bytes = lock(&self.kept).admission.clone();
            let admission = Admission::from_bytes(&bytes, local.project, local.reg)?;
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
        if self.elsewhere {
            return Ok(news);
        }
        if let Some(local) = local.as_deref() {
            self.attach(local)?;
        }
        lock(&self.kept).finish();
        // First, since what follows may end a connection.
        self.exchange(local.as_deref_mut(), &mut news);
        for event in self.hosting.pump(now_secs()) {
            self.take(event, &mut news);
        }
        self.exchange(local, &mut news);
        Ok(news)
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
            HostEvent::Elsewhere => {
                self.elsewhere = true;
                self.requests.clear();
                self.leave_all();
            }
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
    fn exchange(&mut self, local: Option<&mut Local>, news: &mut Vec<HostNews>) {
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

    /// Takes all that arrived, before the session ends for somebody or everybody. A caller that
    /// stores the project next and then ends the session has them hear that their last changes
    /// are safe.
    pub fn take_rest(&mut self, local: &mut Local) -> Vec<HostNews> {
        let mut news = Vec::new();
        self.exchange_last(local, &mut news);
        news
    }

    fn exchange_last(&mut self, local: &mut Local, news: &mut Vec<HostNews>) {
        let start = Instant::now();
        while start.elapsed() < LAST_PUMPS {
            self.exchange(Some(local), news);
            let mut connected = self.connected.keys();
            let left = connected.any(|who| {
                let connection = self.hosting.connection(*who);
                connection.is_some_and(|connection| connection.has_message())
            });
            if !left {
                return;
            }
        }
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

    /// Ends the access of `who`, whose changes that arrived stay.
    pub fn remove(&mut self, who: ParticipantId, local: &mut Local) -> Vec<HostNews> {
        let news = self.take_rest(local);
        self.change_admission(|admission| admission.remove(who));
        self.hosting.change(|host| host.remove(who.uuid()));
        news
    }

    /// Makes a new code in place of the one there is, and has an ended session run again.
    pub fn replace_code(&mut self) {
        self.hosting.change(Host::new_code);
    }

    /// Ends the session for everyone. Those who were away hear so when they come back.
    pub fn end(&mut self, local: &mut Local) -> Vec<HostNews> {
        let news = self.take_rest(local);
        self.requests.clear();
        self.hosting.change(Host::end);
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
