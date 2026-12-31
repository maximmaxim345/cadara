//! A device that runs another program and keeps to no limit.
#![cfg(not(target_arch = "wasm32"))]

mod common;

use bytes::BytesMut;
use common::{described, event, network};
use connection::{Connection, ConnectionEvent, Ice};
use joining::Description;
use rtc::peer_connection::configuration::setting_engine::SctpMaxMessageSize;
use std::sync::Arc;
use std::time::{Duration, Instant};
use sync::{Channel, Transport};
use webrtc::data_channel::{DataChannel, DataChannelEvent, RTCDataChannelInit};
use webrtc::peer_connection::{
    PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCSessionDescription,
    SettingEngineBuilder,
};

const LONG: usize = 200_000;

struct Nothing;

#[async_trait::async_trait]
impl PeerConnectionEventHandler for Nothing {}

async fn foreign() -> (impl PeerConnection, Arc<dyn DataChannel>) {
    let limit = SctpMaxMessageSize::Bounded(262_144);
    let engine = SettingEngineBuilder::new()
        .with_sctp_max_message_size(limit)
        .with_include_loopback_candidate(true);
    let builder = PeerConnectionBuilder::new()
        .with_setting_engine(engine.build())
        .with_handler(Arc::new(Nothing))
        .with_udp_addrs(vec![common::HERE]);
    let peer = Box::pin(builder.build()).await.unwrap();
    let reliable = RTCDataChannelInit {
        negotiated: Some(0),
        ..Default::default()
    };
    let channel = peer.create_data_channel("reliable", Some(reliable));
    let channel = channel.await.unwrap();
    (peer, channel)
}

#[test]
fn a_message_above_the_limit_never_arrives() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (network, bell) = network();
    let (peer, channel) = runtime.block_on(foreign());
    let offer = runtime.block_on(async {
        let offer = peer.create_offer(None).await.unwrap();
        peer.set_local_description(offer).await.unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        peer.local_description().await.unwrap()
    });
    let mut host = Connection::answer(&network, Ice::default(), Description(offer.sdp));
    let Description(answer) = described(&bell, &mut host);
    let answer = answer.replace("max-message-size:65536", "max-message-size:262144");
    runtime.block_on(async {
        let answer = RTCSessionDescription::answer(answer).unwrap();
        peer.set_remote_description(answer).await.unwrap();
        while !matches!(channel.poll().await, Some(DataChannelEvent::OnOpen)) {}
        channel.send(BytesMut::from(&[1; 10][..])).await.unwrap();
        channel.send(BytesMut::from(&[2; LONG][..])).await.unwrap();
        channel.send(BytesMut::from(&[3; 10][..])).await.unwrap();
    });
    assert_eq!(event(&bell, &mut host), ConnectionEvent::Open);
    for expected in [vec![1; 10], vec![3; 10]] {
        let arrived = bell.wait("a message", || host.receive().unwrap());
        assert_eq!(arrived, (Channel::Reliable, expected));
    }
    // A connection that lacks a channel is of no use.
    let start = Instant::now();
    runtime.block_on(channel.close()).unwrap();
    assert_eq!(event(&bell, &mut host), ConnectionEvent::Closed);
    assert!(start.elapsed() < Duration::from_secs(10));
}

/// All channels of the app are known to both sides, so nobody opens another.
#[test]
fn a_side_that_opens_a_channel_of_its_own_is_let_go() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (network, bell) = network();
    let (peer, first) = runtime.block_on(foreign());
    let offer = runtime.block_on(async {
        for (id, name) in [(1, "unsaved"), (2, "control")] {
            let known = RTCDataChannelInit {
                negotiated: Some(id),
                ..Default::default()
            };
            peer.create_data_channel(name, Some(known)).await.unwrap();
        }
        let offer = peer.create_offer(None).await.unwrap();
        peer.set_local_description(offer).await.unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        peer.local_description().await.unwrap()
    });
    let mut host = Connection::answer(&network, Ice::default(), Description(offer.sdp));
    let Description(answer) = described(&bell, &mut host);
    runtime.block_on(async {
        let answer = RTCSessionDescription::answer(answer).unwrap();
        peer.set_remote_description(answer).await.unwrap();
        while !matches!(first.poll().await, Some(DataChannelEvent::OnOpen)) {}
        first.send(BytesMut::from(&[1; 10][..])).await.unwrap();
    });
    assert_eq!(event(&bell, &mut host), ConnectionEvent::Open);
    let arrived = bell.wait("a message", || host.receive().unwrap());
    assert_eq!(arrived, (Channel::Reliable, vec![1; 10]));

    let start = Instant::now();
    let name = "x".repeat(60_000);
    let own = runtime.block_on(peer.create_data_channel(&name, None));
    assert_eq!(event(&bell, &mut host), ConnectionEvent::Closed);
    assert!(start.elapsed() < Duration::from_secs(10));
    drop(own);
}
