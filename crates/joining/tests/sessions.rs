//! What a host and its guests go through, from the code to the end of the session.

mod common;

use common::{description, name, person, wrong_ending, World, NET};
use joining::{
    Guest, GuestStep, Host, HostState, HostStep, NotAdmitted, Refusal, Via, Way, MOST_WRONG,
};
use signaling::{FromService, ToService, PROTOCOL};
use uuid::Uuid;
use wasm_bindgen_test::wasm_bindgen_test;

const ALEX: Uuid = Uuid::from_u128(1);

/// A session with Alex admitted, and with what Alex comes back.
fn with_alex() -> (World, Way) {
    let mut world = World::new();
    let i = world.visit(world.code(), "Alex");
    world.admit_last(1);
    let way = world.guests[i].way_back();
    (world, way)
}

#[test]
#[wasm_bindgen_test]
fn a_guest_asks_and_is_admitted() {
    let mut world = World::new();
    let i = world.visit(world.code(), "Alex");
    let request = world.guests[i].request().expect("it waits");
    let requests = world.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!((&requests[0].1, requests[0].2.as_str()), (&request, "Alex"));
    let [GuestStep::ShowRequest { host, .. }] = &world.guests[i].steps[..] else {
        panic!("{:?}", world.guests[i].steps);
    };
    assert_eq!(host.as_str(), "Robin");
    assert!(!world.log.contains("MakeOffer") && !world.log.contains("MakeAnswer"));
    assert!(!world.log.contains("Control"));
    assert!(world.guests[i].caller.is_none());
    world.wait(45);
    world.admit_last(1);
    assert!(world.log.contains("MakeOffer") && world.log.contains("MakeAnswer"));
    let steps = &world.guests[i].steps;
    assert!(
        matches!(steps[..], [_, GuestStep::Admitted { .. }]),
        "{steps:?}"
    );
    // The guest's connection to the service is no longer in use.
    let used = world.guests[i].guest.service(FromService::Hello {
        protocol: 9,
        stun: None,
    });
    assert_eq!(used, []);
    assert_eq!(world.guests[i].guest.service_lost(), []);
}

#[test]
#[wasm_bindgen_test]
fn several_guests_ask_with_one_code() {
    let mut world = World::new();
    let alex = world.visit(world.code(), "Alex");
    let sam = world.visit(world.code(), "Alex");
    let requests = world.requests();
    assert_eq!(requests.len(), 2);
    assert_ne!(requests[0].1, requests[1].1);
    world.host(|host| host.decline(requests[0].0));
    assert_eq!(world.guests[alex].refusal(), Some(Refusal::Declined));
    assert_eq!(
        world.host.admit(requests[0].0, ALEX, name("Workshop")),
        Err(NotAdmitted::Gone)
    );
    world.admit_last(1);
    assert_eq!(world.guests[sam].refusal(), None);
    // A second guest is never the same participant.
    world.visit(world.code(), "Kim");
    let kim = world.requests()[2].0;
    assert_eq!(
        world.host.admit(kim, ALEX, name("Workshop")),
        Err(NotAdmitted::Known)
    );
    assert!(world
        .host
        .admit(kim, Uuid::from_u128(2), name("Workshop"))
        .is_ok());
}

#[test]
#[wasm_bindgen_test]
fn a_guest_that_leaves_takes_its_request_along() {
    let mut world = World::new();
    let i = world.visit(world.code(), "Alex");
    let caller = world.requests()[0].0;
    world.hang_up(i);
    assert_eq!(world.steps.last(), Some(&HostStep::Withdrawn(caller)));
    assert_eq!(
        world.host.admit(caller, ALEX, name("Workshop")),
        Err(NotAdmitted::Gone)
    );
    assert_eq!(world.host.decline(caller), []);
}

