//! Taking part in the session of somebody else.

use crate::withheld::KeptWithheld;
use crate::{read_state, Device, ReadStateError, RequestCode};
use connection::{BadAddress, GuestEvent, NotJoined, ServiceAddress, Visiting};
use joining::{Code, HostId, Inquiry, Name, Pass, Person, Receipt, Refusal, Way, MAX_RECEIPTS};
use project::{Access, LogKey, ModuleRegistry, Project, ProjectSource, UserId};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use storage::layout::now_secs;
use sync::{Disconnected, Event, LinkError, LinkId, Local, Peer, Progress, Said, Told, Waited};
use uuid::Uuid;
use web_time::{Duration, Instant};

/// Version of the file of a guest.
const VERSION: u32 = 1;

/// How long to wait before the file is written again after that failed.
const STORE_AGAIN: Duration = Duration::from_secs(5);

/// How often what the host said is written while it says more of what others wrote.
const TOLD_AGAIN: Duration = Duration::from_secs(10);

/// The longest pause between two tries to reach the host.
const MOST_BETWEEN: Duration = Duration::from_secs(60);

/// The file a guest keeps beside the project.
#[derive(Clone, Serialize, Deserialize)]
struct File {
    version: u32,
    project: Uuid,
    /// The signaling service it came over, `None` on the local network alone.
    service: Option<String>,
    pass: Pass,
    host: Name,
    /// Who the host is, so nobody else who hosts this project gets the copy. Missing until a host
    /// proved it, which those of earlier builds don't.
    #[serde(
        default,
        deserialize_with = "if_it_reads",
        skip_serializing_if = "Option::is_none"
    )]
    host_id: Option<HostId>,
    /// What the guest called themselves when they were let in, missing in files of older builds.
    #[serde(
        default,
        deserialize_with = "if_it_reads",
        skip_serializing_if = "Option::is_none"
    )]
    name: Option<Name>,
    /// The code of its request.
    code: Option<RequestCode>,
    /// Why it doesn't come back any more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    over: Option<Over>,
    /// Access has ended, but the host may still answer about offline work.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    checking: bool,
    /// What the host said to hold of the project. One that doesn't read counts as missing, so the
    /// way back stays.
    #[serde(
        default,
        deserialize_with = "if_it_reads",
        skip_serializing_if = "Option::is_none"
    )]
    told: Option<Told>,
    /// Everybody this device wrote the project as. Missing or not readable, only the user of now
    /// counts.
    #[serde(
        default,
        deserialize_with = "if_it_reads",
        skip_serializing_if = "BTreeSet::is_empty"
    )]
    users: BTreeSet<UserId>,
}

fn if_it_reads<'de, D, T>(from: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    let value = serde_json::Value::deserialize(from)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

/// Why a guest does not try again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Over {
    /// The host ended the session.
    Ended,
    /// The host ended the access of this guest.
    Removed,
}

/// Why a guest who was let in is not connected.
#[derive(Debug)]
pub enum Trouble {
    /// The host is away or can't be reached.
    Host(NotJoined),
    /// The two can't exchange the project.
    Exchange(LinkError),
}

/// How far a guest is.
#[derive(Debug)]
pub enum Stage {
    /// Looks for the host, for the first time or again.
    Looking,
    /// The host's user, who is called `host`, sees the request with `code` beside it.
    Waiting {
        code: RequestCode,
        host: Name,
    },
    /// Connected.
    In,
    /// Not connected. It tries again on its own, unless [`GuestSession::disconnect`] stopped it.
    Away(Option<Trouble>),
    /// Another window of this device has the session now.
    Elsewhere,
    Over(Over),
    /// The host did not let the guest in, or was not found. The caller drops it.
    NotJoined(NotJoined),
}

/// What the caller of a guest has to do or to tell. The rest is read from the session.
#[derive(Debug)]
pub enum GuestNews {
    /// The project comes now. The caller makes it with [`project::Project::for_guest`] in a folder
    /// of its own, or opens the one this device has of the same host
    /// ([`GuestSession::has_copy_in`]), and tells [`GuestSession::keep_in`].
    Shared { project: Uuid, root: Uuid },
    /// The project received entries, so it may have changed.
    Received,
    /// The host said what this guest may write from now on.
    Granted { access: Access, removed: bool },
    /// The host refused changes of this guest ([`Peer::refused_work`]).
    Refused,
    /// What others show without saving it changed.
    UnsavedChanged,
    /// A file that arrived could not be stored. It is tried again.
    FileNotStored(io::Error),
    /// The way back to the session could not be stored, so a restart of the app would lose it. It
    /// is tried again, and told once until that worked.
    WayNotStored(io::Error),
}

