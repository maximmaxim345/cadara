//! Hosts and guests in rooms, without a network.

mod common;

use common::{claim, join, open, pass, room, sealed, Told, HERE};
use signaling::{Action, FromService, Limits, LinkId, Rooms, ToService};
use std::net::IpAddr;
use wasm_bindgen_test::wasm_bindgen_test;

const MINUTE: u64 = 60_000;
/// The room of a guest who comes back.
const LONG: &str = "0123456789abcdef0123456789abcdef";

#[test]
#[wasm_bindgen_test]
fn two_peers_hand_each_other_messages() {
    let mut rooms = Rooms::new(Limits::default());
    let (host, guest) = (
        rooms.connect(HERE, 0).unwrap(),
        rooms.connect(HERE, 0).unwrap(),
    );
    for name in ["4K7P", LONG] {
        let opened = FromService::Opened { room: room(name) };
        assert_eq!(
            rooms.tell(host, &open(name, 1), 0),
            [Action::Send(host, opened)]
        );
        let link = rooms.introduce(host, guest, name, 0);
        for (from, to, text) in [(guest, host, "hello"), (host, guest, "welcome")] {
            let data = sealed(text);
            let expected = Action::Send(to, FromService::Pass { link, data });
            assert_eq!(rooms.tell(from, &pass(link, text), 0), [expected]);
        }
        let gone = Action::Send(host, FromService::Gone { link });
        assert_eq!(rooms.tell(guest, &ToService::Leave { link }, 0), [gone]);
        assert_eq!(rooms.tell(host, &ToService::Leave { link }, 0), []);
    }
}

#[test]
#[wasm_bindgen_test]
fn a_room_without_a_host_is_absent() {
    let mut rooms = Rooms::new(Limits::default());
    let (host, guest) = (
        rooms.connect(HERE, 0).unwrap(),
        rooms.connect(HERE, 0).unwrap(),
    );
    let absent = || {
        [Action::Send(
            guest,
            FromService::Absent { room: room("4K7P") },
        )]
    };
    assert_eq!(rooms.tell(guest, &join("4K7P"), 0), absent());
    rooms.tell(host, &open("4K7P", 1), 0);
    rooms.tell(host, &ToService::Close { room: room("4K7P") }, 0);
    assert_eq!(rooms.tell(guest, &join("4K7P"), 0), absent());
    assert_eq!(rooms.rooms(), 0);
}

#[test]
#[wasm_bindgen_test]
fn only_the_host_closes_its_room() {
    let mut rooms = Rooms::new(Limits::default());
    let (host, other) = (
        rooms.connect(HERE, 0).unwrap(),
        rooms.connect(HERE, 0).unwrap(),
    );
    rooms.tell(host, &open("4K7P", 1), 0);
    rooms.tell(other, &ToService::Close { room: room("4K7P") }, 0);
    rooms.introduce(host, other, "4K7P", 0);
}

#[test]
#[wasm_bindgen_test]
fn a_host_that_lost_the_service_takes_its_rooms_back() {
    let mut rooms = Rooms::new(Limits::default());
    let before = rooms.connect(HERE, 0).unwrap();
    let other = rooms.connect(HERE, 0).unwrap();
    rooms.tell(before, &open("4K7P", 1), 0);
    let link = rooms.introduce(before, other, "4K7P", 0);
    let gone = Action::Send(other, FromService::Gone { link });
    assert_eq!(rooms.disconnect(before, 0), [gone]);

    let absent = Action::Send(other, FromService::Absent { room: room("4K7P") });
    assert_eq!(rooms.tell(other, &join("4K7P"), MINUTE), [absent]);
    let taken = Action::Send(other, FromService::Taken { room: room("4K7P") });
    assert_eq!(rooms.tell(other, &open("4K7P", 2), MINUTE), [taken]);

    let again = rooms.connect(HERE, MINUTE).unwrap();
    rooms.tell(again, &open("4K7P", 1), MINUTE);
    rooms.introduce(again, other, "4K7P", MINUTE);

    rooms.disconnect(again, 2 * MINUTE);
    rooms.tick(12 * MINUTE - 1);
    assert_eq!(rooms.rooms(), 1);
    rooms.tick(12 * MINUTE);
    assert_eq!(rooms.rooms(), 0);
    let opened = Action::Send(other, FromService::Opened { room: room("4K7P") });
    assert_eq!(rooms.tell(other, &open("4K7P", 2), 12 * MINUTE), [opened]);
}

