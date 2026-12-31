//! The exchange over the service and the request code, against somebody between the two.

mod common;

use common::sdp;
use joining::proof::{
    Certificates, Channel, FromGuest, GuestProof, HostIdentity, HostKey, HostProof, RequestCheck,
    RequestProof, Unproven, VERSION,
};
use signaling::Room;
use wasm_bindgen_test::wasm_bindgen_test;

const PASSWORD: &[u8] = b"WQ2M";

fn room(name: &str) -> Room {
    Room::try_from(name.to_owned()).unwrap()
}

/// What the host opened and the guest opened, when `change` may alter each of the four messages.
fn exchange(
    passwords: [&[u8]; 2],
    mut change: impl FnMut(usize, Vec<u8>) -> Vec<u8>,
) -> Result<(Vec<u8>, Vec<u8>), (usize, Unproven)> {
    let room = room("4K7P");
    let (guest, hello) = GuestProof::start(&room, passwords[0]);
    let hello = change(0, hello);
    let (host, answer) = HostProof::answer(&room, passwords[1], &hello).map_err(|e| (0, e))?;
    let seal = guest.finish(&change(1, answer)).map_err(|e| (1, e))?;
    let (mut guest, offer) = seal.seal(b"offer");
    let (offer, mut seal) = host.open(&change(2, offer)).map_err(|e| (2, e))?;
    let answer = guest
        .open(&change(3, seal.seal(b"answer")))
        .map_err(|e| (3, e))?;
    Ok((offer, answer))
}

/// An exchange up to where both have sealed, and the four messages.
fn sealed_exchange(name: &str) -> (Channel, FromGuest, [Vec<u8>; 3]) {
    let (guest, hello) = GuestProof::start(&room(name), PASSWORD);
    let (host, answer) = HostProof::answer(&room(name), PASSWORD, &hello).unwrap();
    let (guest, offer) = guest.finish(&answer).unwrap().seal(b"offer");
    (guest, host, [hello, answer, offer])
}

#[test]
#[wasm_bindgen_test]
fn the_same_password_opens_both_ways() {
    let opened = exchange([PASSWORD, PASSWORD], |_, message| message);
    assert_eq!(opened, Ok((b"offer".to_vec(), b"answer".to_vec())));
}

#[test]
#[wasm_bindgen_test]
fn another_password_shows_at_the_host_first() {
    let mut messages = 0;
    let opened = exchange([b"WQ2N", PASSWORD], |_, message| {
        messages += 1;
        message
    });
    assert_eq!(opened, Err((2, Unproven::Wrong)));
    assert_eq!(messages, 3, "the host sealed nothing");
}

/// Tries the exchange with every byte of message `n` changed, and with other lengths.
fn change_message(n: usize) {
    let length = std::cell::Cell::new(0);
    let with = |change: &dyn Fn(&mut Vec<u8>)| {
        exchange([PASSWORD, PASSWORD], |i, mut message| {
            if i == n {
                length.set(message.len());
                change(&mut message);
            }
            message
        })
    };
    assert!(with(&|_| ()).is_ok());
    let end = length.get();
    for at in 0..end {
        assert!(with(&|message| message[at] ^= 1).is_err(), "byte {at}");
    }
    assert!(with(&|message| message[end - 1] ^= 0x80).is_err());
    assert!(with(&|message| message.push(0)).is_err());
    assert!(with(&Vec::clear).is_err());
}

#[test]
#[wasm_bindgen_test]
fn no_changed_hello_opens() {
    change_message(0);
}

#[test]
#[wasm_bindgen_test]
fn no_changed_answer_to_it_opens() {
    change_message(1);
}

#[test]
#[wasm_bindgen_test]
fn no_changed_offer_opens() {
    change_message(2);
}

#[test]
#[wasm_bindgen_test]
fn no_changed_answer_opens() {
    change_message(3);
}

#[test]
#[wasm_bindgen_test]
fn every_shorter_message_is_refused() {
    let (_, _, messages) = sealed_exchange("4K7P");
    for length in 0..messages[0].len() {
        let answer = HostProof::answer(&room("4K7P"), PASSWORD, &messages[0][..length]);
        assert!(answer.is_err());
        let (guest, _) = GuestProof::start(&room("4K7P"), PASSWORD);
        assert!(guest.finish(&messages[1][..length]).is_err());
    }
    for length in 0..messages[2].len() {
        let (_, host, messages) = sealed_exchange("4K7P");
        assert!(host.open(&messages[2][..length]).is_err());
    }
}

