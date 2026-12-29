//! Hosts and guests with a service or a guest that cheats.

mod common;

use common::{changed, description, name, person, state_with, Visitor, World, NET};
use joining::proof::{Channel, GuestProof};
use joining::{Host, HostStep, Refusal, Way, MAX_CONTROL, MOST_WRONG};
use signaling::{FromService, LinkId, Sealed, ToService, PROTOCOL};
use uuid::Uuid;
use wasm_bindgen_test::wasm_bindgen_test;

/// The two halves of the code of `world`.
fn halves(world: &World) -> (String, String) {
    let text = world.host.code().unwrap().text();
    let (room, ending) = text.split_once('-').unwrap();
    (room.to_owned(), ending.to_owned())
}

/// Somebody who waits in the room of `world`, with `ending` as the second half.
fn false_host(world: &World, ending: &str) -> World {
    let (room, _) = halves(world);
    let own = Host::new(name("Robin"), 0);
    let state = state_with(own.state(), &room, ending);
    let mut other = World::of(Host::with(state, name("Robin"), world.now));
    other.host_number = 100;
    other
}

#[test]
#[wasm_bindgen_test]
fn a_service_in_place_of_the_host_gets_nobody() {
    let world = World::new();
    let ending = if halves(&world).1 == "AAAA" {
        "BBBB"
    } else {
        "AAAA"
    };
    let mut service = false_host(&world, ending);
    let i = service.visit(world.code(), "Alex");
    assert_eq!(service.guests[i].refusal(), Some(Refusal::Wrong));
    assert_eq!(service.guests[i].caller, None, "it never saw the offer");
}

#[test]
#[wasm_bindgen_test]
fn one_in_the_middle_with_the_whole_code_shows_in_the_request_codes() {
    let mut world = World::new();
    let mut middle = false_host(&world, &halves(&world).1);
    let alex = middle.visit(world.code(), "Alex");
    world.visit(world.code(), "Alex");
    let on_screen = middle.guests[alex].request().unwrap();
    let requests = world.requests();
    assert_eq!(requests[0].2, "Alex");
    assert_ne!(requests[0].1, on_screen);
}

/// What the guest and the host come to when the service makes `change` of the `n`th message.
fn with_change(change: impl Fn(usize, &Sealed) -> Vec<Sealed> + 'static) -> World {
    let mut world = World::new();
    world.meddler = Some(Box::new(change));
    world.visit(world.code(), "Alex");
    world
}

#[test]
#[wasm_bindgen_test]
fn a_service_that_changes_a_message_connects_nobody() {
    for n in 0..4 {
        let world = with_change(move |i, data| {
            let flip = |bytes: &mut Vec<u8>| {
                let middle = bytes.len() / 2;
                let byte = bytes.get_mut(middle).filter(|_| i == n);
                if let Some(byte) = byte {
                    *byte ^= 1;
                }
            };
            vec![changed(data, flip)]
        });
        assert!(world.guests[0].refusal().is_some(), "message {n}");
        assert_eq!(world.requests(), []);
        let world = with_change(move |i, data| {
            let text = if i == n { "no base64!" } else { data.as_str() };
            vec![Sealed::try_from(text.to_owned()).unwrap()]
        });
        assert!(world.guests[0].refusal().is_some(), "message {n}");
        assert_eq!(world.requests(), []);
    }
}

#[test]
#[wasm_bindgen_test]
fn a_repeated_message_connects_nobody_twice() {
    for n in 0..6 {
        let world = with_change(move |i, data| vec![data.clone(); if i == n { 2 } else { 1 }]);
        assert!(world.requests().len() <= 1);
        assert!(world.guests[0].refusal().is_some(), "message {n}");
        assert!(!world.log.contains("MakeOffer"));
        if n < 3 {
            assert!(world.requests().is_empty());
        }
    }
}

