//! Who may write what into a project shared in a live session (`docs/specs/sessions.md`
//! section 3). The host judges every entry of a guest before it takes it.

use crate::beside::{self, ReadBesideError};
use crate::history::LogKey;
use crate::oplog::{Change, LogEntry, LogPayload};
use crate::private::Access;
use crate::receive::{changes, content_hash};
use crate::saved::ToBytesError;
use crate::user::{SessionId, UserId};
use crate::{BranchId, ModuleRegistry, ModuleVersions, Project, FORKS_SCOPE};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use uuid::Uuid;

/// A person the host admitted to a project, as the transport tells them apart. Neither their
/// user id nor their display name proves anything, since every guest knows those of all others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ParticipantId(Uuid);

impl ParticipantId {
    #[must_use]
    pub const fn uuid(self) -> Uuid {
        self.0
    }

    /// The participant with this id, as the transport kept it.
    #[must_use]
    pub const fn from_uuid(id: Uuid) -> Self {
        Self(id)
    }
}

/// The secret a participant and the host make the ids of the participant's sessions from, so they
/// can start one offline and nobody else can.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SessionKey([Uuid; 2]);

impl fmt::Debug for SessionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionKey")
    }
}

/// The random bytes at the start of a session id. The others prove its participant and branch.
const NONCE: usize = 6;

impl SessionKey {
    fn random() -> Self {
        Self([Uuid::new_v4(), Uuid::new_v4()])
    }

    /// The id with the random bytes `nonce` of a session on `branch` of the project `project`.
    fn id(self, project: Uuid, branch: BranchId, nonce: [u8; NONCE]) -> SessionId {
        let mut key = [0; blake3::KEY_LEN];
        let (first, second) = key.split_at_mut(16);
        first.copy_from_slice(self.0[0].as_bytes());
        second.copy_from_slice(self.0[1].as_bytes());
        let mut hasher = blake3::Hasher::new_keyed(&key);
        hasher.update(project.as_bytes());
        hasher.update(branch.uuid().as_bytes());
        hasher.update(&nonce);
        let mut id = [0; 16];
        id[..NONCE].copy_from_slice(&nonce);
        id[NONCE..].copy_from_slice(&hasher.finalize().as_bytes()[..16 - NONCE]);
        SessionId::from_uuid(uuid::Builder::from_custom_bytes(id).into_uuid())
    }

    /// A new session of its participant on `branch` of the project `project`.
    #[must_use]
    pub fn session(self, project: Uuid, branch: BranchId) -> SessionId {
        let [nonce @ .., _, _, _, _, _, _, _, _, _, _] = Uuid::new_v4().into_bytes();
        self.id(project, branch, nonce)
    }

    /// Whether `session` was made from this key for `branch` of the project `project`.
    #[must_use]
    pub fn made(self, session: SessionId, project: Uuid, branch: BranchId) -> bool {
        let [nonce @ .., _, _, _, _, _, _, _, _, _, _] = session.uuid().into_bytes();
        self.id(project, branch, nonce) == session
    }
}

/// What the host gives a guest: what they may write, and the key of their sessions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub access: Access,
    pub key: SessionKey,
    /// The host removed them from the session.
    #[serde(default)]
    pub removed: bool,
}

/// Why the host did not take an entry of a guest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum Denial {
    #[error("You have view only access.")]
    ViewOnly,
    #[error("You were removed from the session.")]
    Removed,
    #[error("You can only edit your own branch.")]
    OtherBranch,
    #[error("You can't merge into this branch.")]
    MergeTarget,
    #[error("Only someone who can edit every branch can change what all branches share.")]
    SharedByBranches,
    #[error("A branch with this id exists already.")]
    BranchExists,
    /// It writes in a session, as a user or under a name that is not the guest's.
    #[error("The change is not in one of your sessions.")]
    NotYours,
    #[error("It builds on an edit that was refused.")]
    BuildsOn(LogKey),
    #[error("The project holds another change in its place.")]
    OtherContent,
    #[error("The change breaks a rule of the project.")]
    Invalid,
}

