//! Files on their way to this device.
//!
//! Until a file is whole its hash proves nothing, so its bytes are always those of one peer: when
//! another one is asked it starts anew, and only who sent every byte is held to them.

use crate::link::LinkId;
use crate::message::{Piece, Want};
use crate::withheld::Withheld;
use project::AttachmentId;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use uuid::Uuid;

/// The longest file a peer sends or takes. The project keeps every file in memory.
pub const MAX_FILE: u64 = 1 << 30;

/// The most bytes and files held of one peer that are not in the project yet, and also of all
/// peers that left.
pub const MAX_HELD: u64 = 1 << 30;
pub const MAX_FILES: usize = 4096;

/// The most bytes of files a host takes from all its guests together, since the project keeps them
/// in memory. A browser has 4 GiB for everything.
pub const MAX_TAKEN: u64 = if cfg!(target_arch = "wasm32") {
    1 << 30
} else {
    2 << 30
};

/// What a file counts towards [`MAX_TAKEN`] at least, also one that is only named.
pub const SMALLEST: u64 = 4096;

/// The most files asked of one peer at once.
pub const MAX_ASKED: usize = 64;

/// Milliseconds a peer may fall behind [`PACE`] before another one is asked for the file.
const PATIENCE: u64 = 20_000;

/// The most files it is remembered of who was asked for them in vain.
const MAX_TRIED: usize = 4096;

/// The bytes a peer is expected to send in a millisecond.
const PACE: u64 = 64;

/// Milliseconds the files of a peer that left are kept for when it comes back.
const KEPT: u64 = 10 * 60_000;

/// A peer to ask for files.
#[derive(Clone, Copy, Debug)]
pub struct Source {
    pub link: LinkId,
    /// What the peer calls itself. One that lies gains nothing, see [`Taken::Restart`].
    pub name: Uuid,
}

/// A file that is not whole.
#[derive(Debug)]
struct Arriving {
    /// The connection asked for it, `None` once that is lost.
    from: Option<LinkId>,
    /// The peer all its bytes came from.
    name: Uuid,
    request: u64,
    bytes: Vec<u8>,
    total: Option<u64>,
    /// Some of its bytes came by an earlier connection.
    resumed: bool,
    /// When it was asked for or its last bytes came.
    moved: u64,
    /// When the connection was lost.
    left: u64,
}

/// Who was asked for a file that is not here yet. It outlasts each request, so a peer that never
/// gives the file can't come before one that does by answering or connecting again.
#[derive(Debug)]
struct Tried {
    links: BTreeMap<LinkId, Turn>,
    /// How often all of them were asked in vain.
    turns: u32,
    /// The last connection made when the turn began. A later one comes after all before it, so
    /// connecting anew gains a peer nothing.
    newest: LinkId,
    /// When a connection asked for it was last lost or told that it can't give it.
    free: u64,
}

impl Tried {
    fn turn(&mut self, link: LinkId) -> &mut Turn {
        let vain = link > self.newest;
        self.links.entry(link).or_insert(Turn {
            vain,
            lacks: false,
            total: 0,
        })
    }
}

#[derive(Debug)]
struct Turn {
    /// It was asked in this turn and did not give the file, or connected since.
    vain: bool,
    /// It said it can't give the file, and not since that it can.
    lacks: bool,
    /// The length it told when there was no room for the file.
    total: u64,
}

/// A whole file whose entry is not in the log yet.
#[derive(Debug)]
struct Here {
    from: Option<LinkId>,
    bytes: Vec<u8>,
    /// Stored on this device.
    stored: bool,
    left: u64,
}