/// A removed guest checks its own keys in bounded batches. A restart lists them anew.
#[derive(Default)]
struct Checking {
    left: Vec<LogKey>,
}

impl Checking {
    fn inquiry(&self) -> Inquiry {
        let batch = self.left.iter().rev().take(MAX_RECEIPTS);
        Inquiry(batch.map(|key| (key.lamport, key.session.uuid())).collect())
    }

    fn take(&mut self, receipts: Vec<Receipt>, peer: &mut Peer) {
        // The host can end the session between batches. Replace only what it answered.
        let mut told = peer.told().unwrap_or_default();
        told.own_only = true;
        for receipt in receipts {
            let key = self.left.pop().expect("joining checked the reply length");
            told.stored.remove(&key);
            told.held.remove(&key);
            told.refused.remove(&key);
            let keys = match receipt {
                Receipt::Stored => &mut told.stored,
                Receipt::Held => &mut told.held,
                Receipt::Refused => &mut told.refused,
            };
            keys.insert(key);
        }
        peer.remember(told);
    }
}

/// A guest in the session of somebody else, connected or not.
pub struct GuestSession {
    way: Way,
    service: Option<ServiceAddress>,
    me: Person,
    /// The name of the project at the host, only known to one who was just let in.
    title: Option<Name>,
    host: Option<Name>,
    host_id: Option<HostId>,
    name: Option<Name>,
    code: Option<RequestCode>,
    /// Where the project is, once it is there.
    folder: Option<PathBuf>,
    /// The project that comes.
    project: Option<Uuid>,
    /// When to write the file again after that failed.
    store_again: Option<Instant>,
    /// Why it failed, until the caller hears so.
    not_stored: Option<io::Error>,
    visiting: Option<Visiting>,
    checking: Option<Checking>,
    peer: Peer,
    /// What the host had said when the file was written last, and when that was.
    kept: (Said, Option<Instant>),
    /// The files the host named and did not give.
    withheld: KeptWithheld,
    link: Option<LinkId>,
    /// Whether everything the host had arrived once.
    arrived: bool,
    stage: Stage,
    other_version: Option<Refusal>,
    tries: u32,
    /// When to try again, `None` while connected or stopped.
    again: Option<Instant>,
    since: Instant,
}

impl GuestSession {
    /// Asks the host whose session has the `code` to be let in as `me`.
    #[must_use]
    pub fn join(device: &Device, code: Code, me: Person, reg: &ModuleRegistry) -> Self {
        Self::new(Way::Code(code), device.settings.service.clone(), me, reg)
    }

    /// The same guest looking for the host over `service` in place of the one in the settings, also
    /// each time they come back.
    #[must_use]
    pub fn over(mut self, service: ServiceAddress) -> Self {
        self.service = Some(service);
        self
    }

    /// The signaling service this guest looks for the host over.
    #[must_use]
    pub const fn service(&self) -> Option<&ServiceAddress> {
        self.service.as_ref()
    }

    /// Comes back to the session the project in the folder `folder` is from, or `None` when it is
    /// from none.
    ///
    /// # Errors
    /// Returns [`ReadStateError`] for a file that does not read.
    pub fn resume(
        folder: &Path,
        me: Person,
        reg: &ModuleRegistry,
    ) -> Result<Option<Self>, ReadStateError> {
        let Some(file) = read(folder)? else {
            return Ok(None);
        };
        let service = file.service.as_deref().map(ServiceAddress::parse);
        let service = match service.transpose() {
            // Nobody is looked for any more.
            Err(_) if file.over.is_some() => None,
            Err(BadAddress::Service) => return Err(ReadStateError::Damaged),
            service => service?,
        };
        let stage = file.over.map_or(Stage::Looking, Stage::Over);
        let again = file.over.is_none().then(Instant::now);
        let mut peer = Peer::new(reg);
        if let Some(told) = file.told {
            peer.remember(told);
        }
        for user in file.users {
            peer.count_as_own(user);
        }
        let withheld = KeptWithheld::read(folder, file.project)?;
        peer.withhold(withheld.stored().clone());
        Ok(Some(Self {
            kept: (peer.said(), None),
            withheld,
            peer,
            host: Some(file.host),
            host_id: file.host_id,
            name: file.name,
            code: file.code,
            folder: Some(folder.to_path_buf()),
            project: Some(file.project),
            stage,
            checking: file.checking.then(Checking::default),
            again,
            ..Self::new(Way::Pass(file.pass), service, me, reg)
        }))
    }

