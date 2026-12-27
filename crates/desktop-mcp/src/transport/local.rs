//! The window polls a bounded set of nonblocking sockets. It never waits on a helper.

mod client;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as platform;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;

use platform::Stream;
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::Value;
use uuid::Uuid;

use super::{invalid, object, Channel, Request, MAX_INPUT};
pub use client::Client;

const MAX_CHANNELS: usize = 16;
use super::MAX_REPLY;
const HELLO: &[u8] = b"CADARA/1\n";
const TIMEOUT: Duration = Duration::from_secs(10);

/// One opt-in window. Dropping this closes all channels and removes the endpoint.
pub struct Listener {
    endpoint: platform::Endpoint,
    peers: Vec<Peer>,
}

impl Listener {
    /// Start listening in the private directory of this account.
    ///
    /// # Errors
    /// Fails for a busy or insecure endpoint or if the platform is unsupported.
    pub fn start() -> io::Result<Self> {
        Self::start_in(&platform::directory())
    }

    /// Start a separate listener in a private scratch directory.
    ///
    /// # Errors
    /// Fails if this account cannot claim the directory exclusively.
    pub fn start_in(dir: &Path) -> io::Result<Self> {
        Ok(Self {
            endpoint: platform::Endpoint::bind(dir)?,
            peers: Vec::new(),
        })
    }

    /// Accept connections, advance transfers and return at most one call per helper.
    /// A broken, slow or malformed transfer closes just that socket.
    pub fn poll(&mut self) -> Vec<Request> {
        for _ in 0..MAX_CHANNELS {
            let Ok(stream) = self.endpoint.accept() else {
                break;
            };
            if self.peers.len() < MAX_CHANNELS {
                self.peers.push(Peer::new(stream, &self.peers));
            }
        }
        let mut calls = Vec::new();
        self.peers.retain_mut(|peer| {
            let Ok(call) = peer.advance() else {
                return false;
            };
            if !peer.live() {
                return false;
            }
            if let Some(value) = call {
                calls.push(Request {
                    channel: peer.channel.clone(),
                    value,
                });
            }
            true
        });
        calls
    }

    /// The connections a person can match and approve.
    #[must_use]
    pub fn channels(&self) -> Vec<Channel> {
        self.peers
            .iter()
            .filter(|p| p.state != State::Hello && p.live())
            .map(|p| p.channel.clone())
            .collect()
    }

    /// Whether this channel still has part of a reply to deliver.
    #[must_use]
    pub fn sending(&self, id: Uuid) -> bool {
        self.peers
            .iter()
            .any(|p| p.channel.id == id && p.state == State::Sending)
    }
    /// Check the socket now, including while a worker is preparing a result.
    #[must_use]
    pub fn is_live(&self, id: Uuid) -> bool {
        self.peers
            .iter()
            .any(|p| p.channel.id == id && p.state != State::Hello && p.live())
    }

    /// Close this connection and discard any pending output for it.
    pub fn stop(&mut self, id: Uuid) {
        self.peers.retain(|p| p.channel.id != id);
    }

    /// Send only to the same live channel awaiting a response. Returns whether
    /// the reply was accepted, without waiting for the helper to read it.
    pub fn respond(&mut self, id: Uuid, value: Value) -> bool {
        let Some(peer) = self.peers.iter_mut().find(|p| p.channel.id == id) else {
            return false;
        };
        if peer.state != State::Busy {
            return false;
        }
        if peer.live() && peer.send(value).is_ok() {
            return true;
        }
        self.stop(id);
        false
    }
}

#[derive(PartialEq, Eq)]
enum State {
    Hello,
    Reading,
    Busy,
    Sending,
}

struct Peer {
    stream: Stream,
    channel: Channel,
    state: State,
    buffer: Vec<u8>,
    written: usize,
    started: Instant,
}

impl Peer {
    fn new(stream: Stream, peers: &[Self]) -> Self {
        let label = loop {
            let hex = Uuid::new_v4().simple().to_string().to_uppercase();
            let label = format!("{}-{}", &hex[..4], &hex[4..8]);
            if !peers.iter().any(|p| p.channel.label == label) {
                break label;
            }
        };
        Self {
            stream,
            channel: Channel {
                id: Uuid::new_v4(),
                label,
            },
            state: State::Hello,
            buffer: Vec::new(),
            written: 0,
            started: Instant::now(),
        }
    }

    fn live(&self) -> bool {
        platform::live(
            &self.stream,
            matches!(self.state, State::Hello | State::Reading),
        )
    }

    fn advance(&mut self) -> io::Result<Option<Value>> {
        if self.state == State::Busy {
            return Ok(None);
        }
        if self.state == State::Reading && self.buffer.is_empty() {
            self.started = Instant::now();
        } else if self.started.elapsed() > TIMEOUT {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if self.state == State::Sending {
            self.flush()?;
            return Ok(None);
        }

        let mut bytes = [0; 8192];
        let count = match self.stream.read(&mut bytes) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
            Err(e) => return Err(e),
        };
        let limit = if self.state == State::Hello {
            HELLO.len()
        } else {
            MAX_INPUT
        };
        if self.buffer.len() + count > limit || bytes[..count - 1].contains(&b'\n') {
            return Err(invalid());
        }
        self.buffer.extend_from_slice(&bytes[..count]);
        if bytes[count - 1] != b'\n' {
            return if self.buffer.len() == limit {
                Err(invalid())
            } else {
                Ok(None)
            };
        }
        if self.state == State::Hello {
            if self.buffer != HELLO {
                return Err(invalid());
            }
            self.buffer.clear();
            self.buffer.extend_from_slice(self.channel.label.as_bytes());
            self.buffer.push(b'\n');
            self.flush()?;
            return Ok(None);
        }
        let value = object(&self.buffer)?;
        self.buffer.clear();
        self.state = State::Busy;
        Ok(Some(value))
    }

    fn send(&mut self, value: Value) -> io::Result<()> {
        self.started = Instant::now();
        self.buffer = line(value, MAX_REPLY)?;
        self.flush()
    }

    fn flush(&mut self) -> io::Result<()> {
        self.state = State::Sending;
        match self.stream.write(&self.buffer[self.written..]) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => self.written += n,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(e) => return Err(e),
        }
        if self.written == self.buffer.len() {
            self.state = State::Reading;
            self.buffer = Vec::new();
            self.written = 0;
        }
        Ok(())
    }
}

fn line(value: Value, limit: usize) -> io::Result<Vec<u8>> {
    let Value::Object(fields) = value else {
        return Err(invalid());
    };
    let mut frame = Frame {
        bytes: Vec::new(),
        limit,
    };
    serde_json::to_writer(&mut frame, &fields).map_err(|_| invalid())?;
    frame.bytes.push(b'\n');
    Ok(frame.bytes)
}

// Enforce the limit during serialization, before allocating the full model reply.
struct Frame {
    bytes: Vec<u8>,
    limit: usize,
}

impl Write for Frame {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() >= self.limit - self.bytes.len() {
            return Err(invalid());
        }
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
