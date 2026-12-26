//! What peers show each other without saving it, such as open drafts.
//!
//! Each peer has slots only it writes. A newer value replaces the older one, so a lost message
//! costs nothing once the next one arrives, and every value is said again now and then. What a
//! peer took back stays known for a while, so a late message can't bring it back.

use crate::link::LinkId;
use project::ParticipantId;
use serde::{Deserialize, Serialize};
use serde_json::value::{to_raw_value, RawValue};
use serde_json::Value;
use std::collections::BTreeMap;
use uuid::Uuid;

/// Milliseconds after which a peer says a value again that did not change.
pub const REPEAT: u64 = 10_000;

/// Milliseconds after which a value nobody said again goes away.
pub const SILENT: u64 = 30_000;

/// The most slots and bytes of JSON kept of one connection.
#[derive(Clone, Copy, Debug)]
pub struct Share {
    slots: usize,
    bytes: usize,
}

impl Share {
    /// Of a peer that also passes on what others say.
    pub const ALL: Self = Self {
        slots: 1024,
        bytes: 16 << 20,
    };

    /// Of a guest, who only speaks for themselves.
    pub const GUEST: Self = Self {
        slots: 64,
        bytes: 4 << 20,
    };
}

/// The most bytes of JSON of one value.
pub const MAX_VALUE: usize = 4 << 20;

/// A value of too many bytes, which is not shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("This is too large to show to others before it is saved.")]
pub struct UnsavedTooLarge;

/// The peer that wrote a slot, new with every [`Peer`](crate::Peer).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Origin(Uuid);

impl Origin {
    #[must_use]
    pub const fn uuid(self) -> Uuid {
        self.0
    }

    /// What a host calls the origin `self` of the guest `who`, so no guest can speak for another.
    #[must_use]
    pub fn of(self, who: ParticipantId) -> Self {
        Self(Uuid::new_v5(&who.uuid(), self.0.as_bytes()))
    }
}

/// A value another peer shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unsaved<'a> {
    pub origin: Origin,
    pub slot: Uuid,
    /// The value as valid JSON. Another peer chose it, so parsing it can still fail, such as for
    /// a number too large. It is kept as text, since a parsed one can take a hundred times as
    /// much memory.
    pub json: &'a str,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Update {
    pub origin: Origin,
    pub slot: Uuid,
    /// Rises with everything its origin says.
    pub number: u64,
    /// `None` once taken back.
    pub value: Option<Box<RawValue>>,
}

#[derive(Debug)]
struct Slot {
    number: u64,
    value: Option<Box<RawValue>>,
    /// When it was last said.
    heard: u64,
    /// The connection it came by, `None` for this peer's own.
    via: Option<LinkId>,
    /// The newest connection when the one it came by was lost. It went with that one and was not
    /// taken back, so a later one brings it again.
    lost: Option<LinkId>,
}

pub type SlotKey = (Origin, Uuid);

#[derive(Debug)]
pub struct Slots {
    own: Origin,
    number: u64,
    held: BTreeMap<SlotKey, Slot>,
}

impl Slot {
    fn json(&self) -> Option<&str> {
        self.value.as_deref().map(RawValue::get)
    }

    fn bytes(&self) -> usize {
        self.json().map_or(0, str::len)
    }
}

impl Slots {
    pub fn new() -> Self {
        Self {
            own: Origin(Uuid::new_v4()),
            number: 0,
            held: BTreeMap::new(),
        }
    }

    pub const fn own(&self) -> Origin {
        self.own
    }

    /// Writes this peer's `slot`, telling which one to say to others when it changed.
    pub fn set(
        &mut self,
        slot: Uuid,
        value: Option<&Value>,
        now: u64,
    ) -> Result<Option<SlotKey>, UnsavedTooLarge> {
        let key = (self.own, slot);
        let value = value.map(|value| to_raw_value(value).expect("a value has a JSON form"));
        let json = value.as_deref().map(RawValue::get);
        if self.held.get(&key).and_then(Slot::json) == json {
            return Ok(None);
        }
        if json.is_some_and(|json| json.len() > MAX_VALUE) {
            return Err(UnsavedTooLarge);
        }
        self.number += 1;
        let said = Slot {
            number: self.number,
            value,
            heard: now,
            via: None,
            lost: None,
        };
        self.held.insert(key, said);
        Ok(Some(key))
    }

