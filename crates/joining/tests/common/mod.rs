//! What the tests share.
#![allow(dead_code)]

/// The description of a connection of the device number `device`, as Chrome writes it in short.
pub fn sdp(device: u8) -> String {
    let print = vec![format!("{device:02X}"); 32].join(":");
    format!(
        "v=0\r\no=- {device} 2 IN IP4 127.0.0.1\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n\
         a=ice-ufrag:abcd\r\na=fingerprint:sha-256 {print}\r\na=setup:actpass\r\n"
    )
}