#[test]
#[wasm_bindgen_test]
fn an_admitted_guest_comes_back_without_asking() {
    let (mut world, way) = with_alex();
    let id = world.guests[0].host_id().unwrap();
    world.hang_up(0);
    let mut alex = person("Alex");
    alex.name = name("Alexandra");
    for restart in [false, true] {
        if restart {
            world.restart_host();
        }
        let i = world.visit_as(way.clone(), alex.clone());
        let (host, id) = (name("Robin"), Some(id.clone()));
        // The name they were let in under, not the one of today.
        let name = Some(name("Alex"));
        let welcome = GuestStep::Welcome { host, id, name };
        assert_eq!(world.guests[i].steps, [welcome]);
        let Some(HostStep::Returned {
            participant, name, ..
        }) = world.steps.last()
        else {
            panic!("{:?}", world.steps.last());
        };
        assert_eq!((*participant, name.as_str()), (ALEX, "Alexandra"));
        world.hang_up(i);
    }
    assert_eq!(world.requests().len(), 1);
    // Its changes carry the user id the host admitted.
    world.log.clear();
    let i = world.visit(way, "Sam");
    assert_eq!(world.guests[i].refusal(), Some(Refusal::Declined));
    assert!(!world.log.contains("MakeOffer") && !world.log.contains("MakeAnswer"));
}

#[test]
#[wasm_bindgen_test]
fn a_second_connection_of_a_guest_ends_the_first() {
    let (mut world, way) = with_alex();
    let i = world.visit(way, "Alex");
    assert_eq!(world.guests[0].refusal(), Some(Refusal::Elsewhere));
    assert_eq!(world.guests[i].refusal(), None);
}

#[test]
#[wasm_bindgen_test]
fn a_replaced_code_disappears_and_changes_nothing_for_others() {
    let (mut world, way) = with_alex();
    let old = world.code();
    world.host(Host::new_code);
    assert_ne!(world.code(), old);
    assert_eq!(world.guests[0].refusal(), None);
    let i = world.visit(old.clone(), "Sam");
    assert_eq!(world.guests[i].refusal(), Some(Refusal::Absent));
    let i = world.visit(world.code(), "Sam");
    assert!(world.guests[i].request().is_some());
    let i = world.visit(way, "Alex");
    assert_eq!(world.guests[i].refusal(), None);
    world.restart_host();
    world.wait(61);
    let i = world.visit(old, "Sam");
    assert_eq!(world.guests[i].refusal(), Some(Refusal::Absent));
}

#[test]
#[wasm_bindgen_test]
fn the_end_reaches_connected_guests_and_leaves_no_rooms() {
    let (mut world, way) = with_alex();
    let code = world.code();
    let sam = world.visit(code.clone(), "Sam");
    // Kim is in the middle of the exchange.
    let kim = world.start(code.clone(), person("Kim"));
    for _ in 0..3 {
        world.step();
    }
    world.host(Host::end);
    assert!(!world.host.runs() && !world.host.is_needed());
    assert_eq!(world.host.code(), None);
    assert_eq!(world.rooms.rooms(), 0);
    assert!(world.guests[kim].refusal().is_some());
    for i in [0, sam] {
        assert_eq!(world.guests[i].refusal(), Some(Refusal::Ended));
    }
    assert!(matches!(world.steps.last(), Some(HostStep::Withdrawn(_))));
    world.restart_host();
    assert!(!world.host.runs());
    for way in [&way, &code] {
        let i = world.visit(way.clone(), "Alex");
        assert_eq!(world.guests[i].refusal(), Some(Refusal::Absent));
    }
    world.wait(31 * 24 * 3600);
    assert!(!world.host.is_needed());
    assert_eq!(world.rooms.rooms(), 0);
    let i = world.visit(way, "Alex");
    assert_eq!(world.guests[i].refusal(), Some(Refusal::Absent));
}

#[test]
#[wasm_bindgen_test]
fn ending_during_identification_preserves_a_removal() {
    for removed in [false, true] {
        let (mut world, way) = with_alex();
        world.hang_up(0);
        let reason = if removed {
            world.host(|host| host.remove(ALEX));
            Refusal::Removed
        } else {
            Refusal::Ended
        };
        world.log.clear();
        let i = world.start(way.clone(), person("Alex"));
        // The guest answered Identify, but the host has not seen the answer yet.
        while !world.log.contains("Identify") {
            assert!(world.step());
        }
        world.host(Host::end);
        assert_eq!(world.guests[i].refusal(), Some(reason));
        world.restart_host();
        let i = world.visit(way, "Alex");
        assert_eq!(world.guests[i].refusal(), Some(Refusal::Absent));
        assert!(!world.log.contains("MakeOffer") && !world.log.contains("MakeAnswer"));
    }
}

