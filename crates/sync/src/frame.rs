//! Splitting messages into frames a transport takes, and joining them again.

use crate::message::{ReadError, Step};
use crate::transport::MAX_FRAME;

/// The first byte of a frame: whether the message goes on in the next one.
const LAST: u8 = 0;
const MORE: u8 = 1;

/// The bytes of a message that fit in one frame.
pub const ROOM: usize = MAX_FRAME - 1;

/// The frames of `message`.
pub fn split(message: &[u8]) -> impl Iterator<Item = Vec<u8>> + '_ {
    let last = message.len().saturating_sub(1) / ROOM;
    message.chunks(ROOM).enumerate().map(move |(i, part)| {
        let mut frame = Vec::with_capacity(1 + part.len());
        frame.push(if i == last { LAST } else { MORE });
        frame.extend_from_slice(part);
        frame
    })
}

/// The start of a message whose last frame has not arrived.
#[derive(Debug, Default)]
pub struct Joined(Vec<u8>);

impl Joined {
    /// Adds a frame, giving the message once it is whole. One that is not due at `step`, or longer
    /// than any of its kind, is refused with the first frame that shows it.
    pub fn add(&mut self, frame: &[u8], step: Step) -> Result<Option<Vec<u8>>, ReadError> {
        let (&flag, part) = frame.split_first().ok_or(ReadError::Short)?;
        let kind = self.0.first().or_else(|| part.first());
        let most = step.most(*kind.ok_or(ReadError::Short)?)?;
        if frame.len() > MAX_FRAME || self.0.len() + part.len() > most {
            return Err(ReadError::TooLong);
        }
        self.0.extend_from_slice(part);
        match flag {
            LAST => Ok(Some(std::mem::take(&mut self.0))),
            MORE => Ok(None),
            _ => Err(ReadError::Unknown),
        }
    }
}
