//! The saved form of `CADara` files: a version prefix and a deflated JSON body.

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
    "This project was saved by a newer CADara. Reload the page to open it."
} else {
    "This project was saved by a newer CADara. Update CADara to open it."
};

/// Error of [`decode`].
#[derive(thiserror::Error, Debug)]
pub enum DecodeError {
    #[error("The file is not a CADara file.")]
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
#[must_use]
pub fn deflate(bytes: &[u8]) -> Vec<u8> {
    deflate_into(Vec::with_capacity(bytes.len() / 4), bytes)
}

/// The bytes of a zlib stream written by [`deflate`].
///
/// # Errors
/// Returns the [`std::io::Error`] of a damaged stream.
pub fn inflate(bytes: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(bytes.len() * 4);
    flate2::read::ZlibDecoder::new(bytes).read_to_end(&mut out)?;
    Ok(out)
}

/// The bytes of a zlib stream another peer sent, which may hold no more than `max` bytes.
///
/// # Errors
/// Returns the [`std::io::Error`] of a damaged stream or one holding more.
pub fn inflate_within(bytes: &[u8], max: usize) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(bytes.len().saturating_mul(4).min(max));
    let limit = u64::try_from(max).unwrap_or(u64::MAX).saturating_add(1);
    flate2::read::ZlibDecoder::new(bytes)
        .take(limit)
        .read_to_end(&mut out)?;
    if out.len() > max {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "it holds more than allowed",
        ));
    }
    Ok(out)
}

fn deflate_into(out: Vec<u8>, bytes: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::ZlibEncoder::new(out, LEVEL);
    encoder
        .write_all(bytes)
        .expect("writing into a Vec never fails");
    encoder.finish().expect("writing into a Vec never fails")
}
