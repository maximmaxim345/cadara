//! Sockets and connections of the desktop app, on a thread of their own.

use crate::limits::{
    ANSWERING, CONNECTING, GATHERING, LAST_WORDS, LOST, MOST_UNSENT, PATIENCE, PATIENCE_NEARBY,
    SILENT_FOR,
};
use crate::{ConnectionEvent, Ice, ServiceAddress, Wake};
use bytes::BytesMut;
use futures_util::future::{join3, select, select_ok, Either};
use futures_util::{SinkExt, StreamExt};
use joining::{Control, Description};
use rtc::ice::mdns::MulticastDnsMode;
use rustls::{ClientConfig, RootCertStore};
use signaling::{FromService, ToService, MAX_MESSAGE};
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::pin::pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;
use sync::{Channel, Disconnected, Transport};
use tokio::runtime::{Builder, Handle};
use tokio::sync::{mpsc, oneshot, watch, Notify};
use tokio::time::{sleep, timeout, Instant};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{connect_async_tls_with_config, Connector};
use webrtc::data_channel::{DataChannel, DataChannelEvent, RTCDataChannelInit};
use webrtc::peer_connection::turn_tls::{TurnTlsConfig, TurnTlsTrust};
use webrtc::peer_connection::{
    PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCConfigurationBuilder,
    RTCIceGatheringState, RTCIceServer, RTCPeerConnectionState, RTCSessionDescription,
    SettingEngineBuilder,
};

/// Without a sign of life for this long a connection counts as disturbed.
const DISTURBED: Duration = Duration::from_secs(5);
const READY_BELOW: usize = MOST_UNSENT / 2;
/// Messages that wait for the app. `WebRTC` keeps about 500 more, and then the other side waits.
const WAITING: usize = 16;

/// The thread all connections of this device run on. It ends with the last of them.
#[derive(Clone)]
pub struct Network(Arc<Running>);

struct Running {
    handle: Handle,
    /// Dropped to end the thread.
    _stop: oneshot::Sender<()>,
    /// Held by everything that still has to finish.
    busy: mpsc::WeakSender<()>,
    wake: Wake,
    /// The addresses connections start from.
    from: Vec<IpAddr>,
    tls: OnceLock<Arc<RootCertStore>>,
    /// Hears when the thread ended.
    ended: Arc<Mutex<std::sync::mpsc::Receiver<()>>>,
}

impl Network {
    /// Starts the thread.
    ///
    /// # Errors
    /// Returns the [`std::io::Error`] of a system that gives no thread.
    pub fn new(wake: Wake) -> std::io::Result<Self> {
        let any: [IpAddr; 2] = [Ipv4Addr::UNSPECIFIED.into(), Ipv6Addr::UNSPECIFIED.into()];
        // Some systems have only one of the two, and `WebRTC` makes no connection without all.
        let has = |ip: &IpAddr| UdpSocket::bind((*ip, 0)).is_ok();
        Self::from(wake, any.into_iter().filter(has).collect())
    }

    /// One whose connections stay within this device, for tests.
    ///
    /// # Errors
    /// Returns the [`std::io::Error`] of a system that gives no thread.
    pub fn within_this_device(wake: Wake) -> std::io::Result<Self> {
        Self::from(wake, vec![Ipv4Addr::LOCALHOST.into()])
    }

    fn from(wake: Wake, from: Vec<IpAddr>) -> std::io::Result<Self> {
        let runtime = Builder::new_current_thread().enable_all().build()?;
        let handle = runtime.handle().clone();
        let (stop, stopped) = oneshot::channel::<()>();
        let (busy, mut all_done) = mpsc::channel::<()>(1);
        let weak = busy.downgrade();
        let (ends, ended) = std::sync::mpsc::channel::<()>();
        let thread = std::thread::Builder::new().name("connections".to_owned());
        thread.spawn(move || {
            let _ends = ends;
            runtime.block_on(async {
                let _ = stopped.await;
                drop(busy);
                let _ = timeout(LAST_WORDS * 2, all_done.recv()).await;
            });
            // Not later for a host name that is still being looked up.
            runtime.shutdown_background();
        })?;
        Ok(Self(Arc::new(Running {
            handle,
            _stop: stop,
            busy: weak,
            wake,
            from,
            tls: OnceLock::new(),
            ended: Arc::new(Mutex::new(ended)),
        })))
    }

