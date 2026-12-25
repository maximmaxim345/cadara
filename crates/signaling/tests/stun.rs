//! The answer to a STUN Binding request.

use signaling::stun::answer;
use std::net::SocketAddr;
use wasm_bindgen_test::wasm_bindgen_test;

/// The transaction id of the examples in RFC 5769 section 2.
const ID: [u8; 12] = [
    0xb7, 0xe7, 0xa7, 0x01, 0xbc, 0x34, 0xd6, 0x86, 0xfa, 0x87, 0xdf, 0xae,
];

fn request(attributes: &[u8]) -> Vec<u8> {
    let mut packet = vec![
        0,
        1,
        0,
        u8::try_from(attributes.len()).unwrap(),
        0x21,
        0x12,
        0xa4,
        0x42,
    ];
    packet.extend(ID);
    packet.extend(attributes);
    packet
}

#[test]
#[wasm_bindgen_test]
fn it_tells_the_address_as_the_rfc_shows_it() {
    // The mapped addresses of RFC 5769 sections 2.2 and 2.3, without their other attributes.
    let from: SocketAddr = "192.0.2.1:32853".parse().unwrap();
    let mut expected = vec![1, 1, 0, 12, 0x21, 0x12, 0xa4, 0x42];
    expected.extend(ID);
    expected.extend([0, 0x20, 0, 8, 0, 1, 0xa1, 0x47, 0xe1, 0x12, 0xa6, 0x43]);
    assert_eq!(answer(&request(&[]), from).unwrap(), expected);
    let mapped: SocketAddr = "[::ffff:192.0.2.1]:32853".parse().unwrap();
    assert_eq!(answer(&request(&[]), mapped).unwrap(), expected);

    let from: SocketAddr = "[2001:db8:1234:5678:11:2233:4455:6677]:32853"
        .parse()
        .unwrap();
    let mut expected = vec![1, 1, 0, 24, 0x21, 0x12, 0xa4, 0x42];
    expected.extend(ID);
    expected.extend([0, 0x20, 0, 20, 0, 2, 0xa1, 0x47]);
    expected.extend([0x01, 0x13, 0xa9, 0xfa, 0xa5, 0xd3, 0xf1, 0x79]);
    expected.extend([0xbc, 0x25, 0xf4, 0xb5, 0xbe, 0xd2, 0xb9, 0xd9]);
    assert_eq!(answer(&request(&[0; 8]), from).unwrap(), expected);
}

#[test]
#[wasm_bindgen_test]
fn it_answers_nothing_else() {
    let from: SocketAddr = "192.0.2.1:32853".parse().unwrap();
    let good = request(&[0; 4]);
    for length in 0..good.len() {
        assert_eq!(answer(&good[..length], from), None, "{length} bytes");
    }
    // The type, the cookie, and an answer, which would let two services talk forever.
    for (at, byte) in [(0, 0x40), (1, 3), (4, 0x20), (0, 1)] {
        let mut wrong = good.clone();
        wrong[at] = byte;
        assert_eq!(answer(&wrong, from), None);
    }
    assert_eq!(answer(&answer(&good, from).unwrap(), from), None);
}
