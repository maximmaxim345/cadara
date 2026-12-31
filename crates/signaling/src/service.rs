//! The service on a network: [`Rooms`] over `WebSocket`, and the STUN responder.

use crate::message::{FromService, MAX_MESSAGE, PROTOCOL};
use crate::rooms::{Action, Conn, Limits, Rooms};
use crate::stun;
use futures_util::{SinkExt, StreamExt};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::{interval, sleep, timeout, MissedTickBehavior};
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{accept_hdr_async_with_config, WebSocketStream};

/// How long a peer may take to connect, or to take a message.
const PATIENCE: Duration = Duration::from_secs(10);
/// A page in the background sends nothing by itself, but every browser answers a ping.
const PING_EVERY: Duration = Duration::from_secs(30);
const SILENT_FOR: Duration = Duration::from_secs(75);
/// Messages that wait for one peer. One that reads slower is let go.
const WAITING: usize = 256;
const REPORT_EVERY: Duration = Duration::from_secs(600);

/// Where a [`Service`] listens and what it allows.
#[derive(Clone, Debug)]
pub struct Options {
    /// Without TLS, which a web server in front of it adds.
    pub listen: SocketAddr,
    /// The UDP address of the STUN responder.
    pub stun: Option<SocketAddr>,
    /// Takes the address of a peer from the last one in `X-Forwarded-For`, which the web server in
    /// front adds. Without one there, anybody could write it.
    pub behind_proxy: bool,
    /// Refuses whoever sends an `Origin`, as every browser does for a page. For the listener inside
    /// an app, which only apps come to: a page open on that machine would count as one of them.
    pub refuse_pages: bool,
    pub limits: Limits,
}

/// Why a [`Service`] did not start.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("The service can't listen on {0}: {1}")]
    Listen(SocketAddr, std::io::Error),
    #[error("The STUN responder can't listen on {0}: {1}")]
    Stun(SocketAddr, std::io::Error),
}

/// A service that listens. It answers while [`Service::run`] runs.
pub struct Service {
    tcp: TcpListener,
    udp: Option<UdpSocket>,
    behind_proxy: bool,
    refuse_pages: bool,
    connections: usize,
    shared: Arc<Shared>,
}

struct Shared {
    start: Instant,
    stun: Option<u16>,
    state: Mutex<State>,
}

struct State {
    rooms: Rooms,
    waiting: HashMap<Conn, mpsc::Sender<String>>,
}

impl Shared {
    fn now(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How many peers and rooms there are.
    fn counts(&self) -> (usize, usize) {
        let state = self.state();
        (state.rooms.peers(), state.rooms.rooms())
    }

    /// Applies `change` to the rooms and hands out what follows from it.
    fn update(&self, change: impl FnOnce(&mut Rooms, u64) -> Vec<Action>) {
        // Read under the lock, so it never goes back for the rooms.
        let mut state = self.state();
        let now = self.now();
        for action in change(&mut state.rooms, now) {
            match action {
                Action::Send(conn, message) => {
                    let to = state.waiting.get(&conn);
                    if to.is_some_and(|to| to.try_send(message.to_json()).is_err()) {
                        state.waiting.remove(&conn);
                    }
                }
                // Its task ends once nobody can write to it any more.
                Action::Close(conn) => drop(state.waiting.remove(&conn)),
            }
        }
    }

    /// Takes a new peer, or `None` when there are too many.
    fn connect(self: &Arc<Self>, address: IpAddr) -> Option<Peer> {
        let mut state = self.state();
        let now = self.now();
        let conn = state.rooms.connect(address, now)?;
        let (to, messages) = mpsc::channel(WAITING);
        let (protocol, stun) = (PROTOCOL, self.stun);
        let hello = FromService::Hello { protocol, stun };
        to.try_send(hello.to_json()).expect("the channel is empty");
        state.waiting.insert(conn, to);
        drop(state);
        let shared = Arc::clone(self);
        Some(Peer {
            conn,
            messages,
            shared,
        })
    }
}

/// A connected peer, which leaves its rooms and links when it is dropped.
struct Peer {
    conn: Conn,
    messages: mpsc::Receiver<String>,
    shared: Arc<Shared>,
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.shared.state().waiting.remove(&self.conn);
        self.shared
            .update(|rooms, now| rooms.disconnect(self.conn, now));
    }
}

impl Service {
    /// # Errors
    /// Returns a [`StartError`] when an address is in use or not one of this machine.
    pub async fn bind(options: Options) -> Result<Self, StartError> {
        let tcp = TcpListener::bind(options.listen).await;
        let tcp = tcp.map_err(|error| StartError::Listen(options.listen, error))?;
        let udp = match options.stun {
            Some(at) => {
                let udp = UdpSocket::bind(at).await;
                Some(udp.map_err(|error| StartError::Stun(at, error))?)
            }
            None => None,
        };
        let port = |udp: &UdpSocket| udp.local_addr().ok().map(|at| at.port());
        let (rooms, waiting) = (Rooms::new(options.limits), HashMap::new());
        let shared = Arc::new(Shared {
            start: Instant::now(),
            stun: udp.as_ref().and_then(port),
            state: Mutex::new(State { rooms, waiting }),
        });
        let Options {
            behind_proxy,
            refuse_pages,
            ..
        } = options;
        let connections = options.limits.connections;
        Ok(Self {
            tcp,
            udp,
            behind_proxy,
            refuse_pages,
            connections,
            shared,
        })
    }