    /// Takes what another peer said, telling which slot to pass on when it is news.
    pub fn take(&mut self, update: Update, via: LinkId, share: Share, now: u64) -> Option<SlotKey> {
        let key = (update.origin, update.slot);
        if update.origin == self.own {
            return None;
        }
        let news = (update.number, update.value.is_none());
        let known = self.held.get(&key);
        let back = |slot: &Slot| {
            slot.number == update.number && slot.lost.is_some_and(|newest| via > newest)
        };
        if known.is_some_and(|slot| news <= (slot.number, slot.value.is_none()) && !back(slot)) {
            return None;
        }
        let bytes = update.value.as_ref().map_or(0, |value| value.get().len());
        let others = self.held.iter();
        let others = others.filter(|(k, slot)| **k != key && slot.via == Some(via));
        let (slots, held) = others.fold((0, 0), |(n, sum), (_, slot)| (n + 1, sum + slot.bytes()));
        if slots >= share.slots || bytes > share.bytes.saturating_sub(held) {
            return None;
        }
        let said = Slot {
            number: update.number,
            value: update.value,
            heard: now,
            via: Some(via),
            lost: None,
        };
        self.held.insert(key, said);
        Some(key)
    }

    /// Makes this peer's values news again for a new connection, since the peers behind it took
    /// them back when the one before was lost. The others hear them again when they are due.
    pub fn renew(&mut self) {
        let own = self.held.values_mut();
        for slot in own.filter(|slot| slot.via.is_none() && slot.value.is_some()) {
            self.number += 1;
            slot.number = self.number;
        }
    }

    /// The slots of this peer to say again, once values nobody said again are gone.
    pub fn tick(&mut self, now: u64) -> (Vec<SlotKey>, bool) {
        let mut again = Vec::new();
        let mut gone = false;
        let number = &mut self.number;
        self.held.retain(|key, slot| {
            let quiet = now.saturating_sub(slot.heard);
            match (slot.via, &slot.value) {
                (None, Some(_)) if quiet >= REPEAT => {
                    *number += 1;
                    slot.number = *number;
                    slot.heard = now;
                    again.push(*key);
                }
                (Some(_), Some(_)) if quiet >= SILENT => {
                    slot.value = None;
                    slot.heard = now;
                    gone = true;
                }
                (_, None) => return quiet < SILENT,
                _ => {}
            }
            true
        });
        (again, gone)
    }

    /// Takes back what came by the lost connection `link`, telling which slots to pass on.
    /// `newest` is the last connection made.
    pub fn leave(&mut self, link: LinkId, newest: LinkId, now: u64) -> Vec<SlotKey> {
        let left = self.held.iter_mut();
        let left = left.filter(|(_, slot)| slot.via == Some(link) && slot.value.is_some());
        left.map(|(key, slot)| {
            slot.value = None;
            slot.heard = now;
            slot.lost = Some(newest);
            *key
        })
        .collect()
    }

    /// What to say of the slot `key` now.
    pub fn update(&self, key: SlotKey) -> Option<Update> {
        let slot = self.held.get(&key)?;
        Some(Update {
            origin: key.0,
            slot: key.1,
            number: slot.number,
            value: slot.value.clone(),
        })
    }

    /// Whether the slot `key` came by the connection `link`.
    pub fn came_by(&self, key: SlotKey, link: LinkId) -> bool {
        self.held
            .get(&key)
            .is_some_and(|slot| slot.via == Some(link))
    }

    /// The slots holding a value.
    pub fn shown(&self) -> impl Iterator<Item = SlotKey> + '_ {
        let slots = self.held.iter();
        slots.filter_map(|(key, slot)| slot.value.is_some().then_some(*key))
    }

    /// What other peers show.
    pub fn of_others(&self) -> impl Iterator<Item = Unsaved<'_>> {
        let slots = self.held.iter().filter(|(_, slot)| slot.via.is_some());
        slots.filter_map(|(key, slot)| {
            Some(Unsaved {
                origin: key.0,
                slot: key.1,
                json: slot.json()?,
            })
        })
    }
}