#[test]
#[wasm_bindgen_test]
fn messages_of_another_exchange_or_direction_do_not_open() {
    // A repeated offer.
    let (_, _, before) = sealed_exchange("4K7P");
    let (mut guest, host, messages) = sealed_exchange("4K7P");
    assert!(host.open(&before[2]).is_err());
    // The guest's own offer sent back to it.
    assert!(guest.open(&messages[2]).is_err());
    // The guest's own first message as the answer.
    let (guest, hello) = GuestProof::start(&room("4K7P"), PASSWORD);
    assert!(guest.finish(&hello).is_err());
    // An answer as the first message of a guest.
    assert!(HostProof::answer(&room("4K7P"), PASSWORD, &messages[1]).is_err());
}

#[test]
#[wasm_bindgen_test]
fn an_exchange_fits_only_its_room() {
    let (guest, hello) = GuestProof::start(&room("4K7P"), PASSWORD);
    let (host, answer) = HostProof::answer(&room("4K7Q"), PASSWORD, &hello).unwrap();
    let (_, offer) = guest.finish(&answer).unwrap().seal(b"offer");
    assert_eq!(host.open(&offer).unwrap_err(), Unproven::Wrong);
}

#[test]
#[wasm_bindgen_test]
fn another_version_is_told_apart() {
    let (_, mut hello) = GuestProof::start(&room("4K7P"), PASSWORD);
    for (version, expected) in [
        (VERSION + 1, Unproven::NewerVersion),
        (VERSION - 1, Unproven::OlderVersion),
    ] {
        hello[0] = version;
        let answer = HostProof::answer(&room("4K7P"), PASSWORD, &hello);
        assert_eq!(answer.unwrap_err(), expected);
        let (guest, _) = GuestProof::start(&room("4K7P"), PASSWORD);
        assert_eq!(guest.finish(&[version]).unwrap_err(), expected);
    }
}

fn channels() -> (Channel, Channel) {
    let (guest, host, messages) = sealed_exchange("4K7P");
    (guest, host.open(&messages[2]).unwrap().1)
}

/// Both screens when somebody relays the commitment and both nonces unaltered.
fn request_codes(at_guest: &Channel, at_host: &Channel) -> [String; 2] {
    let (host, commitment) = RequestProof::start();
    let (guest, nonce) = RequestCheck::answer(commitment);
    let (at_host, reveal) = host.reveal(&nonce, at_host);
    let at_guest = guest.check(&reveal, at_guest).unwrap();
    [at_guest.text(), at_host.text()]
}

#[test]
#[wasm_bindgen_test]
fn both_screens_show_the_same_request_code() {
    let (g, h) = channels();
    let [guest, host] = request_codes(&g, &h);
    assert_eq!(guest, host);
    let signs: Vec<_> = guest.split('-').map(str::len).collect();
    assert_eq!(signs, [3, 3]);
    assert_ne!(request_codes(&g, &h)[0], guest, "a new code each time");
}

#[test]
#[wasm_bindgen_test]
fn one_in_the_middle_leads_to_other_request_codes() {
    let (at_guest, _) = channels();
    let (_, at_host) = channels();
    let [guest, host] = request_codes(&at_guest, &at_host);
    assert_ne!(guest, host);
}

#[test]
#[wasm_bindgen_test]
fn each_direction_accepts_only_the_next_message_of_its_exchange() {
    let (mut guest, mut host) = channels();
    let one = host.seal(b"same");
    let two = host.seal(b"same");
    assert_ne!(one, two);
    assert_eq!(guest.open(&one).unwrap(), b"same");
    let answer = guest.seal(b"other way");
    assert_eq!(host.open(&answer).unwrap(), b"other way");
    assert_eq!(guest.open(&one), Err(Unproven::Wrong));
    let (mut guest, mut host) = channels();
    let _lost = host.seal(b"lost");
    assert_eq!(guest.open(&host.seal(b"late")), Err(Unproven::Wrong));
    let (mut guest, _) = channels();
    assert_eq!(guest.open(&two), Err(Unproven::Wrong));
}

