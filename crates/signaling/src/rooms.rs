//! Who waits where, and which two peers talk, without a network or a clock.

use crate::message::{Claim, FromService, LinkId, Room, Sealed, ToService};
use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::net::{IpAddr, Ipv6Addr};

const MINUTE: u64 = 60_000;

/// What one address, host or guest may use.
///
/// Counts per address hold for the first 64 bits of an IPv6 address, which one household or server
/// has for itself. The addresses that share the first 48 bits, of which one customer can have
/// 65,536, may together use [`Limits::addresses_per_site`] times that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Connections of all addresses together.
    pub connections: usize,
    /// Rooms of all hosts together.
    pub rooms: usize,
    pub connections_per_address: usize,
    /// Rooms the hosts of one address have together.
    pub rooms_per_address: usize,
    /// As how many addresses those that share the first 48 bits of IPv6 count.
    pub addresses_per_site: u32,
    /// Times an address may join a room or meet one that is taken in a minute, which keeps anyone
    /// from trying all codes to see which are in use.
    pub joins_per_minute: u32,
    /// Codes nobody uses that all addresses together may ask for or take in a minute. After that
    /// only an address that did so less than [`Limits::misses_left`] times in this minute may, so
    /// that somebody with many addresses finds the codes in use slowly and most people still join.
    pub misses_per_minute: u32,
    /// Codes nobody uses an address may ask for or take in any minute: a host its own, and a guest
    /// one with a mistake in it.
    pub misses_left: u32,
    /// Times an address may open a room in a minute.
    pub opens_per_minute: u32,
    /// Bytes an address may send in a minute.
    pub bytes_per_minute: u64,
    pub rooms_per_host: usize,
    /// Guests a room introduces at the same time.
    pub guests_per_room: usize,
    /// Messages a link passes in both directions together. A new guest and host need nine.
    pub messages_per_link: u32,
    /// Milliseconds a link stays.
    pub link_time: u64,
    /// Milliseconds a room stays taken for a host that lost its connection.
    pub absence: u64,
    /// Whether only hosts on the machine of the service may open rooms. Another one is let go.
    pub only_own_hosts: bool,
    /// Connections kept for peers of this machine. With any, `connections_per_address` holds for
    /// others alone.
    pub kept_for_own: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            connections: 20_000,
            rooms: 200_000,
            connections_per_address: 40,
            rooms_per_address: 1_000,
            addresses_per_site: 4,
            joins_per_minute: 30,
            misses_per_minute: 1_000,
            misses_left: 2,
            opens_per_minute: 300,
            bytes_per_minute: 4 * 1024 * 1024,
            rooms_per_host: 100,
            guests_per_room: 8,
            messages_per_link: 16,
            link_time: 2 * MINUTE,
            absence: 10 * MINUTE,
            only_own_hosts: false,
            kept_for_own: 0,
        }
    }
}

impl Limits {
    /// For the service inside an app, which other devices on its local network come to.
    #[must_use]
    pub fn inside_an_app() -> Self {
        Self {
            // An app started from the Finder of macOS has 256 file handles for everything. Each
            // guest needs one or two, and a few devices of the network must not fill it, nor all
            // of them keep the app itself from its rooms.
            connections: 100,
            connections_per_address: 8,
            kept_for_own: 40,
            // The app itself opens them all.
            rooms: 5_000,
            rooms_per_address: 5_000,
            opens_per_minute: 5_000,
            misses_per_minute: 5_000,
            only_own_hosts: true,
            ..Self::default()
        }
    }
}

/// One connection of a peer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Conn(u64);

/// What the caller does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Send(Conn, FromService),
    /// Ends the connection, whose peer broke a rule. [`Rooms::disconnect`] follows as always.
    Close(Conn),
}

struct Peer {
    address: IpAddr,
    /// Whether it is on the machine of the service.
    is_own: bool,
    may_open: bool,
    rooms: HashSet<Room>,
    links: BTreeSet<LinkId>,
}

