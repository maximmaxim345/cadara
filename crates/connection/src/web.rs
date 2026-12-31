//! Sockets and connections of the web app, over the `WebSocket` and `WebRTC` of its browser.
// A page has one thread.
#![allow(clippy::future_not_send)]

use crate::limits::{
    ANSWERING, CONNECTING, GATHERING, LAST_WORDS, LOST, MOST_UNSENT, PATIENCE, SILENT_FOR,
};
use crate::{ConnectionEvent, Ice, ServiceAddress, Wake};
use joining::{Control, Description};
use js_sys::{Array, ArrayBuffer, Date, Uint8Array};
use signaling::{Claim, FromService, Room, ToService, MAX_MESSAGE};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;
use sync::{Channel, Disconnected, Transport, MAX_FRAME};
use uuid::Uuid;
use wasm_bindgen::convert::FromWasmAbi;
use wasm_bindgen::prelude::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{spawn_local, JsFuture};
use web_sys::{
    Event, MessageEvent, RtcConfiguration, RtcDataChannel, RtcDataChannelInit, RtcDataChannelState,
    RtcDataChannelType, RtcIceGatheringState, RtcIceServer, RtcPeerConnection,
    RtcPeerConnectionState, RtcSdpType, RtcSessionDescriptionInit, WebSocket, Window,
};

/// How often to ask a service for a sign of life. A page doesn't see its pings.
const ASK_EVERY: Duration = Duration::from_secs(30);
/// A page can't make the other side wait. With more messages than this waiting for the app, a
/// socket ends.
const MOST_MESSAGES: usize = 256;
/// The same for the bytes of a connection, where each message counts `EACH` more.
const MOST_UNREAD: usize = 64 * 1024 * 1024;
const EACH: usize = 64;
/// The same from somebody a host has not let in, who has only a request to send.
const MOST_UNREAD_OF_A_STRANGER: usize = 1024 * 1024;

/// What all connections of this page share.
#[derive(Clone)]
pub struct Network(Wake);

impl Network {
    /// # Errors
    /// Returns an [`std::io::Error`] in a worker, which has no `WebRTC`.
    pub fn new(wake: Wake) -> std::io::Result<Self> {
        web_sys::window().ok_or(std::io::ErrorKind::Unsupported)?;
        Ok(Self(wake))
    }

    /// Has the app pump again.
    pub(crate) fn wake(&self) {
        ring(&self.0);
    }
}

fn window() -> Window {
    web_sys::window().expect("`Network::new` found it")
}

/// A browser can't look around on the local network, so there is none.
pub struct Search(std::convert::Infallible);

impl Search {
    pub(crate) const fn found(&mut self) -> Option<Found> {
        match self.0 {}
    }
}

/// What a [`Search`] finds natively.
pub struct Found {
    pub name: String,
    pub addresses: Vec<ServiceAddress>,
}

/// Wakes the app in a task of its own, since it may be in the middle of a pump.
fn ring(wake: &Wake) {
    let wake = Wake::clone(wake);
    spawn_local(async move { wake() });
}

/// A function for the browser that calls `call` as long as something else holds `on`.
fn weak<T: 'static, E: FromWasmAbi + 'static>(
    on: &Rc<T>,
    call: fn(&Rc<T>, E),
) -> Closure<dyn FnMut(E)> {
    let on = Rc::downgrade(on);
    Closure::new(move |event| {
        if let Some(on) = on.upgrade() {
            call(&on, event);
        }
    })
}

/// Calls something again and again until it is dropped, also by what it calls.
struct Timer {
    id: i32,
    _call: Closure<dyn FnMut()>,
}

impl Timer {
    fn every(time: Duration, call: impl FnMut() + 'static) -> Self {
        let call = Closure::<dyn FnMut()>::new(call);
        let time = i32::try_from(time.as_millis()).expect("all times are short");
        let function = call.as_ref().unchecked_ref();
        let id = window().set_interval_with_callback_and_timeout_and_arguments_0(function, time);
        Self {
            id: id.expect("a page has timers"),
            _call: call,
        }
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        window().clear_interval_with_handle(self.id);
    }
}