#[test]
#[wasm_bindgen_test]
fn a_session_can_run_again_with_a_new_code() {
    let (mut world, way) = with_alex();
    world.host(Host::end);
    world.host(Host::new_code);
    assert!(world.host.runs());
    let i = world.visit(world.code(), "Sam");
    assert!(world.guests[i].request().is_some());
    let i = world.visit(way, "Alex");
    assert_eq!(world.guests[i].refusal(), Some(Refusal::Absent));
}

#[test]
#[wasm_bindgen_test]
fn a_removed_guest_learns_it_until_it_is_forgotten() {
    let (mut world, way) = with_alex();
    world.host(|host| host.remove(ALEX));
    assert_eq!(world.guests[0].refusal(), Some(Refusal::Removed));
    for restart in [false, true] {
        if restart {
            world.restart_host();
        }
        world.log.clear();
        let i = world.visit(way.clone(), "Alex");
        assert_eq!(world.guests[i].refusal(), Some(Refusal::Removed));
        assert!(!world.host.lets_back(ALEX));
        assert!(!world.log.contains("MakeOffer") && !world.log.contains("MakeAnswer"));
    }
    world.host(|host| host.forget(ALEX));
    let i = world.visit(way, "Alex");
    assert_eq!(world.guests[i].refusal(), Some(Refusal::Absent));
    // The place is free again.
    world.visit(world.code(), "Alex");
    world.admit_last(1);
}

#[test]
#[wasm_bindgen_test]
fn a_guest_without_its_host_hears_so() {
    let (mut world, way) = with_alex();
    let code = world.code();
    world.go_offline();
    assert_eq!(world.guests[0].refusal(), None, "it stays connected");
    for way in [&way, &code] {
        let i = world.visit(way.clone(), "Alex");
        assert_eq!(world.guests[i].refusal(), Some(Refusal::Absent));
    }
    world.go_online();
    let i = world.visit(way, "Alex");
    assert_eq!(world.guests[i].refusal(), None);
}

#[test]
#[wasm_bindgen_test]
fn a_code_closes_after_twenty_wrong_endings() {
    let (mut world, way) = with_alex();
    let (code, wrong) = (world.code(), Way::Code(wrong_ending(&world.host)));
    for n in 1..=MOST_WRONG {
        // The count is kept over a restart.
        if n == 10 {
            world.restart_host();
        }
        assert!(world.host.code().is_some());
        world.now += 60;
        let i = world.visit(wrong.clone(), "Mallory");
        assert_eq!(world.guests[i].refusal(), Some(Refusal::Wrong));
    }
    assert_eq!(world.requests().len(), 1, "only the one of Alex");
    assert_eq!(world.steps.last(), Some(&HostStep::CodeClosed));
    assert!(world.host.runs() && world.host.code().is_none());
    let i = world.visit(code, "Sam");
    assert_eq!(world.guests[i].refusal(), Some(Refusal::Absent));
    let i = world.visit(way, "Alex");
    assert_eq!(world.guests[i].refusal(), None);
    world.host(Host::new_code);
    let i = world.visit(world.code(), "Sam");
    assert!(world.guests[i].request().is_some());
}

#[test]
#[wasm_bindgen_test]
fn a_ninth_request_has_to_wait() {
    let mut world = World::new();
    for _ in 0..8 {
        let i = world.visit(world.code(), "Alex");
        assert!(world.guests[i].request().is_some());
    }
    let i = world.visit(world.code(), "Sam");
    assert_eq!(world.guests[i].refusal(), Some(Refusal::Busy));
    world.hang_up(0);
    let i = world.visit(world.code(), "Sam");
    assert!(world.guests[i].request().is_some());
}