    /// Waits shortly until all that dropped connections still send is sent, before the app ends.
    /// The caller dropped everything else that is on this network.
    pub fn finish(self) {
        let ended = Arc::clone(&self.0.ended);
        drop(self);
        let ended = ended.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = ended.recv_timeout(LAST_WORDS * 2);
    }

    /// Has the app pump again.
    pub(crate) fn wake(&self) {
        (self.0.wake)();
    }

    /// Whether it was made with [`Network::within_this_device`].
    pub(crate) fn is_within_this_device(&self) -> bool {
        self.0.from.iter().any(IpAddr::is_loopback)
    }

    /// What has the app pump again.
    pub(crate) fn waker(&self) -> Wake {
        Arc::clone(&self.0.wake)
    }

    pub(crate) fn spawn(&self, work: impl Future<Output = ()> + Send + 'static) {
        let busy = self.0.busy.upgrade();
        self.0.handle.spawn(async move {
            work.await;
            drop(busy);
        });
    }

    /// The certificates this system trusts.
    fn trusted(&self) -> Arc<RootCertStore> {
        let read = || {
            let mut roots = RootCertStore::empty();
            let found = rustls_native_certs::load_native_certs();
            for error in &found.errors {
                log::warn!("A certificate of the system can't be read: {error}");
            }
            roots.add_parsable_certificates(found.certs);
            Arc::new(roots)
        };
        Arc::clone(self.0.tls.get_or_init(read))
    }
}

/// A connection to a signaling service. Dropping it closes it.
pub struct Socket {
    incoming: mpsc::Receiver<FromService>,
    outgoing: mpsc::UnboundedSender<ToService>,
    _network: Network,
}

impl Socket {
    #[must_use]
    pub fn new(network: &Network, address: &ServiceAddress) -> Self {
        Self::to(network, std::slice::from_ref(address), PATIENCE)
    }

    /// Connects to the first of the `addresses` of a host on the local network that answers.
    pub(crate) fn nearby(network: &Network, addresses: &[ServiceAddress]) -> Self {
        Self::to(network, addresses, PATIENCE_NEARBY)
    }

    fn to(network: &Network, addresses: &[ServiceAddress], patience: Duration) -> Self {
        let addresses = addresses.to_vec();
        let (to_app, incoming) = mpsc::channel(WAITING);
        let (outgoing, from_app) = mpsc::unbounded_channel();
        let wake = network.waker();
        // Reading the certificates takes a moment, so the thread does it.
        let weak = Arc::downgrade(&network.0);
        network.spawn(async move {
            let Some(running) = weak.upgrade() else {
                return;
            };
            let roots = Network(running).trusted();
            socket(&addresses, patience, roots, to_app, from_app, &wake).await;
            wake();
        });
        Self {
            incoming,
            outgoing,
            _network: network.clone(),
        }
    }

    /// Sends a message, also while it is still connecting.
    pub fn send(&self, message: ToService) {
        // A closed one tells it with the next `receive`.
        let _ = self.outgoing.send(message);
    }

    /// The next message that arrived, `None` when there is none now.
    ///
    /// # Errors
    /// Returns [`Disconnected`] when the service can't be reached or the connection is lost.
    pub fn receive(&mut self) -> Result<Option<FromService>, Disconnected> {
        match self.incoming.try_recv() {
            Ok(message) => Ok(Some(message)),
            Err(mpsc::error::TryRecvError::Empty) => Ok(None),
            Err(mpsc::error::TryRecvError::Disconnected) => Err(Disconnected),
        }
    }
}

// Its key exchange is no secret to a quantum computer of later days. What passes the service is
// sealed by `joining`, and the alternatives need more C code than `ring`.
#[allow(deprecated)]
fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