#[test]
#[wasm_bindgen_test]
fn the_newer_connection_of_a_host_gets_the_room() {
    let mut rooms = Rooms::new(Limits::default());
    let (old, new) = (
        rooms.connect(HERE, 0).unwrap(),
        rooms.connect(HERE, 0).unwrap(),
    );
    let guest = rooms.connect(HERE, 0).unwrap();
    rooms.tell(old, &open("4K7P", 1), 0);
    let expected = [
        Action::Send(old, FromService::Replaced { room: room("4K7P") }),
        Action::Send(new, FromService::Opened { room: room("4K7P") }),
    ];
    assert_eq!(rooms.tell(new, &open("4K7P", 1), 0), expected);
    rooms.disconnect(old, 0);
    rooms.introduce(new, guest, "4K7P", 0);
}

#[test]
#[wasm_bindgen_test]
fn a_stranger_reaches_no_link() {
    let mut rooms = Rooms::new(Limits::default());
    let peers: Vec<_> = (0..3).map(|_| rooms.connect(HERE, 0).unwrap()).collect();
    rooms.tell(peers[0], &open("4K7P", 1), 0);
    let link = rooms.introduce(peers[0], peers[1], "4K7P", 0);
    for wrong in [link, LinkId(99)] {
        let gone = Action::Send(peers[2], FromService::Gone { link: wrong });
        assert_eq!(rooms.tell(peers[2], &pass(wrong, "x"), 0), [gone]);
        assert_eq!(
            rooms.tell(peers[2], &ToService::Leave { link: wrong }, 0),
            []
        );
    }
    assert_eq!(rooms.tell(peers[1], &pass(link, "x"), 0).len(), 1);
}

#[test]
#[wasm_bindgen_test]
fn a_link_ends_after_its_messages_and_its_time() {
    let limits = Limits {
        messages_per_link: 2,
        ..Limits::default()
    };
    let mut rooms = Rooms::new(limits);
    let (host, guest) = (
        rooms.connect(HERE, 0).unwrap(),
        rooms.connect(HERE, 0).unwrap(),
    );
    rooms.tell(host, &open("4K7P", 1), 0);
    let both = |link| [host, guest].map(|to| Action::Send(to, FromService::Gone { link }));
    let link = rooms.introduce(host, guest, "4K7P", 0);
    rooms.tell(guest, &pass(link, "1"), 0);
    rooms.tell(host, &pass(link, "2"), 0);
    assert_eq!(rooms.tell(guest, &pass(link, "3"), 0), both(link));

    let link = rooms.introduce(host, guest, "4K7P", 0);
    assert_eq!(rooms.tick(2 * MINUTE - 1), []);
    assert_eq!(rooms.tick(2 * MINUTE), both(link));
}

#[test]
#[wasm_bindgen_test]
fn a_room_introduces_a_few_guests_at_once() {
    let limits = Limits {
        guests_per_room: 2,
        ..Limits::default()
    };
    let mut rooms = Rooms::new(limits);
    let peers: Vec<_> = (0..4).map(|_| rooms.connect(HERE, 0).unwrap()).collect();
    rooms.tell(peers[0], &open("4K7P", 1), 0);
    let link = rooms.introduce(peers[0], peers[1], "4K7P", 0);
    rooms.introduce(peers[0], peers[2], "4K7P", 0);
    let busy = Action::Send(peers[3], FromService::Busy { room: room("4K7P") });
    assert_eq!(rooms.tell(peers[3], &join("4K7P"), 0), [busy]);
    rooms.tell(peers[0], &ToService::Leave { link }, 0);
    rooms.introduce(peers[0], peers[3], "4K7P", 0);
}

#[test]
#[wasm_bindgen_test]
fn an_address_tries_a_few_rooms_a_minute() {
    let limits = Limits {
        joins_per_minute: 4,
        ..Limits::default()
    };
    let mut rooms = Rooms::new(limits);
    let away: IpAddr = [203, 0, 113, 1].into();
    let host = rooms.connect(away, 0).unwrap();
    rooms.tell(host, &open("4K7P", 1), 0);
    let first = rooms.connect(HERE, 0).unwrap();
    // Meeting a room that is taken tells as much as joining one, and a new connection starts no
    // new count.
    for n in 0..2 {
        rooms.tell(first, &open("4K7P", 2), n);
        rooms.tell(first, &join("9999"), n);
    }
    rooms.disconnect(first, 3);
    let second = rooms.connect(HERE, 3).unwrap();
    let busy = || {
        [Action::Send(
            second,
            FromService::Busy { room: room("4K7P") },
        )]
    };
    assert_eq!(rooms.tell(second, &join("4K7P"), 4), busy());
    assert_eq!(rooms.tell(second, &open("4K7P", 2), 4), busy());
    rooms.tick(MINUTE);
    rooms.introduce(host, second, "4K7P", MINUTE);
}

