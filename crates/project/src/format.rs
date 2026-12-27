//! The saved form of `CADara` files: a version prefix and a deflated JSON body.

use serde::Deserializer;
use std::io::{Read, Write};

/// Version of the prefix, compression, body and log entry encoding.
pub const FORMAT_VERSION: u16 = 2;

const MAGIC: &[u8; 6] = b"CADARA";
const PREFIX_LEN: usize = MAGIC.len() + 2;

/// How hard the body is compressed.
pub(crate) const LEVEL: flate2::Compression = flate2::Compression::new(6);

/// The bytes before the body of a file of [`FORMAT_VERSION`].
pub(crate) fn prefix() -> Vec<u8> {
    let mut out = Vec::with_capacity(PREFIX_LEN);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    out
}

/// What opening a project this build is too old for says, with the way out.
pub const NEWER_CADARA: &str = if cfg!(target_arch = "wasm32") {
    "This project was saved by a newer Hinagata. Reload the page to open it."
} else {
    "This project was saved by a newer Hinagata. Update Hinagata to open it."
};

/// Error of [`decode`].
#[derive(thiserror::Error, Debug)]
pub enum DecodeError {
    #[error("The file is not a Hinagata file.")]
    NotCadara,
    #[error("{}", NEWER_CADARA)]
    NewerFormat,
    #[error("The file is damaged: {0}.")]
    Inflate(#[from] std::io::Error),
}

/// `json` behind the format prefix, deflated.
#[must_use]
pub fn encode(json: &[u8]) -> Vec<u8> {
    deflate_into(prefix(), json)
}

/// The JSON body of bytes written by [`encode`].
///
/// # Errors
/// Returns [`DecodeError`] for a missing prefix, a newer format version or a damaged body.
pub fn decode(bytes: &[u8]) -> Result<Vec<u8>, DecodeError> {
    Ok(decode_with_version(bytes)?.1)
}

/// The id of the project whose log `bytes` are, also of one a newer version saved, `None` for
/// anything else. It is read without the entries behind it.
#[must_use]
pub fn project_id(bytes: &[u8]) -> Option<uuid::Uuid> {
    let (prefix, body) = bytes.split_at_checked(PREFIX_LEN)?;
    if &prefix[..MAGIC.len()] != MAGIC {
        return None;
    }
    let json = std::io::BufReader::new(flate2::read::ZlibDecoder::new(body));
    let mut id = None;
    // An error since the rest of the body is left out.
    let _ = serde_json::Deserializer::from_reader(json).deserialize_map(FindId(&mut id));
    id
}

/// Reads a JSON body up to the id of its project.
struct FindId<'a>(&'a mut Option<uuid::Uuid>);

impl<'de> serde::de::Visitor<'de> for FindId<'_> {
    type Value = ();

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str("the body of a project")
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some(key) = map.next_key::<String>()? {
            if key == "uuid" {
                *self.0 = Some(map.next_value()?);
                return Ok(());
            }
            map.next_value::<serde::de::IgnoredAny>()?;
        }
        Ok(())
    }
}

/// The format version and JSON body of bytes written by [`encode`] of this or an older version.
///
/// # Errors
/// Returns [`DecodeError`] for a missing prefix, a newer format version or a damaged body.
pub(crate) fn decode_with_version(bytes: &[u8]) -> Result<(u16, Vec<u8>), DecodeError> {
    let Some((prefix, body)) = bytes.split_at_checked(PREFIX_LEN) else {
        return Err(DecodeError::NotCadara);
    };
    if &prefix[..MAGIC.len()] != MAGIC {
        return Err(DecodeError::NotCadara);
    }
    let version = u16::from_le_bytes([prefix[MAGIC.len()], prefix[MAGIC.len() + 1]]);
    if version == 0 {
        return Err(DecodeError::NotCadara);
    }
    if version > FORMAT_VERSION {
        return Err(DecodeError::NewerFormat);
    }
    Ok((version, inflate(body)?))
}

/// `bytes` as a zlib stream, the codec of the body of [`encode`].
///
/// A large file that does not shrink, like a photo, goes into the stream as it is.
#[must_use]
pub fn deflate(bytes: &[u8]) -> Vec<u8> {
    if shrinks(bytes) {
        deflate_into(Vec::with_capacity(bytes.len() / 4), bytes)
    } else {
        store(bytes)
    }
}

/// `bytes` in a zlib stream of stored blocks, ten times as fast as the encoder writes them.
fn store(bytes: &[u8]) -> Vec<u8> {
    let blocks = bytes.chunks(usize::from(u16::MAX));
    let last = blocks.len().saturating_sub(1);
    let mut out = Vec::with_capacity(bytes.len() + 5 * blocks.len() + 6);
    out.extend_from_slice(&[0x78, 0x01]);
    for (index, block) in blocks.enumerate() {
        let len = u16::try_from(block.len()).expect("a block is no longer than its length counts");
        out.push(u8::from(index == last));
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(block);
    }
    out.extend_from_slice(&adler2::adler32_slice(bytes).to_be_bytes());
    out
}

/// The size of each part [`shrinks`] tries.
const SAMPLE: usize = 32 * 1024;

/// Whether deflating `bytes` is worth its time, told by a part from the start, the middle and the
/// end of a large file.
fn shrinks(bytes: &[u8]) -> bool {
    if bytes.len() < 8 * SAMPLE {
        return true;
    }
    let last = bytes.len() - SAMPLE;
    [0, last / 2, last].into_iter().any(|from| {
        let deflated = deflate_into(Vec::with_capacity(SAMPLE), &bytes[from..from + SAMPLE]);
        deflated.len() < SAMPLE / 20 * 19
    })
}

/// The bytes of a zlib stream written by [`deflate`].
///
/// # Errors
/// Returns the [`std::io::Error`] of a damaged stream.
pub fn inflate(bytes: &[u8]) -> std::io::Result<Vec<u8>> {
    inflate_within(bytes, isize::MAX as usize)
}

/// The bytes of a zlib stream that may hold no more than `max` bytes.
///
/// # Errors
/// Returns the [`std::io::Error`] of a damaged stream or one holding more.
pub fn inflate_within(bytes: &[u8], max: usize) -> std::io::Result<Vec<u8>> {
    let max = max.min(isize::MAX as usize);
    let mut decoder = flate2::read::ZlibDecoder::new(bytes);
    let mut out = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        // Probe one byte past the limit without reserving it in the output.
        let room = max - out.len();
        let limit = chunk.len().min(room + 1);
        let n = decoder.read(&mut chunk[..limit])?;
        if n == 0 {
            return Ok(out);
        }
        if n > room {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "it holds more than allowed",
            ));
        }
        // read_to_end can double a 1 GiB buffer past isize::MAX on wasm32, even when
        // the next chunk fits. Grow only as data arrives and cap the last doubling.
        let needed = out.len() + n;
        if needed > out.capacity() {
            let capacity = (out.capacity() * 2).max(needed).min(max);
            out.try_reserve_exact(capacity - out.len())?;
        }
        out.extend_from_slice(&chunk[..n]);
    }
}

fn deflate_into(out: Vec<u8>, bytes: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::ZlibEncoder::new(out, LEVEL);
    encoder
        .write_all(bytes)
        .expect("writing into a Vec never fails");
    encoder.finish().expect("writing into a Vec never fails")
}