    fn new(way: Way, service: Option<ServiceAddress>, me: Person, reg: &ModuleRegistry) -> Self {
        Self {
            way,
            service,
            me,
            title: None,
            host: None,
            host_id: None,
            name: None,
            code: None,
            folder: None,
            project: None,
            store_again: None,
            not_stored: None,
            visiting: None,
            checking: None,
            peer: Peer::new(reg),
            kept: (Said::default(), None),
            withheld: KeptWithheld::default(),
            link: None,
            arrived: false,
            other_version: None,
            stage: Stage::Looking,
            tries: 0,
            again: Some(Instant::now()),
            since: Instant::now(),
        }
    }

    /// The project the session in the folder `folder` is about, when the project there is from one.
    #[must_use]
    pub fn project_in(folder: &Path) -> Option<Uuid> {
        read(folder).ok().flatten().map(|file| file.project)
    }

    /// Whether the folder `folder` has the copy of `project` from an earlier session of the host
    /// this guest is with. Everybody who was in a session of a project knows its id, so another
    /// host, or one that does not prove who it is, gets nothing of that copy.
    #[must_use]
    pub fn has_copy_in(&self, folder: &Path, project: Uuid) -> bool {
        let file = read(folder).ok().flatten();
        let id = file
            .filter(|file| file.project == project)
            .and_then(|file| file.host_id);
        id.is_some() && id == self.host_id
    }

    #[must_use]
    pub const fn stage(&self) -> &Stage {
        &self.stage
    }

    /// When the last try failed, whether an app on the local network is newer than this one
    /// ([`Refusal::Update`]) or older ([`Refusal::OtherIsOlder`]). It may be the host or anybody.
    #[must_use]
    pub const fn other_version(&self) -> Option<Refusal> {
        self.other_version
    }

    /// What the host calls themselves, once they said so.
    #[must_use]
    pub const fn host(&self) -> Option<&Name> {
        self.host.as_ref()
    }

    /// The name the host let this guest in under. It takes no work under another one, so the caller
    /// has the project write under it, whatever the user calls themselves since. `None` when a copy
    /// of an older build does not say it and the host did not yet.
    #[must_use]
    pub const fn name(&self) -> Option<&Name> {
        self.name.as_ref()
    }

    /// The code of the request this guest was let in with.
    #[must_use]
    pub const fn code(&self) -> Option<&RequestCode> {
        self.code.as_ref()
    }

    /// The name of the project at the host, for a folder of its own.
    #[must_use]
    pub const fn title(&self) -> Option<&Name> {
        self.title.as_ref()
    }

    /// Whether everything the host had arrived at least once since this session is there.
    #[must_use]
    pub const fn has_arrived(&self) -> bool {
        self.arrived
    }

    /// Whether everything the host has is here while connected, but for files it lacks itself.
    #[must_use]
    pub fn has_all(&self) -> bool {
        self.arrived && self.link.is_some_and(|link| self.peer.has_all(link))
    }

    /// How much of what the host has is here.
    #[must_use]
    pub fn progress(&self) -> Option<Progress> {
        self.peer.progress(self.link?)
    }

    /// The exchange and the connection to the host while there is one, such as for
    /// [`Peer::waiting`] and [`Peer::refused_work`].
    #[must_use]
    pub const fn peer(&self) -> (&Peer, Option<LinkId>) {
        (&self.peer, self.link)
    }

    /// Like [`GuestSession::peer`], to show others what is drawn here.
    pub const fn peer_mut(&mut self) -> &mut Peer {
        &mut self.peer
    }

    /// What the user wrote in `project` that has not arrived at the host as far as it said, also before a restart and
    /// with what was drawn since ([`Peer::waited`]). `None` when it never said what it holds.
    #[must_use]
    pub fn waited(&self, project: &Project) -> Option<Waited> {
        self.peer.waited(project)
    }

