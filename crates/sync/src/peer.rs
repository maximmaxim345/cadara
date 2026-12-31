//! One peer of a project and its connections to others.

use crate::files::{
    Ask, Fetching, Source, Taken, MAX_ASKED, MAX_FILE, MAX_FILES, MAX_HELD, MAX_TAKEN, SMALLEST,
};
use crate::frame::{split, Joined, ROOM};
use crate::keys::Keys;
use crate::link::{Link, LinkId, Other, WINDOW};
use crate::message::{self, Message, ReadError, Step, Summary, Want, Welcome, CHUNK, MAX_JSON};
use crate::report::{Progress, Said, Told, Waited};
use crate::transport::{Channel, Disconnected, FileRead, Files, Transport};
use crate::unsaved::{Origin, Share, SlotKey, Slots, Unsaved, UnsavedTooLarge, Update};
use crate::versions::{VersionMismatch, Versions};
use crate::withheld::Withheld;
use project::{
    Access, Admission, AttachmentId, Delivery, Denial, InsertAttachmentError, Invalid, LogEntry,
    LogKey, LogPayload, ModuleRegistry, OutdatedCopy, Participant, ParticipantId, Project,
    ProjectSource, RefusedWork, SessionId, UserId, Verdict,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Bound;
use std::sync::Arc;
use uuid::Uuid;

/// The bytes of entries, as JSON, one message takes before the next one starts.
const BATCH: usize = 256 << 10;

/// The most messages one pump reads, so a fast peer doesn't hold the caller up.
const MESSAGES: usize = 1024;

/// The most files a peer asked for in vain that it is told of once they are here.
const MAX_DENIED: usize = 1 << 14;

/// The most files the project lacks that one pump looks at. The next one goes on after them.
const LOOK: usize = 4096;

/// The most files named by other peers that nobody gave this one. A guest's entry that would pass it
/// is refused, and a project that lost more of its files can't be joined.
const MAX_WITHHELD: usize = 4096;

/// Milliseconds after which files no entry waits for are looked for again.
const TIDY: u64 = 1000;

/// The open project and what it needs of its device, lent for one call.
pub struct Local<'a> {
    /// The project of every call of one [`Peer`]. Its log gets shorter only in
    /// [`Peer::let_go`].
    pub project: &'a mut Project,
    pub reg: &'a ModuleRegistry,
    pub files: &'a mut dyn Files,
    /// How many entries of the log, from its start, are stored safely. Only those are passed on
    /// and told as stored, so a crash never leaves another peer with more of the project than
    /// this one. After [`Peer::let_go`] none is until the project is stored again.
    pub stored: usize,
}

/// What a pump brought.
#[derive(Debug)]
pub enum Event {
    /// Both sides have the same versions. Nothing of the project passes before
    /// [`Peer::share`].
    Agreed,
    /// The other peer shares this project. A guest without one makes it with
    /// [`Project::for_guest`].
    Shared { project: Uuid, root: Uuid },
    /// The project received entries.
    Received(Delivery),
    /// The host said what this guest may write from now on, and the project follows it. A guest who
    /// was `removed` gets nothing of the project any more.
    Granted { access: Access, removed: bool },
    /// The host refused changes of this guest and answered to all others:
    /// [`Peer::refused_work`] gives what to keep of them. A caller that could not keep it asks
    /// again.
    Refused,
    /// What other peers show without saving it changed.
    UnsavedChanged,
    /// A file that arrived could not be stored. Its entry waits, and the next pump tries again.
    FileNotStored(AttachmentId, std::io::Error),
    /// This host refused a change of a guest for the files it adds, and all of them together gave
    /// about as many as it takes. Told once.
    FilesFull,
    /// The connection ended, always the last event of it.
    Ended(LinkError),
}

