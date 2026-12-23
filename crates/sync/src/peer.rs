//! One peer of a project and its connections to others.

use crate::files::{Ask, Fetching, Source, Taken, MAX_ASKED, MAX_FILE, MAX_FILES, MAX_HELD};
use crate::frame::{split, Joined, ROOM};
use crate::keys::Keys;
use crate::link::{Link, LinkId, WINDOW};
use crate::message::{self, Message, ReadError, Step, Summary, Want, Welcome, CHUNK, MAX_JSON};
use crate::report::Progress;
use crate::transport::{Channel, Disconnected, FileRead, Files, Transport};
use crate::unsaved::{Origin, SlotKey, Slots, Unsaved, UnsavedTooLarge, Update};
use crate::versions::{VersionMismatch, Versions};
use project::{
    AttachmentId, Delivery, InsertAttachmentError, Invalid, LogEntry, LogKey, ModuleRegistry,
    Project, ProjectSource,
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

/// Milliseconds after which files no entry waits for are looked for again.
const TIDY: u64 = 1000;

/// The open project and what it needs of its device, lent for one call.
pub struct Local<'a> {
    /// The project of every call of one [`Peer`]. Its log only ever grows.
    pub project: &'a mut Project,
    pub reg: &'a ModuleRegistry,
    pub files: &'a mut dyn Files,
    /// How many entries of the log are stored safely. Only those are passed on and told as
    /// stored, so a crash never leaves another peer with more of the project than this one.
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
    /// What other peers show without saving it changed.
    UnsavedChanged,
    /// A file that arrived could not be stored. Its entry waits, and the next pump tries again.
    FileNotStored(AttachmentId, std::io::Error),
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
}

impl Peer {
    /// A peer of a build with the modules of `reg`.
    #[must_use]
    pub fn new(reg: &ModuleRegistry) -> Self {
        Self {
            versions: Versions::of(reg),
            name: Uuid::new_v4(),
            links: BTreeMap::new(),
            connected: 0,
            now: 0,
            index: HashMap::new(),
            beside: None,
            aside: HashSet::new(),
            refused: HashSet::new(),
            files: Fetching::default(),
            tidied: (0, None),
            unsaved: Slots::new(),
        }
    }

    /// Starts on a new connection. The peers only tell their versions until [`Peer::share`].
    pub fn connect(&mut self) -> LinkId {
        self.connected += 1;
        let id = LinkId(self.connected);
        self.links.insert(id, Link::default());
        self.files.newest = id;
        id
    }

    /// Lets the project pass on `link`, once both sides agree on their versions. A host calls it
    /// for a guest it admitted, a guest once it has a project to receive into.
    pub fn share(&mut self, link: LinkId) {
        if let Some(link) = self.links.get_mut(&link) {
            link.opening.share = true;
        }
    }

