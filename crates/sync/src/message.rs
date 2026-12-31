//! The messages of a connection and their bytes: a byte naming the message, then deflated JSON.
//!
//! The first message and a refusal are plain JSON in one frame. Every later version reads and
//! writes these two as this one does, so any two builds can tell why they don't connect.

use crate::frame::ROOM;
use crate::keys::Keys;
use crate::unsaved::{Update, MAX_VALUE};
use crate::versions::{VersionMismatch, Versions};
use project::format::{deflate, inflate_within};
use project::{AttachmentId, Denial, Grant, LogEntry, LogKey, ModuleRegistry, SessionId};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The most bytes of JSON one message holds.
pub const MAX_JSON: usize = 32 << 20;

/// The bytes of a file one message holds, which fit in one frame also when they don't shrink.
pub const CHUNK: usize = ROOM - 1 - PIECE_HEAD - 128;

/// The most bytes of the first message and of a refusal, which are not deflated.
const MAX_HELLO: usize = 16 << 10;

/// The most bytes of the JSON of a message that has one length.
const MAX_SMALL: usize = 1 << 10;

const HELLO: u8 = 0;
const REFUSAL: u8 = 1;
const WELCOME: u8 = 2;
const SUMMARY: u8 = 3;
const ENTRIES: u8 = 4;
const STATUS: u8 = 5;
const WANT: u8 = 6;
const ENOUGH: u8 = 7;
const PIECE: u8 = 8;
const LACKS: u8 = 9;
const HAVE: u8 = 10;
pub const UNSAVED: u8 = 11;
const GRANT: u8 = 12;

/// The length of the hash, the request, the offset and the total before the bytes of a file.
const PIECE_HEAD: usize = 32 + 8 + 8 + 8;

/// How far a connection got, which tells what the other peer may send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Its versions, before it is known to be a peer of this build.
    Versions,
    /// The project it shares.
    Welcome,
    /// Nothing before this peer answered.
    Nothing,
    /// What it holds.
    Summary,
    /// Everything else.
    Exchange,
}

/// The most bytes of the JSON of a message of `kind`, or of a piece of a file.
const fn most(kind: u8) -> usize {
    match kind {
        HELLO | REFUSAL => MAX_HELLO,
        WELCOME | WANT | ENOUGH | LACKS | HAVE | GRANT => MAX_SMALL,
        PIECE => CHUNK,
        UNSAVED => MAX_VALUE + MAX_SMALL,
        _ => MAX_JSON,
    }
}

impl Step {
    /// The most bytes of a message of `kind` as sent, which must be due.
    pub const fn most(self, kind: u8) -> Result<usize, ReadError> {
        let due = match kind {
            REFUSAL => true,
            HELLO => matches!(self, Self::Versions),
            WELCOME => matches!(self, Self::Welcome),
            SUMMARY => matches!(self, Self::Summary),
            ENTRIES..=UNSAVED => matches!(self, Self::Exchange),
            GRANT => !matches!(self, Self::Versions | Self::Welcome),
            _ => return Err(ReadError::Unknown),
        };
        if !due {
            return Err(ReadError::NotDue);
        }
        // Deflate adds a few bytes to what it can't shrink.
        Ok(1 + PIECE_HEAD + most(kind) + most(kind) / 1024 + 64)
    }
}

/// Why bytes of another peer are no message. The connection ends, since what follows can't be
/// trusted to mean what it says.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("A message is cut short.")]
    Short,
    #[error("A message is longer than allowed.")]
    TooLong,
    #[error("A message is of no known kind.")]
    Unknown,
    #[error("A message came before its turn, or again.")]
    NotDue,
    #[error("A message is damaged: {0}.")]
    Inflate(#[from] std::io::Error),
    #[error("A message is not valid: {0}.")]
    Json(#[from] serde_json::Error),
}

/// The project a peer shares and the root of its fixed ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Welcome {
    pub project: uuid::Uuid,
    pub root: uuid::Uuid,
    /// The name of the peer, new when its app starts and only told to those it connects to. A
    /// file cut off goes on with the peer of the same name.
    pub peer: uuid::Uuid,
}

/// Why a peer ends the connection, as told to the other one. A later version may add reasons.
#[derive(Debug, Serialize, Deserialize)]
struct Refusal {
    reason: String,
}

const OLDER: &str = "older";
const NEWER: &str = "newer";
const DIFFERENT: &str = "different";
/// The guest made another connection.
const ELSEWHERE: &str = "elsewhere";

/// Asks for a file from `offset` on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Want {
    pub id: AttachmentId,
    /// Rises with every request of a peer. Pieces name it, so late ones of a request it gave up
    /// are not taken for those of the next.
    pub request: u64,
    pub offset: u64,
}