struct Place {
    claim: Claim,
    /// Where its host is, or was last.
    address: IpAddr,
    /// The connection of the host, or when it was lost.
    host: Result<Conn, u64>,
    guests: usize,
}

struct Link {
    room: Room,
    host: Conn,
    guest: Conn,
    since: u64,
    passed: u32,
}

#[derive(Default)]
struct Usage {
    connections: usize,
    rooms: usize,
    minute: u64,
    joins: u32,
    misses: u32,
    opens: u32,
    bytes: u64,
}

/// The rooms of a service and the peers it introduces. `now` is a clock in milliseconds that
/// never goes back.
pub struct Rooms {
    limits: Limits,
    next: u64,
    peers: HashMap<Conn, Peer>,
    places: HashMap<Room, Place>,
    links: HashMap<LinkId, Link>,
    usage: HashMap<Counted, Usage>,
    /// Codes nobody uses that were asked for or taken since the start of that minute.
    misses: (u64, u32),
}

/// Whom the limits count together.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Counted {
    Address(IpAddr),
    /// The first 48 bits of an IPv6 address.
    Site(u128),
}

/// What the limits count an address as.
const fn counted(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V6(ip) => IpAddr::V6(Ipv6Addr::from_bits(ip.to_bits() >> 64 << 64)),
        v4 @ IpAddr::V4(_) => v4,
    }
}

/// All that count what `address` uses, which is [`counted`].
fn counts(address: IpAddr) -> impl Iterator<Item = Counted> {
    let site = match address {
        IpAddr::V6(ip) => Some(Counted::Site(ip.to_bits() >> 80)),
        IpAddr::V4(_) => None,
    };
    std::iter::once(Counted::Address(address)).chain(site)
}

/// Whether the room is the first half of a code, which somebody can guess.
fn is_code(room: &Room) -> bool {
    room.as_str().len() == 4
}

impl Rooms {
    #[must_use]
    pub fn new(limits: Limits) -> Self {
        Self {
            limits,
            next: 0,
            peers: HashMap::new(),
            places: HashMap::new(),
            links: HashMap::new(),
            usage: HashMap::new(),
            misses: (0, 0),
        }
    }

    /// How many peers are connected.
    #[must_use]
    pub fn peers(&self) -> usize {
        self.peers.len()
    }

    /// How many rooms are open, also those kept for a host that lost its connection.
    #[must_use]
    pub fn rooms(&self) -> usize {
        self.places.len()
    }

    /// Takes a new peer from `address`, or `None` when there are too many.
    pub fn connect(&mut self, address: IpAddr, now: u64) -> Option<Conn> {
        let is_own = address.to_canonical().is_loopback();
        let address = counted(address);
        let Limits {
            connections,
            connections_per_address,
            only_own_hosts,
            kept_for_own,
            ..
        } = self.limits;
        let is_full = if kept_for_own == 0 || is_own {
            self.peers.len() >= connections
        } else {
            let others = self.peers.values().filter(|peer| !peer.is_own);
            others.count() + kept_for_own >= connections
        };
        // Whoever is on this machine could stop the app anyway.
        let is_counted = kept_for_own == 0 || !is_own;
        if is_full
            || is_counted
                && self.is_at(address, None, now, connections_per_address, |usage| {
                    usage.connections
                })
        {
            return None;
        }
        self.each(address, now, |usage| usage.connections += 1);
        let conn = Conn(self.number());
        let (rooms, links) = (HashSet::new(), BTreeSet::new());
        let peer = Peer {
            address,
            is_own,
            may_open: is_own || !only_own_hosts,
            rooms,
            links,
        };
        self.peers.insert(conn, peer);
        Some(conn)
    }