/// What the host does with an entry of a guest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The project may receive it, or holds it already.
    Take,
    Refuse(Denial),
    /// It names an entry that is not here, so whether it builds on refused work is not known.
    Unknown,
}

/// Error of [`Admission::admit`]. For a user id somebody has or had it says who, for the host to
/// tell whether they are the same ([`Admission::replace`]).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AdmitError {
    #[error("The user id is the one of the host.")]
    Host,
    #[error("The user id stands for nobody.")]
    Nobody,
    #[error("The user id belongs to another person in the session.")]
    Taken(ParticipantId),
    #[error("The user id belongs to somebody who was removed from the session.")]
    Removed(ParticipantId),
    /// With the name they wrote under last.
    #[error("The project holds changes of somebody with this user id.")]
    Wrote { name: Option<String> },
}

/// A person the host admitted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Participant {
    /// Whom their changes and user state count for.
    pub user: UserId,
    /// What they call themselves. Two people may use one name.
    pub name: String,
    access: Access,
    removed: bool,
    /// Somebody else has their place since ([`Admission::replace`]).
    #[serde(default)]
    replaced: bool,
    key: SessionKey,
}

impl Participant {
    /// What they may write now, nothing once removed.
    #[must_use]
    pub const fn access(&self) -> Access {
        if self.removed {
            Access::View
        } else {
            self.access
        }
    }

    #[must_use]
    pub const fn is_removed(&self) -> bool {
        self.removed
    }

    /// Whether another participant has their place ([`Admission::replace`]).
    #[must_use]
    pub const fn is_replaced(&self) -> bool {
        self.replaced
    }
}

/// Version of the file of [`Admission::to_bytes`].
const VERSION: u32 = 1;

/// Whether a guest of `project` can write as `user`.
fn check_guest(project: &Project, user: UserId) -> Result<(), AdmitError> {
    if user == UserId::local() {
        Err(AdmitError::Nobody)
    } else if user == project.user() {
        Err(AdmitError::Host)
    } else {
        Ok(())
    }
}

/// Whom the host of a project admitted. It is no part of the project: the host's app keeps it in
/// a file beside the log ([`Admission::to_bytes`]), which is never sent or exported.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Admission {
    version: u32,
    #[serde(default)]
    modules: ModuleVersions,
    uuid: Uuid,
    participants: BTreeMap<ParticipantId, Participant>,
}

/// What the host found of the entries of one connection of a guest.
#[derive(Debug, Default)]
pub struct Judged {
    /// Taken, but the project did not get them yet.
    pending: HashSet<LogKey>,
    refused: HashSet<LogKey>,
    /// The branch and the start of each session the guest started, also one that was refused. A
    /// taken entry may come again, when the project had no room to let it wait.
    sessions: HashMap<SessionId, (LogKey, BranchId)>,
    /// The branches the guest created, with their fork.
    forks: HashMap<BranchId, LogKey>,
}

impl Judged {
    /// The project got every entry taken so far.
    pub fn received(&mut self) {
        self.pending.clear();
    }

    /// Whether the entry at `key` was taken and the project did not get it yet.
    #[must_use]
    pub fn is_pending(&self, key: &LogKey) -> bool {
        self.pending.contains(key)
    }

    /// Refuses the entry at `key` after all, which was taken and the project did not get.
    pub fn refuse(&mut self, key: LogKey) {
        self.pending.remove(&key);
        self.refused.insert(key);
    }

    /// How many entries and sessions it holds, of which a guest can make any number.
    #[must_use]
    pub fn remembered(&self) -> usize {
        self.refused.len() + self.sessions.len()
    }
}

impl Admission {
    /// Admits nobody to `project` yet.
    #[must_use]
    pub const fn new(project: &Project) -> Self {
        Self {
            version: VERSION,
            modules: ModuleVersions::new(),
            uuid: project.uuid,
            participants: BTreeMap::new(),
        }
    }