#[test]
#[wasm_bindgen_test]
fn a_host_can_not_choose_its_nonce_later() {
    let (_, commitment) = RequestProof::start();
    let (other, _) = RequestProof::start();
    let (guest, nonce) = RequestCheck::answer(commitment);
    let (both, _) = channels();
    let (_, reveal) = other.reveal(&nonce, &both);
    assert_eq!(guest.check(&reveal, &both).unwrap_err(), Unproven::Wrong);
}

#[test]
#[wasm_bindgen_test]
fn only_a_description_with_one_fingerprint_counts() {
    let (good, other) = (sdp(1), sdp(2));
    assert!(Certificates::of(&good, &other).is_ok());
    let line = good
        .lines()
        .find(|line| line.contains("fingerprint"))
        .unwrap();
    let bad = [
        good.replace(line, "a=other"),
        format!("{good}{line}\r\n"),
        format!("{good}a=FINGERPRINT:sha-1 00\r\n"),
        format!("{good}i=fingerprint\r\n"),
        good.replace("sha-256", "sha-1"),
        good.replace(":01:01", ":01"),
        good.replace(":01:01", ":0101"),
        good.replacen("sha-256 01", "sha-256 0g", 1),
        good.replace(line, &format!("x{line}")),
        String::new(),
    ];
    for bad in bad {
        assert!(Certificates::of(&bad, &good).is_err(), "{bad}");
        assert!(Certificates::of(&good, &bad).is_err(), "{bad}");
    }
    let small = good
        .replace(line, &line.to_lowercase())
        .replace("\r\n", "\n");
    assert_eq!(
        Certificates::of(&small, &other),
        Certificates::of(&good, &other)
    );
}

#[test]
#[wasm_bindgen_test]
fn nothing_secret_shows_in_debug_outputs() {
    let (guest, host, _) = sealed_exchange("4K7P");
    assert_eq!(format!("{guest:?} {host:?}"), "Channel FromGuest");
    let (request, commitment) = RequestProof::start();
    let (check, nonce) = RequestCheck::answer(commitment);
    assert_eq!(
        format!("{request:?} {check:?}"),
        "RequestProof RequestCheck"
    );
    let (code, _) = request.reveal(&nonce, &channels().0);
    assert_eq!(format!("{code:?}"), "RequestCode");
}

#[test]
#[wasm_bindgen_test]
fn a_host_is_known_again_by_its_key() {
    let key = HostKey::random();
    for _ in 0..2 {
        let (guest, host) = channels();
        let identity = key.prove(&host.binding());
        assert_eq!(identity.check(&guest.binding()), Ok(key.id()));
    }
    // As it is stored.
    let stored = serde_json::to_string(&key).unwrap();
    let again: HostKey = serde_json::from_str(&stored).unwrap();
    assert_eq!(again.id(), key.id());
    assert_ne!(HostKey::random().id(), key.id());
}

/// Somebody who was a guest of a host has its proof, and may host the same project.
#[test]
#[wasm_bindgen_test]
fn a_host_can_not_pass_for_another_one() {
    let (robin, mallory) = (HostKey::random(), HostKey::random());
    let (_, to_mallory) = channels();
    let (alex, from_mallory) = channels();
    let heard = robin.prove(&to_mallory.binding());
    assert!(heard.clone().check(&alex.binding()).is_err());

    // The id of one with the proof of the other, and a changed proof.
    let own = mallory.prove(&from_mallory.binding());
    let json = |identity: &HostIdentity| serde_json::to_value(identity).unwrap();
    let mut mixed = json(&own);
    mixed["id"] = json(&heard)["id"].clone();
    let mixed: HostIdentity = serde_json::from_value(mixed).unwrap();
    assert!(mixed.check(&alex.binding()).is_err());
    let mut turned = json(&own);
    turned["proof"].as_array_mut().unwrap().reverse();
    let turned: HostIdentity = serde_json::from_value(turned).unwrap();
    assert!(turned.check(&alex.binding()).is_err());
    // Keys of small order, for which one signature fits many messages.
    for id in [[0; 32], std::array::from_fn(|i| u8::from(i == 0))] {
        let mut weak = json(&own);
        weak["id"] = serde_json::to_value(joining::Secret::from(id)).unwrap();
        let weak: HostIdentity = serde_json::from_value(weak).unwrap();
        assert!(weak.check(&alex.binding()).is_err());
    }
    assert_eq!(own.check(&alex.binding()), Ok(mallory.id()));
}
