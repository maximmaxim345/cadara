//! One local connection per helper. Only the window can listen or assign a channel.
//!
//! The kernel identifies an OS account. A label helps a person match a connection,
//! but neither that label nor anything in a request confers access.

use std::io;

use serde_json::Value;
use uuid::Uuid;

use crate::policy::{Error, Limit};

mod input;
pub use input::BoundedInput;

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod local;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub use local::{Client, Listener};
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod unavailable;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub use unavailable::{Client, Listener};

/// Largest input line in bytes, including the newline. Applies to stdio and IPC.
pub const MAX_INPUT: usize = 64 * 1024;

pub const MAX_REPLY: usize = 2 * 1024 * 1024;

/// A result that doesn't fit into one reply.
#[must_use]
pub fn reply_too_large() -> Error {
    let what = texts::untranslated("Bytes in one reply");
    Limit::over(what, MAX_REPLY as u64).into()
}

/// Check the entire IPC envelope, including its trailing newline, before commit.
#[must_use]
pub fn fits_reply(value: &Value) -> bool {
    struct Size(usize);
    impl io::Write for Size {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if buf.len() >= MAX_REPLY - self.0 {
                return Err(invalid());
            }
            self.0 += buf.len();
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    serde_json::to_writer(Size(0), value).is_ok()
}

/// A live helper, named by the window. Reconnecting always gets a new identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Channel {
    /// Opaque identifier within the app. Never accepted from the wire.
    pub id: Uuid,
    /// Short identifier also shown to the person using the helper.
    pub label: String,
}

/// One outstanding call. Check `Listener::is_live` and the grant again before committing.
pub struct Request {
    /// The socket this came from.
    pub channel: Channel,
    /// The untrusted call, without any transport metadata.
    pub value: Value,
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

fn object(line: &[u8]) -> io::Result<Value> {
    let value = serde_json::from_slice::<Value>(line).map_err(|_| invalid())?;
    if !value.is_object() {
        return Err(invalid());
    }
    Ok(value)
}