#[test]
#[wasm_bindgen_test]
fn messages_of_another_guest_connect_nobody() {
    // The service swaps what two guests say: each gets the messages of the other.
    let mut world = World::new();
    let mut held: Vec<Sealed> = Vec::new();
    world.meddler = Some(Box::new(move |_, data| {
        held.push(data.clone());
        if held.len() % 2 == 1 {
            return Vec::new();
        }
        vec![held[held.len() - 2].clone()]
    }));
    let guests = [person("Alex"), person("Sam")].map(|who| world.start(world.code(), who));
    world.run();
    assert_eq!(world.requests(), []);
    for i in guests {
        world.hang_up(i);
        assert!(world.guests[i].refusal().is_some());
    }
}

const LINK: LinkId = LinkId(7);

fn pass(bytes: &[u8]) -> FromService {
    let data = Sealed::try_from(data_encoding::BASE64URL_NOPAD.encode(bytes)).unwrap();
    FromService::Pass { link: LINK, data }
}

fn reply(steps: &[HostStep]) -> Vec<u8> {
    let [HostStep::Service(_, ToService::Pass { data, .. })] = steps else {
        panic!("{steps:?}");
    };
    data_encoding::BASE64URL_NOPAD
        .decode(data.as_str().as_bytes())
        .unwrap()
}

/// An authenticated guest with the channel in its own hands, up to the commitment.
fn committed() -> (Host, Channel, Vec<u8>) {
    let mut host = Host::new(name("Robin"), 1);
    let code = host.code().unwrap().clone();
    let (guest, hello) = GuestProof::start(&code.room, code.ending.as_bytes());
    host.service(
        NET,
        FromService::Hello {
            protocol: PROTOCOL,
            stun: None,
        },
    );
    host.service(
        NET,
        FromService::Guest {
            room: code.room,
            link: LINK,
        },
    );
    let answer = reply(&host.service(NET, pass(&hello)));
    let (mut guest, confirm) = guest.finish(&answer).unwrap().seal(&[]);
    let hash = reply(&host.service(NET, pass(&confirm)));
    let commit = guest.open(&hash).unwrap();
    (host, guest, commit)
}

#[test]
#[wasm_bindgen_test]
fn even_an_authenticated_guest_cannot_offer_before_approval() {
    for asked in [false, true] {
        let (mut host, mut guest, _) = committed();
        let mut expected = vec![HostStep::Service(NET, ToService::Leave { link: LINK })];
        if asked {
            let steps = host.service(NET, pass(&guest.seal(&ask())));
            let HostStep::Asks { caller, .. } = steps[0] else {
                panic!()
            };
            expected.push(HostStep::Withdrawn(caller));
        }
        let early = pass(&guest.seal(description(1).0.as_bytes()));
        assert_eq!(host.service(NET, early.clone()), expected);
        assert!(host.service(NET, early).is_empty());
    }
}

fn ask() -> Vec<u8> {
    let nonce = "A".repeat(43);
    let person = person("Alex");
    serde_json::to_vec(&serde_json::json!({"ask": {"nonce": nonce, "person": person}})).unwrap()
}

