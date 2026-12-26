//! All cryptography of joining: how two devices prove that they know the same secret, seal what
//! they tell each other to connect, and show their users that nobody stands between them.
//!
//! The parts come from libraries: the key exchange SPAKE2 (`spake2`), ChaCha20-Poly1305
//! (`chacha20poly1305`) and BLAKE3 (`blake3`). This module only puts them together.
//!
//! # The key exchange
//!
//! Guest and host know a password: the ending of a code, which has 20 random bits, or the 256
//! random bits a guest got to come back. Everything here passes through the signaling service,
//! which may read, change, drop, repeat and make up messages, but does not know the password.
//!
//! ```text
//! guest                                                host
//! GuestProof::start         -- version, SPAKE2 A -->   HostProof::answer
//! GuestProof::finish        <-- version, SPAKE2 B --
//! ToHost::seal              -- sealed offer -------->  FromGuest::open
//! FromHost::open            <-- sealed answer -------  ToGuest::seal
//! ```
//!
//! - SPAKE2 gives both the same 256 bit key only when both used the same password, and lets one who
//!   does not know it test one password for each exchange with a peer that does. Offline, with what
//!   passed, nothing can be tested. So 20 bits are enough as long as somebody counts the tries.
//! - **The host counts them.** It seals nothing before it opened something of the guest, so a guest
//!   learns whether its password was right only from a message the host saw fail. The type
//!   [`ToGuest`] exists only after [`FromGuest::open`] went well. An exchange that ends earlier
//!   told nothing about the password.
//! - A false host gets one try from each guest that comes to it, with the sealed offer. So a guest
//!   never comes with a code again without its user, and offers one typed code to few hosts
//!   (`MOST_HOSTS`).
//! - The room and both roles are the identities of SPAKE2, which it hashes into the key. So a
//!   message sent back to its sender, or carried into another room, fits nothing.
//! - Each direction has a key of its own, derived with BLAKE3, and each exchange has new ones, since
//!   SPAKE2 takes new random numbers each time. A key seals **one** message, so the nonce is always
//!   zero, and a message repeated, from another exchange or in the wrong direction does not open.
//!   Sealing and opening use the key up (`self` by value).
//! - ChaCha20-Poly1305 does not commit to its key: one text can be made to open under several
//!   known keys. That would let a guest test several passwords at once if it knew the keys they
//!   lead to. It does not: from one exchange it can compute the key of one password at most, which
//!   is what SPAKE2 proves.
//!
//! What is sealed are the descriptions of a `WebRTC` connection. They hold the fingerprint of each
//! side's certificate, and `WebRTC` refuses a connection with another one. So whoever is on the
//! connection knew the password. [`Certificates::of`] takes only descriptions with one fingerprint,
//! so what this module and what `WebRTC` read from them can't differ.
//!
//! # The request code
//!
//! A code may be known to more people than its host thinks. Someone who has it and sits at the
//! service can take part in both exchanges and stand between guest and host, with a connection to
//! each. So both screens show a request code that depends on the certificates each device sees:
//!
//! ```text
//! guest (on the open connection)                       host
//! RequestCheck::answer      <-- hash of nonce H -----  RequestProof::start
//!                           -- nonce G ------------->  RequestProof::reveal, shows the request
//! RequestCheck::check       <-- nonce H -------------
//! both show 30 bits of the hash of (certificate G, certificate H, nonce G, nonce H)
//! ```
//!
//! - One in the middle has another certificate than the device it stands for, so the codes come from
//!   different inputs. It could still look for certificates or nonces that lead to the same 30 bits,
//!   which is a billion tries, so the order stops it: both certificates are fixed before the first
//!   message, the host is bound to its nonce before it sees the guest's, and the guest's is random
//!   and sent before the host's shows. Whoever plays one of the two learns the last input only
//!   when it can no longer choose its own. This is the known commitment scheme of short
//!   authentication strings, as ZRTP (RFC 6189) and Matrix use it.
//! - **The host commits, not the guest,** so that each try is seen. Whoever plays the guest has sent
//!   its nonce before it can tell the code, and with that the request is on the host's screen. Whoever
//!   plays the host can tell the code after the guest's nonce, and break off when it is not the one
//!   it needs, but then the guest's user has to enter the code again. So there is one try in
//!   1,073,741,824 for each request the host sees and each time a guest's user enters the code.
//! - The nonces have 256 random bits, so the hash does not tell the nonce.
//!
//! # The room of a guest that comes back
//!
//! On a local network a guest tells its room to everybody who announces a host there. Anybody who
//! knew the room it has at the service on the internet could take it there. So on a local network
//! the room is the first 128 bits of a hash of its secret and the name the host announces,
//! which only the two can compute. It tells neither the secret nor the guest's other rooms.
//! Whoever announces the same name again sees the same room again.
//!
//! # What this does not do
//!
//! It hides neither who talks to the service, nor when or how much. It doesn't help on a device
//! someone else controls, and the code only helps people who compare it.