/// The files the project needs and does not hold.
#[derive(Debug, Default)]
pub struct Fetching {
    /// The files the log names.
    pub named: BTreeSet<AttachmentId>,
    /// Those of them the project does not hold, and whether this device was asked for them.
    pub missing: BTreeMap<AttachmentId, bool>,
    /// Files of entries not in the log yet that this device had stored before.
    pub found: HashSet<AttachmentId>,
    /// Files named by an entry from another peer that nobody gave this one.
    pub withheld: Withheld,
    /// The bytes a host takes from its guests in all ([`MAX_TAKEN`]), `None` where nobody is a
    /// guest.
    pub most: Option<u64>,
    /// How many of them it took: every file they named, and the bytes of those that came.
    pub taken: u64,
    /// The files that guests named first.
    pub of_guests: BTreeSet<AttachmentId>,
    arriving: BTreeMap<AttachmentId, Arriving>,
    here: BTreeMap<AttachmentId, Here>,
    tried: BTreeMap<AttachmentId, Tried>,
    /// When a connection with open requests was last on time.
    on_time: BTreeMap<LinkId, u64>,
    requests: u64,
    /// The last connection made.
    pub newest: LinkId,
    /// Files that stalled in the way of others, with who was asked for them and is to stop.
    pub stalled: Vec<(AttachmentId, LinkId)>,
}

/// What a request does.
#[derive(Debug, PartialEq, Eq)]
pub enum Ask {
    Send(Want),
    /// As [`Ask::Send`], while the connection asked before took too long and can stop.
    Instead(Want, LinkId),
    /// It is asked for already, or here, or another peer comes first.
    Waits,
    /// The peer has as many requests or files as it may.
    Full,
}

/// What a piece of a file did.
#[derive(Debug, PartialEq, Eq)]
pub enum Taken {
    /// More is to come, or nobody waits for it any more.
    Fine,
    /// The bytes are not those of the file, but some came by an earlier connection of a peer of
    /// that name. All are dropped, and the file is asked for from the start.
    Restart,
    /// The peer sent bytes that are not of the file.
    Wrong,
    /// The file is more than is held of one peer beside its others, or than the host takes from its
    /// guests. What came is dropped, and the file is asked for again once there is room.
    NoRoom,
}

impl Fetching {
    fn asked(&self, link: LinkId) -> usize {
        let arriving = self.arriving.values();
        arriving.filter(|file| file.from == Some(link)).count()
    }

    /// Whether a file of the hash `id` on this device is of another project as far as anybody told.
    /// The project itself has it only once its bytes come over a connection.
    pub fn is_foreign(&self, id: AttachmentId) -> bool {
        !self.named.contains(&id) || self.withheld.contains(&id)
    }

    /// Whether a file is on its way by `link`.
    pub fn waits_for(&self, link: LinkId) -> bool {
        self.asked(link) > 0
    }

    pub fn is_here(&self, id: AttachmentId) -> bool {
        self.here.contains_key(&id) || self.found.contains(&id)
    }

    pub fn is_arriving(&self, id: AttachmentId) -> bool {
        self.arriving.contains_key(&id)
    }

    /// How many milliseconds `link` is behind with what it was asked for.
    fn late(&self, link: LinkId, now: u64) -> u64 {
        now.saturating_sub(self.on_time.get(&link).copied().unwrap_or(now))
    }

    /// Whether `link` was asked for `id` in vain while another connection was not. That one may be
    /// busy, so it has only a while to ask, of which `waited` went by.
    fn comes_later(&self, id: AttachmentId, link: LinkId, waited: u64) -> bool {
        let turns = self.tried.get(&id).map(|tried| &tried.links);
        waited < PATIENCE
            && turns.is_some_and(|links| {
                links.get(&link).is_some_and(|turn| turn.vain)
                    && links.values().any(|turn| !turn.vain && !turn.lacks)
            })
    }