#[test]
#[wasm_bindgen_test]
fn a_guest_that_breaks_the_rules_is_cut_off() {
    let nonce = "A".repeat(43);
    let user = person("Alex").user;
    let ask =
        format!(r#"{{"ask":{{"nonce":"{nonce}","person":{{"user":"{user}","name":"Alex"}}}}}}"#);
    let back = format!(r#"{{"back":{{"person":{{"user":"{user}","name":"Alex"}}}}}}"#);
    let long = format!("{}{}", " ".repeat(MAX_CONTROL), ask);
    let deep = "[".repeat(MAX_CONTROL);
    let bad = [
        &ask,
        &back,
        &long,
        &deep,
        "",
        "{}",
        "\u{0}",
        "{\"later\":{}}",
    ];
    for message in bad {
        let mut world = World::new();
        world.visit(world.code(), "Alex");
        let caller = world.requests()[0].0;
        world.host(|host| host.control(caller, message.as_bytes()));
        assert!(
            matches!(world.steps[..], [_, HostStep::Withdrawn(_)]),
            "{message}"
        );
        assert_eq!(world.guests[0].refusal(), Some(Refusal::Broken));
        // Also once it is in.
        let i = world.visit(world.code(), "Alex");
        world.admit_last(1);
        world.say_to_host(i, message.as_bytes());
        assert_eq!(world.guests[i].refusal(), Some(Refusal::Lost), "{message}");
    }
}

#[test]
#[wasm_bindgen_test]
fn a_guest_with_a_code_can_not_come_back_as_another() {
    let (mut host, mut guest, _) = committed();
    let back = serde_json::json!({"back": {"person": person("Alex")}});
    let sealed = guest.seal(&serde_json::to_vec(&back).unwrap());
    assert_eq!(
        host.service(NET, pass(&sealed)),
        [HostStep::Service(NET, ToService::Leave { link: LINK })]
    );
}

#[test]
#[wasm_bindgen_test]
fn no_secret_reaches_a_log() {
    let mut world = World::new();
    let (room, ending) = halves(&world);
    let i = world.visit(world.code(), "Alex");
    world.admit_last(1);
    let Way::Pass(pass) = world.guests[i].way_back() else {
        unreachable!()
    };
    world.hang_up(i);
    let back = world.visit(Way::Pass(pass.clone()), "Alex");
    let wrong = world.visit(Way::Code(common::wrong_ending(&world.host)), "Sam");
    world.host(Host::new_code);
    let (new_room, new_ending) = halves(&world);
    world.host(Host::end);
    assert_eq!(world.guests[back].refusal(), Some(Refusal::Ended));
    assert_eq!(world.guests[wrong].refusal(), Some(Refusal::Wrong));

    let mut log = world.log.clone();
    log += &format!("{:?} {pass:?}", world.stored);
    assert!(log.contains("Admitted") && log.contains("Welcome"), "{log}");
    let secret = String::from(pass.secret.clone());
    let numbers = format!("{:?}", pass.secret.as_bytes());
    let numbers = numbers.trim_matches(['[', ']']);
    for hidden in [
        &room,
        &ending,
        &new_room,
        &new_ending,
        &secret,
        pass.room.as_str(),
        numbers,
    ] {
        assert!(!log.contains(hidden), "{hidden}");
    }
    // Nor the addresses in a description, nor what a control message says, as numbers.
    assert!(
        !log.contains("127.0.0.1") && !log.contains("34, 97, 100"),
        "{log}"
    );
}

/// Small random numbers, the same ones for each `seed`.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % sides
    }
}

/// A session with everything in any order, over a service that loses and repeats messages.
fn anything(seed: u64) {
    let mut dice = Dice(seed);
    let mut world = World::new();
    let mut ways = vec![world.code()];
    let mut participants = 0;
    let mut luck = Dice(seed + 1000);
    world.meddler = Some(Box::new(move |_, data| {
        let times = match luck.roll(40) {
            0 => 0,
            1 => 2,
            _ => 1,
        };
        vec![data.clone(); times]
    }));
    for _ in 0..40 {
        // Mostly one of the last ways, since the older ones no longer lead anywhere.
        let late = if dice.roll(4) == 0 {
            ways.len()
        } else {
            ways.len().min(6)
        };
        let back = usize::try_from(dice.roll(late as u64)).unwrap();
        let way = ways[ways.len() - 1 - back].clone();
        match dice.roll(12) {
            0..=4 => {
                let i = world.start(way, person("Alex"));
                for _ in 0..dice.roll(60) {
                    world.step();
                }
                if dice.roll(4) == 0 {
                    world.hang_up(i);
                }
            }
            5 | 6 => {
                participants += 1;
                let id = Uuid::from_u128(participants);
                let admitted = world.requests().pop();
                let admitted =
                    admitted.map(|(caller, ..)| world.host.admit(caller, id, name("Workshop")));
                if let Some(Ok(steps)) = admitted {
                    world.host(|_| steps);
                }
            }
            7 if dice.roll(3) == 0 => world.host(Host::new_code),
            8 if dice.roll(3) == 0 => world.host(|host| host.forget(Uuid::from_u128(participants))),
            9 => world.restart_host(),
            10 => world.wait(70),
            _ => {
                if dice.roll(4) == 0 {
                    world.host(Host::end);
                    world.host(Host::new_code);
                }
            }
        }
        world.run();
        assert_eq!(world.stored, *world.host.state(), "seed {seed}");
        assert_eq!(world.rooms.rooms(), world.rooms_of_host(), "seed {seed}");
        ways.extend(world.host.code().cloned().map(Way::Code));
        let passes = world.guests.iter().filter_map(Visitor::pass);
        ways.extend(passes.map(Way::Pass));
        let mut inside: Vec<_> = world.guests.iter().filter_map(Visitor::inside).collect();
        let all = inside.len();
        inside.sort();
        inside.dedup();
        assert_eq!(inside.len(), all, "one guest is in twice, seed {seed}");
    }
    // Nothing that went wrong keeps a place.
    world.meddler = None;
    for i in 0..world.guests.len() {
        world.hang_up(i);
    }
    world.wait(130);
    world.host(Host::new_code);
    for _ in 0..8 {
        let i = world.visit(world.code(), "Alex");
        assert!(world.guests[i].request().is_some(), "seed {seed}");
    }
}

