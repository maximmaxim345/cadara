//! Devices with a project each, connected in memory: what a device stored survives its restart,
//! and a connection loses what is on its way when it is cut.

#![allow(dead_code, reason = "each test file uses its own part of the devices")]

#[path = "../../../modules/tests/common/peers.rs"]
pub mod peers;

pub mod acts;
pub mod messages;

use peers::Peer as Part;
use project::{
    Access, Admission, AttachmentId, BranchId, Change, ChangeBuilder, GivenFiles, LogEntry, LogKey,
    LogPayload, ModuleRegistry, ParticipantId, Project, ProjectSource, RefusedWork, UserId,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;
use sync::{Channel, Disconnected, Event, FileRead, Files, LinkError, LinkId, Local, Transport};

/// Changes of about `kib` KiB, none of whose names is longer than a peer takes.
#[allow(dead_code, reason = "not every test file needs large entries")]
pub fn large_changes(kib: usize) -> Vec<Change> {
    let folder = |i| format!("/{i} {}", "a".repeat(50 << 10));
    (0..kib.div_ceil(50))
        .map(|i| Change::CreateFolder(folder(i).try_into().unwrap()))
        .collect()
}

type Messages = VecDeque<(Channel, Vec<u8>)>;

/// A connection between two devices.
#[derive(Debug, Default)]
pub struct Wire {
    /// What is on its way to either side.
    pub to: [Messages; 2],
    pub cut: bool,
    /// How many more messages it moves before it is cut.
    pub left: Option<usize>,
    /// How many messages of either side it takes before the other read them.
    pub room: Option<usize>,
    /// How many messages it took.
    pub sent: usize,
    pub bytes: usize,
}

pub struct End {
    pub wire: Rc<RefCell<Wire>>,
    pub side: usize,
}

impl Transport for End {
    fn ready(&mut self) -> bool {
        let wire = self.wire.borrow();
        let waiting = wire.to[1 - self.side].len();
        wire.cut || wire.room.is_none_or(|room| waiting < room)
    }

    fn send(&mut self, channel: Channel, message: Vec<u8>) -> Result<(), Disconnected> {
        let mut wire = self.wire.borrow_mut();
        if wire.left == Some(0) {
            wire.cut = true;
        }
        if wire.cut {
            wire.to = Default::default();
            return Err(Disconnected);
        }
        assert!(message.len() <= sync::MAX_FRAME);
        wire.left = wire.left.map(|left| left - 1);
        wire.sent += 1;
        wire.bytes += message.len();
        wire.to[1 - self.side].push_back((channel, message));
        Ok(())
    }

    fn receive(&mut self) -> Result<Option<(Channel, Vec<u8>)>, Disconnected> {
        let mut wire = self.wire.borrow_mut();
        match wire.to[self.side].pop_front() {
            None if wire.cut => Err(Disconnected),
            message => Ok(message),
        }
    }
}

/// What a device keeps over a restart.
#[derive(Default)]
pub struct Disk {
    pub log: Vec<u8>,
    pub waiting: Option<Vec<u8>>,
    /// What a guest may write.
    pub viewer: Option<Vec<u8>>,
    /// Whom a host admitted.
    pub admission: Option<Vec<u8>>,
    /// The files the project was given ([`Project::given_files`]).
    pub given: Option<GivenFiles>,
    /// The projects of refused work, by their id.
    pub copies: BTreeMap<uuid::Uuid, Vec<u8>>,
    pub files: BTreeMap<AttachmentId, Vec<u8>>,
    /// Writes of files fail.
    pub full: bool,
    /// Files read, to tell that none is read again and again.
    pub reads: usize,
}

impl Files for Disk {
    fn read(&mut self, id: AttachmentId) -> FileRead {
        self.reads += 1;
        let file = self.files.get(&id).cloned();
        file.map_or(FileRead::Missing, FileRead::Bytes)
    }

    fn write(&mut self, id: AttachmentId, bytes: &[u8]) -> std::io::Result<()> {
        if self.full {
            return Err(std::io::Error::other("no space left"));
        }
        assert_eq!(AttachmentId::of(bytes), id);
        self.files.insert(id, bytes.to_vec());
        Ok(())
    }

    fn remove(&mut self, id: AttachmentId) {
        assert!(self.files.remove(&id).is_some());
    }
}

pub struct Device {
    pub part: Part,
    pub peer: sync::Peer,
    pub disk: Disk,
    pub user: UserId,
    /// Entries of the log on the disk.
    pub stored: usize,
    /// [`Project::times_dropped`] of the log on the disk.
    dropped: u64,
    pub events: Vec<Event>,
    /// Whom the host admitted it as.
    pub participant: Option<ParticipantId>,
}

impl Device {
    pub fn new(part: Part, reg: &ModuleRegistry) -> Self {
        let user = part.project.user();
        let mut device = Self {
            part,
            peer: sync::Peer::new(reg),
            disk: Disk::default(),
            user,
            stored: 0,
            dropped: 0,
            events: Vec::new(),
            participant: None,
        };
        device.save(reg);
        device
    }

    pub const fn project(&self) -> &Project {
        &self.part.project
    }

    /// Stores the project as autosave does: the files first, then the log and what waits.
    pub fn save(&mut self, reg: &ModuleRegistry) {
        let project = &self.part.project;
        for (id, attachment) in project.attachments() {
            let files = &mut self.disk.files;
            files.entry(id).or_insert_with(|| attachment.to_vec());
        }
        if self.stored < project.log_len() || self.dropped != project.times_dropped() {
            self.disk.log = project.to_bytes(reg).unwrap();
        }
        self.disk.waiting = project.waiting_to_bytes(reg).unwrap();
        self.disk.viewer = project.viewer_to_bytes(reg).unwrap();
        let admission = self.peer.admission();
        self.disk.admission = admission.map(|admission| admission.to_bytes().unwrap());
        self.disk.given = project.given_files();
        self.dropped = project.times_dropped();
        self.stored = project.log_len();
    }

    /// Ends the app without another save and opens the project again.
    pub fn restart(&mut self, reg: &ModuleRegistry) {
        let mut project = Project::from_bytes(&self.disk.log, reg).unwrap();
        project.set_user(self.user, None);
        match &self.disk.given {
            Some(given) => project.read_given(given).unwrap(),
            None => project.take_given(project.files_of_user().unwrap()),
        }
        if let Some(waiting) = &self.disk.waiting {
            project.read_waiting(waiting, reg).unwrap();
        }
        if let Some(viewer) = &self.disk.viewer {
            project.read_viewer(viewer, reg).unwrap();
        }
        for id in project.attachment_ids() {
            if let Some(bytes) = self.disk.files.get(&id) {
                project.insert_attachment(id, bytes.clone()).unwrap();
            }
        }
        self.stored = Project::from_bytes(&self.disk.log, reg).unwrap().log_len();
        self.dropped = 0;
        self.peer = sync::Peer::new(reg);
        if let Some(admission) = &self.disk.admission {
            let admission = Admission::from_bytes(admission, &project, reg).unwrap();
            self.peer.host(admission);
        }
        self.part = Part::open(project, self.part.part);
    }

    /// Stores the copy of what the host refused, unless the disk is full or an earlier app stored
    /// it. Returns what the project may let go of then.
    pub fn store_copy(&mut self, link: LinkId, reg: &ModuleRegistry) -> Option<RefusedWork> {
        let work = self.peer.refused_work(link, self.project())?;
        let id = work.copy().uuid();
        let there = self.disk.copies.get(&id);
        let there = there.map(|bytes| Project::from_bytes(bytes, reg).unwrap());
        if there.is_some_and(|there| work.is_kept_in(&there)) {
            return Some(work);
        }
        if self.disk.full {
            return None;
        }
        let bytes = work.copy().to_bytes(reg).unwrap();
        let before = self.disk.copies.insert(id, bytes);
        assert!(before.is_none(), "no copy is written over");
        Some(work)
    }

    /// Keeps what the host refused in a project of its own, as the app does, and lets go of it.
    /// Returns whether there was something to keep and it was.
    pub fn keep_refused(&mut self, link: LinkId, reg: &ModuleRegistry) -> bool {
        let Some(work) = self.store_copy(link, reg) else {
            return false;
        };
        self.let_go(link, &work, reg)
    }

    /// Lets go of `work`, whose copy is stored. Returns whether the host still refuses it.
    pub fn let_go(&mut self, link: LinkId, work: &RefusedWork, reg: &ModuleRegistry) -> bool {
        if self
            .peer
            .let_go(link, &mut self.part.project, work)
            .is_err()
        {
            return false;
        }
        self.stored = 0;
        self.save(reg);
        true
    }

    /// The entries its copies of refused work hold.
    pub fn kept(&self, reg: &ModuleRegistry) -> BTreeSet<LogKey> {
        let copies = self.disk.copies.values();
        let copies = copies.map(|bytes| Project::from_bytes(bytes, reg).unwrap());
        copies
            .flat_map(|copy| copy.log().iter().map(LogEntry::key).collect::<Vec<_>>())
            .collect()
    }

    pub fn pump(
        &mut self,
        link: LinkId,
        end: &mut dyn Transport,
        reg: &ModuleRegistry,
        now: u64,
    ) -> Result<(), LinkError> {
        let mut local = Local {
            project: &mut self.part.project,
            reg,
            files: &mut self.disk,
            stored: self.stored,
        };
        let mut events = self.peer.pump(link, end, Some(&mut local), now);
        let end = events.pop_if(|event| matches!(event, Event::Ended(_)));
        self.events.extend(events);
        match end {
            Some(Event::Ended(error)) => Err(error),
            _ => Ok(()),
        }
    }

    /// Adds a file to the project, as importing one does.
    pub fn add_file(&mut self, bytes: Vec<u8>, reg: &ModuleRegistry) -> AttachmentId {
        let view = self.part.project.create_view(reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let id = cb.add_attachment(bytes);
        self.part.project.apply_changes(cb, reg).unwrap();
        id
    }

    pub fn keys(&self) -> Vec<LogKey> {
        let mut keys: Vec<LogKey> = self.project().log().iter().map(LogEntry::key).collect();
        keys.sort_unstable();
        keys
    }
}

/// A connection of the devices `ends`.
pub struct Cable {
    pub ends: [usize; 2],
    pub links: [LinkId; 2],
    pub wire: Rc<RefCell<Wire>>,
    pub errors: [Option<LinkError>; 2],
}

pub struct World {
    pub reg: ModuleRegistry,
    pub devices: Vec<Device>,
    pub cables: Vec<Cable>,
    pub now: u64,
}

impl World {
    /// Alex's `/Bracket` on `count` devices, of which only the first holds more than its start.
    pub fn new(count: u128) -> Self {
        wasm_libc::init();
        let reg = modules::registry();
        let base = peers::bracket(&reg);
        let others: Vec<Part> = (2..=count).map(|n| base.fork(n)).collect();
        let parts = std::iter::once(base).chain(others);
        let devices = parts.map(|part| Device::new(part, &reg)).collect();
        Self {
            reg,
            devices,
            cables: Vec::new(),
            now: 0,
        }
    }

    /// Connects two devices that both share their project.
    pub fn connect(&mut self, a: usize, b: usize) -> usize {
        let links = [a, b].map(|device| {
            let peer = &mut self.devices[device].peer;
            let link = peer.connect();
            peer.share(link);
            link
        });
        self.cables.push(Cable {
            ends: [a, b],
            links,
            wire: Rc::default(),
            errors: [None, None],
        });
        self.cables.len() - 1
    }

    /// Makes the first device the host, whose guests are the others with `access`.
    pub fn host(&mut self, access: Access) {
        let (host, guests) = self.devices.split_first_mut().unwrap();
        let project = &host.part.project;
        let mut admission = Admission::new(project);
        for guest in guests {
            // The name is no way to tell them apart.
            let id = admission.admit(project, guest.user, "Alex".into(), access);
            guest.participant = Some(id.unwrap());
            // They hold no entry the host lacks.
            guest.part = Part::open(project.fork_replica(guest.user), host.part.part);
            guest.part.project.set_access(Access::View);
            guest.stored = 0;
        }
        host.peer.host(admission);
        host.save(&self.reg);
        for guest in 1..self.devices.len() {
            self.devices[guest].save(&self.reg);
        }
    }

    /// Connects the guest `guest` to the host.
    pub fn connect_guest(&mut self, guest: usize) -> usize {
        let who = self.devices[guest].participant.unwrap();
        let to_guest = self.devices[0].peer.connect();
        self.devices[0].peer.share_with(to_guest, who);
        let peer = &mut self.devices[guest].peer;
        let to_host = peer.connect();
        peer.join(to_host);
        peer.share(to_host);
        self.cables.push(Cable {
            ends: [0, guest],
            links: [to_guest, to_host],
            wire: Rc::default(),
            errors: [None, None],
        });
        self.cables.len() - 1
    }

    /// A session of the guest `guest` and a change in it that names `files`, as an app without them
    /// would write it.
    pub fn naming(&self, guest: usize, files: &[AttachmentId]) -> [LogEntry; 2] {
        let guest = &self.devices[guest];
        let admission = self.devices[0].peer.admission().unwrap();
        let grant = admission.grant(guest.participant.unwrap()).unwrap();
        let session = grant.key.session(guest.project().uuid(), BranchId::main());
        let seen = guest.project().heads();
        let lamport = seen.iter().map(|key| key.lamport).max().unwrap() + 1;
        let start = LogPayload::NewSession {
            user: guest.user,
            branch: BranchId::main(),
            root: None,
            name: None,
        };
        let start = LogEntry::new(LogKey { lamport, session }, 0, None, Some(seen), start);
        let key = LogKey {
            lamport: lamport + 1,
            session,
        };
        let changes = files.iter().map(|file| Change::AddAttachment(*file));
        let changes = LogPayload::Changes(changes.collect());
        let change = LogEntry::new(key, 0, None, Some(vec![start.key()]), changes);
        [start, change]
    }

    /// Puts `frames` on their way to the side `side` of a connection.
    pub fn put(&self, cable: usize, side: usize, frames: Vec<Vec<u8>>) {
        let frames = frames.into_iter().map(|frame| (Channel::Reliable, frame));
        self.cables[cable].wire.borrow_mut().to[side].extend(frames);
    }

    /// Changes what the guest `guest` may write.
    pub fn give(&mut self, guest: usize, access: Access) {
        let who = self.devices[guest].participant.unwrap();
        let admission = self.devices[0].peer.admission_mut().unwrap();
        admission.set_access(who, access);
        let stored = admission.to_bytes().unwrap();
        self.devices[0].disk.admission = Some(stored);
    }

    /// One side of a connection reads and sends.
    pub fn pump(&mut self, cable: usize, side: usize) {
        let cable = &mut self.cables[cable];
        if cable.errors[side].is_some() {
            return;
        }
        let mut end = End {
            wire: Rc::clone(&cable.wire),
            side,
        };
        let device = &mut self.devices[cable.ends[side]];
        let done = device.pump(cable.links[side], &mut end, &self.reg, self.now);
        if let Err(error) = done {
            cable.wire.borrow_mut().cut = true;
            cable.errors[side] = Some(error);
        }
    }

    /// The requests for files on their way from either side.
    pub fn wants(&self, cable: usize, side: usize) -> Vec<(AttachmentId, u64, u64)> {
        let wire = self.cables[cable].wire.borrow();
        messages::wants(wire.to[1 - side].iter().map(|(_, frame)| frame))
    }

    /// Loses the connection and what is on its way.
    pub fn cut(&mut self, cable: usize) {
        {
            let mut wire = self.cables[cable].wire.borrow_mut();
            wire.cut = true;
            wire.to = Default::default();
        }
        self.pump(cable, 0);
        self.pump(cable, 1);
    }

    /// Ends a device's app and opens it again. Its connections are lost.
    pub fn restart(&mut self, device: usize) {
        for cable in 0..self.cables.len() {
            let side = self.cables[cable].ends.iter().position(|d| *d == device);
            if let Some(side) = side {
                let cut = &mut self.cables[cable];
                let mut wire = cut.wire.borrow_mut();
                wire.cut = true;
                wire.to = Default::default();
                cut.errors[side] = Some(Disconnected.into());
            }
        }
        self.devices[device].restart(&self.reg);
    }

    /// Everybody reads, sends and saves until nothing moves any more.
    pub fn run(&mut self) {
        for round in 0.. {
            assert!(round < 10_000, "the devices never come to rest");
            let before = self.moved();
            let quiet = self.cables.iter().all(|c| {
                let wire = c.wire.borrow();
                let read = |side: usize| c.errors[side].is_some() || wire.to[side].is_empty();
                read(0) && read(1)
            });
            for cable in 0..self.cables.len() {
                self.pump(cable, 0);
                self.pump(cable, 1);
            }
            let mut saved = false;
            for device in &mut self.devices {
                saved |= device.stored < device.project().log_len();
                device.save(&self.reg);
            }
            if quiet && !saved && before == self.moved() {
                return;
            }
        }
    }

    fn moved(&self) -> usize {
        self.cables.iter().map(|c| c.wire.borrow().sent).sum()
    }

    pub fn messages(&self, cable: usize) -> usize {
        self.cables[cable].wire.borrow().sent
    }

    /// Every device holds the same entries, once each, and shows the same.
    pub fn assert_alike(&self) {
        let first = &self.devices[0];
        let mut once = first.keys();
        once.dedup();
        assert_eq!(once, first.keys(), "no entry is held twice");
        for device in &self.devices[1..] {
            let (here, there) = (first.keys(), device.keys());
            let only = |a: &[LogKey], b: &[LogKey]| -> Vec<LogKey> {
                a.iter().filter(|key| !b.contains(key)).copied().collect()
            };
            assert_eq!((only(&here, &there), only(&there, &here)), (vec![], vec![]));
            peers::assert_alike(&first.part, &device.part, &self.reg);
            let missing = device.project().missing_attachments();
            assert_eq!(first.project().missing_attachments(), missing);
        }
        for cable in self.cables.iter().filter(|c| c.errors[0].is_none()) {
            for side in [0, 1] {
                let device = &self.devices[cable.ends[side]];
                let link = cable.links[side];
                assert!(device.peer.settled(link, device.project()));
                assert_eq!(device.peer.waiting(link, device.project()), []);
                let progress = device.peer.progress(link).unwrap();
                assert_eq!(progress.entries.0, progress.entries.1);
            }
        }
    }
}

/// A small generator, the same for the same seed.
pub struct Rng(pub u64);

impl Rng {
    pub const fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    #[allow(clippy::cast_possible_truncation)]
    pub const fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    pub const fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    /// Bytes no compression shrinks.
    pub fn bytes(&mut self, count: usize) -> Vec<u8> {
        (0..count).map(|_| self.next().to_le_bytes()[0]).collect()
    }
}