    /// Admits the person who writes as `user` and calls themselves `name`. A project starts them
    /// on [`Access::View`] unless its host chose another access.
    ///
    /// # Errors
    /// Returns [`AdmitError`] when `user` is the host or nobody, or when their id is known: of
    /// somebody in the session, of somebody removed, or of a writer of the project. Everybody in a
    /// session knows the ids of all others, so the host has to confirm that they are the same.
    pub fn admit(
        &mut self,
        project: &Project,
        user: UserId,
        name: String,
        access: Access,
    ) -> Result<ParticipantId, AdmitError> {
        check_guest(project, user)?;
        if let Some((id, before)) = self.place_of(user) {
            return Err(if before.removed {
                AdmitError::Removed(id)
            } else {
                AdmitError::Taken(id)
            });
        }
        if let Some((_, name)) = project.last_start_of(user) {
            let name = name.cloned();
            return Err(AdmitError::Wrote { name });
        }
        Ok(self.add(user, name, access))
    }

    /// Whether `session` of the project `project`, on `branch`, is of somebody admitted here, also
    /// of one who was removed since.
    #[must_use]
    pub fn made(&self, session: SessionId, project: Uuid, branch: BranchId) -> bool {
        let mut places = self.participants.values();
        places.any(|place| place.key.made(session, project, branch))
    }

    /// The place of `user`, also when they were removed.
    fn place_of(&self, user: UserId) -> Option<(ParticipantId, &Participant)> {
        let mut places = self.participants();
        places.find(|(_, place)| place.user == user && !place.replaced)
    }

    fn add(&mut self, user: UserId, name: String, access: Access) -> ParticipantId {
        let id = ParticipantId(Uuid::new_v4());
        let participant = Participant {
            user,
            name,
            access,
            removed: false,
            replaced: false,
            key: SessionKey::random(),
        };
        self.participants.insert(id, participant);
        id
    }

    /// Admits a person who writes as `user` although that id is known, once the host confirmed that
    /// they are who had it: whoever asks can name any user id. The one before is removed, and
    /// their key makes no session the host takes any more. What the project holds of them stays.
    ///
    /// # Errors
    /// Returns [`AdmitError::Host`] or [`AdmitError::Nobody`] and removes nobody.
    pub fn replace(
        &mut self,
        project: &Project,
        user: UserId,
        name: String,
        access: Access,
    ) -> Result<ParticipantId, AdmitError> {
        check_guest(project, user)?;
        for before in self.participants.values_mut() {
            if before.user == user {
                before.removed = true;
                before.replaced = true;
            }
        }
        Ok(self.add(user, name, access))
    }

    /// Changes what `who` may write from the next entry on. Nobody comes back that way after
    /// [`Admission::remove`].
    pub fn set_access(&mut self, who: ParticipantId, access: Access) {
        if let Some(participant) = self.participants.get_mut(&who) {
            participant.access = access;
        }
    }

    /// Ends the access of `who`. What the project took from them stays.
    pub fn remove(&mut self, who: ParticipantId) {
        if let Some(participant) = self.participants.get_mut(&who) {
            participant.removed = true;
        }
    }

    #[must_use]
    pub fn participant(&self, who: ParticipantId) -> Option<&Participant> {
        self.participants.get(&who)
    }

    /// Everybody admitted so far, also who was removed.
    pub fn participants(&self) -> impl Iterator<Item = (ParticipantId, &Participant)> {
        self.participants.iter().map(|(id, p)| (*id, p))
    }

    /// What to give `who`.
    #[must_use]
    pub fn grant(&self, who: ParticipantId) -> Option<Grant> {
        let participant = self.participants.get(&who)?;
        Some(Grant {
            access: participant.access(),
            key: participant.key,
            removed: participant.removed,
        })
    }

    /// The bytes of the file the host's app keeps, which holds the key of every participant.
    ///
    /// # Errors
    /// Returns [`ToBytesError`] when it fails to serialize.
    pub fn to_bytes(&self) -> Result<Vec<u8>, ToBytesError> {
        beside::encode(self)
    }