    /// Takes the text of a message `conn` sent. Nothing of it is read above the limits.
    pub fn receive(&mut self, conn: Conn, text: &str, now: u64) -> Vec<Action> {
        let Some(peer) = self.peers.get(&conn) else {
            return Vec::new();
        };
        let (address, may_open) = (peer.address, peer.may_open);
        let length = text.len() as u64;
        self.each(address, now, |usage| {
            usage.bytes = usage.bytes.saturating_add(length);
        });
        let most = self.limits.bytes_per_minute;
        if self.is_past(address, now, most, |usage| usage.bytes) {
            return vec![Action::Close(conn)];
        }
        match ToService::parse(text) {
            Ok(ToService::Open { .. }) if !may_open => vec![Action::Close(conn)],
            Ok(ToService::Open { room, claim }) => self.open(conn, address, room, claim, now),
            Ok(ToService::Close { room }) => self.close(conn, &room, now),
            Ok(ToService::Join { room }) => self.join(conn, address, room, now),
            Ok(ToService::Pass { link, data }) => self.pass(conn, link, data),
            Ok(ToService::Leave { link }) if self.is_on(conn, link) => {
                self.end(link, conn).into_iter().collect()
            }
            Ok(ToService::Leave { .. }) => Vec::new(),
            Err(_) => vec![Action::Close(conn)],
        }
    }

    /// The connection `conn` ended. Its rooms stay taken for a while.
    pub fn disconnect(&mut self, conn: Conn, now: u64) -> Vec<Action> {
        let Some(peer) = self.peers.remove(&conn) else {
            return Vec::new();
        };
        self.each(peer.address, now, |usage| usage.connections -= 1);
        for room in &peer.rooms {
            if let Some(place) = self.places.get_mut(room) {
                place.host = Err(now);
            }
        }
        let links = peer.links.into_iter();
        links.filter_map(|link| self.end(link, conn)).collect()
    }

    /// Lets go of what ran out. The caller does this every few seconds.
    pub fn tick(&mut self, now: u64) -> Vec<Action> {
        let Limits {
            absence, link_time, ..
        } = self.limits;
        let mut left = Vec::new();
        self.places.retain(|_, place| {
            let is_over = matches!(place.host, Err(lost) if now - lost >= absence);
            left.extend(is_over.then_some(place.address));
            !is_over
        });
        for address in left {
            self.each(address, now, |usage| usage.rooms -= 1);
        }
        self.usage.retain(|_, usage| {
            usage.connections > 0 || usage.rooms > 0 || now - usage.minute < MINUTE
        });
        let links = self.links.iter();
        let mut over: Vec<LinkId> = links
            .filter(|(_, link)| now - link.since >= link_time)
            .map(|(id, _)| *id)
            .collect();
        over.sort_unstable();
        over.into_iter()
            .flat_map(|link| self.end_for_both(link))
            .collect()
    }

    const fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// What `who` used in this minute.
    fn usage(&mut self, who: Counted, now: u64) -> &mut Usage {
        let usage = self.usage.entry(who).or_default();
        if now - usage.minute >= MINUTE {
            let (connections, rooms) = (usage.connections, usage.rooms);
            *usage = Usage {
                connections,
                rooms,
                minute: now,
                ..Usage::default()
            };
        }
        usage
    }

    /// Notes with all that count `address` what it uses.
    fn each(&mut self, address: IpAddr, now: u64, note: impl Fn(&mut Usage)) {
        for who in counts(address) {
            note(self.usage(who, now));
        }
    }

    /// Whether `address`, or all of its site, uses more than `most` of what `of` reads.
    fn is_past<N: Into<u64>>(
        &mut self,
        address: IpAddr,
        now: u64,
        most: N,
        of: impl Fn(&Usage) -> N,
    ) -> bool {
        let most = most.into();
        let site = u64::from(self.limits.addresses_per_site);
        counts(address).any(|who| {
            let most = match who {
                Counted::Address(_) => most,
                Counted::Site(_) => most.saturating_mul(site),
            };
            of(self.usage(who, now)).into() > most
        })
    }