/// A connection to a signaling service. Dropping it closes it.
pub struct Socket {
    line: Rc<ServiceLine>,
    _calls: [Closure<dyn FnMut(Event)>; 2],
    _messages: Closure<dyn FnMut(MessageEvent)>,
}

struct ServiceLine {
    wake: Wake,
    /// `None` for an address the browser lets no page call.
    socket: Option<WebSocket>,
    state: RefCell<ServiceState>,
}

#[derive(Default)]
struct ServiceState {
    incoming: VecDeque<FromService>,
    /// Waits until it is connected.
    outgoing: Vec<ToService>,
    connected: bool,
    timer: Option<Timer>,
    /// In milliseconds of a clock that goes on while the device sleeps.
    heard: f64,
    /// Opened again and again so the service answers. Its name is random, so nobody else has it.
    probe: Option<Room>,
    lost: bool,
}

impl Socket {
    /// Only a host on the local network has several, which a browser doesn't look for.
    pub(crate) fn nearby(network: &Network, addresses: &[ServiceAddress]) -> Self {
        Self::new(network, &addresses[0])
    }

    #[must_use]
    pub fn new(network: &Network, address: &ServiceAddress) -> Self {
        let line = Rc::new(ServiceLine {
            wake: Wake::clone(&network.0),
            socket: WebSocket::new(address.as_str()).ok(),
            state: RefCell::default(),
        });
        let calls = [
            weak(&line, |line, _| line.connected()),
            weak(&line, |line, _| line.lose()),
        ];
        let messages = weak(&line, ServiceLine::message);
        if let Some(socket) = &line.socket {
            socket.set_onopen(Some(calls[0].as_ref().unchecked_ref()));
            socket.set_onclose(Some(calls[1].as_ref().unchecked_ref()));
            socket.set_onmessage(Some(messages.as_ref().unchecked_ref()));
            // Ends it unless a service greets before.
            line.every(PATIENCE, |line| line.lose());
        } else {
            line.lose();
        }
        Self {
            line,
            _calls: calls,
            _messages: messages,
        }
    }

    /// Sends a message, also while it is still connecting.
    pub fn send(&self, message: ToService) {
        self.line.send(message);
    }

    /// The next message that arrived, `None` when there is none now.
    ///
    /// # Errors
    /// Returns [`Disconnected`] when the service can't be reached or the connection is lost.
    pub fn receive(&mut self) -> Result<Option<FromService>, Disconnected> {
        let mut state = self.line.state.borrow_mut();
        match state.incoming.pop_front() {
            None if state.lost => Err(Disconnected),
            message => Ok(message),
        }
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        if let Some(socket) = &self.line.socket {
            socket.set_onopen(None);
            socket.set_onclose(None);
            socket.set_onmessage(None);
            // What was sent still arrives.
            let _ = socket.close();
        }
    }
}

impl ServiceLine {
    fn every(self: &Rc<Self>, time: Duration, call: fn(&Rc<Self>)) {
        let line = Rc::downgrade(self);
        let timer = Timer::every(time, move || line.upgrade().iter().for_each(call));
        let old = self.state.borrow_mut().timer.replace(timer);
        drop(old);
    }

    fn connected(&self) {
        let mut state = self.state.borrow_mut();
        state.connected = true;
        let waiting = std::mem::take(&mut state.outgoing);
        drop(state);
        for message in waiting {
            self.send(message);
        }
    }

    fn send(&self, message: ToService) {
        let mut state = self.state.borrow_mut();
        if !state.connected {
            state.outgoing.push(message);
        } else if let Some(socket) = &self.socket {
            // A closed one tells it with the next `receive`.
            let _ = socket.send_with_str(&message.to_json());
        }
    }

