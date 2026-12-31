//! All cryptography of joining: how two devices prove that they know the same secret, seal what
//! they tell each other to connect, and give their users a request code to compare.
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
//! ToHost::seal              -- sealed confirmation -> FromGuest::open
//! Channel::open             <-- sealed commitment --  Channel::seal
//!                           -- sealed request ----->
//!                           <-- sealed reveal ------
//!                           <-- sealed approval ----
//!                           -- sealed offer ------->
//!                           <-- sealed answer ------
//! ```
//!
//! - The host counts wrong confirmations. It cannot seal anything until it has opened one from
//!   the guest. The confirmation contains no name, user id or addresses. A false host gets one
//!   password guess from it, so each typed code is tried at few hosts and never retried silently.
//! - The version, room and both roles are the identities of SPAKE2. Its fresh exchange key gives
//!   separate keys for the two directions and for binding the request code to this exchange.
//!   Each direction numbers messages from zero. The receiver expects exactly the next number.
//! - A returning guest proves its pass instead of the code. After confirmation the host asks for
//!   its identity and checks the user id and current admission. A removed guest can ask
//!   for receipts with the same proof, without exchanging connection descriptions.
//!
//! # The request code
//!
//! Before there is a connection or a certificate, both sides already share an authenticated
//! channel. The request code uses that channel's binding and two fresh 256 bit nonces. The host
//! commits to its nonce before the guest picks its own, then queues the request before revealing
//! its nonce. Each side fixes its inputs before learning the other's last input. A middleman
//! who knows the password and terminates two exchanges gets different bindings even if it
//! forwards the commitment and both nonces unchanged.
//!
//! Only the approved channel carries the offer and answer, including the fingerprints that
//! `WebRTC` checks against the actual certificates. [`Certificates::of`] requires exactly one
//! SHA-256 fingerprint on each side. The pass and project name wait for the direct channel.
//!
//! # Which host it is
//!
//! A code says nothing of whose it is, and the id of a project is known to everybody who was ever
//! in a session of it. So each host has a key pair for its project (Ed25519, `ed25519-dalek`) and
//! signs the binding of the exchange with it ([`HostKey::prove`]). The guest keeps the public key
//! beside the project and lets only the host with that key have what it kept
//! ([`HostIdentity::check`]). The binding is a fresh key of two sides who know the password, so a
//! signature proves nothing in another exchange, also to a guest of a host that is itself a guest
//! elsewhere. A host without a key, of an earlier build, counts as an unknown one.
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

use crate::code::Secret;
use blake3::derive_key;
use chacha20poly1305::aead::Aead;
use chacha20poly1305::{ChaCha20Poly1305, KeyInit, Nonce};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use signaling::{Room, CODE_SIGNS};
use spake2::{Ed25519Group, Identity, Password, Spake2};

/// The version of the exchange, the first byte of the first message of each side. It changes with
/// anything in this module that both sides have to do alike.
pub const VERSION: u8 = 2;

const TO_HOST: &str = "cadara joining 2 guest to host";
const TO_GUEST: &str = "cadara joining 2 host to guest";
const BINDING: &str = "cadara joining 2 request binding";
const COMMITMENT: &str = "cadara joining 2 request commitment";
const REQUEST_CODE: &str = "cadara joining 2 request code";
const HOST: &str = "cadara joining 2 host identity";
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

/// One direction of a single exchange. Never cloned or reset.
struct Direction {
    key: [u8; 32],
    next: u64,
}

impl Direction {
    fn nonce(&mut self) -> Nonce {
        let mut nonce = Nonce::default();
        nonce[4..].copy_from_slice(&self.next.to_be_bytes());
        self.next = self
            .next
            .checked_add(1)
            .expect("a link carries at most 16 messages");
        nonce
    }
}

/// The encrypted exchange through the service, in order in each direction.
pub struct Channel {
    send: Direction,
    receive: Direction,
    binding: [u8; 32],
}

impl Channel {
    fn new(exchange: Exchange, other: &[u8], guest: bool) -> Result<Self, Unproven> {
        let key = exchange.finish(other).map_err(|_| Unproven::Wrong)?;
        let direction = |context| Direction {
            key: derive_key(context, &key),
            next: 0,
        };
        let (send, receive) = if guest {
            (TO_HOST, TO_GUEST)
        } else {
            (TO_GUEST, TO_HOST)
        };
        Ok(Self {
            send: direction(send),
            receive: direction(receive),
            binding: derive_key(BINDING, &key),
        })
    }

    #[must_use]
    pub const fn binding(&self) -> Binding {
        Binding(self.binding)
    }

    /// Seals the next message in this direction.
    ///
    /// # Panics
    /// Panics if the message exceeds the cipher's size limit, far above the service limit.
    pub fn seal(&mut self, text: &[u8]) -> Vec<u8> {
        let cipher = ChaCha20Poly1305::new(&self.send.key.into());
        cipher
            .encrypt(&self.send.nonce(), text)
            .expect("only texts of many gigabytes are too long")
    }