    /// Reads back what [`Admission::to_bytes`] wrote for `project`. Without the file every guest
    /// has to ask again.
    ///
    /// # Errors
    /// Returns [`ReadBesideError`] when `bytes` are damaged, of a newer build or of another
    /// project.
    pub fn from_bytes(
        bytes: &[u8],
        project: &Project,
        reg: &ModuleRegistry,
    ) -> Result<Self, ReadBesideError> {
        let read: Self = beside::read(bytes, reg)?;
        if read.version > VERSION {
            return Err(ReadBesideError::Newer);
        }
        if read.uuid != project.uuid {
            return Err(ReadBesideError::OtherProject);
        }
        Ok(read)
    }

    /// Judges `entry` of the guest `who` by what they may write now, after the entries `judged`
    /// on the same connection. One `project` holds already is not judged again.
    ///
    /// Nothing refused here is kept in `project`: a guest can name the key somebody else's next
    /// entry will have, and refusing it there would refuse theirs.
    pub fn judge(
        &self,
        who: ParticipantId,
        entry: &LogEntry,
        project: &mut Project,
        reg: &ModuleRegistry,
        judged: &mut Judged,
    ) -> Verdict {
        project.index_log();
        let verdict = self.verdict(who, entry, project, reg, judged);
        match verdict {
            Verdict::Take => {
                judged.refused.remove(&entry.key());
                judged.pending.insert(entry.key());
                if let LogPayload::MergeBranch { into, .. } = &entry.payload {
                    if entry.scope == Some(FORKS_SCOPE) {
                        judged.forks.insert(*into, entry.key());
                    }
                }
            }
            Verdict::Refuse(_) => {
                judged.refused.insert(entry.key());
            }
            Verdict::Unknown => {}
        }
        verdict
    }

    fn verdict(
        &self,
        who: ParticipantId,
        entry: &LogEntry,
        project: &Project,
        reg: &ModuleRegistry,
        judged: &mut Judged,
    ) -> Verdict {
        let key = entry.key();
        let participant = self.participants.get(&who);
        let participant = participant.filter(|participant| !participant.removed);
        let held = project.held(&key);
        if matches!(held, Some(Held::Taken(hash)) if hash == content_hash(entry)) {
            return Verdict::Take;
        }
        // Before the others, since those tell which keys of other people the project holds.
        let Some(participant) = participant else {
            return Verdict::Refuse(Denial::Removed);
        };
        match held {
            Some(Held::Refused(hash)) if hash == content_hash(entry) => {
                return Verdict::Refuse(Denial::Invalid);
            }
            Some(_) => return Verdict::Refuse(Denial::OtherContent),
            None => {}
        }
        if entry.seen.is_none() || entry.invalid().is_some() || entry.past_bounds(reg).is_some() {
            return Verdict::Refuse(Denial::Invalid);
        }
        let (start, branch) = match participant.session_of(entry, project, judged) {
            Ok(session) => session,
            Err(denial) => return Verdict::Refuse(denial),
        };
        if let Err(denial) = participant.allowed(entry, branch, project, reg, judged) {
            return Verdict::Refuse(denial);
        }
        let mut unknown = false;
        // The start of its session too, which `seen` need not reach in an entry no app wrote.
        let start = Some(&start).filter(|start| **start != key);
        for named in entry.seen.iter().flatten().chain(start) {
            let refused = &project.received.refused;
            if judged.refused.contains(named) || refused.contains_key(named) {
                return Verdict::Refuse(Denial::BuildsOn(*named));
            }
            unknown |= !judged.pending.contains(named) && project.entry_at(named).is_none();
        }
        if unknown {
            Verdict::Unknown
        } else {
            Verdict::Take
        }
    }
}