#[test]
#[wasm_bindgen_test]
fn somebody_else_with_the_first_half_changes_the_code() {
    let mut world = World::new();
    world.go_offline();
    let old = world.code();
    // The service forgot the host, and another one has the room now.
    world.rooms = signaling::Rooms::new(signaling::Limits::default());
    let Way::Code(taken) = &old else {
        unreachable!()
    };
    let other = world.rooms.connect([10, 9, 9, 9].into(), 0).unwrap();
    let claim = format!("{:032x}", 5);
    let open = format!(
        r#"{{"open":{{"room":"{}","claim":"{claim}"}}}}"#,
        taken.room.as_str()
    );
    world.rooms.receive(other, &open, world.now * 1000);
    world.go_online();
    assert_eq!(world.steps, [HostStep::CodeChanged]);
    assert_ne!(world.code(), old);
    assert_eq!(world.stored, *world.host.state());
    let i = world.visit(world.code(), "Alex");
    assert!(world.guests[i].request().is_some());
}

#[test]
#[wasm_bindgen_test]
fn a_service_can_not_change_the_code_forever() {
    let mut host = Host::new(name("Robin"), 0);
    let hello = || FromService::Hello {
        protocol: PROTOCOL,
        stun: None,
    };
    host.service(NET, hello());
    let mut changes = 0;
    for now in 0..200 {
        host.tick(now * 30);
        assert_eq!(host.service(NET, hello()), [], "it said so already");
        let room = host.code().unwrap().room.clone();
        changes += usize::from(!host.service(NET, FromService::Taken { room }).is_empty());
    }
    assert_eq!(changes, 5);
}

#[test]
#[wasm_bindgen_test]
fn a_new_code_opens_where_the_service_gives_no_more_rooms() {
    let mut world = World::new();
    let i = world.visit(world.code(), "Alex");
    world.admit_last(1);
    world.hang_up(i);
    // As after many guests: the same one again and again, each with a room of its own.
    let mut json = serde_json::to_value(world.host.state()).unwrap();
    let known = json["known"].as_array_mut().unwrap();
    for n in 2..120_u128 {
        let mut other = known[0].clone();
        other["participant"] = Uuid::from_u128(n).to_string().into();
        other["pass"]["room"] = format!("{n:032x}").into();
        known.push(other);
    }
    let state = serde_json::from_value(json).unwrap();
    let mut world = World::of(Host::with(state, name("Robin"), world.now));
    assert_eq!(world.rooms.rooms(), 100);
    world.host(Host::new_code);
    assert_eq!(world.rooms.rooms(), 100);
    let i = world.visit(world.code(), "Sam");
    assert!(world.guests[i].request().is_some());
}

#[test]
#[wasm_bindgen_test]
fn a_room_given_up_while_it_opens_is_closed() {
    let mut host = Host::new(name("Robin"), 0);
    let room = host.code().unwrap().room.clone();
    let steps = host.service(NET, FromService::Opened { room });
    assert_eq!(steps, []);
    let room = joining::Pass::random().room;
    let steps = host.service(NET, FromService::Opened { room });
    assert!(matches!(steps[..], [HostStep::Service(..)]), "{steps:?}");
}

#[test]
#[wasm_bindgen_test]
fn a_second_window_of_the_host_takes_over_for_good() {
    let (mut world, _) = with_alex();
    let mut second = World::of(Host::with(world.stored.clone(), name("Robin"), world.now));
    let room = world.host.code().unwrap().room.clone();
    let replaced = FromService::Replaced { room };
    let steps = world.host.service(NET, replaced.clone());
    assert_eq!(steps, [HostStep::Elsewhere]);
    assert_eq!(world.host.service(NET, replaced), []);
    // It doesn't ask for the rooms again.
    world.now += 1000;
    assert_eq!(world.host.tick(world.now), []);
    let i = second.visit(second.code(), "Sam");
    assert!(second.guests[i].request().is_some());
}