use blake3::derive_key;
use chacha20poly1305::aead::Aead;
use chacha20poly1305::{ChaCha20Poly1305, KeyInit, Nonce};
use signaling::{Room, CODE_SIGNS};
use spake2::{Ed25519Group, Identity, Password, Spake2};

/// The version of the exchange, the first byte of the first message of each side. It changes with
/// anything in this module that both sides have to do alike.
pub const VERSION: u8 = 1;

const TO_HOST: &str = "cadara joining 1 guest to host";
const TO_GUEST: &str = "cadara joining 1 host to guest";
const COMMITMENT: &str = "cadara joining 1 request commitment";
const REQUEST_CODE: &str = "cadara joining 1 request code";
const ROOM: &str = "cadara joining 1 room on a local network";

/// Why an exchange ended. Tells nothing of what was received.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Unproven {
    /// The other side does not know the password, or something was changed on the way.
    #[error("The other side did not prove itself.")]
    Wrong,
    #[error("The other side uses an older version.")]
    OlderVersion,
    #[error("The other side uses a newer version.")]
    NewerVersion,
}

type Exchange = Spake2<Ed25519Group>;

fn identities(room: &Room) -> [Identity; 2] {
    ["guest", "host"].map(|role| {
        let name = format!("cadara joining {VERSION} {role} {}", room.as_str());
        Identity::new(name.as_bytes())
    })
}

fn with_version(message: &[u8]) -> Vec<u8> {
    [&[VERSION], message].concat()
}

const fn without_version(message: &[u8]) -> Result<&[u8], Unproven> {
    match message {
        [VERSION, rest @ ..] => Ok(rest),
        [version, ..] if *version < VERSION => Err(Unproven::OlderVersion),
        [_, ..] => Err(Unproven::NewerVersion),
        [] => Err(Unproven::Wrong),
    }
}

/// The room of the guest with `secret` at the host that is announced as `place`.
pub(crate) fn room_at(secret: &[u8; 32], place: &str) -> Room {
    let hash = derive_key(ROOM, &[secret, place.as_bytes()].concat());
    crate::hex(&hash[..16])
}

/// The one key of one direction of one exchange.
struct OneKey([u8; 32]);

impl OneKey {
    fn seal(self, text: &[u8]) -> Vec<u8> {
        let sealed = ChaCha20Poly1305::new(&self.0.into()).encrypt(&Nonce::default(), text);
        sealed.expect("only texts of many gigabytes are too long")
    }

    fn open(self, sealed: &[u8]) -> Result<Vec<u8>, Unproven> {
        let text = ChaCha20Poly1305::new(&self.0.into()).decrypt(&Nonce::default(), sealed);
        text.map_err(|_| Unproven::Wrong)
    }
}