#[test]
#[wasm_bindgen_test]
fn anything_in_any_order_leaves_a_working_session() {
    for seed in 0..6 {
        anything(seed);
    }
}

#[test]
#[wasm_bindgen_test]
fn nobody_can_tell_the_request_code_before_the_host_sees_the_request() {
    let (mut host, mut guest, commit) = committed();
    let commit: serde_json::Value = serde_json::from_slice(&commit).unwrap();
    let hash = commit["commit"]["hash"].as_str().unwrap();
    assert!(!commit.to_string().contains("nonce"));
    let steps = host.service(NET, pass(&guest.seal(&ask())));
    assert!(matches!(
        steps[..],
        [HostStep::Asks { .. }, HostStep::Service(..)]
    ));
    let reveal = guest.open(&reply(&steps[1..])).unwrap();
    let reveal: serde_json::Value = serde_json::from_slice(&reveal).unwrap();
    assert_ne!(reveal["reveal"]["nonce"].as_str().unwrap(), hash);
}

#[test]
#[wasm_bindgen_test]
fn changing_the_reveal_approval_or_descriptions_ends_the_exchange() {
    for n in 4..9 {
        let mut world = with_change(move |i, data| {
            vec![changed(data, |bytes| {
                if i == n {
                    bytes[0] ^= 1
                }
            })]
        });
        if n >= 6 {
            world.admit_last(1);
        }
        assert!(world.guests[0].refusal().is_some(), "message {n}");
        assert!(world.guests[0].pass().is_none());
        if n <= 6 {
            assert!(!world.log.contains("MakeOffer"));
        }
        if n <= 7 {
            assert!(!world.log.contains("MakeAnswer"));
        }
    }
}

#[test]
#[wasm_bindgen_test]
fn a_replaced_code_no_longer_answers_even_a_wrong_ending() {
    let mut world = World::new();
    let (old, wrong) = (world.code(), Way::Code(common::wrong_ending(&world.host)));
    // Replacing stops further attempts against the retired code.
    for n in 0..MOST_WRONG {
        if n == 5 {
            world.host(Host::new_code);
        }
        world.now += 60;
        let i = world.visit(wrong.clone(), "Mallory");
        let why = if n < 5 {
            Refusal::Wrong
        } else {
            Refusal::Absent
        };
        assert_eq!(world.guests[i].refusal(), Some(why), "try {n}");
        assert_eq!(world.stored, *world.host.state());
    }
    assert!(!world.steps.contains(&HostStep::CodeClosed));
    let i = world.visit(old, "Alex");
    assert_eq!(world.guests[i].refusal(), Some(Refusal::Absent));
    let i = world.visit(world.code(), "Alex");
    assert!(world.guests[i].request().is_some());
}

#[test]
#[wasm_bindgen_test]
fn a_guest_on_its_way_with_a_replaced_code_never_asks() {
    // However far it got, and whether it sends its request after the code was replaced.
    for messages in 0..12 {
        let mut world = World::new();
        let i = world.start(world.code(), person("Mallory"));
        for _ in 0..messages {
            world.step();
        }
        let asked = world.requests().len();
        world.host(Host::new_code);
        assert_eq!(world.requests().len(), asked, "after {messages} messages");
        // Only an already proven caller can receive an authenticated end notice.
        assert_eq!(
            world.guests[i].refusal().is_some(),
            asked == 0,
            "after {messages} messages"
        );
    }
}