#[test]
#[wasm_bindgen_test]
fn rooms_the_service_refused_are_asked_for_again() {
    let mut host = Host::new(name("Robin"), 0);
    let hello = FromService::Hello {
        protocol: PROTOCOL,
        stun: None,
    };
    let open = host.service(NET, hello);
    assert!(matches!(open[..], [HostStep::Service(..)]));
    let room = host.code().unwrap().room.clone();
    host.service(NET, FromService::Busy { room: room.clone() });
    assert_eq!(host.tick(59), []);
    assert_eq!(host.tick(60), open);
    host.service(NET, FromService::Opened { room });
    assert_eq!(host.tick(200), []);
}

#[test]
#[wasm_bindgen_test]
fn a_silent_guest_does_not_keep_its_place() {
    let mut world = World::new();
    // Each goes one message further than the one before.
    for messages in 0..14 {
        let i = world.start(world.code(), person("Alex"));
        for _ in 0..messages {
            world.step();
        }
        let asked = world.requests().len();
        world.now += 121;
        let steps = world.host.tick(world.now);
        assert!(steps.len() <= 2, "{steps:?}");
        world.host(|_| steps);
        world.hang_up(i);
        assert!(world.requests().len() <= asked + 1);
    }
    for _ in 0..8 {
        let i = world.visit(world.code(), "Alex");
        assert!(world.guests[i].request().is_some());
    }
}

#[test]
#[wasm_bindgen_test]
fn an_older_or_newer_app_is_told_apart() {
    for (protocol, why) in [
        (PROTOCOL + 1, Refusal::Update),
        (PROTOCOL - 1, Refusal::OtherIsOlder),
    ] {
        let code = joining::Code::random();
        let mut guest = Guest::new(Way::Code(code), person("Alex"));
        let steps = guest.service(FromService::Hello {
            protocol,
            stun: None,
        });
        assert_eq!(steps, [GuestStep::Refused(why)]);
    }
    // A guest of the next version hears which one the host has.
    for (theirs, why) in [(3, Refusal::Update), (1, Refusal::OtherIsOlder)] {
        let mut world = World::new();
        world.meddler = Some(Box::new(move |n, data| {
            // The guest's message has another version, and the answer is the bare version.
            let set = |bytes: &mut Vec<u8>| match n {
                0 => bytes[0] = theirs,
                _ => {
                    assert_eq!(*bytes, [joining::proof::VERSION]);
                    bytes[0] = theirs;
                }
            };
            vec![common::changed(data, set)]
        }));
        let i = world.visit(world.code(), "Alex");
        assert_eq!(world.guests[i].refusal(), Some(why));
        assert_eq!(world.stored, *world.host.state(), "not a wrong ending");
    }
}

#[test]
#[wasm_bindgen_test]
fn a_connection_that_never_opens_ends_quietly() {
    let mut world = World::new();
    let i = world.start(world.code(), person("Alex"));
    world.run();
    let caller = world.requests()[0].0;
    let steps = world.host.admit(caller, ALEX, name("Workshop")).unwrap();
    world.host_does(steps);
    while world.guests[i].caller.is_none() {
        assert!(world.step());
    }
    let caller = world.guests[i].caller.unwrap();
    assert_eq!(world.host.disconnected(caller), []);
    assert_eq!(world.host.answered(caller, description(0)), []);
    assert_eq!(world.host.control(caller, b"{}"), []);
    let steps = world.guests[i].guest.disconnected();
    assert_eq!(steps, [GuestStep::Refused(Refusal::Broken)]);
    assert_eq!(world.guests[i].guest.disconnected(), []);
}