async fn socket(
    addresses: &[ServiceAddress],
    patience: Duration,
    roots: Arc<RootCertStore>,
    to_app: mpsc::Sender<FromService>,
    mut from_app: mpsc::UnboundedReceiver<ToService>,
    wake: &Wake,
) {
    let tls = ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .expect("ring has the default versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    let limits = WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE))
        .max_frame_size(Some(MAX_MESSAGE));
    let tls = Connector::Rustls(Arc::new(tls));
    let connect = select_ok(addresses.iter().map(|address| {
        let (tls, limits) = (Some(tls.clone()), Some(limits));
        Box::pin(connect_async_tls_with_config(
            address.as_str(),
            limits,
            true,
            tls,
        ))
    }));
    let connected = tokio::select! {
        biased;
        () = to_app.closed() => return,
        connected = timeout(patience, connect) => connected,
    };
    let Ok(Ok(((mut stream, _), _))) = connected else {
        // Its error may name the address.
        log::info!("The signaling service can't be reached.");
        return;
    };
    // Another server may take the connection too, and then say anything or nothing.
    let hello = async {
        loop {
            match stream.next().await {
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                Some(Ok(Message::Text(text))) => return FromService::parse(&text).ok(),
                _ => return None,
            }
        }
    };
    let hello = tokio::select! {
        hello = timeout(patience, hello) => hello.ok().flatten(),
        () = to_app.closed() => return,
    };
    let Some(hello @ FromService::Hello { .. }) = hello else {
        log::info!("What answers is no signaling service.");
        return;
    };
    let _ = to_app.send(hello).await;
    wake();
    let mut silent_at = Instant::now() + SILENT_FOR;
    loop {
        tokio::select! {
            message = stream.next() => {
                silent_at = Instant::now() + SILENT_FOR;
                match message {
                    Some(Ok(Message::Text(text))) => {
                        // One of a later version, which this one can do without.
                        let Ok(message) = FromService::parse(&text) else { continue };
                        if to_app.send(message).await.is_err() {
                            break;
                        }
                        wake();
                    }
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                    _ => break,
                }
            }
            message = from_app.recv() => {
                let Some(message) = message else { break };
                // A dropped host can still have opens queued ahead of its final closes.
                if to_app.is_closed() && matches!(message, ToService::Open { .. }) {
                    continue;
                }
                let message = Message::text(message.to_json());
                if !matches!(timeout(PATIENCE, stream.send(message)).await, Ok(Ok(()))) {
                    break;
                }
            }
            () = tokio::time::sleep_until(silent_at) => break,
        }
    }
    let _ = timeout(LAST_WORDS, stream.close(None)).await;
}

/// A direct connection to another device. Dropping it sends what was given to it and closes it.
pub struct Connection {
    events: mpsc::Receiver<ConnectionEvent>,
    incoming: mpsc::Receiver<(Channel, Vec<u8>)>,
    /// Reliable, unsaved and control.
    outgoing: [mpsc::UnboundedSender<Vec<u8>>; 3],
    answer: Option<oneshot::Sender<Description>>,
    unsent: Arc<AtomicUsize>,
    /// An event that waits until the messages before it are read.
    held: Option<ConnectionEvent>,
    /// Whether `Closed` was taken.
    told: bool,
    network: Network,
}

/// What the task of a connection has of it.
struct Ends {
    events: mpsc::Sender<ConnectionEvent>,
    incoming: mpsc::Sender<(Channel, Vec<u8>)>,
    outgoing: [mpsc::UnboundedReceiver<Vec<u8>>; 3],
    unsent: Arc<AtomicUsize>,
    wake: Wake,
}

impl Connection {
    /// Starts a connection. Its description goes to the other device, whose answer comes to
    /// [`Connection::accept`].
    #[must_use]
    pub fn offer(network: &Network, ice: Ice) -> Self {
        Self::start(network, ice, None)
    }

    /// Answers the `offer` of another device with a description of this side.
    #[must_use]
    pub fn answer(network: &Network, ice: Ice, offer: Description) -> Self {
        Self::start(network, ice, Some(offer))
    }

    fn start(network: &Network, ice: Ice, offer: Option<Description>) -> Self {
        let (to_events, events) = mpsc::channel(WAITING);
        let (to_incoming, incoming) = mpsc::channel(WAITING);
        let (reliable, from_reliable) = mpsc::unbounded_channel();
        let (unsaved, from_unsaved) = mpsc::unbounded_channel();
        let (control, from_control) = mpsc::unbounded_channel();
        let (to_answer, answer) = oneshot::channel();
        let unsent = Arc::new(AtomicUsize::new(0));
        let wake = Arc::clone(&network.0.wake);
        let ends = Ends {
            events: to_events,
            incoming: to_incoming,
            outgoing: [from_reliable, from_unsaved, from_control],
            unsent: Arc::clone(&unsent),
            wake: Arc::clone(&wake),
        };
        let from = network.0.from.clone();
        let weak = Arc::downgrade(&network.0);
        network.spawn(async move {
            // Only an encrypted relay needs the certificates.
            let relay = ice.relay.as_ref();
            let secure = relay.is_some_and(|relay| relay.address.starts_with("turns:"));
            let roots = weak.upgrade().filter(|_| secure);
            let roots = roots.map(|running| Network(running).trusted());
            let work = Box::pin(connection(&from, &ice, roots, offer, answer, ends));
            if work.await.is_err() {
                // Its error may quote the description.
                log::info!("A connection to another device was not made.");
            }
            // The queues of the app ended with it, which means `Closed`.
            wake();
        });
        Self {
            events,
            incoming,
            outgoing: [reliable, unsaved, control],
            answer: Some(to_answer),
            unsent,
            held: None,
            told: false,
            network: network.clone(),
        }
    }

    /// Takes the other side's answer to the description of this one.
    pub fn accept(&mut self, answer: Description) {
        if let Some(to) = self.answer.take() {
            let _ = to.send(answer);
        }
    }

    /// What happened, `None` when there is nothing new. `Control` and `Closed` come after every
    /// message for the sync crate that arrived before them was read, since they may end it.
    pub fn event(&mut self) -> Option<ConnectionEvent> {
        self.next_event(true)
    }

    /// Like [`Connection::event`], but only waits for the messages when they are `wanted`.
    pub(crate) fn next_event(&mut self, wanted: bool) -> Option<ConnectionEvent> {
        let event = match self.held.take() {
            Some(event) => event,
            None => match self.events.try_recv() {
                Ok(event) => event,
                Err(mpsc::error::TryRecvError::Disconnected) if !self.told => {
                    self.told = true;
                    ConnectionEvent::Closed
                }
                Err(_) => return None,
            },
        };
        let may_end = matches!(event, ConnectionEvent::Control(_) | ConnectionEvent::Closed);
        if wanted && may_end && self.has_message() {
            self.held = Some(event);
            return None;
        }
        Some(event)
    }

    /// Sends a message of `joining`.
    pub fn send_control(&self, message: &Control) {
        // A closed one tells it with an event.
        let _ = self.give(2, message.as_bytes().to_vec());
    }

    /// Whether a message for the sync crate waits.
    #[must_use]
    pub fn has_message(&self) -> bool {
        !self.incoming.is_empty()
    }

    fn give(&self, channel: usize, message: Vec<u8>) -> Result<(), Disconnected> {
        let length = message.len();
        self.unsent.fetch_add(length, Ordering::Relaxed);
        self.outgoing[channel]
            .send(message)
            .map_err(|_| Disconnected)
    }
}

impl Transport for Connection {
    fn ready(&mut self) -> bool {
        self.unsent.load(Ordering::Relaxed) < READY_BELOW
    }

    fn send(&mut self, channel: Channel, message: Vec<u8>) -> Result<(), Disconnected> {
        match channel {
            Channel::Reliable => self.give(0, message),
            // It may get lost anyway, and a newer one follows.
            Channel::Unsaved if !self.ready() => Ok(()),
            Channel::Unsaved => self.give(1, message),
        }
    }

    fn receive(&mut self) -> Result<Option<(Channel, Vec<u8>)>, Disconnected> {
        match self.incoming.try_recv() {
            Ok(message) => {
                // The caller may stop here, and what waits rang before.
                if self.held.is_some() || self.has_message() {
                    self.network.wake();
                }
                Ok(Some(message))
            }
            Err(mpsc::error::TryRecvError::Empty) => Ok(None),
            Err(mpsc::error::TryRecvError::Disconnected) => Err(Disconnected),
        }
    }
}

type Failed = webrtc::error::Error;

/// Tells what `WebRTC` does.
struct Watcher {
    gathered: watch::Sender<bool>,
    state: watch::Sender<RTCPeerConnectionState>,
    /// The other side opened a channel.
    opens: watch::Sender<bool>,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for Watcher {
    async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
        let gathered = state == RTCIceGatheringState::Complete;
        self.gathered.send_replace(gathered);
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        self.state.send_replace(state);
    }

    /// Both sides know their channels, so no app of ours opens another. Each would stay in memory
    /// with its name.
    async fn on_data_channel(&self, _channel: Arc<dyn DataChannel>) {
        self.opens.send_replace(true);
    }
}

fn configuration(ice: &Ice) -> webrtc::peer_connection::RTCConfiguration {
    let stun = ice.stun.iter().map(|stun| RTCIceServer {
        urls: vec![stun.clone()],
        ..Default::default()
    });
    let relay = ice.relay.iter().map(|relay| RTCIceServer {
        urls: vec![relay.address.clone()],
        username: relay.user.clone(),
        credential: relay.password.clone(),
    });
    let servers = stun.chain(relay).collect();
    let configuration = RTCConfigurationBuilder::new();
    configuration.with_ice_servers(servers).build()
}

async fn build(
    from: &[IpAddr],
    ice: &Ice,
    roots: Option<Arc<RootCertStore>>,
    watcher: Watcher,
) -> Result<impl PeerConnection, Failed> {
    let within_this_device = from.iter().any(IpAddr::is_loopback);
    let mut engine = SettingEngineBuilder::new()
        .with_ice_timeouts(Some(DISTURBED), Some(LOST), None)
        // The other side may start seconds later, once it has the answer.
        .with_ice_connection_attempts(None, Some(100))
        .with_include_loopback_candidate(within_this_device);
    if within_this_device {
        // It asks the local network for the `.local` names that browsers put in place of addresses.
        engine = engine.with_multicast_dns_mode(MulticastDnsMode::Disabled);
    }
    if let Some(roots) = roots {
        let trust = TurnTlsTrust::Roots(roots);
        match TurnTlsConfig::with_crypto_provider(trust, provider()) {
            Ok(tls) => engine = engine.with_turn_tls(tls),
            Err(error) => log::warn!("No encrypted relay: {error}"),
        }
    }
    let from = from.iter().map(|ip| SocketAddr::new(*ip, 0)).collect();
    let builder = PeerConnectionBuilder::new()
        .with_configuration(configuration(ice))
        .with_setting_engine(engine.build())
        .with_handler(Arc::new(watcher))
        .with_udp_addrs(from)
        .with_data_channel_send_buffer_limit(MOST_UNSENT / 2);
    Box::pin(builder.build()).await
}

/// Runs one connection until either side ends it.
async fn connection(
    from: &[IpAddr],
    ice: &Ice,
    roots: Option<Arc<RootCertStore>>,
    offer: Option<Description>,
    answer: oneshot::Receiver<Description>,
    ends: Ends,
) -> Result<(), Failed> {
    if ends.events.is_closed() && ends.unsent.load(Ordering::Relaxed) == 0 {
        return Ok(());
    }
    let (gathered, mut is_gathered) = watch::channel(false);
    let (state, mut is_state) = watch::channel(RTCPeerConnectionState::New);
    let (opens, mut has_opened) = watch::channel(false);
    let watcher = Watcher {
        gathered,
        state,
        opens,
    };
    let peer = Box::pin(build(from, ice, roots, watcher)).await?;
    let events = ends.events.clone();
    let unsent = Arc::clone(&ends.unsent);
    let status = is_state.clone();
    let work = async {
        // Both sides know the channels, so none has to be announced.
        let channel = |id, unreliable: bool| RTCDataChannelInit {
            negotiated: Some(id),
            ordered: !unreliable,
            max_retransmits: unreliable.then_some(0),
            ..Default::default()
        };
        let reliable = peer.create_data_channel("reliable", Some(channel(0, false)));
        let channels = [
            reliable.await?,
            peer.create_data_channel("unsaved", Some(channel(1, true)))
                .await?,
            peer.create_data_channel("control", Some(channel(2, false)))
                .await?,
        ];
        let offers = offer.is_none();
        let own = if let Some(Description(offer)) = offer {
            let offer = RTCSessionDescription::offer(offer)?;
            peer.set_remote_description(offer).await?;
            peer.create_answer(None).await?
        } else {
            peer.create_offer(None).await?
        };
        peer.set_local_description(own).await?;
        let _ = timeout(GATHERING, is_gathered.wait_for(|gathered| *gathered)).await;
        let own = peer.local_description().await;
        let own = own.ok_or(Failed::ErrPeerConnLocalDescriptionNil)?;
        let own = ConnectionEvent::Described(Description(own.sdp));
        let _ = ends.events.send(own).await;
        (ends.wake)();
        if offers {
            // Without an answer the other device is gone, or the user gave up.
            let Ok(Ok(Description(answer))) = timeout(ANSWERING, answer).await else {
                return Ok(());
            };
            let answer = RTCSessionDescription::answer(answer)?;
            peer.set_remote_description(answer).await?;
        }
        talk(&channels, &mut is_state, &mut has_opened, ends).await;
        Ok(())
    };
    // Drain already connected peers or queued messages, but do not continue gathering
    // addresses or negotiating a connection the app has abandoned.
    let result = match select(pin!(events.closed()), pin!(work)).await {
        Either::Right((result, _)) => result,
        Either::Left(((), work))
            if *status.borrow() == RTCPeerConnectionState::Connected
                || unsent.load(Ordering::Relaxed) != 0 =>
        {
            timeout(LAST_WORDS, work).await.unwrap_or(Ok(()))
        }
        Either::Left(_) => Ok(()),
    };
    let _ = peer.close().await;
    result
}

/// Moves messages both ways until the connection is lost, the other side `opens` a channel of its
/// own or the app dropped it.
async fn talk(
    channels: &[Arc<dyn DataChannel>; 3],
    state: &mut watch::Receiver<RTCPeerConnectionState>,
    opens: &mut watch::Receiver<bool>,
    ends: Ends,
) {
    let Ends {
        events,
        incoming,
        outgoing: [reliable, unsaved, control],
        unsent,
        wake,
    } = ends;
    let lost = async {
        let lost = |state: &RTCPeerConnectionState| {
            use RTCPeerConnectionState::{Closed, Failed};
            matches!(state, Closed | Failed)
        };
        let (state, opens) = (
            pin!(state.wait_for(lost)),
            pin!(opens.wait_for(|opens| *opens)),
        );
        let _ = select(state, opens).await;
    };
    let opened = async {
        for channel in channels {
            loop {
                match channel.poll().await {
                    Some(DataChannelEvent::OnOpen) => break,
                    Some(_) => {}
                    None => return false,
                }
            }
        }
        true
    };
    let opened = timeout(CONNECTING, opened);
    let mut lost = pin!(lost);
    match select(pin!(opened), &mut lost).await {
        Either::Left((Ok(true), _)) => {}
        _ => return,
    }
    if events.send(ConnectionEvent::Open).await.is_err() {
        return;
    }
    wake();

    let [on_reliable, on_unsaved, on_control] = channels;
    let ended = Notify::new();
    // What arrived before one channel ended still reaches the app.
    let over = async {
        ended.notified().await;
        sleep(LAST_WORDS).await;
    };
    let read = join3(
        read(
            on_reliable,
            |bytes| incoming.send((Channel::Reliable, bytes)),
            &wake,
            &ended,
        ),
        read(
            on_unsaved,
            |bytes| incoming.send((Channel::Unsaved, bytes)),
            &wake,
            &ended,
        ),
        read(
            on_control,
            |bytes| events.send(ConnectionEvent::Control(bytes)),
            &wake,
            &ended,
        ),
    );
    let write = join3(
        write(on_reliable, reliable, &unsent, &wake, &ended),
        write(on_unsaved, unsaved, &unsent, &wake, &ended),
        write(on_control, control, &unsent, &wake, &ended),
    );
    let (read, write, over) = (pin!(read), pin!(write), pin!(over));
    let _ = select(select(read, over), select(write, lost)).await;
}

/// Hands what arrives on `channel` to `to` until either of the two ends. `WebRTC` drops a message
/// above 64 KiB, which is also the most a peer sends.
async fn read<F, E>(
    channel: &Arc<dyn DataChannel>,
    to: impl Fn(Vec<u8>) -> F,
    wake: &Wake,
    ended: &Notify,
) where
    F: Future<Output = Result<(), E>>,
{
    while let Some(event) = channel.poll().await {
        match event {
            DataChannelEvent::OnMessage(message) => {
                if to(message.data.to_vec()).await.is_err() {
                    // The app is gone, but its last words may still be on the way.
                    return std::future::pending().await;
                }
                wake();
            }
            DataChannelEvent::OnClose => break,
            _ => {}
        }
    }
    ended.notify_one();
}

/// Sends what comes from the app until it dropped the connection and everything arrived.
async fn write(
    channel: &Arc<dyn DataChannel>,
    mut from_app: mpsc::UnboundedReceiver<Vec<u8>>,
    unsent: &AtomicUsize,
    wake: &Wake,
    ended: &Notify,
) {
    while let Some(message) = from_app.recv().await {
        let length = message.len();
        if channel.send(BytesMut::from(&message[..])).await.is_err() {
            // A connection without one of its channels is lost.
            ended.notify_one();
        }
        let before = unsent.fetch_sub(length, Ordering::Relaxed);
        if before >= READY_BELOW && before - length < READY_BELOW {
            wake();
        }
    }
    let _ = timeout(LAST_WORDS, async {
        while channel
            .outstanding_bytes()
            .await
            .is_ok_and(|bytes| bytes > 0)
        {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
}