    // The function the browser calls hands it over.
    #[allow(clippy::needless_pass_by_value)]
    fn message(self: &Rc<Self>, event: MessageEvent) {
        let Some(text) = event.data().as_string() else {
            self.lose();
            return;
        };
        let mut state = self.state.borrow_mut();
        if state.lost {
            return;
        }
        state.heard = Date::now();
        let too_long = text.len() > MAX_MESSAGE;
        // One of a later version, which this one can do without.
        let message = FromService::parse(&text).ok();
        let first = state.probe.is_none();
        let greeting = matches!(message, Some(FromService::Hello { .. }));
        if too_long || first && !greeting || state.incoming.len() >= MOST_MESSAGES {
            drop(state);
            self.lose();
            return;
        }
        match message {
            Some(FromService::Opened { room } | FromService::Busy { room })
                if state.probe.as_ref() == Some(&room) =>
            {
                return;
            }
            Some(message) => state.incoming.push_back(message),
            None => return,
        }
        if first {
            state.probe = Some(random_name());
        }
        drop(state);
        if first {
            self.every(ASK_EVERY, Self::ask);
        }
        ring(&self.wake);
    }

    /// Looks whether the service still answers, and asks it again.
    fn ask(self: &Rc<Self>) {
        let mut state = self.state.borrow_mut();
        // The clock may have been set back.
        state.heard = state.heard.min(Date::now());
        let silent = Date::now() - state.heard;
        let probe = state.probe.clone();
        drop(state);
        if silent >= SILENT_FOR.as_secs_f64() * 1000.0 {
            self.lose();
        } else if let Some(room) = probe {
            let claim: Claim = random_name();
            self.send(ToService::Open {
                room: room.clone(),
                claim,
            });
            self.send(ToService::Close { room });
        }
    }

    fn lose(&self) {
        let mut state = self.state.borrow_mut();
        state.lost = true;
        let timer = state.timer.take();
        drop(state);
        drop(timer);
        if let Some(socket) = &self.socket {
            let _ = socket.close();
        }
        ring(&self.wake);
    }
}

/// A random name of 128 bits in hex.
fn random_name<T: TryFrom<String>>() -> T {
    let name = T::try_from(Uuid::new_v4().simple().to_string());
    name.ok().expect("the type is for 128 bits in hex")
}

/// A direct connection to another device. Dropping it sends what was given to it and closes it.
pub struct Connection {
    line: Rc<Line>,
    /// Whether the other side's answer is still to come.
    asks: bool,
}

struct Line {
    wake: Wake,
    /// What the browser made of it, unless that failed.
    peer: OnceCell<Peer>,
    most_unread: Cell<usize>,
    state: RefCell<State>,
}

#[derive(Default)]
struct State {
    events: VecDeque<ConnectionEvent>,
    incoming: VecDeque<(Channel, Vec<u8>)>,
    unread: usize,
    /// A task that has the app pump again is on its way.
    ringing: bool,
    /// Messages of `joining` that arrived before `Open`.
    early: Vec<Vec<u8>>,
    /// Reliable, unsaved and control.
    outgoing: [VecDeque<Vec<u8>>; 3],
    /// How long the step it is at may take.
    timer: Option<Timer>,
    stage: Stage,
    /// The app dropped the connection.
    left: bool,
    /// The other side closed one of the channels, so it ends soon.
    closing: bool,
}

/// How far a connection is.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    New,
    Described,
    Open,
    Over,
}

struct Peer {
    connection: RtcPeerConnection,
    channels: [RtcDataChannel; 3],
    _calls: Vec<Closure<dyn FnMut(Event)>>,
    _messages: [Closure<dyn FnMut(MessageEvent)>; 3],
}

impl Drop for Peer {
    fn drop(&mut self) {
        for channel in &self.channels {
            channel.set_onopen(None);
            channel.set_onclose(None);
            channel.set_onbufferedamountlow(None);
            channel.set_onmessage(None);
        }
        self.connection.set_onconnectionstatechange(None);
        self.connection.set_onicegatheringstatechange(None);
        self.connection.set_ondatachannel(None);
        self.connection.close();
    }
}