#[test]
#[wasm_bindgen_test]
fn a_pass_leads_to_another_room_at_each_host_nearby() {
    let (mut world, way) = with_alex();
    let Way::Pass(pass) = &way else {
        panic!("no pass");
    };
    let hello = || FromService::Hello {
        protocol: PROTOCOL,
        stun: None,
    };
    let asked = |mut guest: Guest| match &guest.service(hello())[..] {
        [GuestStep::Service(ToService::Join { room })] => room.clone(),
        steps => panic!("{steps:?}"),
    };
    let me = person("Alex");
    let nearby = |place| asked(Guest::nearby(place, way.clone(), me.clone()));
    let rooms = [
        nearby("here"),
        nearby("there"),
        asked(Guest::new(way.clone(), me.clone())),
    ];
    assert_eq!(rooms[2], pass.room);
    assert!(rooms[0] != rooms[1] && rooms[0] != rooms[2] && rooms[1] != rooms[2]);

    // The host waits there under the name it is announced as, and at a service as always.
    let mut opened = |via, place: Option<&str>| {
        world.host.set_place(via, place.map(str::to_owned));
        let steps = world.host.service(via, hello());
        let open = |step| match step {
            HostStep::Service(at, ToService::Open { room, .. }) if at == via => Some(room),
            _ => None,
        };
        steps.into_iter().filter_map(open).collect::<Vec<_>>()
    };
    let (near, far) = (opened(Via(1), Some("here")), opened(Via(2), None));
    assert!(near.contains(&rooms[0]) && !near.contains(&rooms[2]));
    assert!(far.contains(&rooms[2]) && !far.contains(&rooms[0]));
    // A code has the same room everywhere.
    let room = world.host.code().unwrap().room.clone();
    assert_eq!(asked(Guest::nearby("here", world.code(), me)), room);
}