/// Both keys of `exchange`, the guest's first.
fn both_keys(exchange: Exchange, other: &[u8]) -> Result<(OneKey, OneKey), Unproven> {
    let key = exchange.finish(other).map_err(|_| Unproven::Wrong)?;
    Ok((
        OneKey(derive_key(TO_HOST, &key)),
        OneKey(derive_key(TO_GUEST, &key)),
    ))
}

/// A guest that asked to prove itself.
pub struct GuestProof(Exchange);

/// What a guest seals its offer with.
pub struct ToHost(OneKey, OneKey);

/// What a guest opens the host's answer with.
pub struct FromHost(OneKey);

/// A host that answered a guest and waits for its offer.
pub struct FromGuest(OneKey, OneKey);

/// What a host seals its answer with, for a guest that proved itself.
pub struct ToGuest(OneKey);

hidden!(GuestProof, ToHost, FromHost, FromGuest, ToGuest);

impl GuestProof {
    /// Starts an exchange with the host in `room`, returning the first message.
    #[must_use]
    pub fn start(room: &Room, password: &[u8]) -> (Self, Vec<u8>) {
        let [guest, host] = identities(room);
        let (exchange, message) = Spake2::start_a(&Password::new(password), &guest, &host);
        (Self(exchange), with_version(&message))
    }

    /// Takes the host's answer to the first message. Whether the host knows the password shows only
    /// with [`FromHost::open`].
    ///
    /// # Errors
    /// Returns [`Unproven`] for an answer no host gives.
    pub fn finish(self, answer: &[u8]) -> Result<ToHost, Unproven> {
        let (to_host, to_guest) = both_keys(self.0, without_version(answer)?)?;
        Ok(ToHost(to_host, to_guest))
    }
}

impl ToHost {
    #[must_use]
    pub fn seal(self, offer: &[u8]) -> (FromHost, Vec<u8>) {
        (FromHost(self.1), self.0.seal(offer))
    }
}

impl FromHost {
    /// # Errors
    /// Returns [`Unproven::Wrong`] when the host does not know the password or the answer changed.
    pub fn open(self, sealed: &[u8]) -> Result<Vec<u8>, Unproven> {
        self.0.open(sealed)
    }
}

/// The host's side of an exchange.
#[derive(Clone, Copy, Debug)]
pub struct HostProof;

impl HostProof {
    /// Answers the first message of a guest in `room`. Whether the guest knows the password shows
    /// only with [`FromGuest::open`].
    ///
    /// # Errors
    /// Returns [`Unproven`] for a message no guest sends.
    pub fn answer(
        room: &Room,
        password: &[u8],
        message: &[u8],
    ) -> Result<(FromGuest, Vec<u8>), Unproven> {
        let message = without_version(message)?;
        let [guest, host] = identities(room);
        let (exchange, answer) = Spake2::start_b(&Password::new(password), &guest, &host);
        let (to_host, to_guest) = both_keys(exchange, message)?;
        Ok((FromGuest(to_host, to_guest), with_version(&answer)))
    }
}

impl FromGuest {
    /// The offer of the guest, and what to seal the answer with.
    ///
    /// # Errors
    /// Returns [`Unproven::Wrong`] when the guest does not know the password or the offer changed.
    /// The caller counts it.
    pub fn open(self, sealed: &[u8]) -> Result<(Vec<u8>, ToGuest), Unproven> {
        Ok((self.0.open(sealed)?, ToGuest(self.1)))
    }
}

impl ToGuest {
    #[must_use]
    pub fn seal(self, answer: &[u8]) -> Vec<u8> {
        self.0.seal(answer)
    }
}

/// The SHA-256 fingerprints of the certificates on both ends of a connection, as one device sees
/// them: its own and the one it accepts from the other side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Certificates {
    guest: [u8; 32],
    host: [u8; 32],
}