/// Why a connection ended.
#[derive(Debug, thiserror::Error)]
pub enum LinkError {
    #[error(transparent)]
    Disconnected(#[from] Disconnected),
    #[error(transparent)]
    Versions(#[from] VersionMismatch),
    /// The other peer found this one unfit first, over the versions as told from here or for a
    /// reason only a later build knows.
    #[error("{}", refused(.0.as_ref()))]
    Refused(Option<VersionMismatch>),
    #[error("The other peer shares another project.")]
    OtherProject,
    /// The host admitted the same guest to another connection.
    #[error("The guest connected again.")]
    Replaced,
    #[error(transparent)]
    Read(#[from] ReadError),
    #[error("The other peer broke the rules of the exchange: {0}.")]
    Broken(&'static str),
    #[error("A change of this project is too large to share.")]
    TooLarge(LogKey),
    /// The other peer would refuse the entry and leave out all that builds on it.
    #[error("A change of this project holds a text or number that can't be shared.")]
    PastBounds(LogKey, Invalid),
}

fn refused(mismatch: Option<&VersionMismatch>) -> String {
    mismatch.map_or_else(
        || "The other peer refused the connection.".to_owned(),
        ToString::to_string,
    )
}

impl From<crate::keys::KeysError> for LinkError {
    fn from(_: crate::keys::KeysError) -> Self {
        Self::Broken("it lists too many entries")
    }
}

/// One peer of a project with its connections. It lives as long as the project is open: what it
/// knows of a connection is told anew when connecting again.
#[derive(Debug)]
pub struct Peer {
    versions: Versions,
    /// What it is called towards the peers it connects to.
    name: Uuid,
    links: BTreeMap<LinkId, Link>,
    /// The connection that ended last of those whose peer had said what it holds, with what
    /// [`Peer::waiting`] and [`Peer::waited`] read of it. A host keeps none of its guests'.
    ended: Option<(LinkId, Told)>,
    connected: u64,
    now: u64,
    /// The entries of the log by key, as far as it was read.
    index: HashMap<LogKey, usize>,
    /// The project's mark of what waits, and how many entries it refused, when `aside` and
    /// `refused` were read. A refusal at a key the log holds does not move the mark.
    beside: Option<(u64, usize)>,
    aside: HashSet<LogKey>,
    refused: HashSet<LogKey>,
    files: Fetching,
    /// When and at which `beside` the files no entry waits for were last let go.
    tidied: (u64, Option<(u64, usize)>),
    unsaved: Slots,
    /// Whom this peer admitted as the host of the project.
    admission: Option<Admission>,
    /// [`Project::times_dropped`] when `index` was read.
    times_dropped: u64,
    /// Whose each session of the project's log is.
    writers: HashMap<SessionId, UserId>,
    /// The sessions of those among them whom this host let in.
    of_guests: HashSet<SessionId>,
    /// Everybody this device wrote the project as.
    users: BTreeSet<UserId>,
    said: Said,
    /// Whether it refused entries since its guests gave as many files as it takes, and whether the
    /// caller was told.
    files_full: (bool, bool),
}

impl Peer {
    /// A peer of a build with the modules of `reg`.
    #[must_use]
    pub fn new(reg: &ModuleRegistry) -> Self {
        Self {
            versions: Versions::of(reg),
            name: Uuid::new_v4(),
            links: BTreeMap::new(),
            ended: None,
            connected: 0,
            now: 0,
            index: HashMap::new(),
            beside: None,
            aside: HashSet::new(),
            refused: HashSet::new(),
            files: Fetching::default(),
            tidied: (0, None),
            unsaved: Slots::new(),
            admission: None,
            times_dropped: 0,
            writers: HashMap::new(),
            of_guests: HashSet::new(),
            users: BTreeSet::new(),
            said: Said::default(),
            files_full: (false, false),
        }
    }

    /// Files other peers named and nobody gave this one, which are not given out. The caller stores
    /// them whenever they changed, before the project, and says so again after a restart
    /// ([`Peer::withhold`]).
    #[must_use]
    pub const fn withheld(&self) -> &Withheld {
        &self.files.withheld
    }

    /// Goes on withholding `files`, before the first pump.
    pub fn withhold(&mut self, files: Withheld) {
        self.files.withheld.join(files);
    }

    /// Starts on a new connection. The peers only tell their versions until [`Peer::share`].
    pub fn connect(&mut self) -> LinkId {
        self.connected += 1;
        let id = LinkId(self.connected);
        self.links.insert(id, Link::default());
        self.files.newest = id;
        id
    }

    /// Makes this peer the host of its project, who judges what the guests of `admission` write,
    /// before it shares the project with anybody.
    /// The caller stores [`Peer::admission`] whenever it changed.
    ///
    /// It takes a bounded amount of files from all guests together and refuses an entry that adds
    /// more, until another session with a new `admission` starts ([`Peer::take_files_up_to`]).
    pub fn host(&mut self, admission: Admission) {
        self.admission = Some(admission);
        self.files.most = Some(MAX_TAKEN);
    }

    /// Has this host take `bytes` of files from its guests in all, also those they added to the
    /// project before since they were let in. Each file counts 4 KiB at least.
    pub const fn take_files_up_to(&mut self, bytes: u64) {
        self.files.most = Some(bytes);
    }

    #[must_use]
    pub const fn admission(&self) -> Option<&Admission> {
        self.admission.as_ref()
    }

    /// Whom this host admitted, to admit another person or to change what one may write. Each
    /// guest is told with the next pump of their connection.
    pub const fn admission_mut(&mut self) -> Option<&mut Admission> {
        self.admission.as_mut()
    }

    /// Lets the project pass on `link` to `who`, whom this host admitted and the transport knows
    /// to be there, and from them what they may write. Another connection of the same person ends.
    /// Who was removed is only told which of their own changes the project has.
    pub fn share_with(&mut self, link: LinkId, who: ParticipantId) {
        for (id, other) in &mut self.links {
            other.replaced |= *id != link && other.other == Other::Guest(who);
        }
        if let Some(link) = self.links.get_mut(&link) {
            link.other = Other::Guest(who);
        }
        self.share(link);
    }

    /// Says that the peer on `link` is the host of the project, whose word this guest takes on
    /// what it may write. The caller says so before the first pump, and [`Peer::share`] once it
    /// has a project.
    pub fn join(&mut self, link: LinkId) {
        if let Some(link) = self.links.get_mut(&link) {
            link.other = Other::Host;
        }
    }

    /// Lets the project pass on `link`, once both sides agree on their versions, a guest once it
    /// has a project to receive into. Without a host the other peer may write what this one may.
    ///
    /// A host shares with whom it admitted only ([`Peer::share_with`]), so here this does nothing.
    pub fn share(&mut self, link: LinkId) {
        let hosts = self.admission.is_some();
        if let Some(link) = self.links.get_mut(&link) {
            link.opening.share = !hosts || link.other != Other::Equal;
        }
    }

    /// Ends the connection `link`. Files that arrived in part stay a while for the next one of the
    /// same peer. Returns whether something others show without saving it went with it.
    pub fn disconnect(&mut self, link: LinkId) -> bool {
        // One that ended before its summary would forget what the peer said on the one before.
        let told = self.links.remove(&link);
        let told = told.filter(|link| link.opening.got_summary && !link.is_guest());
        if let Some(told) = told {
            self.ended = Some((link, told.told()));
        }
        self.files.leave(link, self.now);
        let newest = LinkId(self.connected);
        let left = self.unsaved.leave(link, newest, self.now);
        self.pass_on(&left);
        !left.is_empty()
    }

    /// The connections that have not ended.
    pub fn links(&self) -> impl Iterator<Item = LinkId> + '_ {
        self.links.keys().copied()
    }

    /// Reads what arrived on `link`, hands the project the entries whose files are here, and
    /// sends what the transport takes. The caller calls it again when a message arrived, the
    /// project changed or was stored, and at least every few seconds. `now` is a clock in
    /// milliseconds that never goes back.
    ///
    /// One call reads a bounded amount and leaves the rest in the transport, so the caller calls
    /// it again right away while the transport holds more.
    ///
    /// `local` is `None` only for a guest that has no project yet.
    #[must_use = "the project may have changed, and the connection may have ended"]
    pub fn pump(
        &mut self,
        link: LinkId,
        transport: &mut dyn Transport,
        local: Option<&mut Local>,
        now: u64,
    ) -> Vec<Event> {
        let mut events = Vec::new();
        self.now = self.now.max(now);
        let Some(mut state) = self.links.remove(&link) else {
            return vec![Event::Ended(Disconnected.into())];
        };
        let end = self.run(link, &mut state, transport, local, &mut events);
        self.links.insert(link, state);
        if let Err(error) = end {
            if self.disconnect(link) {
                events.push(Event::UnsavedChanged);
            }
            events.push(Event::Ended(error));
        }
        events
    }

    fn run(
        &mut self,
        id: LinkId,
        link: &mut Link,
        transport: &mut dyn Transport,
        mut local: Option<&mut Local>,
        events: &mut Vec<Event>,
    ) -> Result<(), LinkError> {
        if self.is_replaced(link) {
            // After the rest of a message sent in part.
            let reason = message::elsewhere();
            let reason = split(&reason).map(|frame| (Channel::Reliable, frame));
            for (channel, frame) in link.frames.drain(..).chain(reason) {
                let _ = transport.send(channel, frame);
            }
            return Err(LinkError::Replaced);
        }
        self.look_up_grant(id, link, events);
        if let Some(local) = local.as_deref_mut() {
            self.follow_drop(link, local);
            self.catch_up(local);
        }
        // First, so the other peer learns why this one ends the connection over its versions.
        if !link.opening.sent_hello {
            if !transport.ready() {
                return Ok(());
            }
            link.opening.sent_hello = true;
            for frame in split(&message::hello(&self.versions)) {
                transport.send(Channel::Reliable, frame)?;
            }
        }
        let mut lost = false;
        let mut read = 0;
        for _ in 0..MESSAGES {
            // The bytes sent say little, since spaces deflate to a thousandth.
            if read >= MAX_JSON {
                break;
            }
            match transport.receive() {
                Ok(Some((channel, frame))) => {
                    let taken =
                        self.take_frame(id, link, channel, &frame, local.as_deref(), events);
                    if let Err(LinkError::Versions(mismatch)) = &taken {
                        // A later version may judge otherwise and would never know why.
                        for frame in split(&message::refusal(*mismatch)) {
                            let _ = transport.send(Channel::Reliable, frame);
                        }
                    }
                    read += taken?;
                }
                Ok(None) => break,
                Err(Disconnected) => {
                    lost = true;
                    break;
                }
            }
        }
        let (again, gone) = self.unsaved.tick(self.now);
        link.unsaved.extend(&again);
        self.pass_on(&again);
        if gone {
            events.push(Event::UnsavedChanged);
        }
        if let Some(local) = local.as_deref_mut() {
            self.advance(id, link, local, events)?;
        }
        if link.is_overrun() {
            return Err(LinkError::Broken(
                "it sends too much that is refused or reads no answers",
            ));
        }
        if lost {
            return Err(Disconnected.into());
        }
        while transport.ready() {
            if link.frames.is_empty() {
                let next = self.next_message(id, link, local.as_deref_mut())?;
                let Some((channel, message)) = next else {
                    break;
                };
                let frames = split(&message).map(|frame| (channel, frame));
                link.frames.extend(frames);
            }
            if let Some((channel, frame)) = link.frames.pop_front() {
                transport.send(channel, frame)?;
            }
        }
        Ok(())
    }

    /// Whether the guest on `link` is there on another connection by now, or as another
    /// participant.
    fn is_replaced(&self, link: &Link) -> bool {
        let Other::Guest(who) = link.other else {
            return false;
        };
        let admission = self.admission.as_ref();
        let participant = admission.and_then(|admission| admission.participant(who));
        link.replaced || participant.is_some_and(Participant::is_replaced)
    }

    /// Reads what the guest on `link` may write now. What they show goes when that is nothing.
    fn look_up_grant(&mut self, id: LinkId, link: &mut Link, events: &mut Vec<Event>) {
        let Other::Guest(who) = link.other else {
            return;
        };
        let admission = self.admission.as_ref();
        let grant = admission.and_then(|admission| admission.grant(who));
        if grant == link.grant {
            return;
        }
        link.grant = grant;
        link.grant_due = grant.is_some();
        if link.is_removed() {
            link.to_send.clear();
        }
        if link.is_viewer() {
            let newest = LinkId(self.connected);
            let left = self.unsaved.leave(id, newest, self.now);
            self.pass_on(&left);
            if !left.is_empty() {
                events.push(Event::UnsavedChanged);
            }
        }
    }

    /// Follows a log some entries left ([`Project::drop_refused`]).
    fn follow_drop(&mut self, link: &mut Link, local: &Local) {
        let dropped = local.project.times_dropped();
        if std::mem::replace(&mut self.times_dropped, dropped) == dropped {
            return;
        }
        let mut before: Vec<(usize, LogKey)> = self.index.iter().map(|(k, at)| (*at, *k)).collect();
        before.sort_unstable();
        let before: Vec<LogKey> = before.into_iter().map(|(_, key)| key).collect();
        let log = local.project.log().iter().enumerate();
        let now = log.map(|(at, entry)| (entry.key(), at));
        let now: HashMap<LogKey, usize> = now.filter(|(k, _)| self.index.contains_key(k)).collect();
        for link in self.links.values_mut().chain([link]) {
            link.move_positions(&before, &now);
        }
        self.index = now;
        self.files.named = local.project.attachment_ids().into_iter().collect();
        let named = &self.files.named;
        self.files.missing.retain(|file, _| named.contains(file));
    }

    /// Reads the entries the log gained and what the project keeps beside it.
    fn catch_up(&mut self, local: &Local) {
        self.count_as_own(local.project.user());
        let log = local.project.log();
        for (at, entry) in log.iter().enumerate().skip(self.index.len()) {
            self.index.insert(entry.key(), at);
            let session = entry.key().session;
            if let LogPayload::NewSession { user, branch, .. } = entry.payload() {
                self.writers.entry(session).or_insert(*user);
                // By the key of this admission, so who wrote before it counts for nothing.
                let project = local.project.uuid();
                let admission = self.admission.as_ref();
                if admission.is_some_and(|admission| admission.made(session, project, *branch)) {
                    self.of_guests.insert(session);
                }
            }
            let writer = self.writers.get(&session);
            let is_own = writer.is_some_and(|user| self.users.contains(user));
            for id in entry.attachments() {
                if is_own {
                    self.files.withheld.wrote(&entry.key(), id);
                }
                if self.files.named.insert(id) {
                    self.files.missing.insert(id, false);
                    if self.of_guests.contains(&session) {
                        self.files.of_guests.insert(id);
                        self.files.taken += SMALLEST;
                    }
                }
            }
        }
        let beside = (local.project.beside_mark().0, local.project.refused().len());
        if self.beside != Some(beside) {
            self.beside = Some(beside);
            self.aside = local.project.waiting().map(LogEntry::key).collect();
            self.refused = local.project.refused().iter().copied().collect();
        }
    }

    /// Takes a frame and what it completes, giving the bytes that inflated to.
    fn take_frame(
        &mut self,
        id: LinkId,
        link: &mut Link,
        channel: Channel,
        frame: &[u8],
        local: Option<&Local>,
        events: &mut Vec<Event>,
    ) -> Result<usize, LinkError> {
        let step = link.opening.step();
        let message = match channel {
            Channel::Reliable => link.joined.add(frame, step)?,
            // A value may overtake the first messages of a connection.
            Channel::Unsaved if step != Step::Exchange => return Ok(0),
            // Only values that fit in one frame go this way.
            Channel::Unsaved => Joined::default().add(frame, step)?,
        };
        let Some(bytes) = message else {
            return Ok(0);
        };
        if channel == Channel::Unsaved && bytes.first() != Some(&message::UNSAVED) {
            return Err(LinkError::Broken("it sent a change on the unsaved channel"));
        }
        let opening = &mut link.opening;
        let (message, size) = match local {
            Some(local) => message::read(&bytes, local.reg)?,
            None => message::read(&bytes, &ModuleRegistry::new())?,
        };
        match message {
            Message::Versions(theirs) => {
                self.versions.agree(&theirs)?;
                opening.agreed = true;
                events.push(Event::Agreed);
            }
            Message::Refusal(mismatch) => return Err(LinkError::Refused(mismatch)),
            Message::Welcome(welcome) => {
                opening.theirs = Some(welcome);
                events.push(Event::Shared {
                    project: welcome.project,
                    root: welcome.root,
                });
            }
            Message::Summary(summary) => {
                opening.got_summary = true;
                let Summary {
                    stored,
                    held,
                    refused,
                    files,
                } = summary;
                link.theirs.extend(stored, held, refused)?;
                link.theirs.files = files;
                self.note_said(true);
                self.unsaved.renew();
                link.unsaved.clear();
                link.first_unsaved = self.unsaved.shown().collect();
            }
            Message::Grant(grant) => {
                if link.other != Other::Host {
                    return Err(LinkError::Broken("it says what this peer may write"));
                }
                link.grant = Some(grant);
                link.grant_due = true;
                self.note_said(true);
            }
            Message::Unsaved(mut update) => {
                if link.is_viewer() {
                    return Ok(size);
                }
                let share = if let Other::Guest(who) = link.other {
                    update.origin = update.origin.of(who);
                    Share::GUEST
                } else {
                    Share::ALL
                };
                if let Some(news) = self.unsaved.take(update, id, share, self.now) {
                    self.pass_on(&[news]);
                    events.push(Event::UnsavedChanged);
                }
            }
            message => self.take_message(id, link, message, size)?,
        }
        Ok(size)
    }

    /// Takes a message of the exchange, once both sides know what the other holds.
    fn take_message(
        &mut self,
        id: LinkId,
        link: &mut Link,
        message: Message,
        bytes: usize,
    ) -> Result<(), LinkError> {
        match message {
            Message::Entries(entries) => {
                if entries.is_empty() {
                    return Err(LinkError::Broken("it sent a message of no changes"));
                }
                // Small changes take more memory than their JSON.
                let share = bytes / entries.len();
                let sizes = entries.iter().map(|entry| share.max(entry.size()));
                let sizes: Vec<usize> = sizes.collect();
                if link.queue_bytes + sizes.iter().sum::<usize>() > WINDOW + MAX_JSON {
                    return Err(LinkError::Broken("it does not wait for an answer"));
                }
                self.note_said(entries.iter().any(|entry| {
                    // The first of a session says whose it is.
                    matches!(entry.payload(), LogPayload::NewSession { user, .. } if self.users.contains(user))
                        || self.is_own(entry.key().session)
                }));
                let keys = entries.iter().map(LogEntry::key).collect();
                link.theirs.stored.extend(keys)?;
                for (entry, size) in entries.into_iter().zip(sizes) {
                    link.queue_bytes += size;
                    link.queue.push_back((entry, size));
                }
            }
            Message::Status(status) => {
                self.note_said(status.sessions().any(|session| self.is_own(session)));
                let again = link.take_status(status, |key| self.index.contains_key(key))?;
                if !again.is_empty() {
                    let positions = again.iter().filter_map(|key| self.index.get(key).copied());
                    let queued: HashSet<usize> = link.to_send.drain(..).chain(positions).collect();
                    let keys = self.index.iter().filter(|(_, at)| queued.contains(at));
                    let by_key: BTreeMap<LogKey, usize> = keys.map(|(k, at)| (*k, *at)).collect();
                    link.to_send = by_key.into_values().collect();
                }
            }
            Message::Want(want) => {
                link.serve.retain(|before| before.id != want.id);
                if link.serve.len() >= MAX_ASKED {
                    return Err(LinkError::Broken("it asks for too many files"));
                }
                link.serve.push_back(want);
            }
            Message::Enough(file) => link.serve.retain(|want| want.id != file),
            Message::Piece(piece) => match self.files.take(&piece, id, self.now) {
                Taken::Fine => {}
                Taken::Restart => {
                    self.ask(piece.id, id, link);
                }
                Taken::Wrong => return Err(LinkError::Broken("a file does not match its hash")),
                Taken::NoRoom => link.call_off(piece.id),
            },
            Message::Lacks(file) => {
                if self.files.lacks(file, id, self.now) {
                    // It may not even have got the request.
                    link.want.retain(|want| want.id != file);
                    link.lacks.insert(file);
                }
            }
            Message::Have(file) => {
                link.lacks.remove(&file);
            }
            Message::Versions(_)
            | Message::Refusal(_)
            | Message::Welcome(_)
            | Message::Summary(_)
            | Message::Grant(_)
            | Message::Unsaved(_) => {}
        }
        Ok(())
    }

    /// Stores the files that arrived and hands the project what no longer waits for one.
    fn advance(
        &mut self,
        id: LinkId,
        link: &mut Link,
        local: &mut Local,
        events: &mut Vec<Event>,
    ) -> Result<(), LinkError> {
        if let (Other::Host, true, Some(grant)) = (link.other, link.grant_due, link.grant) {
            link.grant_due = false;
            local.project.set_grant(grant);
            let (access, removed) = (grant.access, grant.removed);
            events.push(Event::Granted { access, removed });
        }
        let mut taken = 0;
        for (file, bytes, stored) in self.files.unstored() {
            match local.files.write(file, bytes) {
                Ok(()) => {
                    *stored = true;
                    taken += bytes.len() as u64;
                }
                Err(error) => events.push(Event::FileNotStored(file, error)),
            }
        }
        // Also those of entries the project never gets, which stay on some devices.
        self.files.taken += taken;
        loop {
            link.judged.received();
            let ready = self.ready_entries(id, link, local)?;
            if ready.is_empty() {
                break;
            }
            link.fresh.extend(ready.iter().map(LogEntry::key));
            events.push(Event::Received(local.project.receive(&ready, local.reg)));
            self.catch_up(local);
        }
        if self.is_refused_anew(link, local) {
            events.push(Event::Refused);
        }
        self.fill_missing(id, link, local);
        for (file, late) in std::mem::take(&mut self.files.stalled) {
            if let Some(late) = self.links.get_mut(&late) {
                late.call_off(file);
            }
        }
        if self.files_full == (true, false) {
            self.files_full.1 = true;
            events.push(Event::FilesFull);
        }
        self.tidy(link, local);
        Ok(())
    }

    /// Asks the peer on `link` for `file` unless it is on its way. Returns whether it takes more
    /// requests.
    fn ask(&mut self, file: AttachmentId, id: LinkId, link: &mut Link) -> bool {
        let Some(theirs) = link.opening.theirs else {
            return false;
        };
        let source = Source {
            link: id,
            name: theirs.peer,
        };
        match self.files.ask(file, source, self.now) {
            Ask::Send(want) => link.ask_for(want),
            Ask::Instead(want, late) => {
                link.ask_for(want);
                if let Some(late) = self.links.get_mut(&late) {
                    late.call_off(file);
                }
            }
            Ask::Waits => {}
            Ask::Full => return false,
        }
        true
    }

    /// Whether the host refused entries of this guest's log since it last looked, once it answered
    /// to all of them.
    fn is_refused_anew(&self, link: &mut Link, local: &Local) -> bool {
        let refused = link.theirs.refused.count();
        if link.other != Other::Host
            || link.looked_at_refused == refused
            || !link.is_answered(local.stored.min(local.project.log_len()))
        {
            return false;
        }
        link.looked_at_refused = refused;
        let mut keys = self.index.keys();
        keys.any(|key| link.theirs.refused.contains(key) && !link.theirs.stored.contains(key))
    }

    /// Judges the entry at the front of the queue of `link` by who sent it, and takes it out when
    /// the project does not get it. Returns whether it stays.
    fn is_admitted(&self, link: &mut Link, local: &mut Local) -> bool {
        let Some((entry, share)) = link.queue.front() else {
            return false;
        };
        let key = entry.key();
        let (project, reg) = (&mut *local.project, local.reg);
        let verdict = match (link.other, &self.admission) {
            (Other::Equal, None) | (Other::Host, _) => Verdict::Take,
            (Other::Guest(who), Some(admission)) => {
                admission.judge(who, entry, project, reg, &mut link.judged)
            }
            (Other::Equal, Some(_)) | (Other::Guest(_), None) => Verdict::Refuse(Denial::Removed),
        };
        let share = *share;
        match verdict {
            Verdict::Take => return true,
            Verdict::Refuse(denial) => refuse(link, key, denial),
            Verdict::Unknown => {
                link.status.gone.insert(key);
            }
        }
        link.queue.pop_front();
        link.queue_bytes -= share;
        false
    }

    /// Asks the peer on `link` for those of `files`, which an entry of it adds, that are not here.
    /// Returns whether the entry waits for one of them.
    fn waits_for(
        &mut self,
        files: &BTreeSet<AttachmentId>,
        id: LinkId,
        link: &mut Link,
        local: &mut Local,
    ) -> bool {
        let mut waits = false;
        for &file in files {
            // Only the peer that names a foreign one is asked for it.
            let foreign = link.other != Other::Equal && self.files.is_foreign(file);
            let here = if foreign {
                self.files.is_given(file)
            } else {
                local.project.attachment(file).is_some() || self.files.is_stored(file)
            };
            if here || link.lacks.contains(&file) {
                continue;
            }
            if !foreign && !self.files.is_arriving(file) && !self.files.is_here(file) {
                match local.files.read(file) {
                    FileRead::Bytes(bytes) if AttachmentId::of(&bytes) == file => {
                        self.files.found.insert(file);
                        continue;
                    }
                    FileRead::Later => {
                        waits = true;
                        continue;
                    }
                    FileRead::Bytes(_) | FileRead::Missing => {}
                }
            }
            waits = true;
            if !self.ask(file, id, link) {
                break;
            }
        }
        waits
    }

    /// The entries at the front of the queue the project may have and whose files are here. The
    /// first one that waits for a file is asked for it and holds the ones behind it up, which
    /// mostly name it anyway. No file of an entry a guest may not write is asked for.
    fn ready_entries(
        &mut self,
        id: LinkId,
        link: &mut Link,
        local: &mut Local,
    ) -> Result<Vec<LogEntry>, LinkError> {
        let mut ready = Vec::new();
        while let Some((entry, _)) = link.queue.front() {
            // What was taken since the last pump has to be in the project to tell them apart.
            if link.judged.is_pending(&entry.key()) {
                break;
            }
            if !self.is_admitted(link, local) {
                continue;
            }
            let Some((entry, _)) = link.queue.front() else {
                break;
            };
            let key = entry.key();
            let files: BTreeSet<AttachmentId> = entry.attachments().collect();
            if files.len() > MAX_FILES {
                return Err(LinkError::Broken("a change adds too many files"));
            }
            let waits = self.waits_for(&files, id, link, local);
            // Those whose bytes did not come.
            let ungiven = |file: &AttachmentId| {
                link.other != Other::Equal
                    && self.files.is_foreign(*file)
                    && !self.files.is_given(*file)
            };
            let new: Vec<AttachmentId> = files.iter().copied().filter(ungiven).collect();
            if link.is_guest() && self.files.is_too_much(&new, id, self.now) {
                self.files_full.0 |= self.files.is_full();
                for file in new {
                    if self.files.stop(file, id) {
                        link.call_off(file);
                    }
                }
                refuse_front(link, key);
                continue;
            }
            if waits {
                if self.files.never_fit(&files, id) {
                    return Err(LinkError::Broken("the files of a change are too large"));
                }
                break;
            }
            // None of them comes any more.
            let withheld = &self.files.withheld;
            let more = new.iter().filter(|file| !withheld.contains(file));
            if withheld.len() + more.count() > MAX_WITHHELD {
                if !link.is_guest() {
                    return Err(LinkError::Broken(
                        "it names too many files it does not have",
                    ));
                }
                refuse_front(link, key);
                continue;
            }
            // One the project has already is no news of its writer.
            if !new.is_empty() && !self.index.contains_key(&key) {
                self.files.withheld.add(key, new);
            }
            if let Some((entry, share)) = link.queue.pop_front() {
                link.queue_bytes -= share;
                ready.push(entry);
            }
        }
        Ok(ready)
    }

    /// Gives the project the files its log names and asks for those this device does not have,
    /// also those its log named before this connection.
    ///
    /// A change can name files nobody has, so there may be any number of them. One call looks at
    /// those that came and at [`LOOK`] of the others, and the next one goes on after them.
    fn fill_missing(&mut self, id: LinkId, link: &mut Link, local: &mut Local) {
        let missing = &self.files.missing;
        let mut look: Vec<AttachmentId> = self.files.came().collect();
        if missing.len() <= LOOK {
            link.looked = None;
        }
        let after = link.looked.map_or(Bound::Unbounded, Bound::Excluded);
        let rest = missing.range((after, Bound::Unbounded));
        look.extend(
            rest.chain(missing)
                .map(|(file, _)| *file)
                .take(LOOK.min(missing.len())),
        );
        link.looked = look.last().copied();
        let mut full = false;
        for file in look {
            let Some(&looked) = self.files.missing.get(&file) else {
                continue;
            };
            let withheld = self.files.withheld.contains(&file);
            if let Some(here) = local.project.attachment(file).filter(|_| !withheld) {
                self.files.missing.remove(&file);
                self.count_taken(file, here.len());
                continue;
            }
            let looked = withheld || looked && !self.files.found.contains(&file);
            let given = self.files.give(file);
            let came = given.is_some();
            let read = match given {
                Some(bytes) => FileRead::Bytes(bytes),
                None if looked => FileRead::Missing,
                None => local.files.read(file),
            };
            match read {
                FileRead::Bytes(bytes) => {
                    let length = bytes.len();
                    match local.project.insert_attachment(file, bytes) {
                        Ok(()) => {
                            self.files.missing.remove(&file);
                            // What came was counted as it was stored.
                            if !came {
                                self.count_taken(file, length);
                            }
                            continue;
                        }
                        Err(
                            InsertAttachmentError::HashMismatch
                            | InsertAttachmentError::Unreferenced,
                        ) => {}
                    }
                }
                FileRead::Later => {
                    self.files.missing.insert(file, false);
                    continue;
                }
                FileRead::Missing => {}
            }
            self.files.missing.insert(file, true);
            if !full && link.opening.done() && !link.lacks.contains(&file) {
                full = !self.ask(file, id, link);
            }
        }
    }

    /// Counts a file guests added that was on this device when the peer began.
    fn count_taken(&mut self, file: AttachmentId, length: usize) {
        if self.files.of_guests.contains(&file) {
            self.files.taken += length as u64;
        }
    }

    /// Lets go of the files whose entries were refused or never came.
    fn tidy(&mut self, link: &mut Link, local: &mut Local) {
        let (when, beside) = self.tidied;
        if beside == self.beside && self.now.saturating_sub(when) < TIDY {
            return;
        }
        self.tidied = (self.now, self.beside);
        if !self.files.holds_some() && link.lacks.is_empty() {
            return;
        }
        let links = self.links.values().chain([&*link]);
        let entries = links.flat_map(|link| &link.queue).map(|(entry, _)| entry);
        let entries = entries.chain(local.project.waiting());
        let needed: HashSet<AttachmentId> = entries.flat_map(LogEntry::attachments).collect();
        link.lacks
            .retain(|file| needed.contains(file) || self.files.missing.contains_key(file));
        for file in self.files.tidy(&needed, self.now) {
            local.files.remove(file);
        }
    }

    /// Notes for the other peer what became of the entries it sent, and which it shall not send.
    fn report(&self, link: &mut Link, user: UserId) {
        for key in std::mem::take(&mut link.fresh) {
            if self.refused.contains(&key) {
                link.status.refused.insert(key);
                link.told_refused.insert(key);
            } else if self.aside.contains(&key) {
                link.status.held.insert(key);
                link.told_aside.insert(key);
            } else if self.index.contains_key(&key) {
                link.status.held.insert(key);
            } else {
                link.status.gone.insert(key);
            }
        }
        let at = (self.beside, self.index.len());
        if link.told_at == Some(at) {
            return;
        }
        link.told_at = Some(at);
        let removed = link.is_removed();
        let told = self.talked_of(link, user);
        let status = &mut link.status;
        link.told_aside.retain(|key| {
            if self.aside.contains(key) {
                return true;
            }
            if told(key) && !self.index.contains_key(key) && !self.refused.contains(key) {
                status.gone.insert(*key);
            }
            false
        });
        if removed {
            return;
        }
        for key in &self.refused {
            if !link.told_refused.contains(key) {
                link.told_refused.insert(*key);
                status.refused.insert(*key);
            }
        }
    }

    /// Queues the entries stored since for the other peer, or tells it that they are when it
    /// has them.
    fn queue_new(&self, link: &mut Link, local: &Local) {
        let log = local.project.log();
        let stored = local.stored.min(log.len());
        if link.cursor >= stored {
            return;
        }
        let removed = link.is_removed();
        let told = self.talked_of(link, local.project.user());
        let mut new: Vec<usize> = Vec::new();
        for (at, entry) in log.iter().enumerate().take(stored).skip(link.cursor) {
            let key = entry.key();
            if !link.theirs.has(&key) {
                if !removed && told(&key) {
                    new.push(at);
                }
            } else if at >= link.summarized && told(&key) {
                link.status.stored.insert(key);
            }
        }
        new.sort_by_key(|&at| log[at].key());
        link.to_send.extend(new);
        link.cursor = stored;
    }

    /// The next message for the other peer, the one it waits for most first.
    fn next_message(
        &self,
        id: LinkId,
        link: &mut Link,
        local: Option<&mut Local>,
    ) -> Result<Option<(Channel, Vec<u8>)>, LinkError> {
        let reliable = |message| Ok(Some((Channel::Reliable, message)));
        let opening = &mut link.opening;
        let Some(local) = local.filter(|_| opening.agreed && opening.share) else {
            return Ok(None);
        };
        let project = local.project.uuid();
        if !opening.sent_welcome {
            opening.sent_welcome = true;
            let root = local.project.root();
            let peer = self.name;
            return reliable(message::welcome(&Welcome {
                project,
                root,
                peer,
            }));
        }
        if link.other != Other::Host && link.grant_due {
            if let Some(grant) = &link.grant {
                link.grant_due = false;
                return reliable(message::grant(grant));
            }
        }
        let removed = link.is_removed();
        let opening = &mut link.opening;
        let Some(theirs) = opening.theirs else {
            return Ok(None);
        };
        if theirs.project != project {
            return Err(LinkError::OtherProject);
        }
        if !opening.sent_summary {
            // Who was removed learns only of the entries they list.
            if removed && !opening.got_summary {
                return Ok(None);
            }
            opening.sent_summary = true;
            return reliable(message::summary(&self.summary(link, local)));
        }
        if !opening.got_summary {
            return Ok(None);
        }
        self.report(link, local.project.user());
        self.queue_new(link, local);
        if !link.status.is_empty() {
            return reliable(message::status(&std::mem::take(&mut link.status)));
        }
        if let Some((update, first)) = self.next_unsaved(id, link) {
            let message = message::unsaved(&update);
            let lossy = !first && update.value.is_some() && message.len() <= ROOM;
            let channel = if lossy {
                Channel::Unsaved
            } else {
                Channel::Reliable
            };
            return Ok(Some((channel, message)));
        }
        if let Some(file) = link.enough.pop_first() {
            return reliable(message::enough(file));
        }
        if let Some(want) = link.want.pop_front() {
            return reliable(message::want(&want));
        }
        // Before the entries, which may name it again.
        if let Some(file) = self.next_have(link, local.project) {
            return reliable(message::have(file));
        }
        if let Some(entries) = next_entries(link, local.project, local.reg)? {
            return reliable(entries);
        }
        // An entry the other peer got meanwhile is not sent, only told as stored.
        if !link.status.is_empty() {
            return reliable(message::status(&std::mem::take(&mut link.status)));
        }
        let piece = self.next_piece(link, local);
        Ok(piece.map(|message| (Channel::Reliable, message)))
    }

    /// Which entries this peer and that on `link` still talk of. With a removed guest only those of
    /// the guest: the others would tell when somebody works. `user` writes in this peer's project.
    fn talked_of(&self, link: &Link, user: UserId) -> impl Fn(&LogKey) -> bool + '_ {
        let removed = link.is_removed() || link.grant.is_some_and(|grant| grant.removed);
        let guest = match (link.other, &self.admission) {
            (Other::Guest(who), Some(admission)) => admission.participant(who).map(|p| p.user),
            _ => Some(user),
        };
        move |key| {
            let writer = self.writers.get(&key.session);
            !removed || (guest.is_some() && writer == guest.as_ref())
        }
    }

    fn summary(&self, link: &mut Link, local: &Local) -> Summary {
        let log = local.project.log();
        let (stored, rest) = log.split_at(local.stored.min(log.len()));
        link.summarized = stored.len();
        link.told_at = Some((self.beside, self.index.len()));
        link.told_aside = self.aside.iter().copied().collect();
        link.told_refused = self.refused.iter().copied().collect();
        let aside = self.aside.iter().copied();
        if link.is_removed() {
            let (theirs, told) = (&link.theirs, self.talked_of(link, local.project.user()));
            let known = |key: &LogKey| {
                told(key) && (theirs.stored.contains(key) || theirs.held.contains(key))
            };
            return Summary {
                stored: stored.iter().map(LogEntry::key).filter(known).collect(),
                held: rest
                    .iter()
                    .map(LogEntry::key)
                    .chain(aside)
                    .filter(known)
                    .collect(),
                ..Summary::default()
            };
        }
        Summary {
            stored: stored.iter().map(LogEntry::key).collect(),
            held: rest.iter().map(LogEntry::key).chain(aside).collect(),
            refused: link.told_refused.clone(),
            files: self.files.named.len() as u64,
        }
    }

    /// The next value to say, and whether this connection tells it for the first time.
    fn next_unsaved(&self, id: LinkId, link: &mut Link) -> Option<(Update, bool)> {
        if link.is_removed() {
            link.first_unsaved.clear();
            link.unsaved.clear();
        }
        // A guest does not know their own under the name the host gave it.
        if matches!(link.other, Other::Guest(_)) {
            let own = |key: &SlotKey| self.unsaved.came_by(*key, id);
            link.first_unsaved.retain(|key| !own(key));
            link.unsaved.retain(|key| !own(key));
        }
        while let Some(key) = link.first_unsaved.pop_first() {
            link.unsaved.remove(&key);
            if let Some(update) = self.unsaved.update(key) {
                return Some((update, true));
            }
        }
        while let Some(key) = link.unsaved.pop_first() {
            if let Some(update) = self.unsaved.update(key) {
                return Some((update, false));
            }
        }
        None
    }

    /// A file the other peer asked for in vain that the project holds by now.
    fn next_have(&self, link: &mut Link, project: &Project) -> Option<AttachmentId> {
        let at = (self.files.named.len(), self.files.missing.len());
        if link.is_removed() {
            return None;
        }
        if link.denied_at == Some(at) {
            return None;
        }
        let here = |file: &&AttachmentId| {
            let attachment = project.attachment(**file);
            self.files.named.contains(file)
                && !self.files.withheld.contains(file)
                && attachment.is_some_and(|bytes| bytes.len() as u64 <= MAX_FILE)
        };
        let Some(file) = link.denied.iter().find(here).copied() else {
            link.denied_at = Some(at);
            return None;
        };
        link.denied.remove(&file);
        Some(file)
    }

    /// The next piece of a file the other peer asked for, or that this one can't give it.
    fn next_piece(&self, link: &mut Link, local: &mut Local) -> Option<Vec<u8>> {
        for _ in 0..link.serve.len() {
            let want = link.serve.pop_front()?;
            let file = want.id;
            // The files of this device may be those of other projects.
            let named = self.files.named.contains(&file)
                && !self.files.withheld.contains(&file)
                && !link.is_removed();
            let attachment = local
                .project
                .attachment(file)
                .filter(|_| named)
                .map(Arc::clone);
            if attachment.is_none() && link.serving.as_ref().is_none_or(|(of, _)| *of != file) {
                // Not read either, since the time it takes would tell that it is here.
                let read = if named {
                    local.files.read(file)
                } else {
                    FileRead::Missing
                };
                match read {
                    FileRead::Bytes(bytes) if AttachmentId::of(&bytes) == file => {
                        link.serving = Some((file, bytes));
                    }
                    FileRead::Later => {
                        link.serve.push_back(want);
                        continue;
                    }
                    FileRead::Bytes(_) | FileRead::Missing => return Some(deny(link, file)),
                }
            }
            let bytes: &[u8] = match (&attachment, &link.serving) {
                (Some(attachment), _) => attachment,
                (None, Some((_, bytes))) => bytes,
                (None, None) => &[],
            };
            let total = bytes.len() as u64;
            if total > MAX_FILE {
                return Some(deny(link, file));
            }
            // Asked past its end, by who got wrong bytes elsewhere, the length alone tells.
            let at = usize::try_from(want.offset).unwrap_or(usize::MAX);
            let rest = bytes.get(at..).unwrap_or_default();
            let part = &rest[..rest.len().min(CHUNK)];
            let message = message::piece(&want, total, part);
            if part.len() < rest.len() {
                let offset = want.offset + part.len() as u64;
                link.serve.push_front(Want { offset, ..want });
            } else {
                link.serving = None;
            }
            return Some(message);
        }
        None
    }

    /// Says the slots `keys` to every connection but the one being pumped.
    fn pass_on(&mut self, keys: &[SlotKey]) {
        for link in self.links.values_mut() {
            link.unsaved.extend(keys);
        }
    }

    /// Shows `value` to the other peers in this peer's `slot`, such as the draft of one data,
    /// without saving it. It stays until [`Peer::clear_unsaved`], and reaches peers that connect
    /// later too.
    ///
    /// # Errors
    /// Returns [`UnsavedTooLarge`] for more than 4 MiB of JSON, and shows what `slot` had before.
    pub fn set_unsaved(
        &mut self,
        slot: Uuid,
        value: &serde_json::Value,
    ) -> Result<(), UnsavedTooLarge> {
        let news = self.unsaved.set(slot, Some(value), self.now)?;
        self.pass_on(news.as_slice());
        Ok(())
    }

    /// Takes back what this peer showed in `slot`.
    pub fn clear_unsaved(&mut self, slot: Uuid) {
        if let Ok(news) = self.unsaved.set(slot, None, self.now) {
            self.pass_on(news.as_slice());
        }
    }

    /// What other peers show now, also those reached through others.
    pub fn unsaved(&self) -> impl Iterator<Item = Unsaved<'_>> {
        self.unsaved.of_others()
    }

    /// The name others see this peer's slots under.
    #[must_use]
    pub const fn origin(&self) -> Origin {
        self.unsaved.own()
    }

    /// The entries the peer on `link` stored, as it told so far. A caller that keeps them can say
    /// after a restart which changes still wait.
    #[must_use]
    pub fn stored_by(&self, link: LinkId) -> Option<&Keys> {
        Some(&self.links.get(&link)?.theirs.stored)
    }

    /// The entries the peer on `link` refused.
    #[must_use]
    pub fn refused_by(&self, link: LinkId) -> Option<&Keys> {
        Some(&self.links.get(&link)?.theirs.refused)
    }

    /// Whether the peer on `link` is the host and answered to every entry of this guest's log, so
    /// [`Peer::refused_work`] knows of all it refused.
    #[must_use]
    pub fn has_judged(&self, link: LinkId) -> bool {
        let link = self.links.get(&link);
        link.is_some_and(|link| link.other == Other::Host && link.is_answered(0))
    }

    /// The changes of this guest the host on `link` refused, with all that builds on them, and a
    /// copy of `project` to keep them in. `None` while there are none, or while the host has not
    /// answered to every other one.
    ///
    /// The caller stores the copy, then calls [`Peer::let_go`]. The next pump goes on without
    /// them. Nothing is lost when it does so later or not at all.
    ///
    /// It reads the whole log, so the caller looks again only once [`Peer::said`],
    /// [`Peer::has_judged`] or the log changed.
    #[must_use]
    pub fn refused_work(&self, link: LinkId, project: &Project) -> Option<RefusedWork> {
        if !self.has_judged(link) {
            return None;
        }
        let link = self.links.get(&link)?;
        let theirs = &link.theirs;
        if theirs.refused.is_empty() {
            return None;
        }
        let keys = project.log().iter().map(LogEntry::key);
        let refused = keys.filter(|k| theirs.refused.contains(k) && !theirs.stored.contains(k));
        let denial = |key: LogKey| link.reasons.get(&key).copied();
        let refused = refused.map(|key| (key, denial(key).unwrap_or(Denial::Invalid)));
        project.refused_work(&refused.collect())
    }

    /// Takes `work` out of `project` once its copy is stored, while the host on `link` still
    /// refuses it. The link may be a later one than `work` is from: a host judges anew on each.
    /// The caller stores the shorter project next.
    ///
    /// # Errors
    /// Returns [`OutdatedCopy`] and drops nothing when the host has not refused it on this
    /// connection or took some of it since, or when newer work builds on it.
    /// [`Peer::refused_work`] then says what is refused now.
    pub fn let_go(
        &self,
        link: LinkId,
        project: &mut Project,
        work: &RefusedWork,
    ) -> Result<(), OutdatedCopy> {
        let link = self.links.get(&link).ok_or(OutdatedCopy)?;
        let theirs = &link.theirs;
        let refused = work.refused().iter().all(|(key, denial)| {
            let refused = theirs.refused.contains(key);
            let takes = theirs.stored.contains(key) || (theirs.held.contains(key) && !refused);
            let follows = matches!(denial, Denial::BuildsOn(on) if work.refused().contains_key(on));
            !takes && (refused || follows)
        });
        if link.other != Other::Host || !refused {
            return Err(OutdatedCopy);
        }
        project.drop_refused(work)
    }

    /// The entries of `project` the peer on `link` has neither stored nor refused, in key order.
    /// From a host who removed this guest only their own are, since it says nothing of the others.
    ///
    /// The connection that ended last still tells what the peer had said until then, one that ended
    /// before the peer said what it holds aside. Of any other every entry waits.
    #[must_use]
    pub fn waiting(&self, link: LinkId, project: &Project) -> Vec<LogKey> {
        let ended = self.ended.as_ref().filter(|(ended, _)| *ended == link);
        if let (None, Some((_, told))) = (self.links.get(&link), ended) {
            let user = BTreeSet::from([project.user()]);
            let mut keys = told.leaves(project, told.own_only.then_some(&user));
            keys.retain(|key| !told.refused.contains(key));
            return keys;
        }
        let mut keys: Vec<LogKey> = project.log().iter().map(LogEntry::key).collect();
        if let Some(link) = self.links.get(&link) {
            let (theirs, talked) = (&link.theirs, self.talked_of(link, project.user()));
            keys.retain(|key| {
                talked(key) && !theirs.stored.contains(key) && !theirs.refused.contains(key)
            });
        }
        keys.sort_unstable();
        keys
    }

    /// Whether this connection has its own receipts, independent of any earlier one.
    #[must_use]
    pub fn has_summary(&self, link: LinkId) -> bool {
        self.links
            .get(&link)
            .is_some_and(|link| link.opening.got_summary)
            || self.ended.as_ref().is_some_and(|(ended, _)| *ended == link)
    }

    /// What the peer said of the entries of the project, on the newest connection on which it
    /// said what it holds. `None` when it never did.
    #[must_use]
    pub fn told(&self) -> Option<Told> {
        let mut links = self.links.values().rev();
        let told = links.find(|link| link.opening.got_summary).map(Link::told);
        told.or_else(|| self.ended.as_ref().map(|(_, told)| told.clone()))
    }

    /// Goes on from what the peer said before a restart ([`Peer::told`]), until it says more.
    pub fn remember(&mut self, told: Told) {
        self.ended = Some((LinkId(0), told));
        self.note_said(true);
    }

    /// Forgets what the peer said on connections that ended.
    pub fn forget(&mut self) {
        self.ended = None;
        self.note_said(true);
    }

    /// Moves whenever [`Peer::told`] or [`Peer::users`] says something else, which costs no look at it.
    #[must_use]
    pub const fn said(&self) -> Said {
        self.said
    }

    const fn note_said(&mut self, own: bool) {
        self.said.all += 1;
        self.said.own += own as u64;
    }

    /// Whether this device wrote `session`.
    fn is_own(&self, session: SessionId) -> bool {
        let writer = self.writers.get(&session);
        writer.is_some_and(|user| self.users.contains(user))
    }

    /// Counts what `user` wrote as written on this device too, such as before it lost its user and
    /// went on as another one. The user of the project counts from the first pump on.
    pub fn count_as_own(&mut self, user: UserId) {
        if self.users.insert(user) {
            self.note_said(true);
        }
    }

    /// Whom [`Peer::count_as_own`] named and who the project was pumped as.
    #[must_use]
    pub const fn users(&self) -> &BTreeSet<UserId> {
        &self.users
    }

    /// Every entry of this device, including those for which a previous receipt may be stale.
    #[must_use]
    pub fn own_keys(&self, project: &Project) -> Vec<LogKey> {
        let mut users = self.users.clone();
        users.insert(project.user());
        Told::default().leaves(project, Some(&users))
    }

    /// What of the entries this device wrote to `project` waits, by what the peer said last
    /// ([`Peer::told`]), also of those written since. `None` when it never said what it holds.
    ///
    /// Those of others came from the peer or go there from who wrote them, also where the peer
    /// ended before it said so.
    #[must_use]
    pub fn waited(&self, project: &Project) -> Option<Waited> {
        let told = self.told()?;
        let mut waited = Waited::default();
        let mut users = self.users.clone();
        users.insert(project.user());
        for key in told.leaves(project, Some(&users)) {
            let kind = if told.refused.contains(&key) {
                &mut waited.refused
            } else if told.held.contains(&key) {
                &mut waited.held
            } else {
                &mut waited.missing
            };
            kind.push(key);
        }
        Some(waited)
    }

    /// How much of what the peer on `link` has arrived here.
    #[must_use]
    pub fn progress(&self, link: LinkId) -> Option<Progress> {
        let theirs = &self.links.get(&link)?.theirs;
        let here = self.index.keys().filter(|key| theirs.stored.contains(key));
        let named = self.files.named.len() as u64;
        Some(Progress {
            entries: (here.count() as u64, theirs.stored.count()),
            files: (
                named - self.files.missing.len() as u64,
                named.max(theirs.files),
            ),
        })
    }

    /// Whether everything the peer on `link` said to have is here. A file it said to lack never
    /// comes from it, so that one doesn't count.
    #[must_use]
    pub fn has_all(&self, link: LinkId) -> bool {
        self.links.get(&link).is_some_and(|link| {
            let stored = &link.theirs.stored;
            let here = self.index.keys().filter(|key| stored.contains(key));
            let mut missing = self.files.missing.keys();
            here.count() as u64 >= stored.count() && missing.all(|file| link.lacks.contains(file))
        })
    }

    /// Whether the peer on `link` and this one, whose project is `project`, have nothing left to
    /// send each other: each entry one stored the other has stored too, holds aside or refused,
    /// and no file is on its way.
    #[must_use]
    pub fn settled(&self, link: LinkId, project: &Project) -> bool {
        let Some(state) = self.links.get(&link) else {
            return false;
        };
        let theirs = &state.theirs;
        let mut here: HashSet<&LogKey> = self.index.keys().collect();
        here.extend(&self.aside);
        here.extend(&self.refused);
        here.retain(|key| theirs.stored.contains(key));
        state.opening.done()
            && state.cursor == project.log_len()
            && state.to_send.is_empty()
            && state.flying.is_empty()
            && state.gone.is_empty()
            && state.queue.is_empty()
            && state.status.is_empty()
            && !state.grant_due
            && state.frames.is_empty()
            && state.want.is_empty()
            && state.enough.is_empty()
            && state.serve.is_empty()
            && !self.files.waits_for(link)
            && here.len() as u64 == theirs.stored.count()
    }
}

/// Tells the guest on `link` that the project does not get its entry at `key`.
fn refuse(link: &mut Link, key: LogKey, denial: Denial) {
    link.status.refused.insert(key);
    link.status.denied.insert(key, denial);
    link.told_refused.insert(key);
    // The project may get another entry at this key, from whom it belongs to.
    link.theirs.stored.remove(&key);
}

/// Refuses the entry at `key`, the first in the queue of the guest on `link`, for the files it adds.
fn refuse_front(link: &mut Link, key: LogKey) {
    link.judged.refuse(key);
    if let Some((_, share)) = link.queue.pop_front() {
        link.queue_bytes -= share;
    }
    refuse(link, key, Denial::Invalid);
}

/// Tells the other peer that this one can't give `file`. Past the bound it won't hear of the
/// file coming here later, since a project may name any number of files nobody has.
fn deny(link: &mut Link, file: AttachmentId) -> Vec<u8> {
    if link.denied.len() < MAX_DENIED {
        link.denied.insert(file);
    }
    message::lacks(file)
}

/// The next entries the other peer lacks, as many as fit in one message and in the window.
fn next_entries(
    link: &mut Link,
    project: &Project,
    reg: &ModuleRegistry,
) -> Result<Option<Vec<u8>>, LinkError> {
    let log = project.log();
    let (mut batch, mut size) = (Vec::new(), 0);
    while link.flying_bytes < WINDOW && size < BATCH {
        let Some(at) = link.to_send.pop_front() else {
            break;
        };
        let key = log[at].key();
        if link.theirs.has(&key) {
            link.status.stored.insert(key);
            continue;
        }
        if let Some(bound) = log[at].past_bounds(reg) {
            return Err(LinkError::PastBounds(key, bound));
        }
        let json = message::entry_json(&log[at]);
        let files: BTreeSet<AttachmentId> = log[at].attachments().collect();
        let sizes = files.iter().filter_map(|file| project.attachment(*file));
        // A longer one is told as lacking.
        let sizes = sizes
            .map(|file| file.len() as u64)
            .filter(|n| *n <= MAX_FILE);
        let held: u64 = sizes.sum();
        if json.len() + 2 > MAX_JSON || held > MAX_HELD || files.len() > MAX_FILES {
            return Err(LinkError::TooLarge(key));
        }
        if size + json.len() + 2 > MAX_JSON {
            link.to_send.push_front(at);
            break;
        }
        size += json.len() + 1;
        link.flying.insert(key, json.len() + 2);
        link.flying_bytes += json.len() + 2;
        batch.push(json);
    }
    Ok((!batch.is_empty()).then(|| message::entries(&batch)))
}