#[test]
#[wasm_bindgen_test]
fn an_address_holds_a_few_connections() {
    let limits = Limits {
        connections_per_address: 2,
        connections: 3,
        ..Limits::default()
    };
    let mut rooms = Rooms::new(limits);
    let v6 = |last: u16| IpAddr::from([0x2001, 0xdb8, 0, 7, 1, 2, 3, last]);
    let first = rooms.connect(v6(1), 0).unwrap();
    rooms.connect(v6(2), 0).unwrap();
    assert!(rooms.connect(v6(3), 0).is_none(), "the same household");
    rooms.connect(HERE, 0).unwrap();
    let mapped = IpAddr::from([0, 0, 0, 0, 0, 0xffff, 0xcb00, 0x7101]);
    assert!(
        rooms.connect(mapped, 0).is_none(),
        "three are too many of all"
    );
    rooms.disconnect(first, 0);
    assert!(rooms.connect(v6(3), 0).is_some());
}

#[test]
#[wasm_bindgen_test]
fn a_host_opens_a_few_rooms() {
    let limits = Limits {
        rooms_per_host: 2,
        opens_per_minute: 4,
        ..Limits::default()
    };
    let mut rooms = Rooms::new(limits);
    let host = rooms.connect(HERE, 0).unwrap();
    for name in ["AAAA", "BBBB"] {
        rooms.tell(host, &open(name, 1), 0);
    }
    let busy = |name| [Action::Send(host, FromService::Busy { room: room(name) })];
    assert_eq!(rooms.tell(host, &open("CCCC", 1), 0), busy("CCCC"));
    rooms.tell(host, &ToService::Close { room: room("AAAA") }, 0);
    assert_eq!(rooms.tell(host, &open("CCCC", 1), 0).len(), 1);
    assert_eq!(rooms.rooms(), 2);
    rooms.tell(host, &ToService::Close { room: room("CCCC") }, 0);
    assert_eq!(rooms.tell(host, &open("CCCC", 1), 0), busy("CCCC"));
}

#[test]
#[wasm_bindgen_test]
fn a_peer_that_breaks_a_rule_is_let_go() {
    let limits = Limits {
        bytes_per_minute: 1_000,
        ..Limits::default()
    };
    let mut rooms = Rooms::new(limits);
    let peer = rooms.connect(HERE, 0).unwrap();
    for text in [
        "",
        "{}",
        "{\"open\":{\"room\":\"4K7P\"}}",
        "{\"join\":{\"room\":\"4K7O\"}}",
    ] {
        assert_eq!(
            rooms.receive(peer, text, 0),
            [Action::Close(peer)],
            "{text}"
        );
    }
    assert_eq!(
        rooms.receive(peer, &" ".repeat(1_000), 0),
        [Action::Close(peer)]
    );
    assert_eq!(
        rooms.tell(peer, &join("4K7P"), 1),
        [Action::Close(peer)],
        "too much this minute"
    );
    assert_eq!(rooms.tell(peer, &join("4K7P"), MINUTE).len(), 1);
    rooms.disconnect(peer, MINUTE);
    assert_eq!(rooms.tell(peer, &open("4K7P", 1), MINUTE), []);
    assert_eq!((rooms.peers(), rooms.rooms()), (0, 0));
}

#[test]
#[wasm_bindgen_test]
fn a_claim_belongs_to_one_host() {
    assert_ne!(claim(1), claim(2));
    let mut rooms = Rooms::new(Limits::default());
    let (host, thief) = (
        rooms.connect(HERE, 0).unwrap(),
        rooms.connect(HERE, 0).unwrap(),
    );
    rooms.tell(host, &open(LONG, 1), 0);
    let taken = Action::Send(thief, FromService::Taken { room: room(LONG) });
    assert_eq!(rooms.tell(thief, &open(LONG, 2), 0), [taken]);
}

#[test]
#[wasm_bindgen_test]
fn a_service_of_one_device_takes_no_other_hosts() {
    let mut rooms = Rooms::new(Limits {
        only_own_hosts: true,
        ..Limits::default()
    });
    for own in ["127.0.0.1", "::1", "::ffff:127.0.0.1"] {
        let host = rooms.connect(own.parse().unwrap(), 0).unwrap();
        let opened = Action::Send(host, FromService::Opened { room: room("4K7P") });
        assert_eq!(rooms.tell(host, &open("4K7P", 1), 0).last(), Some(&opened));
        for other in ["192.168.1.7", "fe80::1"] {
            let other = rooms.connect(other.parse().unwrap(), 0).unwrap();
            let closed = [Action::Close(other)];
            assert_eq!(rooms.tell(other, &open("7KP2", 2), 0), closed);
            rooms.introduce(host, other, "4K7P", 0);
        }
    }
    assert_eq!(rooms.rooms(), 1);
}
