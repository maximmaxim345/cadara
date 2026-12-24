//! Tells who asks which address its packets come from (STUN, RFC 8489, Binding only).
//!
//! A peer behind a router learns its public address this way, without a service of someone else.

use std::net::{IpAddr, SocketAddr};

const REQUEST: [u8; 2] = [0x00, 0x01];
const SUCCESS: [u8; 2] = [0x01, 0x01];
const COOKIE: [u8; 4] = [0x21, 0x12, 0xA4, 0x42];
const XOR_MAPPED_ADDRESS: [u8; 2] = [0x00, 0x20];
const HEADER: usize = 20;

/// The answer to `packet`, which came from `from`, or `None` when it is no Binding request. Its
/// attributes are not looked at, as a request without credentials needs none.
#[must_use]
pub fn answer(packet: &[u8], from: SocketAddr) -> Option<Vec<u8>> {
    let header = packet.get(..HEADER)?;
    let length = usize::from(u16::from_be_bytes([header[2], header[3]]));
    if header[..2] != REQUEST || header[4..8] != COOKIE || packet.len() != HEADER + length {
        return None;
    }
    // The address is hidden from routers that rewrite addresses they find in a packet.
    let mask = &header[4..HEADER];
    let hide = |bytes: &[u8]| -> Vec<u8> { bytes.iter().zip(mask).map(|(a, b)| a ^ b).collect() };
    let (family, value, address) = match from.ip().to_canonical() {
        IpAddr::V4(ip) => (1, 8, hide(&ip.octets())),
        IpAddr::V6(ip) => (2, 20, hide(&ip.octets())),
    };

    let mut out = Vec::with_capacity(HEADER + 4 + usize::from(value));
    out.extend(SUCCESS);
    out.extend([0, 4 + value]);
    out.extend(mask);
    out.extend(XOR_MAPPED_ADDRESS);
    out.extend([0, value]);
    out.extend([0, family]);
    out.extend(hide(&from.port().to_be_bytes()));
    out.extend(address);
    Some(out)
}