#[test]
#[wasm_bindgen_test]
fn claims_last_for_one_invitation_or_one_session() {
    let (mut world, way) = with_alex();
    let hello = FromService::Hello {
        protocol: PROTOCOL,
        stun: None,
    };
    let claims = |host: &mut Host| {
        let open = host.service(Via(2), hello.clone());
        host.service_lost(Via(2));
        open.into_iter()
            .filter_map(|step| match step {
                HostStep::Service(Via(2), ToService::Open { claim, .. }) => Some(claim),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let first = claims(&mut world.host);
    assert_eq!(first.len(), 2);
    assert_ne!(first[0], first[1]);
    world.restart_host();
    assert_eq!(claims(&mut world.host), first);
    world.host(Host::new_code);
    let next = claims(&mut world.host);
    assert_ne!(first[0], next[0]);
    assert_eq!(first[1], next[1]);
    world.restart_host();
    assert_eq!(claims(&mut world.host), next);
    let back = world.visit(way, "Alex");
    assert_eq!(world.guests[back].refusal(), None);
    world.host(Host::end);
    assert!(world.host.service(NET, hello.clone()).is_empty());
    assert!(world.host.tick(world.now + 3600).is_empty());
    world.host(Host::new_code);
    world.visit(world.code(), "Sam");
    world.admit_last(2);
    for claim in claims(&mut world.host) {
        assert!(!first.contains(&claim) && !next.contains(&claim));
    }
}

#[test]
#[wasm_bindgen_test]
fn a_pending_request_expires_without_a_connection() {
    let mut world = World::new();
    let i = world.visit(world.code(), "Alex");
    let caller = world.requests()[0].0;
    world.wait(120);
    assert_eq!(world.steps.last(), Some(&HostStep::Withdrawn(caller)));
    assert_eq!(
        world.host.admit(caller, ALEX, name("Workshop")),
        Err(NotAdmitted::Gone)
    );
    assert_eq!(world.guests[i].refusal(), Some(Refusal::Broken));
    assert!(!world.log.contains("MakeOffer"));
}

#[test]
#[wasm_bindgen_test]
fn legacy_retired_rooms_are_discarded_before_the_first_hello() {
    let (world, way) = with_alex();
    let mut json = serde_json::to_value(world.host.state()).unwrap();
    json.as_object_mut().unwrap().remove("invite_claim");
    json["old"] = serde_json::json!([{"code": joining::Code::random(), "until": u64::MAX}]);
    for until in [1, u64::MAX] {
        let mut retired = json["known"][0].clone();
        retired["participant"] = Uuid::new_v4().to_string().into();
        retired["pass"] = serde_json::to_value(joining::Pass::random()).unwrap();
        retired["ended"] = until.into();
        json["known"].as_array_mut().unwrap().push(retired);
    }
    for running in [true, false] {
        json["running"] = running.into();
        let state = serde_json::from_value(json.clone()).unwrap();
        let mut restored = World::of(Host::with(state, name("Robin"), world.now));
        assert_eq!(restored.rooms.rooms(), if running { 2 } else { 0 });
        let saved = serde_json::to_value(restored.host.state()).unwrap();
        assert_eq!(saved["old"], serde_json::json!([]));
        assert_eq!(
            saved["known"].as_array().unwrap().len(),
            usize::from(running)
        );
        let alex = restored.visit(way.clone(), "Alex");
        assert_eq!(
            restored.guests[alex].refusal(),
            (!running).then_some(Refusal::Absent)
        );
    }
}

#[test]
#[wasm_bindgen_test]
fn losing_the_service_withdraws_only_pending_requests() {
    let (mut world, _) = with_alex();
    let i = world.visit(world.code(), "Sam");
    let caller = world.requests()[1].0;
    world.go_offline();
    assert_eq!(world.steps.last(), Some(&HostStep::Withdrawn(caller)));
    assert_eq!(world.guests[0].refusal(), None);
    assert_eq!(world.guests[i].refusal(), Some(Refusal::Broken));
    assert_eq!(
        world
            .host
            .admit(caller, Uuid::from_u128(2), name("Workshop")),
        Err(NotAdmitted::Gone)
    );
}

#[test]
#[wasm_bindgen_test]
fn a_replaced_pass_only_learns_of_removal_even_for_an_inquiry() {
    let (mut world, way) = with_alex();
    world.host(|host| host.retire(ALEX));
    assert_eq!(world.guests[0].refusal(), Some(Refusal::Removed));
    world.restart_host();
    let Way::Pass(pass) = way.clone() else {
        panic!("Alex has a pass");
    };
    let inquiry = joining::Inquiry(vec![(1, ALEX)]);
    for visit in [way.clone(), Way::Receipts(pass, inquiry)] {
        world.log.clear();
        let i = world.visit(visit, "Alex");
        assert_eq!(world.guests[i].refusal(), Some(Refusal::Removed));
        assert!(!world.host.lets_back(ALEX));
        assert!(!world.log.contains("MakeOffer") && !world.log.contains("MakeAnswer"));
        assert!(!world.log.contains("Identify"));
    }
    world.wait(30 * 24 * 3600);
    let i = world.visit(way, "Alex");
    assert_eq!(world.guests[i].refusal(), Some(Refusal::Absent));
}

#[test]
#[wasm_bindgen_test]
fn a_host_keeps_its_key_from_one_session_to_the_next() {
    let (mut world, _) = with_alex();
    let id = world.guests[0].host_id().unwrap();
    world.host(Host::end);
    // What it stored outlasts the end, and the user starts the next session.
    let key = world.stored.key().unwrap().clone();
    let mut world = World::of(Host::known_by(key, name("Robin"), world.now));
    let i = world.visit(world.code(), "Alex");
    world.admit_last(7);
    assert_eq!(world.guests[i].host_id(), Some(id.clone()));

    // Somebody else with the same name is another one.
    let mut other = World::new();
    let i = other.visit(other.code(), "Alex");
    other.admit_last(7);
    assert_ne!(other.guests[i].host_id(), Some(id));
}

/// A host of an earlier build keeps a state without a key, and says nothing of one.
#[test]
#[wasm_bindgen_test]
fn a_state_without_a_key_gets_one_and_an_older_host_lets_guests_in() {
    let (world, way) = with_alex();
    let mut state = serde_json::to_value(&world.stored).unwrap();
    state.as_object_mut().unwrap().remove("key").unwrap();
    let state: HostState = serde_json::from_value(state).unwrap();
    assert!(state.key().is_none());
    let mut world = World::of(Host::with(state, name("Robin"), world.now));
    let i = world.visit(way, "Alex");
    let key = world.host.state().key().unwrap();
    assert_eq!(world.guests[i].host_id(), Some(key.id()));

    let mut world = World::new();
    world.is_older = true;
    let i = world.visit(world.code(), "Alex");
    world.admit_last(1);
    assert_eq!(world.guests[i].host_id(), None);
    let way = world.guests[i].way_back();
    world.hang_up(i);
    let i = world.visit(way, "Alex");
    assert!(world.guests[i].inside().is_some());
    assert_eq!(world.guests[i].host_id(), None);
}