impl Peer {
    fn new(line: &Rc<Line>, ice: &Ice) -> Result<Self, JsValue> {
        if ice.relay.as_ref().is_some_and(crate::Relay::needs_password) {
            return Err(JsValue::NULL);
        }
        let connection = RtcPeerConnection::new_with_configuration(&configuration(ice))?;
        // Both sides know the channels, so none has to be announced.
        let channel = |id, name, unreliable: bool| {
            let how = RtcDataChannelInit::new();
            how.set_negotiated(true);
            how.set_id(id);
            how.set_ordered(!unreliable);
            if unreliable {
                how.set_max_retransmits(0);
            }
            let channel = connection.create_data_channel_with_data_channel_dict(name, &how);
            channel.set_binary_type(RtcDataChannelType::Arraybuffer);
            channel.set_buffered_amount_low_threshold(LOW);
            channel
        };
        let channels = [
            channel(0, "reliable", false),
            channel(1, "unsaved", true),
            channel(2, "control", false),
        ];
        let calls = vec![
            weak(line, |line, _| line.look_open()),
            weak(line, |line, _| line.look_closed()),
            weak(line, |line, _| line.drained()),
            weak(line, |line, _| line.look_state()),
            weak(line, |line, _| line.look_gathered()),
            // Both sides know their channels, so no app of ours opens another. Each would stay in
            // memory with its name.
            weak(line, |line, _| line.end()),
        ];
        let messages = [
            weak(line, |line, event| {
                line.message(Some(Channel::Reliable), &event);
            }),
            weak(line, |line, event| {
                line.message(Some(Channel::Unsaved), &event);
            }),
            weak(line, |line, event| line.message(None, &event)),
        ];
        for (channel, message) in channels.iter().zip(&messages) {
            channel.set_onopen(Some(calls[0].as_ref().unchecked_ref()));
            channel.set_onclose(Some(calls[1].as_ref().unchecked_ref()));
            channel.set_onbufferedamountlow(Some(calls[2].as_ref().unchecked_ref()));
            channel.set_onmessage(Some(message.as_ref().unchecked_ref()));
        }
        connection.set_onconnectionstatechange(Some(calls[3].as_ref().unchecked_ref()));
        connection.set_onicegatheringstatechange(Some(calls[4].as_ref().unchecked_ref()));
        connection.set_ondatachannel(Some(calls[5].as_ref().unchecked_ref()));
        Ok(Self {
            connection,
            channels,
            _calls: calls,
            _messages: messages,
        })
    }

    async fn set_remote(&self, kind: RtcSdpType, text: &str) -> Result<(), JsValue> {
        let description = RtcSessionDescriptionInit::new(kind);
        description.set_sdp(text);
        JsFuture::from(self.connection.set_remote_description(&description)).await?;
        Ok(())
    }

    fn are_all(&self, state: RtcDataChannelState) -> bool {
        self.channels
            .iter()
            .all(|channel| channel.ready_state() == state)
    }
}

/// A channel that has at most this many unsent bytes left takes more.
const LOW: u32 = 128 * 1024;

