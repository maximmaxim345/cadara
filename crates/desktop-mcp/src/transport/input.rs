//! Expose only complete, bounded JSON objects to the SDK's line decoder.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncBufRead, AsyncRead, BufReader, ReadBuf};

use super::{invalid, object, Client, MAX_INPUT};

/// Stops the helper on a broken or oversized line, before the SDK buffers it.
/// An incomplete final line never becomes a request.
pub struct BoundedInput<R> {
    reader: BufReader<R>,
    line: Vec<u8>,
    ready: usize,
    ended: bool,
    client: Option<Client>,
}

impl<R: AsyncRead + Unpin> BoundedInput<R> {
    /// Wrap a newline-delimited input stream.
    pub fn new(reader: R) -> Self {
        Self {
            reader: BufReader::new(reader),
            line: Vec::new(),
            ready: 0,
            ended: false,
            client: None,
        }
    }

    /// Also revoke the socket on EOF, error or cancellation of the stdio transport.
    pub fn for_client(reader: R, client: Client) -> Self {
        let mut input = Self::new(reader);
        input.client = Some(client);
        input
    }

    fn next_line(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<bool>> {
        loop {
            let bytes = std::task::ready!(Pin::new(&mut self.reader).poll_fill_buf(cx))?;
            if bytes.is_empty() {
                return Poll::Ready(if self.line.is_empty() {
                    Ok(false)
                } else {
                    Err(invalid())
                });
            }
            let end = bytes.iter().position(|&b| b == b'\n');
            let n = end.map_or(bytes.len(), |i| i + 1);
            let size = self.line.len() + n;
            if size > MAX_INPUT || (size == MAX_INPUT && end.is_none()) {
                return Poll::Ready(Err(invalid()));
            }
            self.line.extend_from_slice(&bytes[..n]);
            Pin::new(&mut self.reader).consume(n);
            if end.is_some() {
                object(&self.line)?;
                self.ready = self.line.len();
                return Poll::Ready(Ok(true));
            }
        }
    }
}

impl<R> Drop for BoundedInput<R> {
    fn drop(&mut self) {
        if let Some(client) = self.client.take() {
            client.stop();
        }
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for BoundedInput<R> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.ended || buf.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        if this.ready == 0 {
            match std::task::ready!(this.next_line(cx)) {
                Ok(true) => {}
                result => {
                    this.ended = true;
                    if let Some(client) = this.client.take() {
                        client.stop();
                    }
                    return Poll::Ready(result.map(|_| ()));
                }
            }
        }
        let start = this.line.len() - this.ready;
        let n = this.ready.min(buf.remaining());
        buf.put_slice(&this.line[start..start + n]);
        this.ready -= n;
        if this.ready == 0 {
            this.line.clear();
        }
        Poll::Ready(Ok(()))
    }
}
