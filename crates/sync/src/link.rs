//! The state of one connection.

use crate::frame::Joined;
use crate::keys::{Keys, KeysError, MAX_RUNS};
use crate::message::{Status, Step, Want, Welcome};
use crate::report::Told;
use crate::transport::Channel;
use crate::unsaved::SlotKey;
use project::{Access, AttachmentId, Denial, Grant, Judged, LogEntry, LogKey, ParticipantId};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

/// The most bytes of entries, as JSON, on their way to a peer that has not said it has them.
pub const WINDOW: usize = 4 << 20;

/// The most entries and sessions of a guest a host remembers of one connection, and the most
/// entries whose fate waits until the other peer reads. A guest who may write nothing any more
/// sends all they did offline, which is far less.
const MAX_REMEMBERED: usize = 1 << 18;

/// One connection of a [`Peer`](crate::Peer).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LinkId(pub(crate) u64);

/// What the other peer said it holds.
#[derive(Debug, Default)]
pub struct Theirs {
    pub stored: Keys,
    pub held: Keys,
    pub refused: Keys,
    pub files: u64,
}

impl Theirs {
    /// Whether it would do nothing with the entry at `key`.
    pub fn has(&self, key: &LogKey) -> bool {
        self.stored.contains(key) || self.held.contains(key) || self.refused.contains(key)
    }

    /// Adds what it says it stored, holds and refused.
    ///
    /// # Errors
    /// Returns [`KeysError`] when that is more than a peer keeps of another.
    pub fn extend(&mut self, stored: Keys, held: Keys, refused: Keys) -> Result<(), KeysError> {
        self.stored.extend(stored)?;
        self.held.extend(held)?;
        self.refused.extend(refused)?;
        // An entry is held first and stored later, so what is stored counts for both.
        if self.stored.runs().max(self.held.runs()) + self.refused.runs() > MAX_RUNS {
            return Err(KeysError);
        }
        Ok(())
    }
}

/// Who the other peer is to this one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Other {
    /// A peer that may write whatever this one may, such as another device of the same person.
    #[default]
    Equal,
    /// The host of the project, who says what this peer may write.
    Host,
    /// A guest of this peer.
    Guest(ParticipantId),
}

/// How far a connection got.
#[derive(Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each side's steps are taken on their own"
)]
pub struct Opening {
    pub sent_hello: bool,
    /// Both sides have the same versions.
    pub agreed: bool,
    /// The caller lets the project pass.
    pub share: bool,
    pub sent_welcome: bool,
    pub theirs: Option<Welcome>,
    pub sent_summary: bool,
    pub got_summary: bool,
}

impl Opening {
    /// Both sides know what the other holds.
    pub const fn done(&self) -> bool {
        self.sent_summary && self.got_summary
    }

    /// Which messages the other peer may send now.
    pub const fn step(&self) -> Step {
        if !self.agreed {
            Step::Versions
        } else if self.theirs.is_none() {
            Step::Welcome
        } else if self.done() {
            Step::Exchange
        } else if self.sent_welcome && !self.got_summary {
            Step::Summary
        } else {
            Step::Nothing
        }
    }
}

#[derive(Debug, Default)]
pub struct Link {
    pub opening: Opening,
    pub other: Other,
    /// What this peer found of the entries of the other one.
    pub judged: Judged,
    /// What the guest may write, or this peer as the host said last.
    pub grant: Option<Grant>,
    /// The guest was not told yet, or the project of this peer.
    pub grant_due: bool,
    /// The guest was admitted to another connection since.
    pub replaced: bool,
    /// Why the host refused entries of this guest.
    pub reasons: BTreeMap<LogKey, Denial>,
    /// How many entries the host had refused when this guest last looked for its own.
    pub looked_at_refused: u64,
    pub joined: Joined,
    /// The frames of the message being sent.
    pub frames: VecDeque<(Channel, Vec<u8>)>,
    pub theirs: Theirs,

    /// How many entries of the log the summary listed as stored.
    pub summarized: usize,
    /// The entries of the log up to here are told or in `to_send`.
    pub cursor: usize,
    /// Positions in the log of the entries the other peer lacks.
    pub to_send: VecDeque<usize>,
    /// The entries sent that the other peer has not spoken of, with their bytes of JSON.
    pub flying: BTreeMap<LogKey, usize>,
    pub flying_bytes: usize,
    /// Entries the other peer let go, to send again once it stored more.
    pub gone: BTreeSet<LogKey>,

    /// Entries received and not yet handed to the project, since a file of the first is missing,
    /// with what each takes: its share of the bytes of JSON they came in or its size in memory.
    pub queue: VecDeque<(LogEntry, usize)>,
    pub queue_bytes: usize,
    /// Entries handed to the project the other peer has not been told of.
    pub fresh: BTreeSet<LogKey>,
    /// Entries waiting for their history the other peer was told of.
    pub told_aside: BTreeSet<LogKey>,
    pub told_refused: Keys,
    /// What the project held aside and refused, and the length of its log, `told_*` hold for.
    pub told_at: Option<(Option<(u64, usize)>, usize)>,
    pub status: Status,