impl Certificates {
    /// Reads them from the descriptions of a connection.
    ///
    /// # Errors
    /// Returns [`Unproven::Wrong`] when one of the two doesn't have exactly one SHA-256 fingerprint.
    pub fn of(offer: &str, answer: &str) -> Result<Self, Unproven> {
        let guest = fingerprint(offer).ok_or(Unproven::Wrong)?;
        let host = fingerprint(answer).ok_or(Unproven::Wrong)?;
        Ok(Self { guest, host })
    }
}

/// The only fingerprint in `description`. The word may stand nowhere else in it, since another
/// reader could take a line for one that this one skips.
fn fingerprint(description: &str) -> Option<[u8; 32]> {
    let lower = description.to_ascii_lowercase();
    if lower.matches("fingerprint").count() != 1 {
        return None;
    }
    let mut lines = lower.split("\r\n").flat_map(|line| line.split('\n'));
    let hex = lines.find_map(|line| line.strip_prefix("a=fingerprint:sha-256 "))?;
    let byte = |pair: &str| data_encoding::HEXLOWER.decode(pair.as_bytes()).ok();
    let bytes: Vec<_> = hex.split(':').map(byte).collect::<Option<_>>()?;
    let ones = bytes.iter().all(|byte| byte.len() == 1);
    ones.then(|| bytes.concat().try_into().ok()).flatten()
}

/// What both screens show for one request, 6 of [`CODE_SIGNS`].
#[derive(Clone, PartialEq, Eq)]
pub struct RequestCode([u8; 6]);

impl RequestCode {
    fn new(certificates: &Certificates, guest: &[u8; 32], host: &[u8; 32]) -> Self {
        // All four have a fixed length, so no two inputs give the same bytes.
        let input = [certificates.guest, certificates.host, *guest, *host].concat();
        let hash = derive_key(REQUEST_CODE, &input);
        Self(std::array::from_fn(|i| {
            CODE_SIGNS[usize::from(hash[i] % 32)]
        }))
    }

    /// As the screens show it, two groups of three with a dash between.
    #[must_use]
    pub fn text(&self) -> String {
        let signs = |range: std::ops::Range<usize>| self.0[range].iter().map(|b| char::from(*b));
        signs(0..3).chain(['-']).chain(signs(3..6)).collect()
    }
}

/// The host's side of the request code.
pub struct RequestProof([u8; 32]);

/// The guest's side of the request code.
pub struct RequestCheck {
    commitment: [u8; 32],
    nonce: [u8; 32],
}

hidden!(RequestCode, RequestProof, RequestCheck);

impl RequestProof {
    /// Binds the host to a new nonce, returning its hash for the guest.
    #[must_use]
    pub fn start() -> (Self, [u8; 32]) {
        let nonce = crate::random();
        (Self(nonce), derive_key(COMMITMENT, &nonce))
    }

    /// The code of this request, and the host's nonce for the guest, once the guest sent its own.
    /// The caller shows the request before it sends the nonce.
    #[must_use]
    pub fn reveal(self, guest: &[u8; 32], certificates: &Certificates) -> (RequestCode, [u8; 32]) {
        (RequestCode::new(certificates, guest, &self.0), self.0)
    }
}

impl RequestCheck {
    /// Takes the hash of the host's nonce, returning the guest's own.
    #[must_use]
    pub fn answer(commitment: [u8; 32]) -> (Self, [u8; 32]) {
        let nonce = crate::random();
        (Self { commitment, nonce }, nonce)
    }

    /// The code of this request, once the host sent its nonce.
    ///
    /// # Errors
    /// Returns [`Unproven::Wrong`] for another nonce than the one the host was bound to.
    pub fn check(
        self,
        host: &[u8; 32],
        certificates: &Certificates,
    ) -> Result<RequestCode, Unproven> {
        if derive_key(COMMITMENT, host) == self.commitment {
            Ok(RequestCode::new(certificates, &self.nonce, host))
        } else {
            Err(Unproven::Wrong)
        }
    }
}