/// What a peer holds of the project.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Summary {
    /// The entries in its log, stored.
    pub stored: Keys,
    /// The entries it has but does not count yet: not stored, or waiting for their history.
    pub held: Keys,
    /// The entries it refused and wants no more.
    pub refused: Keys,
    /// How many files its log names.
    pub files: u64,
}

/// What changed since the summary or the last status.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Status {
    #[serde(default, skip_serializing_if = "Keys::is_empty")]
    pub stored: Keys,
    #[serde(default, skip_serializing_if = "Keys::is_empty")]
    pub held: Keys,
    #[serde(default, skip_serializing_if = "Keys::is_empty")]
    pub refused: Keys,
    /// Why a host refused those of a guest, among `refused`.
    #[serde(default, with = "pairs", skip_serializing_if = "BTreeMap::is_empty")]
    pub denied: BTreeMap<LogKey, Denial>,
    /// Entries it no longer has, since too many wait for their history: they have to come again.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub gone: BTreeSet<LogKey>,
}

/// A map as a list of pairs, since a key of JSON is a text.
mod pairs {
    use super::{BTreeMap, Denial, LogKey};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(
        denied: &BTreeMap<LogKey, Denial>,
        to: S,
    ) -> Result<S::Ok, S::Error> {
        to.collect_seq(denied)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        from: D,
    ) -> Result<BTreeMap<LogKey, Denial>, D::Error> {
        Vec::deserialize(from).map(|pairs: Vec<_>| pairs.into_iter().collect())
    }
}

impl Status {
    pub fn is_empty(&self) -> bool {
        self.stored.is_empty()
            && self.held.is_empty()
            && self.refused.is_empty()
            && self.denied.is_empty()
            && self.gone.is_empty()
    }

    /// The sessions whose entries it speaks of.
    pub fn sessions(&self) -> impl Iterator<Item = SessionId> + '_ {
        let sets = [&self.stored, &self.held, &self.refused];
        let gone = self.gone.iter().map(|key| key.session);
        sets.into_iter().flat_map(Keys::sessions).chain(gone)
    }
}

/// Bytes of a file from `offset` on.
#[derive(Debug, PartialEq, Eq)]
pub struct Piece {
    pub id: AttachmentId,
    pub request: u64,
    pub offset: u64,
    /// The length of the whole file.
    pub total: u64,
    pub bytes: Vec<u8>,
}

#[derive(Debug)]
pub enum Message {
    Versions(Versions),
    /// The versions differ as told, or another reason this build does not know.
    Refusal(Option<VersionMismatch>),
    Welcome(Welcome),
    Summary(Summary),
    Entries(Vec<LogEntry>),
    Status(Status),
    Want(Want),
    /// Takes back a [`Message::Want`].
    Enough(AttachmentId),
    Piece(Piece),
    /// Answers a [`Message::Want`] of a file this peer has not or does not send.
    Lacks(AttachmentId),
    /// This peer has a file by now it answered [`Message::Lacks`] for.
    Have(AttachmentId),
    Unsaved(Update),
    /// What the host lets the guest write from now on.
    Grant(Grant),
}

fn packed(kind: u8, body: &impl Serialize) -> Vec<u8> {
    let json = serde_json::to_vec(body).expect("a message has a JSON form");
    raw(kind, &deflate(&json))
}

fn raw(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(1 + body.len());
    out.push(kind);
    out.extend_from_slice(body);
    out
}

/// The JSON of an entry as the file holds it.
pub fn entry_json(entry: &LogEntry) -> Vec<u8> {
    serde_json::to_vec(entry).expect("a log entry serializes")
}

/// The message holding the entries whose JSON is `entries`.
pub fn entries(entries: &[Vec<u8>]) -> Vec<u8> {
    let mut json = vec![b'['];
    for (i, entry) in entries.iter().enumerate() {
        if i > 0 {
            json.push(b',');
        }
        json.extend_from_slice(entry);
    }
    json.push(b']');
    raw(ENTRIES, &deflate(&json))
}

/// The first message.
pub fn hello(versions: &Versions) -> Vec<u8> {
    let json = serde_json::to_vec(versions).expect("versions have a JSON form");
    raw(HELLO, &json)
}

/// Tells the other peer that this one ends the connection over `mismatch`, as found here.
pub fn refusal(mismatch: VersionMismatch) -> Vec<u8> {
    let reason = match mismatch {
        VersionMismatch::OursIsOlder => NEWER,
        VersionMismatch::TheirsIsOlder => OLDER,
        VersionMismatch::BothDiffer => DIFFERENT,
    };
    refusal_for(reason)
}