    /// What is remembered of who was asked for `id`, letting go of another file at the bound: one
    /// not on its way that was asked for in the fewest turns.
    fn tried(&mut self, id: AttachmentId) -> &mut Tried {
        if self.tried.len() >= MAX_TRIED && !self.tried.contains_key(&id) {
            let idle = self.tried.iter();
            let idle = idle.filter(|(id, _)| !self.arriving.contains_key(id));
            let least = idle.min_by_key(|(_, tried)| tried.turns);
            if let Some(least) = least.map(|(id, _)| *id) {
                self.tried.remove(&least);
            }
        }
        let newest = self.newest;
        self.tried.entry(id).or_insert_with(|| Tried {
            links: BTreeMap::new(),
            turns: 0,
            newest,
            free: 0,
        })
    }

    /// Asks `source` for `id` unless another peer is busy sending it or comes first.
    pub fn ask(&mut self, id: AttachmentId, source: Source, now: u64) -> Ask {
        if self.here.contains_key(&id) {
            return Ask::Waits;
        }
        if let Some(tried) = self.tried.get_mut(&id) {
            tried.turn(source.link).lacks = false;
        }
        let (turns, free) = self.tried.get(&id).map_or((0, 0), |of| (of.turns, of.free));
        let mut waited = now.saturating_sub(free);
        let mut late = None;
        if let Some(file) = self.arriving.get(&id) {
            if let Some(from) = file.from {
                // Longer with every turn, so peers that are all slow finish it too. Nothing is
                // lost with one that sent nothing.
                let turns = if file.bytes.is_empty() { 0 } else { turns };
                let patience = PATIENCE << turns.min(10);
                let behind = self.late(from, now);
                if from == source.link || behind < patience {
                    return Ask::Waits;
                }
                waited = behind - patience;
                late = Some(from);
            }
        }
        let asked = self.asked(source.link);
        if asked >= MAX_ASKED {
            return Ask::Full;
        }
        if let Some(late) = late {
            self.tried(id).turn(late).vain = true;
        }
        if self.comes_later(id, source.link, waited) {
            return Ask::Waits;
        }
        let (files, bytes) = self.held(Some(source.link));
        if files >= MAX_FILES {
            return Ask::Full;
        }
        let newest = self.newest;
        let turn = self
            .tried
            .get(&id)
            .and_then(|tried| tried.links.get(&source.link));
        let total = turn.map_or(0, |turn| turn.total);
        let over = bytes > 0 && bytes + total > MAX_HELD;
        if over || total > 0 && !self.fits(total, source.link, now) {
            return Ask::Waits;
        }
        if let Some(tried) = self.tried.get_mut(&id) {
            let turn = tried.turn(source.link);
            if turn.vain {
                // Everybody was asked in vain, so it goes around once more.
                tried.turns += 1;
                tried.newest = newest;
                tried.links.values_mut().for_each(|turn| turn.vain = false);
            }
        }
        if asked == 0 {
            self.on_time.insert(source.link, now);
        }
        let kept = self.arriving.remove(&id);
        let kept = kept.filter(|file| file.from.is_none() && file.name == source.name);
        let (bytes, total) = kept.map_or((Vec::new(), None), |file| (file.bytes, file.total));
        self.requests += 1;
        let want = Want {
            id,
            request: self.requests,
            offset: bytes.len() as u64,
        };
        let file = Arriving {
            from: Some(source.link),
            name: source.name,
            request: self.requests,
            resumed: !bytes.is_empty(),
            moved: now,
            bytes,
            total,
            left: 0,
        };
        self.arriving.insert(id, file);
        late.map_or(Ask::Send(want), |link| Ask::Instead(want, link))
    }

    /// The connection `link` can't give `id`. Returns whether it was asked for it.
    pub fn lacks(&mut self, id: AttachmentId, link: LinkId, now: u64) -> bool {
        let file = self.arriving.get(&id);
        let asked = file.is_some_and(|file| file.from == Some(link));
        if asked {
            self.arriving.remove(&id);
            let tried = self.tried(id);
            let turn = tried.turn(link);
            turn.vain = true;
            turn.lacks = true;
            tried.free = now;
        }
        asked
    }