    /// Whether `address`, or all of its site, has as many as it may of what `of` reads. Whoever
    /// counts for `from` too gets no more when one moves from there.
    fn is_at(
        &mut self,
        address: IpAddr,
        from: Option<IpAddr>,
        now: u64,
        most: usize,
        of: fn(&Usage) -> usize,
    ) -> bool {
        let site = usize::try_from(self.limits.addresses_per_site).unwrap_or(usize::MAX);
        let has_it = |who: &Counted| from.is_some_and(|from| counts(from).any(|had| had == *who));
        counts(address).filter(|who| !has_it(who)).any(|who| {
            let most = match who {
                Counted::Address(_) => most,
                Counted::Site(_) => most.saturating_mul(site),
            };
            of(self.usage(who, now)) >= most
        })
    }

    /// Counts a join, or a room met that is in use. Returns whether that was one too many.
    fn joined_too_often(&mut self, address: IpAddr, now: u64) -> bool {
        self.each(address, now, |usage| {
            usage.joins = usage.joins.saturating_add(1);
        });
        let most = self.limits.joins_per_minute;
        self.is_past(address, now, most, |usage| usage.joins)
    }

    /// Whether `address` learns nothing of a code now, not even whether it is in use, since codes
    /// nobody uses were asked for too often and it did so more than once.
    fn is_held_back(&mut self, address: IpAddr, now: u64) -> bool {
        let (minute, misses) = self.misses;
        let left = self.limits.misses_left.saturating_sub(1);
        now - minute < MINUTE
            && misses >= self.limits.misses_per_minute
            && self.is_past(address, now, left, |usage| usage.misses)
    }

    /// Counts that `address` met a code nobody uses.
    fn note_miss(&mut self, address: IpAddr, now: u64) {
        if now - self.misses.0 >= MINUTE {
            self.misses = (now, 0);
        }
        self.misses.1 = self.misses.1.saturating_add(1);
        self.each(address, now, |usage| {
            usage.misses = usage.misses.saturating_add(1);
        });
    }

    fn open(
        &mut self,
        conn: Conn,
        address: IpAddr,
        room: Room,
        claim: Claim,
        now: u64,
    ) -> Vec<Action> {
        let Limits {
            rooms,
            rooms_per_host,
            rooms_per_address,
            opens_per_minute,
            ..
        } = self.limits;
        self.each(address, now, |usage| {
            usage.opens = usage.opens.saturating_add(1);
        });
        let often = self.is_past(address, now, opens_per_minute, |usage| usage.opens);
        let held = self.peers[&conn].rooms.len();
        let own = self.places.get(&room);
        let own = own.filter(|place| place.claim == claim);
        let own = own.map(|place| place.address);
        let full = held >= rooms_per_host || self.places.len() >= rooms;
        if often
            || full
            // A host that comes back has its rooms already, but one that moves takes them along.
            || self.is_at(address, own, now, rooms_per_address, |usage| usage.rooms)
            || own.is_none() && is_code(&room) && self.is_held_back(address, now)
        {
            return vec![Action::Send(conn, FromService::Busy { room })];
        }
        let mut out = Vec::new();
        match self.places.entry(room.clone()) {
            Entry::Occupied(place) if place.get().claim != claim => {
                let full = self.joined_too_often(address, now);
                let answer = if full {
                    FromService::Busy { room }
                } else {
                    FromService::Taken { room }
                };
                return vec![Action::Send(conn, answer)];
            }
            Entry::Occupied(mut place) => {
                let before = std::mem::replace(&mut place.get_mut().host, Ok(conn));
                let from = std::mem::replace(&mut place.get_mut().address, address);
                self.each(from, now, |usage| usage.rooms -= 1);
                self.each(address, now, |usage| usage.rooms += 1);
                if let Some(old) = before.ok().filter(|old| *old != conn) {
                    self.peers
                        .get_mut(&old)
                        .map(|peer| peer.rooms.remove(&room));
                    out.push(Action::Send(
                        old,
                        FromService::Replaced { room: room.clone() },
                    ));
                }
            }
            Entry::Vacant(place) => {
                place.insert(Place {
                    claim,
                    address,
                    host: Ok(conn),
                    guests: 0,
                });
                self.each(address, now, |usage| usage.rooms += 1);
                // Opening one tells as much as joining it.
                if is_code(&room) {
                    self.note_miss(address, now);
                }
            }
        }
        let peer = self
            .peers
            .get_mut(&conn)
            .expect("its message is being read");
        peer.rooms.insert(room.clone());
        out.push(Action::Send(conn, FromService::Opened { room }));
        out
    }