/// Tells the other peer that this one ends the connection, since the same guest made another.
pub fn elsewhere() -> Vec<u8> {
    refusal_for(ELSEWHERE)
}

fn refusal_for(reason: &str) -> Vec<u8> {
    let reason = reason.to_owned();
    let json = serde_json::to_vec(&Refusal { reason }).expect("a refusal has a JSON form");
    raw(REFUSAL, &json)
}

fn read_refusal(body: &[u8]) -> Result<Option<VersionMismatch>, ReadError> {
    let refusal: Refusal = serde_json::from_slice(body)?;
    Ok(match refusal.reason.as_str() {
        OLDER => Some(VersionMismatch::OursIsOlder),
        NEWER => Some(VersionMismatch::TheirsIsOlder),
        DIFFERENT => Some(VersionMismatch::BothDiffer),
        _ => None,
    })
}

pub fn welcome(welcome: &Welcome) -> Vec<u8> {
    packed(WELCOME, welcome)
}

pub fn summary(summary: &Summary) -> Vec<u8> {
    packed(SUMMARY, summary)
}

pub fn status(status: &Status) -> Vec<u8> {
    packed(STATUS, status)
}

pub fn want(want: &Want) -> Vec<u8> {
    packed(WANT, want)
}

pub fn enough(id: AttachmentId) -> Vec<u8> {
    packed(ENOUGH, &id)
}

/// The answer to `want` with `bytes` of the file, which has `total`.
pub fn piece(want: &Want, total: u64, bytes: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(PIECE_HEAD + bytes.len() / 2);
    body.extend_from_slice(want.id.as_bytes());
    body.extend_from_slice(&want.request.to_le_bytes());
    body.extend_from_slice(&want.offset.to_le_bytes());
    body.extend_from_slice(&total.to_le_bytes());
    body.extend_from_slice(&deflate(bytes));
    raw(PIECE, &body)
}

pub fn lacks(id: AttachmentId) -> Vec<u8> {
    packed(LACKS, &id)
}

pub fn have(id: AttachmentId) -> Vec<u8> {
    packed(HAVE, &id)
}

pub fn grant(grant: &Grant) -> Vec<u8> {
    packed(GRANT, grant)
}

pub fn unsaved(update: &Update) -> Vec<u8> {
    packed(UNSAVED, update)
}

fn read_piece(body: &[u8]) -> Result<Piece, ReadError> {
    let (id, rest) = body.split_first_chunk::<32>().ok_or(ReadError::Short)?;
    let (request, rest) = rest.split_first_chunk::<8>().ok_or(ReadError::Short)?;
    let (offset, rest) = rest.split_first_chunk::<8>().ok_or(ReadError::Short)?;
    let (total, rest) = rest.split_first_chunk::<8>().ok_or(ReadError::Short)?;
    Ok(Piece {
        id: AttachmentId::from_bytes(*id),
        request: u64::from_le_bytes(*request),
        offset: u64::from_le_bytes(*offset),
        total: u64::from_le_bytes(*total),
        bytes: inflate_within(rest, CHUNK)?,
    })
}

/// The message another peer sent as `bytes`, its entries read with the modules of `reg`, and how
/// many bytes it is inflated.
pub fn read(bytes: &[u8], reg: &ModuleRegistry) -> Result<(Message, usize), ReadError> {
    fn json<T: DeserializeOwned>(body: &[u8]) -> Result<T, ReadError> {
        Ok(serde_json::from_slice(body)?)
    }
    let (&kind, body) = bytes.split_first().ok_or(ReadError::Short)?;
    if kind == PIECE {
        let piece = read_piece(body)?;
        let size = piece.bytes.len();
        return Ok((Message::Piece(piece), size));
    }
    let inflated;
    let body = if matches!(kind, HELLO | REFUSAL) {
        body
    } else {
        inflated = inflate_within(body, most(kind))?;
        &inflated
    };
    let message = match kind {
        HELLO => Message::Versions(json(body)?),
        REFUSAL => Message::Refusal(read_refusal(body)?),
        WELCOME => Message::Welcome(json(body)?),
        SUMMARY => Message::Summary(json(body)?),
        ENTRIES => Message::Entries(LogEntry::read_all(body, reg)?),
        STATUS => Message::Status(json(body)?),
        WANT => Message::Want(json(body)?),
        ENOUGH => Message::Enough(json(body)?),
        LACKS => Message::Lacks(json(body)?),
        HAVE => Message::Have(json(body)?),
        UNSAVED => Message::Unsaved(json(body)?),
        GRANT => Message::Grant(json(body)?),
        _ => return Err(ReadError::Unknown),
    };
    Ok((message, body.len()))
}
