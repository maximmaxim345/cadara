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

const SIGNS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// The `n`-th first half of a code.
fn half(mut n: usize) -> String {
    let mut sign = || {
        let sign = SIGNS[n % 32];
        n /= 32;
        char::from(sign)
    };
    (0..4).map(|_| sign()).collect()
}

/// An address in the network `net` of the site `site`.
fn v6(site: u16, net: u16) -> IpAddr {
    IpAddr::from([0x2001, 0xdb8, site, net, 0, 0, 0, 1])
}

/// How many first halves are answered for `networks`, who ask as often as one address may, by
/// joining or by opening.
fn learned(rooms: &mut Rooms, networks: impl Iterator<Item = IpAddr>, opens: bool) -> usize {
    let mut next = 0;
    let mut learned = 0;
    for network in networks {
        let Some(conn) = rooms.connect(network, 1) else {
            continue;
        };
        for _ in 0..if opens { 300 } else { 30 } {
            let name = half(next);
            next += 1;
            let ask = if opens { open(&name, 9) } else { join(&name) };
            let out = rooms.tell(conn, &ask, 1);
            let told = out.iter().any(|action| {
                matches!(
                    action,
                    Action::Send(
                        _,
                        FromService::Opened { .. }
                            | FromService::Taken { .. }
                            | FromService::Joined { .. }
                            | FromService::Absent { .. }
                    )
                )
            });
            learned += usize::from(told);
            if opens && told {
                rooms.tell(conn, &ToService::Close { room: room(&name) }, 1);
            }
        }
        rooms.disconnect(conn, 1);
    }
    learned
}

/// Its networks alone could ask for 300,000 of the 1,048,576 in a minute, and one site has 65,536.
#[test]
#[wasm_bindgen_test]
fn one_site_does_not_find_the_open_codes() {
    for opens in [false, true] {
        let mut rooms = Rooms::new(Limits::default());
        let nets = (0..1_000).map(|net| v6(1, net));
        let learned = learned(&mut rooms, nets, opens);
        assert!(learned <= 1_200, "{learned} in a minute, opening: {opens}");
    }
}

#[test]
#[wasm_bindgen_test]
fn many_sites_find_the_open_codes_slowly_while_others_join() {
    let mut rooms = Rooms::new(Limits::default());
    let host = rooms.connect(HERE, 0).unwrap();
    rooms.tell(host, &open("4K7P", 1), 0);
    rooms.tell(host, &open(LONG, 1), 0);
    let sites = 1_500;
    let learned = learned(&mut rooms, (0..sites).map(|site| v6(site, 0)), false);
    assert!(learned <= 1_000 + 2 * usize::from(sites), "{learned}");

    // Who asks for one code that is there, and who comes back, notices nothing.
    let guest = rooms.connect([203, 0, 113, 1].into(), 1).unwrap();
    rooms.introduce(host, guest, "4K7P", 1);
    // Whose neighbors have asked for too many.
    let back = rooms.connect(v6(1, 1), 1).unwrap();
    rooms.introduce(host, back, LONG, 1);
    // One of those who asked for all is not even told that a code is in use, for a minute.
    let busy = Action::Send(back, FromService::Busy { room: room("4K7P") });
    assert_eq!(rooms.tell(back, &join("4K7P"), 1), [busy]);
    rooms.introduce(host, back, "4K7P", 1 + MINUTE);
}

#[test]
#[wasm_bindgen_test]
fn one_site_leaves_rooms_to_others() {
    let mut rooms = Rooms::new(Limits::default());
    let nets = (0..160).map(|n| v6(1, n / 10));
    let hosts: Vec<_> = nets.map(|net| rooms.connect(net, 0).unwrap()).collect();
    let mut name = 0_u128;
    let later = 10 * MINUTE;
    for now in (0..=later).step_by(usize::try_from(MINUTE).unwrap()) {
        for host in &hosts {
            for _ in 0..8 {
                name += 1;
                rooms.tell(*host, &open(&format!("{name:032x}"), 1), now);
            }
        }
    }
    assert_eq!(rooms.rooms(), 4_000);
    let host = rooms.connect(HERE, later).unwrap();
    let opened = Action::Send(host, FromService::Opened { room: room("4K7P") });
    assert_eq!(rooms.tell(host, &open("4K7P", 2), later), [opened]);
}

/// Such as a school behind one address, or phones of one carrier in one site.
#[test]
#[wasm_bindgen_test]
fn people_behind_one_address_or_site_host_and_join() {
    let school: Vec<IpAddr> = vec![HERE; 30];
    let phones: Vec<IpAddr> = (0..100).map(|net| v6(1, net)).collect();
    for people in [school, phones] {
        let mut rooms = Rooms::new(Limits::default());
        for (n, address) in people.into_iter().enumerate() {
            let host = rooms.connect(address, 0).unwrap();
            let opened = Action::Send(
                host,
                FromService::Opened {
                    room: room(&half(n)),
                },
            );
            assert_eq!(rooms.tell(host, &open(&half(n), 1), 0), [opened]);
            let guest = rooms.connect(address, 0).unwrap();
            rooms.introduce(host, guest, &half(n), 0);
            rooms.disconnect(guest, 0);
        }
    }
}

