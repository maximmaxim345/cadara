//! The saved form of a log that only grows, made without going over what was saved before.

use crate::format;
use crate::module_data::ModuleVersions;
use crate::saved::{entry_modules, ToBytesError};
use crate::{LogKey, ModuleRegistry, Project};
use flate2::{Compress, Decompress, FlushCompress, FlushDecompress};

/// The JSON after the last entry of a body.
const BODY_END: &[u8; 2] = b"]}";

/// The most one block of the compressor takes, the size of its own output buffer.
const BLOCK: usize = 64 * 1024 * 13 / 10;

/// What a [`GrowingLog`] took of a log so far.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Taken {
    uuid: uuid::Uuid,
    modules: ModuleVersions,
    len: usize,
    last: Option<LogKey>,
    times_dropped: u64,
}

impl Taken {
    /// Whether the log of `project`, using `modules`, starts with what was taken.
    fn starts(&self, project: &Project, modules: &ModuleVersions) -> bool {
        let last = self.len.checked_sub(1);
        self.uuid == project.uuid
            && self.modules == *modules
            && self.times_dropped == project.times_dropped
            && last.map(|i| project.log.get(i).map(crate::LogEntry::key)) == self.last.map(Some)
    }
}

/// The bytes of [`Project::to_bytes`] for a log that grows between saves.
///
/// [`Self::take`] serializes the entries the log gained and [`Self::file`] compresses only them,
/// behind the compressed bytes of the entries before. Both files hold the same JSON, deflated
/// into other blocks, so every reader of the format reads both. A new piece is read back before
/// it joins the file, and the whole log compressed anew when it does not hold what went in.
#[derive(Debug, Default)]
pub struct GrowingLog {
    taken: Option<Taken>,
    /// JSON taken and not compressed yet.
    waiting: Vec<u8>,
    stream: Option<Stream>,
    spoiled: bool,
}

impl GrowingLog {
    /// Takes the entries the log of `project` gained since the last call, or the whole log when
    /// it does not start with what was taken before.
    ///
    /// # Errors
    /// Returns [`ToBytesError`] when the log uses an unregistered module or fails to serialize.
    /// Nothing is taken then.
    pub fn take(&mut self, project: &Project, reg: &ModuleRegistry) -> Result<(), ToBytesError> {
        let known = self
            .taken
            .as_ref()
            .filter(|taken| taken.len <= project.log.len());
        let (from, mut modules) = known.map_or_else(
            || (0, ModuleVersions::new()),
            |taken| (taken.len, taken.modules.clone()),
        );
        for module in project.log[from..].iter().flat_map(entry_modules) {
            let version = reg
                .version(module)
                .ok_or(ToBytesError::UnknownModule(module))?;
            modules.insert(module, version);
        }
        let continues = known.is_some_and(|taken| taken.starts(project, &modules));
        if !continues && from > 0 {
            *self = Self::default();
            return self.take(project, reg);
        }
        let mut json = Vec::new();
        if !continues {
            json.extend_from_slice(b"{\"modules\":");
            serde_json::to_writer(&mut json, &modules)?;
            json.extend_from_slice(b",\"uuid\":");
            serde_json::to_writer(&mut json, &project.uuid)?;
            json.extend_from_slice(b",\"log\":[");
        }
        for (i, entry) in project.log.iter().enumerate().skip(from) {
            if i > 0 {
                json.push(b',');
            }
            serde_json::to_writer(&mut json, entry)?;
        }
        if continues {
            self.waiting.append(&mut json);
        } else {
            self.waiting = json;
            self.stream = None;
        }
        self.taken = Some(Taken {
            uuid: project.uuid,
            modules,
            len: project.log.len(),
            last: project.log.last().map(crate::LogEntry::key),
            times_dropped: project.times_dropped,
        });
        Ok(())
    }

    /// The project file holding every entry taken so far.
    #[must_use]
    pub fn file(&mut self) -> Vec<u8> {
        let json = std::mem::take(&mut self.waiting);
        let stream = self.stream.get_or_insert_with(Stream::new);
        let (start, checksum) = (stream.out.len(), stream.checksum);
        stream.write(&json);
        if !json.is_empty() && std::mem::take(&mut self.spoiled) {
            stream.out.pop();
        }
        if stream.holds(start, &json) {
            return ended(&stream.out, stream.checksum);
        }
        log::warn!("New entries were not compressed well, so the whole log is compressed anew.");
        let mut whole = body(&stream.out[..start], checksum);
        whole.extend_from_slice(&json);
        self.stream = None;
        whole.extend_from_slice(BODY_END);
        let file = format::encode(&whole);
        whole.truncate(whole.len() - BODY_END.len());
        self.waiting = whole;
        file
    }

