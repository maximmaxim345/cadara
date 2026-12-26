//! The JSON of the messages, and what is refused before it is read.

mod common;

use common::{claim, open, pass, room, sealed};
use signaling::{
    Claim, FromService, Invalid, LinkId, Room, Sealed, ToService, Unreadable, MAX_MESSAGE,
    MAX_SEALED,
};
use wasm_bindgen_test::wasm_bindgen_test;

#[test]
#[wasm_bindgen_test]
fn the_json_stays_as_it_is() {
    // Peers of any two versions read these of each other, so a change needs a new `PROTOCOL`.
    let id = "00000000000000000000000000000001";
    let open_json = format!(r#"{{"open":{{"room":"4K7P","claim":"{id}"}}}}"#);
    for (message, json) in [
        (open("4K7P", 1), open_json.as_str()),
        (
            ToService::Close { room: room("4K7P") },
            r#"{"close":{"room":"4K7P"}}"#,
        ),
        (
            ToService::Join { room: room("4K7P") },
            r#"{"join":{"room":"4K7P"}}"#,
        ),
        (pass(LinkId(3), "x"), r#"{"pass":{"link":3,"data":"x"}}"#),
        (
            ToService::Leave { link: LinkId(3) },
            r#"{"leave":{"link":3}}"#,
        ),
    ] {
        assert_eq!(message.to_json(), json);
        assert_eq!(ToService::parse(json), Ok(message));
    }
    let (link, room, data) = (LinkId(3), || room("4K7P"), sealed("x"));
    for (message, json) in [
        (
            FromService::Hello {
                protocol: 1,
                stun: Some(3478),
            },
            r#"{"hello":{"protocol":1,"stun":3478}}"#,
        ),
        (
            FromService::Opened { room: room() },
            r#"{"opened":{"room":"4K7P"}}"#,
        ),
        (
            FromService::Taken { room: room() },
            r#"{"taken":{"room":"4K7P"}}"#,
        ),
        (
            FromService::Replaced { room: room() },
            r#"{"replaced":{"room":"4K7P"}}"#,
        ),
        (
            FromService::Guest { room: room(), link },
            r#"{"guest":{"room":"4K7P","link":3}}"#,
        ),
        (
            FromService::Joined { room: room(), link },
            r#"{"joined":{"room":"4K7P","link":3}}"#,
        ),
        (
            FromService::Absent { room: room() },
            r#"{"absent":{"room":"4K7P"}}"#,
        ),
        (
            FromService::Busy { room: room() },
            r#"{"busy":{"room":"4K7P"}}"#,
        ),
        (
            FromService::Pass { link, data },
            r#"{"pass":{"link":3,"data":"x"}}"#,
        ),
        (FromService::Gone { link }, r#"{"gone":{"link":3}}"#),
    ] {
        assert_eq!(message.to_json(), json);
        assert_eq!(FromService::parse(json), Ok(message));
    }
}

#[test]
#[wasm_bindgen_test]
fn the_largest_message_fits() {
    let most = pass(LinkId(u64::MAX), &"x".repeat(MAX_SEALED));
    assert_eq!(ToService::parse(&most.to_json()), Ok(most));
    assert_eq!(Sealed::try_from("x".repeat(MAX_SEALED + 1)), Err(Invalid));
    // Valid JSON of this version, but longer than anything a peer sends.
    let long = format!("{}{}", open("4K7P", 1).to_json(), " ".repeat(MAX_MESSAGE));
    assert_eq!(ToService::parse(&long), Err(Unreadable));
    assert_eq!(FromService::parse(&long), Err(Unreadable));
}

#[test]
#[wasm_bindgen_test]
fn a_room_is_half_of_a_code_or_128_bits() {
    for right in ["4K7P", "ZZ99", "0123456789abcdef0123456789abcdef"] {
        assert!(Room::try_from(right.to_owned()).is_ok(), "{right}");
    }
    let wrong = [
        "",
        "4K7",
        "4K7PW",
        "4k7p",
        "4K7O",
        "4K70",
        "4K7I",
        "4K71",
        "4K 7",
        "ÄÄ",
        "0123456789ABCDEF0123456789ABCDEF",
        "0123456789abcdef0123456789abcde",
    ];
    for wrong in wrong {
        assert_eq!(Room::try_from(wrong.to_owned()), Err(Invalid), "{wrong}");
    }
    assert_eq!(Claim::try_from("4K7P".to_owned()), Err(Invalid));
}

#[test]
#[wasm_bindgen_test]
fn no_debug_output_or_error_shows_a_code() {
    let secret = "0123456789abcdef0123456789abcdef";
    let claimed = Claim::try_from(secret.to_owned()).unwrap();
    let opened = ToService::Open {
        room: room("4K7P"),
        claim: claimed,
    };
    let guest = FromService::Guest {
        room: room(secret),
        link: LinkId(3),
    };
    let texts = [
        format!("{opened:?}"),
        format!("{guest:?}"),
        format!("{:?}", pass(LinkId(3), "4K7P")),
        format!("{:?} {}", Invalid, Invalid),
        ToService::parse("{\"join\":{\"room\":\"4K7PP\"}}")
            .unwrap_err()
            .to_string(),
    ];
    for text in texts {
        assert!(!text.contains("4K7P") && !text.contains(secret), "{text}");
    }
    assert!(format!("{:?}", claim(1)).starts_with("Claim("));
}