fn configuration(ice: &Ice) -> RtcConfiguration {
    let servers = Array::new();
    if let Some(stun) = &ice.stun {
        let server = RtcIceServer::new();
        server.set_urls_str(stun);
        servers.push(&server);
    }
    if let Some(relay) = &ice.relay {
        let server = RtcIceServer::new();
        server.set_urls_str(&relay.address);
        server.set_username(&relay.user);
        server.set_credential(&relay.password);
        servers.push(&server);
    }
    let configuration = RtcConfiguration::new();
    configuration.set_ice_servers(&servers);
    configuration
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
        let line = Rc::new(Line {
            wake: Wake::clone(&network.0),
            peer: OnceCell::new(),
            most_unread: Cell::new(MOST_UNREAD),
            state: RefCell::default(),
        });
        let asks = offer.is_none();
        line.work(async move |line| line.describe(&ice, offer).await);
        Self { line, asks }
    }

    /// Takes the other side's answer to the description of this one.
    pub fn accept(&mut self, Description(answer): Description) {
        if std::mem::take(&mut self.asks) {
            self.line.within(CONNECTING, Line::end);
            let work = async move |line: Rc<Line>| match line.peer.get() {
                Some(peer) => peer.set_remote(RtcSdpType::Answer, &answer).await,
                None => Err(JsValue::NULL),
            };
            self.line.work(work);
        }
    }

    /// What happened, `None` when there is nothing new. `Control` and `Closed` come once every
    /// message for the sync crate that arrived before them was read, since they may end it.
    pub fn event(&mut self) -> Option<ConnectionEvent> {
        self.next_event(true)
    }

    /// Like [`Connection::event`], but only waits for the messages when they are `wanted`.
    // As natively, where it changes `self`.
    #[allow(clippy::needless_pass_by_ref_mut)]
    pub(crate) fn next_event(&mut self, wanted: bool) -> Option<ConnectionEvent> {
        let mut state = self.line.state.borrow_mut();
        let next = state.events.front();
        let may_end = matches!(
            next,
            Some(ConnectionEvent::Control(_) | ConnectionEvent::Closed)
        );
        if wanted && may_end && !state.incoming.is_empty() {
            return None;
        }
        let event = state.events.pop_front();
        if let Some(ConnectionEvent::Control(message)) = &event {
            state.unread -= message.len() + EACH;
        }
        event
    }

    /// Sends a message of `joining`.
    pub fn send_control(&self, message: &Control) {
        // A closed one tells it with an event.
        let _ = self.line.give(2, message.as_bytes().to_vec());
    }

    /// Whether a message for the sync crate waits.
    #[must_use]
    pub fn has_message(&self) -> bool {
        !self.line.state.borrow().incoming.is_empty()
    }

    /// Whether to take only little of the other side, as long as a host has not let it in.
    pub(crate) fn set_stranger(&self, stranger: bool) {
        self.line.most_unread.set(if stranger {
            MOST_UNREAD_OF_A_STRANGER
        } else {
            MOST_UNREAD
        });
    }
}

impl Transport for Connection {
    fn ready(&mut self) -> bool {
        self.line.ready()
    }

    fn send(&mut self, channel: Channel, message: Vec<u8>) -> Result<(), Disconnected> {
        match channel {
            Channel::Reliable => self.line.give(0, message),
            // It may get lost anyway, and a newer one follows.
            Channel::Unsaved if !self.line.ready() => Ok(()),
            Channel::Unsaved => self.line.give(1, message),
        }
    }

    fn receive(&mut self) -> Result<Option<(Channel, Vec<u8>)>, Disconnected> {
        let mut state = self.line.state.borrow_mut();
        let message = state.incoming.pop_front();
        match &message {
            Some((_, bytes)) => {
                state.unread -= bytes.len() + EACH;
                let more = !state.incoming.is_empty() || !state.events.is_empty();
                if more && !std::mem::replace(&mut state.ringing, true) {
                    // The caller may stop here, and what waits rang before.
                    let line = Rc::clone(&self.line);
                    spawn_local(async move {
                        line.state.borrow_mut().ringing = false;
                        (line.wake)();
                    });
                }
            }
            None if state.stage == Stage::Over => return Err(Disconnected),
            None => {}
        }
        Ok(message)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let line = Rc::clone(&self.line);
        let mut state = line.state.borrow_mut();
        if state.stage == Stage::Over {
            return;
        }
        state.left = true;
        let nothing = state.outgoing.iter().all(VecDeque::is_empty);
        let unused = state.stage != Stage::Open && nothing;
        // It holds the line until it ends, and `end` drops it.
        let held = Rc::clone(&line);
        let timer = Timer::every(LAST_WORDS, move || held.end());
        let old = state.timer.replace(timer);
        drop(state);
        drop(old);
        if unused {
            line.end();
        } else {
            line.flush();
        }
    }
}