    /// Keeps that this device writes the project as `user`. An install that lost its user goes on as
    /// another one, and what it wrote before is still its own. The caller says so once the project
    /// is open and before anything is written.
    pub fn writes_as(&mut self, user: UserId) {
        self.peer.count_as_own(user);
        self.keep_told(false);
    }

    /// Applies a removal even when autosave had not written the viewer file before a restart.
    /// The caller does this on opening the project, even when the guest no longer connects.
    pub fn restore_access(&self, project: &mut Project) {
        if (self.checking.is_some() || matches!(self.stage, Stage::Over(Over::Removed)))
            && self.project == Some(project.uuid())
        {
            project.set_access(Access::View);
        }
    }

    /// Counts nothing written so far as waiting any more, once the session is over and the caller
    /// kept what never arrived.
    pub fn settle(&mut self) {
        self.peer.forget();
        self.keep_told(true);
    }

    /// Whether it has something to do as time passes, which one that is over never has again.
    #[must_use]
    pub const fn can_connect(&self) -> bool {
        !matches!(self.stage, Stage::Over(_) | Stage::NotJoined(_)) || self.store_again.is_some()
    }

    /// Has the project in the folder `folder` from now on, whose file it writes. Files nobody gave
    /// to the project there in an earlier session stay withheld.
    ///
    /// # Errors
    /// Returns [`ReadStateError`] when it can't tell which these are.
    pub fn keep_in(&mut self, folder: PathBuf) -> Result<(), ReadStateError> {
        if let Some(project) = self.project {
            self.withheld = KeptWithheld::read(&folder, project)?;
            self.peer.withhold(self.withheld.stored().clone());
        }
        self.folder = Some(folder);
        self.store();
        Ok(())
    }

    /// Follows the project folder to `folder`, where it moved with everything in it.
    pub fn move_to(&mut self, folder: PathBuf) {
        self.folder = Some(folder);
    }

    fn store(&mut self) {
        let (Some(folder), Some(project), Some(host), Way::Pass(pass)) =
            (&self.folder, self.project, &self.host, &self.way)
        else {
            return;
        };
        let file = File {
            version: VERSION,
            project,
            service: self.service.as_ref().map(|to| to.as_str().to_owned()),
            pass: pass.clone(),
            host: host.clone(),
            host_id: self.host_id.clone(),
            name: self.name.clone(),
            code: self.code.clone(),
            over: match self.stage {
                Stage::Over(over) => Some(over),
                _ => None,
            },
            checking: self.checking.is_some(),
            told: self.peer.told(),
            users: self.peer.users().clone(),
        };
        self.kept = (self.peer.said(), Some(Instant::now()));
        let path = storage::layout::join_state_path(folder);
        let bytes = serde_json::to_vec(&file).map_err(io::Error::from);
        let stored = bytes.and_then(|bytes| storage::fs::store().write_atomic(&path, &bytes));
        let told = self.store_again.is_some();
        self.store_again = None;
        if let Err(error) = stored {
            self.store_again = Some(Instant::now() + STORE_AGAIN);
            if !told {
                log::error!("storing the way back to a session failed: {error}");
                self.not_stored = Some(error);
            }
        }
    }

    /// Tries to connect now, also when another window has the session.
    pub fn connect(&mut self) {
        if self.visiting.is_none() && !matches!(self.stage, Stage::Over(_) | Stage::NotJoined(_)) {
            self.tries = 0;
            self.again = Some(Instant::now());
            self.stage = Stage::Looking;
        }
    }

    /// Ends the connection until [`GuestSession::connect`].
    pub fn disconnect(&mut self) {
        if !matches!(self.stage, Stage::Over(_) | Stage::NotJoined(_)) {
            self.leave();
            self.again = None;
            self.stage = Stage::Away(None);
        }
    }

    fn leave(&mut self) {
        self.visiting = None;
        if let Some(link) = self.link.take() {
            self.peer.disconnect(link);
            self.keep_told(true);
        }
    }

    /// Writes what the host said, for after a restart, unless the file has that. What it says of
    /// others' changes comes with each of them and can wait, except for the `last` time.
    fn keep_told(&mut self, last: bool) {
        let said = self.peer.said();
        let (kept, at) = self.kept;
        let is_due = last || at.is_none_or(|at| at.elapsed() >= TOLD_AGAIN);
        if let (Some(folder), Some(project)) = (&self.folder, self.project) {
            self.withheld.store(folder, project, self.peer.withheld());
        }
        if said.own != kept.own || (said != kept && is_due) {
            self.store();
        }
    }