    /// Guests already introduced in the room finish.
    fn close(&mut self, conn: Conn, room: &Room, now: u64) -> Vec<Action> {
        let peer = self
            .peers
            .get_mut(&conn)
            .expect("its message is being read");
        if peer.rooms.remove(room) {
            if let Some(place) = self.places.remove(room) {
                self.each(place.address, now, |usage| usage.rooms -= 1);
            }
        }
        Vec::new()
    }

    fn join(&mut self, conn: Conn, address: IpAddr, room: Room, now: u64) -> Vec<Action> {
        if self.joined_too_often(address, now) || is_code(&room) && self.is_held_back(address, now)
        {
            return vec![Action::Send(conn, FromService::Busy { room })];
        }
        let most = self.limits.guests_per_room;
        let place = self.places.get_mut(&room);
        let Some((host, place)) = place.and_then(|place| Some((place.host.ok()?, place))) else {
            if is_code(&room) {
                self.note_miss(address, now);
            }
            return vec![Action::Send(conn, FromService::Absent { room })];
        };
        if place.guests >= most || host == conn {
            return vec![Action::Send(conn, FromService::Busy { room })];
        }
        place.guests += 1;
        let link = LinkId(self.number());
        let (since, passed) = (now, 0);
        self.links.insert(
            link,
            Link {
                room: room.clone(),
                host,
                guest: conn,
                since,
                passed,
            },
        );
        for end in [host, conn] {
            self.peers.get_mut(&end).map(|peer| peer.links.insert(link));
        }
        vec![
            Action::Send(
                host,
                FromService::Guest {
                    room: room.clone(),
                    link,
                },
            ),
            Action::Send(conn, FromService::Joined { room, link }),
        ]
    }

    fn is_on(&self, conn: Conn, link: LinkId) -> bool {
        self.peers
            .get(&conn)
            .is_some_and(|peer| peer.links.contains(&link))
    }

    fn pass(&mut self, conn: Conn, id: LinkId, data: Sealed) -> Vec<Action> {
        // One that just ended may still be on its way, so this breaks no rule.
        if !self.is_on(conn, id) {
            return vec![Action::Send(conn, FromService::Gone { link: id })];
        }
        let link = self.links.get_mut(&id).expect("a peer on it lists it");
        link.passed += 1;
        if link.passed > self.limits.messages_per_link {
            return self.end_for_both(id);
        }
        let other = if link.host == conn {
            link.guest
        } else {
            link.host
        };
        vec![Action::Send(other, FromService::Pass { link: id, data })]
    }

    /// Ends the link `id` and tells the peer that did not end it.
    fn end(&mut self, id: LinkId, by: Conn) -> Option<Action> {
        let link = self.links.remove(&id)?;
        if let Some(place) = self.places.get_mut(&link.room) {
            place.guests = place.guests.saturating_sub(1);
        }
        for end in [link.host, link.guest] {
            self.peers.get_mut(&end).map(|peer| peer.links.remove(&id));
        }
        let other = if by == link.host {
            link.guest
        } else {
            link.host
        };
        Some(Action::Send(other, FromService::Gone { link: id }))
    }

    fn end_for_both(&mut self, id: LinkId) -> Vec<Action> {
        let Some(guest) = self.links.get(&id).map(|link| link.guest) else {
            return Vec::new();
        };
        let to_guest = Action::Send(guest, FromService::Gone { link: id });
        self.end(id, guest).into_iter().chain([to_guest]).collect()
    }
}