/// Rooms count where their host is now, and no more once they are gone.
#[test]
#[wasm_bindgen_test]
fn the_rooms_of_an_address_are_counted_until_they_close() {
    let limits = Limits {
        rooms_per_address: 2,
        ..Limits::default()
    };
    let mut rooms = Rooms::new(limits);
    let away: IpAddr = [203, 0, 113, 1].into();
    let (first, second) = (
        rooms.connect(HERE, 0).unwrap(),
        rooms.connect(HERE, 0).unwrap(),
    );
    rooms.tell(first, &open("AAAA", 1), 0);
    rooms.tell(second, &open("BBBB", 1), 0);
    let busy = Action::Send(second, FromService::Busy { room: room("CCCC") });
    assert_eq!(rooms.tell(second, &open("CCCC", 1), 0), [busy]);
    // Its own room again is none more.
    rooms.disconnect(first, 0);
    assert_eq!(rooms.tell(second, &open("AAAA", 1), 0).len(), 1);
    // The host moved to another network and has its rooms there.
    let moved = rooms.connect(away, 0).unwrap();
    rooms.tell(moved, &open("AAAA", 1), 0);
    let opened = Action::Send(second, FromService::Opened { room: room("CCCC") });
    assert_eq!(rooms.tell(second, &open("CCCC", 1), 0), [opened]);
    rooms.disconnect(second, 0);
    rooms.tick(11 * MINUTE);
    let again = rooms.connect(HERE, 11 * MINUTE).unwrap();
    for name in ["DDDD", "EEEE"] {
        let opened = Action::Send(again, FromService::Opened { room: room(name) });
        assert_eq!(rooms.tell(again, &open(name, 1), 11 * MINUTE), [opened]);
    }
}

/// The listener of an app takes few connections, which others on the network share.
#[test]
#[wasm_bindgen_test]
fn a_few_devices_do_not_fill_the_service_of_one_device() {
    let mut rooms = Rooms::new(Limits::inside_an_app());
    let device = |n: u8| IpAddr::from([192, 168, 1, n]);
    let fill = |rooms: &mut Rooms, devices: std::ops::Range<u8>| {
        let all = devices.flat_map(|n| std::iter::repeat_n(device(n), 40));
        all.filter(|from| rooms.connect(*from, 0).is_some()).count()
    };
    assert_eq!(fill(&mut rooms, 0..3), 24);
    let host = rooms.connect([127, 0, 0, 1].into(), 0).unwrap();
    rooms.tell(host, &open("4K7P", 1), 0);
    let guest = rooms.connect(device(3), 0).unwrap();
    rooms.introduce(host, guest, "4K7P", 0);

    // A whole network leaves the app itself its share.
    assert_eq!(fill(&mut rooms, 4..200), 60 - 24 - 1);
    for _ in 0..39 {
        let own = rooms.connect([127, 0, 0, 1].into(), 0).unwrap();
        assert_eq!(
            rooms.tell(own, &open(LONG, 1), 0).last(),
            Some(&Action::Send(own, FromService::Opened { room: room(LONG) }))
        );
    }
    assert_eq!(rooms.connect([127, 0, 0, 1].into(), 0), None);
}

/// Whoever has the claim of a room may take it over from anywhere, but not past what one site
/// holds. A host that only comes back keeps all it has.
#[test]
#[wasm_bindgen_test]
fn a_site_takes_over_no_more_rooms_than_it_may_open() {
    let limits = Limits {
        rooms_per_address: 2,
        addresses_per_site: 2,
        ..Limits::default()
    };
    let mut rooms = Rooms::new(limits);
    let name = |n: u16| format!("{n:032x}");
    let opened =
        |out: Vec<Action>| matches!(out[..], [.., Action::Send(_, FromService::Opened { .. })]);
    for n in 0..10 {
        let elsewhere = rooms.connect(v6(100 + n, 0), 0).unwrap();
        assert!(opened(rooms.tell(elsewhere, &open(&name(n), 1), 0)));
        rooms.disconnect(elsewhere, 0);
    }
    let mut taken = Vec::new();
    for n in 0..10 {
        let here = rooms.connect(v6(1, n / 2), 1).unwrap();
        if opened(rooms.tell(here, &open(&name(n), 1), 1)) {
            taken.push(n);
        }
        rooms.disconnect(here, 1);
    }
    assert_eq!(taken, [0, 1, 2, 3]);
    for n in taken {
        let back = rooms.connect(v6(1, n / 2), 2).unwrap();
        assert!(opened(rooms.tell(back, &open(&name(n), 1), 2)));
    }
    // Within its site nobody has more rooms than before.
    let next_door = rooms.connect(v6(1, 9), 3).unwrap();
    assert!(opened(rooms.tell(next_door, &open(&name(0), 1), 3)));
    assert!(!opened(rooms.tell(next_door, &open(&name(8), 1), 3)));
    // A host that moves with a room or two is let through.
    let moved = rooms.connect(HERE, 3).unwrap();
    assert!(opened(rooms.tell(moved, &open(&name(9), 1), 3)));
}

/// While somebody asks for all codes, a mistake or a second code costs nobody a minute.
#[test]
#[wasm_bindgen_test]
fn a_mistake_while_codes_are_guessed_costs_nothing() {
    let mut rooms = Rooms::new(Limits::default());
    let nets = (0..40).map(|site| v6(site, 0));
    learned(&mut rooms, nets, false);
    let host = rooms.connect(HERE, 1).unwrap();
    for code in ["4K7P", "4K7R"] {
        let opened = Action::Send(host, FromService::Opened { room: room(code) });
        assert_eq!(rooms.tell(host, &open(code, 1), 1), [opened]);
    }
    let guest = rooms.connect([203, 0, 113, 1].into(), 1).unwrap();
    let absent = Action::Send(guest, FromService::Absent { room: room("4K7Z") });
    assert_eq!(rooms.tell(guest, &join("4K7Z"), 1), [absent]);
    rooms.introduce(host, guest, "4K7P", 1);
    // Another mistake is one too many.
    rooms.tell(guest, &join("4K7Y"), 1);
    let busy = Action::Send(guest, FromService::Busy { room: room("4K7R") });
    assert_eq!(rooms.tell(guest, &join("4K7R"), 1), [busy]);
}