    /// # Errors
    /// Returns [`Unproven::Wrong`] on a missing, repeated or altered message. End the exchange.
    pub fn open(&mut self, sealed: &[u8]) -> Result<Vec<u8>, Unproven> {
        let cipher = ChaCha20Poly1305::new(&self.receive.key.into());
        cipher
            .decrypt(&self.receive.nonce(), sealed)
            .map_err(|_| Unproven::Wrong)
    }
}

/// A guest that asked to prove itself.
pub struct GuestProof(Exchange);

/// What a guest seals its confirmation with.
pub struct ToHost(Channel);

/// A host that answered a guest and waits for its confirmation.
pub struct FromGuest(Channel);

/// What both sides of one exchange know and nobody else.
#[derive(Clone)]
pub struct Binding([u8; 32]);

hidden!(GuestProof, ToHost, FromGuest, Channel, Binding);

impl GuestProof {
    /// Starts an exchange with the host in `room`, returning the first message.
    #[must_use]
    pub fn start(room: &Room, password: &[u8]) -> (Self, Vec<u8>) {
        let [guest, host] = identities(room);
        let (exchange, message) = Spake2::start_a(&Password::new(password), &guest, &host);
        (Self(exchange), with_version(&message))
    }

    /// Takes the host's answer to the first message. Whether the host knows the password shows only
    /// with [`Channel::open`].
    ///
    /// # Errors
    /// Returns [`Unproven`] for an answer no host gives.
    pub fn finish(self, answer: &[u8]) -> Result<ToHost, Unproven> {
        Channel::new(self.0, without_version(answer)?, true).map(ToHost)
    }
}

impl ToHost {
    #[must_use]
    pub fn seal(mut self, confirmation: &[u8]) -> (Channel, Vec<u8>) {
        let sealed = self.0.seal(confirmation);
        (self.0, sealed)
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
        let channel = Channel::new(exchange, message, false)?;
        Ok((FromGuest(channel), with_version(&answer)))
    }
}

impl FromGuest {
    /// The confirmation of the guest, and only then the channel the host can reply on.
    ///
    /// # Errors
    /// Returns [`Unproven::Wrong`] when the password differs or the confirmation changed.
    /// The caller counts it.
    pub fn open(mut self, sealed: &[u8]) -> Result<(Vec<u8>, Channel), Unproven> {
        Ok((self.0.open(sealed)?, self.0))
    }
}

/// The key by which a host proves that it is the same as before. It never leaves the device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct HostKey(Secret);

/// The public half of a [`HostKey`], by which a guest knows a host again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct HostId(Secret);

/// A host's proof that it has the key of an id, in one exchange.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostIdentity {
    id: HostId,
    /// The two halves of the signature.
    proof: [Secret; 2],
}

/// What a host signs.
fn signed(binding: &Binding) -> [u8; 32] {
    derive_key(HOST, &binding.0)
}

impl HostKey {
    #[must_use]
    pub fn random() -> Self {
        Self(Secret::random())
    }

    #[must_use]
    pub fn id(&self) -> HostId {
        let key = SigningKey::from_bytes(self.0.as_bytes());
        HostId(key.verifying_key().to_bytes().into())
    }

    /// Proves to the other side of the exchange with `binding` who this is.
    #[must_use]
    pub fn prove(&self, binding: &Binding) -> HostIdentity {
        let key = SigningKey::from_bytes(self.0.as_bytes());
        let signature = key.sign(&signed(binding));
        HostIdentity {
            id: self.id(),
            proof: [*signature.r_bytes(), *signature.s_bytes()].map(Secret::from),
        }
    }
}

impl HostIdentity {
    /// Who the host is, when it proved that in the exchange with `binding`.
    ///
    /// # Errors
    /// Returns [`Unproven::Wrong`] for a proof of another key or exchange.
    pub fn check(self, binding: &Binding) -> Result<HostId, Unproven> {
        let key = VerifyingKey::from_bytes(self.id.0.as_bytes()).map_err(|_| Unproven::Wrong)?;
        let [r, s] = self.proof.each_ref().map(Secret::as_bytes);
        key.verify_strict(&signed(binding), &Signature::from_components(*r, *s))
            .map_err(|_| Unproven::Wrong)?;
        Ok(self.id)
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
    pub(crate) fn valid_offer(offer: &str) -> bool {
        fingerprint(offer).is_some()
    }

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
    fn new(channel: &Channel, guest: &[u8; 32], host: &[u8; 32]) -> Self {
        // All three have a fixed length, so no two inputs give the same bytes.
        let input = [channel.binding, *guest, *host].concat();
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
    pub fn reveal(self, guest: &[u8; 32], channel: &Channel) -> (RequestCode, [u8; 32]) {
        (RequestCode::new(channel, guest, &self.0), self.0)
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
    pub fn check(self, host: &[u8; 32], channel: &Channel) -> Result<RequestCode, Unproven> {
        if derive_key(COMMITMENT, host) == self.commitment {
            Ok(RequestCode::new(channel, &self.nonce, host))
        } else {
            Err(Unproven::Wrong)
        }
    }
}