    /// What to ask the other peer for, each file once ([`Link::ask_for`]).
    pub want: VecDeque<Want>,
    /// Files asked of the other peer that are not wanted from it now ([`Link::call_off`]).
    pub enough: BTreeSet<AttachmentId>,
    /// Files the other peer said it can't give.
    pub lacks: BTreeSet<AttachmentId>,
    /// Files the other peer asked for, with how far they are sent.
    pub serve: VecDeque<Want>,
    /// The bytes of the file being sent when the project does not hold them.
    pub serving: Option<(AttachmentId, Vec<u8>)>,
    /// Files the other peer asked for that this one could not give.
    pub denied: BTreeSet<AttachmentId>,
    /// The last missing file looked at, while they are more than one pump looks at.
    pub looked: Option<AttachmentId>,
    /// How many files the log named and the project lacked when `denied` was looked through.
    pub denied_at: Option<(usize, usize)>,

    pub unsaved: BTreeSet<SlotKey>,
    /// Values shown before this connection, which must not be lost on their first way.
    pub first_unsaved: BTreeSet<SlotKey>,
}

impl Link {
    /// Whether the other peer is a guest the host removed, who gets nothing of the project.
    pub fn is_removed(&self) -> bool {
        matches!(self.other, Other::Guest(_)) && self.grant.is_none_or(|grant| grant.removed)
    }

    pub const fn is_guest(&self) -> bool {
        matches!(self.other, Other::Guest(_))
    }

    /// What the other peer said of the entries of the project.
    pub fn told(&self) -> Told {
        Told {
            stored: self.theirs.stored.clone(),
            held: self.theirs.held.clone(),
            refused: self.theirs.refused.clone(),
            own_only: self.grant.is_some_and(|grant| grant.removed),
        }
    }

    /// Whether the other peer is a guest who may write nothing now.
    pub fn is_viewer(&self) -> bool {
        matches!(self.other, Other::Guest(_))
            && self.grant.is_none_or(|grant| grant.access == Access::View)
    }

    /// Whether the other peer answered to each of the first `stored` entries of the log it lacked.
    pub fn is_answered(&self, stored: usize) -> bool {
        self.opening.done()
            && self.cursor >= stored
            && self.to_send.is_empty()
            && self.flying.is_empty()
    }

    /// Asks for a file, in place of what was to be asked of it before.
    pub fn ask_for(&mut self, want: Want) {
        self.want.retain(|before| before.id != want.id);
        self.want.push_back(want);
    }

    /// Takes back the last request for `file`, which the other peer may not have got yet.
    pub fn call_off(&mut self, file: AttachmentId) {
        let asked = self.want.len();
        self.want.retain(|want| want.id != file);
        if self.want.len() == asked {
            self.enough.insert(file);
        }
    }

    /// Whether this peer keeps more for the other one than any app makes it keep: entries refused
    /// and sessions met on this connection, by its host or its project, or word of entries the
    /// other peer does not read.
    ///
    /// Everything else kept for a connection is bounded where it grows. A list that repeating a
    /// message makes longer is a set, so sending something again costs this peer nothing.
    pub fn is_overrun(&self) -> bool {
        let unread = self.fresh.len() + self.status.denied.len() + self.status.gone.len();
        let refused = self.judged.remembered().max(self.told_refused.runs());
        refused.max(unread) > MAX_REMEMBERED
    }

    /// Follows the log, from which entries left: `before` is the key at each position before,
    /// `now` where those left are.
    pub fn move_positions(&mut self, before: &[LogKey], now: &HashMap<LogKey, usize>) {
        let left = |len: usize| {
            let keys = before.iter().take(len);
            keys.filter(|key| now.contains_key(key)).count()
        };
        self.summarized = left(self.summarized);
        self.cursor = left(self.cursor);
        let queued = self.to_send.iter().filter_map(|&at| now.get(&before[at]));
        self.to_send = queued.copied().collect();
        self.gone.retain(|key| now.contains_key(key));
        self.reasons.retain(|key, _| now.contains_key(key));
        self.told_at = None;
        self.looked_at_refused = 0;
    }

    /// Takes what the other peer says changed, giving the entries to send it again. `ours` tells
    /// the entries of this peer's log.
    pub fn take_status(
        &mut self,
        status: Status,
        ours: impl Fn(&LogKey) -> bool,
    ) -> Result<BTreeSet<LogKey>, KeysError> {
        let Status {
            stored,
            held,
            refused,
            denied,
            gone,
        } = status;
        self.flying.retain(|key, bytes| {
            let landed = stored.contains(key) || held.contains(key) || refused.contains(key);
            if landed {
                self.flying_bytes -= *bytes;
            }
            !landed
        });
        let progress = !stored.is_empty();
        self.theirs.extend(stored, held, refused)?;
        // Only the host has a say in what this peer writes, and only in that.
        if self.other == Other::Host {
            self.reasons
                .extend(denied.into_iter().filter(|(key, _)| ours(key)));
        }
        for key in gone {
            let bytes = self.flying.remove(&key);
            self.flying_bytes -= bytes.unwrap_or(0);
            // Anything else is no entry it got from here.
            if bytes.is_some() || (ours(&key) && self.theirs.held.contains(&key)) {
                self.theirs.held.remove(&key);
                self.gone.insert(key);
            }
        }
        Ok(if progress {
            std::mem::take(&mut self.gone)
        } else {
            BTreeSet::new()
        })
    }
}