impl Line {
    /// Runs `work`, and ends the connection when it fails.
    fn work<F>(self: &Rc<Self>, work: impl FnOnce(Rc<Self>) -> F)
    where
        F: std::future::Future<Output = Result<(), JsValue>> + 'static,
    {
        let line = Rc::clone(self);
        let work = work(Rc::clone(self));
        spawn_local(async move {
            // Its error may quote the description, so nobody hears of it.
            if work.await.is_err() {
                line.end();
            }
        });
    }

    /// Calls `call` unless something else is called after `time` before.
    fn within(self: &Rc<Self>, time: Duration, call: fn(&Rc<Self>)) {
        let mut state = self.state.borrow_mut();
        if state.left || state.stage == Stage::Over {
            return;
        }
        let line = Rc::downgrade(self);
        let timer = Timer::every(time, move || line.upgrade().iter().for_each(call));
        let old = state.timer.replace(timer);
        drop(state);
        drop(old);
    }

    async fn describe(
        self: &Rc<Self>,
        ice: &Ice,
        offer: Option<Description>,
    ) -> Result<(), JsValue> {
        if self.state.borrow().stage == Stage::Over {
            return Ok(());
        }
        let peer = Peer::new(self, ice)?;
        let peer = self.peer.get_or_init(|| peer);
        let own = if let Some(Description(offer)) = offer {
            peer.set_remote(RtcSdpType::Offer, &offer).await?;
            peer.connection.create_answer()
        } else {
            peer.connection.create_offer()
        };
        let own = JsFuture::from(own).await?;
        JsFuture::from(peer.connection.set_local_description(own.unchecked_ref())).await?;
        if self.state.borrow().stage == Stage::New {
            self.within(GATHERING, Self::tell_description);
        }
        self.look_gathered();
        Ok(())
    }

    fn look_gathered(self: &Rc<Self>) {
        let state = self
            .peer
            .get()
            .map(|peer| peer.connection.ice_gathering_state());
        if state == Some(RtcIceGatheringState::Complete) {
            self.tell_description();
        }
    }

    fn tell_description(self: &Rc<Self>) {
        let own = self
            .peer
            .get()
            .and_then(|peer| peer.connection.local_description());
        let mut state = self.state.borrow_mut();
        let Some(own) = own.filter(|_| state.stage == Stage::New) else {
            return;
        };
        state.stage = Stage::Described;
        let offers = own.type_() == RtcSdpType::Offer;
        let own = ConnectionEvent::Described(Description(own.sdp()));
        state.events.push_back(own);
        drop(state);
        self.within(if offers { ANSWERING } else { CONNECTING }, Self::end);
        ring(&self.wake);
    }

    fn look_open(self: &Rc<Self>) {
        let peer = self.peer.get();
        let ready = peer.is_some_and(|peer| peer.are_all(RtcDataChannelState::Open));
        let mut state = self.state.borrow_mut();
        if !ready || matches!(state.stage, Stage::Open | Stage::Over) {
            return;
        }
        state.stage = Stage::Open;
        state.events.push_back(ConnectionEvent::Open);
        let early = std::mem::take(&mut state.early);
        let early = early.into_iter().map(ConnectionEvent::Control);
        state.events.extend(early);
        drop(state);
        self.calm();
        self.flush();
        ring(&self.wake);
    }

    /// Nothing has to happen within some time any more.
    fn calm(&self) {
        let mut state = self.state.borrow_mut();
        let timer = if state.left { None } else { state.timer.take() };
        drop(state);
        drop(timer);
    }

    /// A connection without one of its channels is lost.
    fn look_closed(self: &Rc<Self>) {
        let peer = self.peer.get();
        if peer.is_some_and(|peer| peer.are_all(RtcDataChannelState::Closed)) {
            self.end();
        } else {
            // What arrives on the others still counts.
            self.within(LAST_WORDS, Self::end);
            self.state.borrow_mut().closing = true;
        }
    }