    /// The connection `link` is lost. What its peer sent stays for a while, for when it is back.
    pub fn leave(&mut self, link: LinkId, now: u64) {
        self.on_time.remove(&link);
        for (id, tried) in &mut self.tried {
            tried.links.remove(&link);
            if self
                .arriving
                .get(id)
                .is_some_and(|file| file.from == Some(link))
            {
                tried.free = now;
            }
        }
        self.arriving
            .retain(|_, file| file.from != Some(link) || !file.bytes.is_empty());
        for file in self.arriving.values_mut() {
            if file.from == Some(link) {
                file.from = None;
                file.left = now;
            }
        }
        for file in self.here.values_mut() {
            if file.from == Some(link) {
                file.from = None;
                file.left = now;
            }
        }
    }

    /// How many files and bytes are held of `link`, or of the peers that left. A file on its way
    /// counts with the length told, one cut off with what came of it.
    fn held(&self, link: Option<LinkId>) -> (usize, u64) {
        let arriving = self.arriving.values().filter(|file| file.from == link);
        let size = |file: &Arriving| match file.total {
            Some(total) if link.is_some() => total,
            _ => file.bytes.len() as u64,
        };
        let arriving = arriving.map(size);
        let here = self.here.values().filter(|file| file.from == link);
        let sizes = arriving.chain(here.map(|file| file.bytes.len() as u64));
        sizes.fold((0, 0), |(n, sum), size| (n + 1, sum + size))
    }

    /// The length of the file `id` as far as `link` told it.
    fn told(&self, id: AttachmentId, link: LinkId) -> u64 {
        if let Some(file) = self.here.get(&id) {
            return file.bytes.len() as u64;
        }
        let of_it = self.arriving.get(&id);
        let of_it = of_it.filter(|file| file.from == Some(link));
        let turn = self.tried.get(&id);
        let turn = turn.and_then(|tried| tried.links.get(&link));
        let total = of_it.and_then(|file| file.total);
        total.or_else(|| turn.map(|turn| turn.total)).unwrap_or(0)
    }

    /// Whether what `link` told of the lengths of `files`, which one entry adds, is more than can
    /// be held of it.
    pub fn never_fit(&self, files: &BTreeSet<AttachmentId>, link: LinkId) -> bool {
        let told = files.iter().map(|id| self.told(*id, link));
        told.sum::<u64>() > MAX_HELD
    }

    /// Whether `files`, new ones an entry of the guest on `link` adds that are not stored yet, are
    /// more than this host still takes, as far as their lengths are told.
    pub fn is_too_much(&mut self, files: &[AttachmentId], link: LinkId, now: u64) -> bool {
        // What of them came is counted already.
        let came = |id: &AttachmentId| {
            let here = self.here.get(id).filter(|file| !file.stored);
            let arriving = self.arriving.get(id);
            let arriving = arriving.filter(|file| file.from == Some(link));
            let bytes = here.map(|file| &file.bytes);
            let bytes = bytes.or_else(|| arriving.map(|file| &file.bytes));
            bytes.map_or(0, |bytes| bytes.len() as u64)
        };
        let more = |id: &AttachmentId| self.told(*id, link).max(SMALLEST) - came(id);
        let more: u64 = files.iter().map(more).sum();
        !files.is_empty() && !self.fits(more, link, now)
    }

    /// Whether this host takes `bytes` more from the guest on `link`, beside all that came so far.
    /// What others only said they will send takes no room from them. Files of others that stand
    /// still go when that makes the room it takes, and are asked for again once there is some.
    fn fits(&mut self, bytes: u64, link: LinkId, now: u64) -> bool {
        let Some(most) = self.most else {
            return true;
        };
        let mut over = self.used().saturating_add(bytes).saturating_sub(most);
        if over == 0 {
            return true;
        }
        let still = self.arriving.iter().filter_map(|(id, file)| {
            let from = file.from.filter(|from| *from != link)?;
            let stands = now.saturating_sub(file.moved) >= PATIENCE && !file.bytes.is_empty();
            stands.then_some((*id, from, file.bytes.len() as u64))
        });
        let still: Vec<_> = still.collect();
        // They stay when all of them together are not enough.
        if still.iter().map(|(_, _, came)| came).sum::<u64>() < over {
            return false;
        }
        for (id, from, came) in still {
            let total = self.told(id, from);
            self.arriving.remove(&id);
            self.no_room(id, from, total, now);
            self.stalled.push((id, from));
            over = over.saturating_sub(came);
            if over == 0 {
                break;
            }
        }
        true
    }