    /// Ends the connection `link`. Files that arrived in part stay a while for the next one of the
    /// same peer. Returns whether something others show without saving it went with it.
    pub fn disconnect(&mut self, link: LinkId) -> bool {
        self.links.remove(&link);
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
        if let Some(local) = local.as_deref_mut() {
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
        if lost {
            return Err(Disconnected.into());
        }
        while transport.ready() {
            if link.frames.is_empty() {
                let next = self.next_message(link, local.as_deref_mut())?;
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

    /// Reads the entries the log gained and what the project keeps beside it.
    fn catch_up(&mut self, local: &Local) {
        let log = local.project.log();
        for (at, entry) in log.iter().enumerate().skip(self.index.len()) {
            self.index.insert(entry.key(), at);
            for id in entry.attachments() {
                if self.files.named.insert(id) {
                    self.files.missing.insert(id, false);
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
                link.theirs.stored.extend(summary.stored)?;
                link.theirs.held.extend(summary.held)?;
                link.theirs.refused.extend(summary.refused)?;
                link.theirs.files = summary.files;
                self.unsaved.renew();
                link.unsaved.clear();
                link.first_unsaved = self.unsaved.shown().collect();
            }
            Message::Unsaved(update) => {
                if let Some(news) = self.unsaved.take(update, id, self.now) {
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
                if link.queue_bytes + bytes > WINDOW + MAX_JSON {
                    return Err(LinkError::Broken("it does not wait for an answer"));
                }
                let share = bytes / entries.len();
                let keys = entries.iter().map(LogEntry::key).collect();
                link.theirs.stored.extend(keys)?;
                for entry in entries {
                    link.queue_bytes += share;
                    link.queue.push_back((entry, share));
                }
            }
            Message::Status(status) => {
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
                Taken::NoRoom => link.enough.push(piece.id),
            },
            Message::Lacks(file) => {
                if self.files.lacks(file, id, self.now) {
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
        for (file, bytes, stored) in self.files.unstored() {
            match local.files.write(file, bytes) {
                Ok(()) => *stored = true,
                Err(error) => events.push(Event::FileNotStored(file, error)),
            }
        }
        let ready = self.ready_entries(id, link, local)?;
        if !ready.is_empty() {
            link.fresh.extend(ready.iter().map(LogEntry::key));
            events.push(Event::Received(local.project.receive(&ready, local.reg)));
            self.catch_up(local);
        }
        self.fill_missing(id, link, local);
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
            Ask::Send(want) => link.want.push_back(want),
            Ask::Instead(want, late) => {
                link.want.push_back(want);
                if let Some(late) = self.links.get_mut(&late) {
                    late.want.retain(|want| want.id != file);
                    late.enough.push(file);
                }
            }
            Ask::Waits => {}
            Ask::Full => return false,
        }
        true
    }

    /// The entries at the front of the queue whose files are here. The first one that waits for
    /// a file is asked for it and holds the ones behind it up, which mostly name it anyway.
    fn ready_entries(
        &mut self,
        id: LinkId,
        link: &mut Link,
        local: &mut Local,
    ) -> Result<Vec<LogEntry>, LinkError> {
        let mut ready = Vec::new();
        while let Some((entry, _)) = link.queue.front() {
            let files: BTreeSet<AttachmentId> = entry.attachments().collect();
            if files.len() > MAX_FILES {
                return Err(LinkError::Broken("a change adds too many files"));
            }
            let mut waits = false;
            for &file in &files {
                if local.project.attachment(file).is_some()
                    || self.files.is_stored(file)
                    || link.lacks.contains(&file)
                {
                    continue;
                }
                if !self.files.is_arriving(file) && !self.files.is_here(file) {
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
            if waits {
                if self.files.never_fit(&files, id) {
                    return Err(LinkError::Broken("the files of a change are too large"));
                }
                break;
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
            if local.project.attachment(file).is_some() {
                self.files.missing.remove(&file);
                continue;
            }
            let looked = looked && !self.files.found.contains(&file);
            let read = match self.files.give(file) {
                Some(bytes) => FileRead::Bytes(bytes),
                None if looked => FileRead::Missing,
                None => local.files.read(file),
            };
            match read {
                FileRead::Bytes(bytes) => match local.project.insert_attachment(file, bytes) {
                    Ok(()) => {
                        self.files.missing.remove(&file);
                        continue;
                    }
                    Err(
                        InsertAttachmentError::HashMismatch | InsertAttachmentError::Unreferenced,
                    ) => {}
                },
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
    fn report(&self, link: &mut Link) {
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
                link.status.gone.push(key);
            }
        }
        let at = (self.beside, self.index.len());
        if link.told_at == Some(at) {
            return;
        }
        link.told_at = Some(at);
        let status = &mut link.status;
        link.told_aside.retain(|key| {
            if self.aside.contains(key) {
                return true;
            }
            if !self.index.contains_key(key) && !self.refused.contains(key) {
                status.gone.push(*key);
            }
            false
        });
        for key in &self.refused {
            if !link.told_refused.contains(key) {
                link.told_refused.insert(*key);
                status.refused.insert(*key);
            }
        }
    }

    /// Queues the entries stored since for the other peer, or tells it that they are when it
    /// has them.
    fn queue_new(link: &mut Link, local: &Local) {
        let log = local.project.log();
        let stored = local.stored.min(log.len());
        if link.cursor >= stored {
            return;
        }
        let mut new: Vec<usize> = Vec::new();
        for (at, entry) in log.iter().enumerate().take(stored).skip(link.cursor) {
            let key = entry.key();
            if !link.theirs.has(&key) {
                new.push(at);
            } else if at >= link.summarized {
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
        let Some(theirs) = opening.theirs else {
            return Ok(None);
        };
        if theirs.project != project {
            return Err(LinkError::OtherProject);
        }
        if !opening.sent_summary {
            opening.sent_summary = true;
            return reliable(message::summary(&self.summary(link, local)));
        }
        if !opening.got_summary {
            return Ok(None);
        }
        self.report(link);
        Self::queue_new(link, local);
        if !link.status.is_empty() {
            return reliable(message::status(&std::mem::take(&mut link.status)));
        }
        if let Some((update, first)) = self.next_unsaved(link) {
            let message = message::unsaved(&update);
            let lossy = !first && update.value.is_some() && message.len() <= ROOM;
            let channel = if lossy {
                Channel::Unsaved
            } else {
                Channel::Reliable
            };
            return Ok(Some((channel, message)));
        }
        if let Some(file) = link.enough.pop() {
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

    fn summary(&self, link: &mut Link, local: &Local) -> Summary {
        let log = local.project.log();
        let (stored, rest) = log.split_at(local.stored.min(log.len()));
        link.summarized = stored.len();
        link.told_at = Some((self.beside, self.index.len()));
        link.told_aside = self.aside.iter().copied().collect();
        link.told_refused = self.refused.iter().copied().collect();
        let aside = self.aside.iter().copied();
        Summary {
            stored: stored.iter().map(LogEntry::key).collect(),
            held: rest.iter().map(LogEntry::key).chain(aside).collect(),
            refused: link.told_refused.clone(),
            files: self.files.named.len() as u64,
        }
    }

    /// The next value to say, and whether this connection tells it for the first time.
    fn next_unsaved(&self, link: &mut Link) -> Option<(Update, bool)> {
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
        if link.denied_at == Some(at) {
            return None;
        }
        let here = |file: &&AttachmentId| {
            let attachment = project.attachment(**file);
            self.files.named.contains(file)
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
            let named = self.files.named.contains(&file);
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

    /// The entries of `project` the peer on `link` has neither stored nor refused, in key order.
    #[must_use]
    pub fn waiting(&self, link: LinkId, project: &Project) -> Vec<LogKey> {
        let theirs = self.links.get(&link).map(|link| &link.theirs);
        let mut keys: Vec<LogKey> = project.log().iter().map(LogEntry::key).collect();
        if let Some(theirs) = theirs {
            keys.retain(|key| !theirs.stored.contains(key) && !theirs.refused.contains(key));
        }
        keys.sort_unstable();
        keys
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
            && state.frames.is_empty()
            && state.want.is_empty()
            && state.enough.is_empty()
            && state.serve.is_empty()
            && !self.files.waits_for(link)
            && here.len() as u64 == theirs.stored.count()
    }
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