    /// Does what there is to do. The caller calls it when the [`Device`] wakes it, when the project
    /// changed or was stored, and about once a second. `local` is `None` only until the project is
    /// there.
    pub fn pump(&mut self, device: &Device, mut local: Option<&mut Local>) -> Vec<GuestNews> {
        let mut news = Vec::new();
        if self
            .store_again
            .is_some_and(|again| Instant::now() >= again)
        {
            self.store();
        }
        // An attempt that has not connected yet holds a copy of the old relay.
        // On a settings conflict drop it too. Existing connections stay up.
        if device.settings.needs_relay_password() && self.link.is_none() && self.visiting.is_some()
        {
            if matches!(self.way, Way::Code(_)) {
                // Only a new request may send the code again.
                self.ended(NotJoined::Refused(Refusal::Broken));
            } else {
                self.leave();
                self.connect();
            }
        }
        if self.visiting.is_none()
            && !device.settings.needs_relay_password()
            && self.again.is_some_and(|again| Instant::now() >= again)
        {
            self.visit(device, local.as_deref());
        }
        // First, since what follows may end the connection.
        self.exchange(local.as_deref_mut(), &mut news);
        let visiting = self.visiting.as_mut();
        let events = visiting.map_or_else(Vec::new, |visiting| {
            visiting.use_relay(device.settings.relay.as_ref());
            visiting.pump(now_secs())
        });
        for event in events {
            self.take(event);
        }
        if let Some(local) = local.as_deref_mut() {
            self.restore_access(local.project);
        }
        self.exchange(local, &mut news);
        self.keep_told(false);
        news.extend(self.not_stored.take().map(GuestNews::WayNotStored));
        news
    }

    fn visit(&mut self, device: &Device, local: Option<&Local>) {
        let way = match (&self.way, &mut self.checking) {
            (Way::Pass(pass), Some(checking)) => {
                let Some(local) = local.filter(|local| Some(local.project.uuid()) == self.project)
                else {
                    return;
                };
                if checking.left.is_empty() {
                    checking.left = self.peer.own_keys(local.project);
                    if checking.left.is_empty() {
                        self.ended(NotJoined::Refused(Refusal::Removed));
                        return;
                    }
                }
                Way::Receipts(pass.clone(), checking.inquiry())
            }
            _ => self.way.clone(),
        };
        self.again = None;
        self.visiting = Some(Visiting::new(
            device.network.clone(),
            self.service.clone(),
            device.search(),
            None,
            way,
            self.me.clone(),
        ));
    }

    fn take(&mut self, event: GuestEvent) {
        match event {
            GuestEvent::Waiting { code, host } => {
                let code = RequestCode(code.text());
                self.code = Some(code.clone());
                self.host = Some(host.clone());
                self.stage = Stage::Waiting { code, host };
            }
            GuestEvent::Admitted { pass, project, id } => {
                self.way = Way::Pass(pass);
                self.host_id = id;
                self.name = Some(self.me.name.clone());
                self.title = Some(project);
                self.enter();
            }
            GuestEvent::Welcome { host, id, name } => {
                // Only the host has the secret of the pass, so it may say so later than at first.
                let id = id.or_else(|| self.host_id.clone());
                let name = name.or_else(|| self.name.clone());
                let is_new =
                    self.host.as_ref() != Some(&host) || self.host_id != id || self.name != name;
                self.host = Some(host);
                self.host_id = id;
                self.name = name;
                self.enter();
                if is_new {
                    self.store();
                }
            }
            GuestEvent::Receipts(receipts) => {
                if let Some(checking) = &mut self.checking {
                    checking.take(receipts, &mut self.peer);
                    if checking.left.is_empty() {
                        self.ended(NotJoined::Refused(Refusal::Removed));
                    } else {
                        self.leave();
                        self.connect();
                    }
                }
            }
            GuestEvent::Ended(NotJoined::Refused(Refusal::Removed))
                if matches!(self.way, Way::Pass(_)) =>
            {
                // A second removal in answer to an inquiry means the pass was replaced.
                // A connected guest already received the last sync messages.
                if self.project.is_none()
                    || self.checking.is_some()
                    || self.link.is_some_and(|link| self.peer.has_summary(link))
                {
                    self.ended(NotJoined::Refused(Refusal::Removed));
                    return;
                }
                self.leave();
                self.checking = Some(Checking::default());
                if self.peer.told().is_none() {
                    self.peer.remember(Told::default());
                }
                self.store();
                self.connect();
            }
            GuestEvent::Ended(why) => self.ended(why),
        }
    }