    /// Whether what came from the guests fills what this host takes, but for a tenth: files rarely
    /// add up to the last byte. What they only said they will send counts for nothing.
    pub fn is_full(&self) -> bool {
        self.most
            .is_some_and(|most| self.used() >= most - most / 10)
    }

    /// The bytes of guests this host took, and those of their files that came and are not stored
    /// yet, whole or in part.
    fn used(&self) -> u64 {
        let asked = self.arriving.values().filter(|file| file.from.is_some());
        let here = self.here.values().filter(|file| !file.stored);
        let bytes = asked.map(|file| &file.bytes);
        let bytes = bytes.chain(here.map(|file| &file.bytes));
        self.taken + bytes.map(|bytes| bytes.len() as u64).sum::<u64>()
    }

    /// What is still to come of the files on their way by `link`, as far as their lengths are told.
    fn rest(&self, link: LinkId) -> u64 {
        let files = self.arriving.values();
        let files = files.filter(|file| file.from == Some(link));
        let rest = files.filter_map(|file| Some(file.total? - file.bytes.len() as u64));
        rest.sum()
    }

    /// Notes that there was no room for the file `id` of `total` bytes `link` has.
    fn no_room(&mut self, id: AttachmentId, link: LinkId, total: u64, now: u64) {
        let tried = self.tried(id);
        tried.turn(link).total = total;
        tried.free = now;
    }

    /// Stops fetching `id` from `link`. Returns whether it was on its way.
    pub fn stop(&mut self, id: AttachmentId, link: LinkId) -> bool {
        let file = self.arriving.get(&id);
        let asked = file.is_some_and(|file| file.from == Some(link));
        if asked {
            self.arriving.remove(&id);
        }
        asked
    }

    pub fn take(&mut self, piece: &Piece, link: LinkId, now: u64) -> Taken {
        let asked = |file: &&mut Arriving| file.from == Some(link) && file.request == piece.request;
        let Some(file) = self.arriving.get_mut(&piece.id).filter(asked) else {
            return Taken::Fine;
        };
        let length = file.bytes.len() as u64 + piece.bytes.len() as u64;
        let sound = piece.offset == file.bytes.len() as u64
            && file.total.is_none_or(|total| total == piece.total)
            && length <= piece.total
            && piece.total <= MAX_FILE
            // A piece without bytes would never bring the file any further.
            && (!piece.bytes.is_empty() || length == piece.total);
        let resumed = file.resumed;
        let told = file.total.replace(piece.total).is_some();
        if sound {
            file.bytes.extend_from_slice(&piece.bytes);
            file.moved = now;
        }
        let whole = length == piece.total;
        let good = sound && (!whole || AttachmentId::of(&file.bytes) == piece.id);
        if !good {
            self.arriving.remove(&piece.id);
            return if resumed {
                Taken::Restart
            } else {
                Taken::Wrong
            };
        }
        let on_time = self.on_time.entry(link).or_insert(now);
        *on_time = now.min(*on_time + piece.bytes.len() as u64 / PACE);
        let (files, bytes) = if told && !resumed {
            (0, 0)
        } else {
            self.held(Some(link))
        };
        // With each piece, since others may have sent theirs meanwhile.
        let over = files > MAX_FILES || bytes > MAX_HELD;
        if over || !self.fits(self.rest(link), link, now) {
            self.arriving.remove(&piece.id);
            self.no_room(piece.id, link, piece.total, now);
            return Taken::NoRoom;
        }
        if whole {
            self.tried.remove(&piece.id);
            if let Some(file) = self.arriving.remove(&piece.id) {
                let here = Here {
                    from: file.from,
                    bytes: file.bytes,
                    stored: false,
                    left: 0,
                };
                self.here.insert(piece.id, here);
            }
        }
        Taken::Fine
    }

