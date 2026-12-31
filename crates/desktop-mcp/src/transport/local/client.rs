//! The helper has one socket for its entire life, including all SDK handler clones.

use std::io;
#[cfg(unix)]
use std::net::Shutdown;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::path::Path;
#[cfg(unix)]
use std::sync::{Arc, Weak};

use super::platform::{self, Connection};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};

use super::{invalid, line, object, HELLO, MAX_INPUT, MAX_REPLY, TIMEOUT};

struct Call {
    bytes: Vec<u8>,
    reply: oneshot::Sender<Value>,
}

/// The helper's end of one channel. Never reconnects silently.
#[derive(Clone)]
pub struct Client {
    label: String,
    calls: mpsc::Sender<Call>,
    #[cfg(unix)]
    socket: Weak<UnixStream>,
    #[cfg(windows)]
    task: tokio::task::AbortHandle,
}

impl Client {
    /// Connect to the listening desktop window without starting it or opening storage.
    ///
    /// # Errors
    /// Fails if no private, same-account window answers in time.
    pub async fn connect() -> io::Result<Self> {
        Self::connect_in(&platform::directory()).await
    }

    /// Connect to a window in a private scratch directory.
    ///
    /// # Errors
    /// Fails if the endpoint or handshake is invalid.
    pub async fn connect_in(dir: &Path) -> io::Result<Self> {
        let (stream, label) = tokio::time::timeout(TIMEOUT, handshake(dir)).await??;
        #[cfg(unix)]
        let socket = Arc::new(stream.into_std()?);
        #[cfg(unix)]
        let stream = Connection::from_std(socket.try_clone()?)?;
        let (calls, mut queue) = mpsc::channel(8);
        #[cfg(unix)]
        let close = Arc::downgrade(&socket);
        let task = tokio::spawn(async move {
            let _ = relay(stream, &mut queue).await;
            #[cfg(unix)]
            drop(socket);
        });
        #[cfg(unix)]
        drop(task);
        Ok(Self {
            label,
            calls,
            #[cfg(unix)]
            socket: close,
            #[cfg(windows)]
            task: task.abort_handle(),
        })
    }

    /// Compare this label with the one in the desktop window.
    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Send one tool call. Bound queued work even if many SDK handlers run together.
    ///
    /// # Errors
    /// Fails on overload, invalid input, cancellation or disconnection.
    pub async fn request(&self, value: Value) -> io::Result<Value> {
        let (reply, receive) = oneshot::channel();
        let call = Call {
            bytes: line(value, MAX_INPUT)?,
            reply,
        };
        self.calls.try_send(call).map_err(|e| match e {
            mpsc::error::TrySendError::Full(_) => io::ErrorKind::WouldBlock,
            mpsc::error::TrySendError::Closed(_) => io::ErrorKind::BrokenPipe,
        })?;
        receive.await.map_err(|_| io::ErrorKind::BrokenPipe.into())
    }

    /// Resolves even when the SDK is idle and the window closes the channel.
    pub async fn closed(&self) {
        self.calls.closed().await;
    }

    /// Close the socket or cancel the pipe task, including while a call is running.
    pub fn stop(&self) {
        #[cfg(windows)]
        self.task.abort();
        #[cfg(unix)]
        if let Some(socket) = self.socket.upgrade() {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }
}

async fn handshake(dir: &Path) -> io::Result<(Connection, String)> {
    let mut stream = platform::connect(dir).await?;
    stream.write_all(HELLO).await?;
    let mut bytes = [0; 10];
    stream.read_exact(&mut bytes).await?;
    if bytes[9] != b'\n'
        || bytes[4] != b'-'
        || !bytes[..4]
            .iter()
            .chain(&bytes[5..9])
            .all(u8::is_ascii_hexdigit)
    {
        return Err(invalid());
    }
    let label = String::from_utf8(bytes[..9].to_vec()).map_err(|_| invalid())?;
    Ok((stream, label))
}

async fn relay(stream: Connection, queue: &mut mpsc::Receiver<Call>) -> io::Result<()> {
    let mut stream = BufReader::new(stream);
    loop {
        // EOF and unsolicited input both invalidate the channel.
        let mut call = tokio::select! {
            biased;
            _ = stream.fill_buf() => break,
            next = queue.recv() => match next { Some(call) => call, None => break },
        };
        if call.reply.is_closed() {
            continue;
        }
        let value = tokio::select! {
            biased;
            () = call.reply.closed() => break,
            result = exchange(&mut stream, &call.bytes) => result?,
        };
        if call.reply.send(value).is_err() {
            break;
        }
    }
    Ok(())
}

async fn exchange(stream: &mut BufReader<Connection>, bytes: &[u8]) -> io::Result<Value> {
    stream.get_mut().write_all(bytes).await?;
    let mut reply = Vec::new();
    stream
        .take(MAX_REPLY as u64)
        .read_until(b'\n', &mut reply)
        .await?;
    if !reply.ends_with(b"\n") {
        return Err(invalid());
    }
    object(&reply)
}