    fn enter(&mut self) {
        let link = self.peer.connect();
        self.peer.join(link);
        self.link = Some(link);
        self.stage = Stage::In;
    }

    fn ended(&mut self, why: NotJoined) {
        self.other_version = self.visiting.as_ref().and_then(Visiting::other_version);
        self.leave();
        let over = match why {
            NotJoined::Refused(Refusal::Elsewhere) => {
                self.stage = Stage::Elsewhere;
                return;
            }
            // The authenticated removal already revoked access. If the host's
            // room has gone since then, preserve unconfirmed work locally.
            NotJoined::Refused(Refusal::Absent) if self.checking.is_some() => Some(Over::Removed),
            NotJoined::Refused(Refusal::Ended) => Some(Over::Ended),
            NotJoined::Refused(Refusal::Removed) => Some(Over::Removed),
            _ => None,
        };
        // Only the host's user can let one in who has a code alone.
        if matches!(self.way, Way::Code(_)) {
            self.stage = Stage::NotJoined(why);
        } else if let Some(over) = over {
            // Ending the session cannot restore access already withdrawn.
            let over = if self.checking.take().is_some() {
                Over::Removed
            } else {
                over
            };
            self.again = None;
            self.stage = Stage::Over(over);
            self.store();
        } else {
            self.try_later(Trouble::Host(why));
        }
    }

    fn try_later(&mut self, trouble: Trouble) {
        let pause = Duration::from_secs(1 << self.tries.min(6)).min(MOST_BETWEEN);
        self.tries += 1;
        self.again = Some(Instant::now() + pause);
        self.stage = Stage::Away(Some(trouble));
    }

    /// Moves what both wrote, without waiting.
    fn exchange(&mut self, mut local: Option<&mut Local>, news: &mut Vec<GuestNews>) {
        let Some(link) = self.link else {
            return;
        };
        let connection = self.visiting.as_mut().and_then(Visiting::connection);
        let Some(connection) = connection else {
            return;
        };
        if local.is_some() {
            self.peer.share(link);
        }
        let now = u64::try_from(self.since.elapsed().as_millis()).unwrap_or(u64::MAX);
        for event in self.peer.pump(link, connection, local.as_deref_mut(), now) {
            news.push(match event {
                Event::Agreed => {
                    // The two get along, so the next try after this connection is soon again.
                    self.tries = 0;
                    continue;
                }
                // The project is here already when it is lent.
                Event::Shared { .. } if local.is_some() => continue,
                Event::Shared { project, root } => {
                    self.project = Some(project);
                    GuestNews::Shared { project, root }
                }
                Event::Received(_) => GuestNews::Received,
                Event::Granted { access, removed } => GuestNews::Granted { access, removed },
                Event::Refused => GuestNews::Refused,
                Event::UnsavedChanged => GuestNews::UnsavedChanged,
                Event::FileNotStored(_, error) => GuestNews::FileNotStored(error),
                // `visiting` tells why, once it read the last message. Only a host takes files up
                // to a total.
                Event::Ended(LinkError::Disconnected(Disconnected)) | Event::FilesFull => continue,
                Event::Ended(LinkError::Refused(None)) => {
                    self.leave();
                    self.stage = Stage::Elsewhere;
                    return;
                }
                Event::Ended(error) => {
                    self.leave();
                    // Nothing changes that soon, such as an update of either app.
                    self.tries = 6;
                    self.try_later(Trouble::Exchange(error));
                    return;
                }
            });
        }
        if let Some(local) = local {
            // Looks at every entry.
            self.arrived = self.arrived || self.peer.settled(link, local.project);
        }
    }
}

fn read(folder: &Path) -> Result<Option<File>, ReadStateError> {
    let path = storage::layout::join_state_path(folder);
    if !storage::fs::store().exists(&path) {
        return Ok(None);
    }
    let bytes = storage::fs::store().read(&path)?;
    read_state(&bytes, VERSION).map(Some)
}