    /// The files the project does not hold that can be given to it now.
    pub fn came(&self) -> impl Iterator<Item = AttachmentId> + '_ {
        let here = self.here.iter().filter(|(_, file)| file.stored);
        let came = here.map(|(id, _)| id).chain(&self.found);
        came.filter(|id| self.missing.contains_key(id)).copied()
    }

    /// The whole files this device has not stored yet.
    pub fn unstored(&mut self) -> impl Iterator<Item = (AttachmentId, &[u8], &mut bool)> {
        let here = self.here.iter_mut().filter(|(_, file)| !file.stored);
        here.map(|(id, file)| (*id, file.bytes.as_slice(), &mut file.stored))
    }

    pub fn is_stored(&self, id: AttachmentId) -> bool {
        self.found.contains(&id) || self.here.get(&id).is_some_and(|file| file.stored)
    }

    /// Whether the whole file came over a connection and is stored.
    pub fn is_given(&self, id: AttachmentId) -> bool {
        self.here.get(&id).is_some_and(|file| file.stored)
    }

    /// Gives out a file that is stored, for the project.
    pub fn give(&mut self, id: AttachmentId) -> Option<Vec<u8>> {
        self.found.remove(&id);
        if !self.here.get(&id)?.stored {
            return None;
        }
        self.withheld.release(id);
        Some(self.here.remove(&id)?.bytes)
    }

    /// Whether [`Fetching::tidy`] has anything to look at.
    pub fn holds_some(&self) -> bool {
        let none = self.here.is_empty() && self.arriving.is_empty();
        let ours = self.withheld.files().is_subset(&self.named);
        !(none && self.found.is_empty() && self.tried.is_empty() && ours)
    }

    /// Lets go of the files no entry waits for, with `needed` naming those one does. Returns which
    /// of them to remove from this device.
    pub fn tidy(&mut self, needed: &HashSet<AttachmentId>, now: u64) -> Vec<AttachmentId> {
        let Self {
            named,
            missing,
            found,
            arriving,
            here,
            tried,
            withheld,
            ..
        } = self;
        let mut removed = Vec::new();
        withheld.retain(|id| named.contains(id) || needed.contains(id));
        found.retain(|id| needed.contains(id) || missing.contains_key(id));
        let kept = |left: u64| now.saturating_sub(left) < KEPT;
        arriving.retain(|_, file| file.from.is_some() || kept(file.left));
        tried.retain(|id, _| {
            needed.contains(id) || missing.contains_key(id) || arriving.contains_key(id)
        });
        here.retain(|id, file| {
            if named.contains(id) {
                return missing.contains_key(id);
            }
            let stays = needed.contains(id) || (file.from.is_none() && kept(file.left));
            if !stays && file.stored {
                removed.push(*id);
            }
            stays
        });
        loop {
            let (files, bytes) = self.held(None);
            if files <= MAX_FILES && bytes <= MAX_HELD {
                return removed;
            }
            let arriving = self.arriving.iter().filter(|(_, file)| file.from.is_none());
            let here = self.here.iter().filter(|(_, file)| file.from.is_none());
            let all = arriving.map(|(id, file)| (file.left, *id));
            let oldest = all.chain(here.map(|(id, file)| (file.left, *id))).min();
            let Some((_, id)) = oldest else {
                return removed;
            };
            self.arriving.remove(&id);
            let file = self.here.remove(&id);
            if file.is_some_and(|file| file.stored) && !self.named.contains(&id) {
                removed.push(id);
            }
        }
    }
}