    fn look_state(self: &Rc<Self>) {
        let state = self
            .peer
            .get()
            .map(|peer| peer.connection.connection_state());
        let here = self.state.borrow();
        let open = here.stage == Stage::Open && !here.closing;
        drop(here);
        match state {
            Some(RtcPeerConnectionState::Failed | RtcPeerConnectionState::Closed) => self.end(),
            Some(RtcPeerConnectionState::Disconnected) if open => self.within(LOST, Self::end),
            Some(RtcPeerConnectionState::Connected) if open => self.calm(),
            _ => {}
        }
    }

    /// Takes a message of the other side, for `joining` without a `channel`.
    fn message(self: &Rc<Self>, channel: Option<Channel>, event: &MessageEvent) {
        // No device of ours sends text, or more than `MAX_FRAME`.
        let Ok(bytes) = event.data().dyn_into::<ArrayBuffer>() else {
            return;
        };
        let bytes = Uint8Array::new(&bytes);
        let mut state = self.state.borrow_mut();
        if bytes.length() as usize > MAX_FRAME || state.stage == Stage::Over || state.left {
            return;
        }
        let bytes = bytes.to_vec();
        state.unread += bytes.len() + EACH;
        let full = state.unread > self.most_unread.get();
        match channel {
            Some(channel) => state.incoming.push_back((channel, bytes)),
            None if state.stage == Stage::Open => {
                state.events.push_back(ConnectionEvent::Control(bytes));
            }
            None => state.early.push(bytes),
        }
        drop(state);
        if full {
            self.end();
        }
        ring(&self.wake);
    }

    /// The bytes that did not leave yet.
    fn unsent(&self) -> usize {
        let state = self.state.borrow();
        let waiting: usize = state.outgoing.iter().flatten().map(Vec::len).sum();
        let peer = self.peer.get();
        let given = peer.map_or(0, |peer| {
            let channels = peer.channels.iter();
            channels.map(RtcDataChannel::buffered_amount).sum()
        });
        waiting + given as usize
    }

    fn ready(&self) -> bool {
        self.unsent() < MOST_UNSENT
    }

    fn give(self: &Rc<Self>, channel: usize, message: Vec<u8>) -> Result<(), Disconnected> {
        let mut state = self.state.borrow_mut();
        if state.stage == Stage::Over {
            return Err(Disconnected);
        }
        state.outgoing[channel].push_back(message);
        drop(state);
        self.flush();
        Ok(())
    }

    /// The browser sent most of what it had.
    fn drained(self: &Rc<Self>) {
        self.flush();
        if self.ready() {
            ring(&self.wake);
        }
    }

    /// Hands the browser what it takes, and closes the channels once the app left and all is sent.
    fn flush(&self) {
        let mut state = self.state.borrow_mut();
        let Some(peer) = self.peer.get().filter(|_| state.stage == Stage::Open) else {
            return;
        };
        for (channel, waiting) in peer.channels.iter().zip(&mut state.outgoing) {
            while let Some(message) = waiting.front() {
                let given = channel.buffered_amount() as usize;
                if given > 0 && given + message.len() > MOST_UNSENT / 2 {
                    break;
                }
                // `look_closed` hears of a closed one.
                let _ = channel.send_with_u8_array(message);
                waiting.pop_front();
            }
        }
        if state.left && state.outgoing.iter().all(VecDeque::is_empty) {
            // The browser sends what it has before.
            for channel in &peer.channels {
                channel.close();
            }
        }
    }

    fn end(self: &Rc<Self>) {
        let mut state = self.state.borrow_mut();
        if std::mem::replace(&mut state.stage, Stage::Over) == Stage::Over {
            return;
        }
        state.events.push_back(ConnectionEvent::Closed);
        let timer = state.timer.take();
        drop(state);
        if let Some(peer) = self.peer.get() {
            peer.connection.close();
        }
        ring(&self.wake);
        // It may hold the last reference.
        drop(timer);
    }
}