    /// Where it listens, with the port the system chose for port 0.
    ///
    /// # Errors
    /// Returns the [`std::io::Error`] of the system.
    pub fn address(&self) -> std::io::Result<SocketAddr> {
        self.tcp.local_addr()
    }

    /// Answers until the future is dropped, which ends every connection.
    pub async fn run(self) {
        let Self {
            tcp,
            udp,
            behind_proxy,
            refuse_pages,
            connections,
            shared,
        } = self;
        let who = Who {
            behind_proxy,
            refuse_pages,
        };
        let mut peers = JoinSet::new();
        let mut packet = [0; 1500];
        let mut tick = interval(Duration::from_secs(1));
        let mut report = interval(REPORT_EVERY);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                stream = tcp.accept() => match stream {
                    // One that does not fit is closed by dropping it.
                    Ok((stream, from)) => if peers.len() < connections {
                        peers.spawn(serve(stream, from.ip(), who, Arc::clone(&shared)));
                    },
                    Err(error) => {
                        log::warn!("Taking a connection failed: {error}");
                        // Out of file handles it would fail again at once.
                        sleep(Duration::from_millis(100)).await;
                    }
                },
                Some(_) = peers.join_next() => {}
                Some((length, from)) = request(udp.as_ref(), &mut packet) => {
                    if let (Some(udp), Some(answer)) = (&udp, stun::answer(&packet[..length], from)) {
                        let _ = udp.try_send_to(&answer, from);
                    }
                }
                _ = tick.tick() => shared.update(Rooms::tick),
                _ = report.tick() => {
                    let (peers, rooms) = shared.counts();
                    log::info!("{peers} connections, {rooms} rooms");
                }
            }
        }
    }
}

/// The next STUN packet. Windows reports a peer that went away as an error of the socket.
async fn request(udp: Option<&UdpSocket>, packet: &mut [u8]) -> Option<(usize, SocketAddr)> {
    match udp {
        Some(udp) => udp.recv_from(packet).await.ok(),
        None => std::future::pending().await,
    }
}

/// The last address the web server in front added.
fn forwarded(request: &Request) -> Option<IpAddr> {
    let headers = request.headers().get_all("x-forwarded-for");
    let last = headers.iter().next_back()?.to_str().ok()?;
    last.rsplit(',').next()?.trim().parse().ok()
}

/// What tells who comes, as in [`Options`].
#[derive(Clone, Copy)]
struct Who {
    behind_proxy: bool,
    refuse_pages: bool,
}

async fn serve(stream: TcpStream, mut from: IpAddr, who: Who, shared: Arc<Shared>) {
    let behind_proxy = who.behind_proxy;
    // Nothing counts per address before the web server's request told it.
    let early = if behind_proxy {
        None
    } else {
        shared.connect(from)
    };
    if early.is_none() && !behind_proxy {
        return;
    }
    let config = WebSocketConfig::default()
        .read_buffer_size(4 * 1024)
        .write_buffer_size(0)
        .max_message_size(Some(MAX_MESSAGE))
        .max_frame_size(Some(MAX_MESSAGE));
    // Its error type is the library's.
    #[allow(clippy::result_large_err)]
    let look = |request: &Request, response: Response| {
        if who.refuse_pages && request.headers().contains_key("origin") {
            let mut refusal = ErrorResponse::new(None);
            *refusal.status_mut() = StatusCode::FORBIDDEN;
            return Err(refusal);
        }
        if behind_proxy {
            from = forwarded(request).unwrap_or(from);
        }
        Ok(response)
    };
    let accepted = accept_hdr_async_with_config(stream, look, Some(config));
    let Ok(Ok(socket)) = timeout(PATIENCE, accepted).await else {
        return;
    };
    if let Some(peer) = early.or_else(|| shared.connect(from)) {
        exchange(socket, peer).await;
    }
}

/// Moves the messages of `peer` until either side ends the connection.
async fn exchange(mut socket: WebSocketStream<TcpStream>, mut peer: Peer) {
    let mut ping = interval(PING_EVERY);
    let mut heard = Instant::now();
    loop {
        let out = tokio::select! {
            message = peer.messages.recv() => match message {
                Some(text) => Message::text(text),
                None => break,
            },
            _ = ping.tick() => {
                if heard.elapsed() >= SILENT_FOR {
                    break;
                }
                Message::Ping(Vec::new().into())
            }
            message = socket.next() => match message {
                Some(Ok(message)) => {
                    heard = Instant::now();
                    match message {
                        Message::Text(text) => {
                            let conn = peer.conn;
                            peer.shared.update(|rooms, now| rooms.receive(conn, &text, now));
                        }
                        Message::Binary(_) | Message::Close(_) => break,
                        _ => {}
                    }
                    continue;
                }
                _ => break,
            },
        };
        if !matches!(timeout(PATIENCE, socket.send(out)).await, Ok(Ok(()))) {
            return;
        }
    }
    let _ = timeout(PATIENCE, socket.close(None)).await;
}