    /// Damages the next piece [`Self::file`] compresses. For tests of what it does then, so no
    /// release build has it.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub const fn spoil(&mut self) {
        self.spoiled = true;
    }
}

/// A zlib stream behind the format prefix that can be ended at any time and still go on.
struct Stream {
    compress: Compress,
    checksum: adler2::Adler32,
    /// The stream so far, at a byte boundary and without its last block.
    out: Vec<u8>,
    /// Reads `out` back piece by piece.
    read: Decompress,
}

impl std::fmt::Debug for Stream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stream")
            .field("len", &self.out.len())
            .finish_non_exhaustive()
    }
}

impl Stream {
    fn new() -> Self {
        Self {
            compress: Compress::new(format::LEVEL, true),
            checksum: adler2::Adler32::new(),
            out: format::prefix(),
            read: Decompress::new(true),
        }
    }

    /// Compresses `json` up to a byte boundary.
    ///
    /// The compressor keeps what had no room in `room` and gives that alone on the next call,
    /// whatever its flush. So it flushes only once nothing is kept, and with room for the block
    /// it may close on the way.
    fn write(&mut self, json: &[u8]) {
        if json.is_empty() {
            return;
        }
        self.checksum.write_slice(json);
        let mut room = Vec::with_capacity(2 * BLOCK);
        self.drain(json, &mut room);
        self.step(&[], &mut room, FlushCompress::Sync);
        self.drain(&[], &mut room);
    }

    /// Compresses `json` until the compressor neither reads nor gives more.
    fn drain(&mut self, mut json: &[u8], room: &mut Vec<u8>) {
        loop {
            let (read, gave) = self.step(json, room, FlushCompress::None);
            if read == 0 && gave == 0 {
                return;
            }
            json = &json[read..];
        }
    }

    /// One call of the compressor, with the bytes it read of `json` and those it gave.
    fn step(&mut self, json: &[u8], room: &mut Vec<u8>, flush: FlushCompress) -> (usize, usize) {
        room.clear();
        let before = self.compress.total_in();
        self.compress
            .compress_vec(json, room, flush)
            .expect("a stream that never finished takes more input");
        self.out.extend_from_slice(room);
        let read = usize::try_from(self.compress.total_in() - before)
            .expect("no more was read than `json` holds");
        (read, room.len())
    }

    /// Whether the bytes from `start` on, which follow those read back before, end at a byte
    /// boundary and hold exactly `json`.
    fn holds(&mut self, start: usize, json: &[u8]) -> bool {
        if json.is_empty() {
            return true;
        }
        let (mut piece, mut json) = (&self.out[start..], json);
        if !piece.ends_with(&[0, 0, 0xff, 0xff]) {
            return false;
        }
        let mut read = Vec::with_capacity(64 * 1024);
        loop {
            read.clear();
            let before = self.read.total_in();
            if self
                .read
                .decompress_vec(piece, &mut read, FlushDecompress::None)
                .is_err()
            {
                return false;
            }
            let took = usize::try_from(self.read.total_in() - before)
                .expect("no more was read than `piece` holds");
            piece = &piece[took..];
            let Some(rest) = json.strip_prefix(&read[..]) else {
                return false;
            };
            json = rest;
            if took == 0 && read.is_empty() {
                return piece.is_empty() && json.is_empty();
            }
        }
    }
}

/// The file of the stream `out`, at a byte boundary, with [`BODY_END`] as the last bytes of its
/// body. `checksum` is that of the body before.
fn ended(out: &[u8], mut checksum: adler2::Adler32) -> Vec<u8> {
    checksum.write_slice(BODY_END);
    let mut file = Vec::with_capacity(out.len() + 11);
    file.extend_from_slice(out);
    // The last block, stored: its header, the length of its bytes and the complement of that.
    file.extend_from_slice(&[1, 2, 0, 0xfd, 0xff]);
    file.extend_from_slice(BODY_END);
    file.extend_from_slice(&checksum.checksum().to_be_bytes());
    file
}

/// The body the stream `out` holds, without [`BODY_END`]. Every piece of it was read back.
fn body(out: &[u8], checksum: adler2::Adler32) -> Vec<u8> {
    if out.len() == format::prefix().len() {
        return Vec::new();
    }
    let mut body =
        format::decode(&ended(out, checksum)).expect("every piece of the stream was read back");
    body.truncate(body.len() - BODY_END.len());
    body
}