#[test]
#[wasm_bindgen_test]
fn a_forgotten_pass_does_not_lead_in_as_the_next_guest_of_that_id() {
    for messages in 0..12 {
        let mut world = World::new();
        let i = world.visit(world.code(), "Alex");
        world.admit_last(1);
        let way = world.guests[i].way_back();
        world.hang_up(i);
        world.visit(world.code(), "Alex");
        let mallory = world.start(way, person("Alex"));
        for _ in 0..messages {
            world.step();
        }
        let steps = world.host.forget(Uuid::from_u128(1));
        let (caller, ..) = world.requests().pop().unwrap();
        let more = world
            .host
            .admit(caller, Uuid::from_u128(1), name("Workshop"))
            .unwrap();
        world.host(|_| [steps, more].concat());
        let refusal = world.guests[mallory].refusal();
        assert!(refusal.is_some(), "after {messages} messages");
    }
}

#[test]
#[wasm_bindgen_test]
fn only_the_user_offers_a_code_again_once_it_was_tried() {
    // The service keeps the host's first or second message, and then ends the link.
    for (n, why) in [(1, Refusal::Lost), (3, Refusal::Broken)] {
        let mut world =
            with_change(move |i, data| if i == n { vec![] } else { vec![data.clone()] });
        world.hang_up(0);
        assert_eq!(world.guests[0].refusal(), Some(why));
    }
    // Once it is in, it has its pass.
    let mut world = World::new();
    world.visit(world.code(), "Alex");
    world.admit_last(1);
    world.hang_up(0);
    assert_eq!(world.guests[0].refusal(), Some(Refusal::Lost));
}

#[test]
#[wasm_bindgen_test]
fn signaling_never_sees_names_ids_or_descriptions() {
    let mut world = World::new();
    let user = person("Alex").user.to_string();
    world.meddler = Some(Box::new(move |_, data| {
        let bytes = data_encoding::BASE64URL_NOPAD
            .decode(data.as_str().as_bytes())
            .unwrap();
        let text = String::from_utf8_lossy(&bytes);
        for private in [
            "Alex",
            "Robin",
            &user,
            "Workshop",
            "127.0.0.1",
            "fingerprint",
            "ice-ufrag",
        ] {
            assert!(!text.contains(private));
        }
        vec![data.clone()]
    }));
    let i = world.visit(world.code(), "Alex");
    world.admit_last(1);
    let way = world.guests[i].way_back();
    world.hang_up(i);
    let back = world.visit(way, "Alex");
    assert!(matches!(
        world.guests[back].steps[..],
        [joining::GuestStep::Welcome { .. }]
    ));
}

#[test]
#[wasm_bindgen_test]
fn a_delayed_write_cannot_approve_a_lost_or_revoked_link() {
    for cancel in [true, false] {
        let mut world = World::new();
        let i = world.visit(world.code(), "Alex");
        let caller = world.requests()[0].0;
        let id = Uuid::from_u128(1);
        let steps = world.host.admit(caller, id, name("Workshop")).unwrap();
        assert!(matches!(steps.last(), Some(HostStep::Allow(_))));
        if cancel {
            world.hang_up(i);
        } else {
            world.host(|host| host.remove(id));
            assert_eq!(world.guests[i].refusal(), Some(Refusal::Removed));
        }
        assert!(world.host.stored(caller).is_empty());
        assert!(!world.log.contains("MakeOffer"));
        assert!(!world.log.contains("MakeAnswer"));
    }
}

