#![allow(dead_code)]

use signaling::{Action, Claim, Conn, FromService, LinkId, Room, Rooms, Sealed, ToService};
use std::net::IpAddr;

pub const HERE: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(198, 51, 100, 7));

pub fn room(name: &str) -> Room {
    name.to_owned().try_into().expect("a room of the test")
}

/// The claim of the `n`-th host.
pub fn claim(n: u8) -> Claim {
    format!("{n:032x}").try_into().expect("128 bits in hex")
}

pub fn sealed(text: &str) -> Sealed {
    text.to_owned().try_into().expect("short enough")
}

pub fn open(name: &str, n: u8) -> ToService {
    let (room, claim) = (room(name), claim(n));
    ToService::Open { room, claim }
}

pub fn join(name: &str) -> ToService {
    ToService::Join { room: room(name) }
}

pub fn pass(link: LinkId, text: &str) -> ToService {
    let data = sealed(text);
    ToService::Pass { link, data }
}

pub trait Told {
    fn tell(&mut self, conn: Conn, message: &ToService, now: u64) -> Vec<Action>;

    /// Lets `guest` join `name` and gives the link both were told.
    fn introduce(&mut self, host: Conn, guest: Conn, name: &str, now: u64) -> LinkId;
}

impl Told for Rooms {
    fn tell(&mut self, conn: Conn, message: &ToService, now: u64) -> Vec<Action> {
        self.receive(conn, &message.to_json(), now)
    }

    fn introduce(&mut self, host: Conn, guest: Conn, name: &str, now: u64) -> LinkId {
        let out = self.tell(guest, &join(name), now);
        let [Action::Send(_, FromService::Guest { link, .. }), _] = out[..] else {
            panic!("no link in {out:?}");
        };
        let (room, other) = (room(name), room(name));
        let expected = [
            Action::Send(host, FromService::Guest { room, link }),
            Action::Send(guest, FromService::Joined { room: other, link }),
        ];
        assert_eq!(out, expected);
        link
    }
}