impl Participant {
    /// The start and the branch of the session of `entry`, once it is one of this person. The start
    /// may still be refused or not be here.
    fn session_of(
        &self,
        entry: &LogEntry,
        project: &Project,
        judged: &mut Judged,
    ) -> Result<(LogKey, BranchId), Denial> {
        let (key, session) = (entry.key(), entry.session);
        let known = judged.sessions.get(&session).copied();
        let started = known.or_else(|| {
            let (start, _, branch) = project.session_start(session)?;
            Some((start, branch))
        });
        let started = started.filter(|(start, _)| *start != key);
        let (start, branch) = match (&entry.payload, started) {
            (LogPayload::NewSession { .. }, Some(_)) => return Err(Denial::Invalid),
            (LogPayload::NewSession { user, branch, .. }, None) if *user == self.user => {
                (key, *branch)
            }
            (_, None) => return Err(Denial::NotYours),
            (_, Some(started)) => started,
        };
        if !self.key.made(session, project.uuid, branch) {
            return Err(Denial::NotYours);
        }
        if let LogPayload::NewSession { root, name, .. } = &entry.payload {
            judged.sessions.insert(session, (key, branch));
            // Everybody sees the name beside what they wrote. A build that knows none gives none.
            if name.as_ref().is_some_and(|name| *name != self.name) {
                return Err(Denial::NotYours);
            }
            // The start with the lowest key would move every fixed id of the project.
            if root.is_some_and(|root| root != project.indexed_root()) {
                return Err(Denial::Invalid);
            }
        }
        Ok((start, branch))
    }

    /// Whether this person may write `entry` in a session on `branch` now.
    fn allowed(
        &self,
        entry: &LogEntry,
        branch: BranchId,
        project: &Project,
        reg: &ModuleRegistry,
        judged: &Judged,
    ) -> Result<(), Denial> {
        let merges = matches!(entry.payload, LogPayload::MergeBranch { .. });
        match self.access() {
            Access::View => return Err(Denial::ViewOnly),
            Access::OwnBranch(own) if own != branch => {
                return Err(if merges {
                    Denial::MergeTarget
                } else {
                    Denial::OtherBranch
                });
            }
            Access::OwnBranch(_) if project.writes_shared(changes(entry), reg) => {
                return Err(Denial::SharedByBranches);
            }
            // Also a change, which with an older clock moves what the undos after it reach.
            Access::OwnBranch(_)
                if !matches!(
                    entry.payload,
                    LogPayload::NewSession { .. } | LogPayload::UserState(_)
                ) && project.undoes_shared(entry.session, entry.scope, reg) =>
            {
                return Err(Denial::SharedByBranches);
            }
            Access::OwnBranch(_) | Access::Edit => {}
        }
        match &entry.payload {
            LogPayload::MergeBranch { into, .. } if *into != branch => Err(Denial::MergeTarget),
            LogPayload::MergeBranch { into, .. } if entry.scope == Some(FORKS_SCOPE) => {
                let fork = entry.key();
                let forked = judged.forks.get(into).is_some_and(|key| *key != fork);
                if forked || project.has_branch(*into, &fork) {
                    Err(Denial::BranchExists)
                } else {
                    Ok(())
                }
            }
            // No undo would take back a change of the design among user state.
            LogPayload::UserState(changes)
                if !changes
                    .iter()
                    .all(|change| matches!(change, Change::UserTransaction { .. })) =>
            {
                Err(Denial::Invalid)
            }
            _ => Ok(()),
        }
    }
}

/// How a project holds a key, with the hash of the content.
enum Held {
    /// In its log or waiting aside.
    Taken(blake3::Hash),
    Refused(blake3::Hash),
}

impl Project {
    fn held(&self, key: &LogKey) -> Option<Held> {
        if let Some(entry) = self.entry_at(key) {
            return Some(Held::Taken(content_hash(entry)));
        }
        self.received.refused.get(key).copied().map(Held::Refused)
    }

    /// The last session `user` started here, with the name they gave.
    fn last_start_of(&self, user: UserId) -> Option<(LogKey, Option<&String>)> {
        let entries = self.log.iter().chain(self.waiting());
        let starts = entries.filter_map(|entry| match &entry.payload {
            LogPayload::NewSession { user: by, name, .. } if *by == user => {
                Some((entry.key(), name.as_ref()))
            }
            _ => None,
        });
        starts.max_by_key(|(key, _)| *key)
    }
}