#[test]
#[wasm_bindgen_test]
fn an_answer_behind_a_second_write_still_belongs_to_the_link() {
    for cancel in 0..=6 {
        let (mut host, mut guest, _) = committed();
        let steps = host.service(NET, pass(&guest.seal(&ask())));
        let HostStep::Asks { caller, .. } = steps[0] else {
            panic!()
        };
        let id = Uuid::from_u128(1);
        host.admit(caller, id, name("Workshop")).unwrap();
        host.stored(caller);
        let offer = pass(&guest.seal(description(1).0.as_bytes()));
        assert!(matches!(
            host.service(NET, offer)[..],
            [HostStep::MakeAnswer(..)]
        ));
        // A second write starts while the connection gathers the host's addresses.
        assert_eq!(host.new_code()[0], HostStep::Store);
        let mut queued = host.answered(caller, description(0));
        match cancel {
            0 => host.remove(id),
            1 => host.service(NET, FromService::Gone { link: LINK }),
            2 => host.service_lost(NET),
            3 => host.tick(121),
            4 => host.disconnected(caller),
            5 => {
                let room = host.code().unwrap().room.clone();
                host.service(NET, FromService::Opened { room: room.clone() });
                host.service(NET, FromService::Replaced { room })
            }
            _ => Vec::new(),
        };
        // The write completes now. Dispatch exactly what the connection queued.
        let HostStep::SendAnswer(by, answer) = queued.pop().unwrap() else {
            panic!()
        };
        assert_eq!(caller, by);
        let sent = host.dispatch_answer(by, answer);
        if cancel == 6 {
            assert!(matches!(
                sent[..],
                [
                    HostStep::Service(_, ToService::Pass { .. }),
                    HostStep::Service(_, ToService::Leave { .. })
                ]
            ));
        } else {
            assert!(sent.is_empty());
        }
    }
}

#[test]
#[wasm_bindgen_test]
fn only_a_takeover_cancels_an_answer_on_another_service() {
    for takeover in [false, true] {
        let (mut host, mut guest, _) = committed();
        let other = joining::Via(1);
        let room = host.code().unwrap().room.clone();
        let hello = FromService::Hello {
            protocol: PROTOCOL,
            stun: None,
        };
        host.service(other, hello);
        host.service(other, FromService::Opened { room: room.clone() });

        let steps = host.service(NET, pass(&guest.seal(&ask())));
        let HostStep::Asks { caller, .. } = steps[0] else {
            panic!()
        };
        host.admit(caller, Uuid::from_u128(1), name("Workshop"))
            .unwrap();
        host.stored(caller);
        host.service(NET, pass(&guest.seal(description(1).0.as_bytes())));
        let mut queued = host.answered(caller, description(0));
        let HostStep::SendAnswer(by, answer) = queued.pop().unwrap() else {
            panic!()
        };

        if takeover {
            host.service(other, FromService::Replaced { room });
        } else {
            host.service_lost(other);
        }
        let sent = host.dispatch_answer(by, answer);
        if takeover {
            assert!(sent.is_empty());
        } else {
            assert!(matches!(
                sent.first(),
                Some(HostStep::Service(NET, ToService::Pass { .. }))
            ));
        }
    }
}

#[test]
#[wasm_bindgen_test]
fn a_receipt_inquiry_cannot_connect_or_change_the_user() {
    let mut world = World::new();
    let first = world.visit(world.code(), "Alex");
    world.admit_last(1);
    let pass = world.guests[first].pass().unwrap();
    world.hang_up(first);
    world.log.clear();
    let ask = |count| {
        let keys = vec![(u64::MAX, Uuid::max()); count];
        Way::Receipts(pass.clone(), joining::Inquiry(keys))
    };
    let max = joining::MAX_RECEIPTS;
    // Even an active pass gets no approval for this kind of request.
    let i = world.visit(ask(max), "Alex");
    assert_eq!(world.guests[i].refusal(), Some(Refusal::Busy));
    world.host(|host| host.remove(Uuid::from_u128(1)));
    let i = world.visit(ask(max), "Sam");
    assert_eq!(world.guests[i].refusal(), Some(Refusal::Declined));
    for size in [0, max + 1] {
        let i = world.visit(ask(size), "Alex");
        assert_eq!(world.guests[i].refusal(), Some(Refusal::Broken));
    }
    assert!(!world.log.contains("MakeOffer") && !world.log.contains("MakeAnswer"));
}
