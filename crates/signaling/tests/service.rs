//! The service on this machine, over real connections.
#![cfg(not(target_arch = "wasm32"))]

mod common;

use common::{claim, join, open, pass, room, sealed};
use futures_util::{SinkExt, StreamExt};
use signaling::{FromService, Limits, Options, Service, ToService, MAX_MESSAGE};
use std::net::SocketAddr;
use std::sync::Mutex;
use std::time::Duration;
use tokio::net::{TcpStream, UdpSocket};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

struct Client(WebSocketStream<MaybeTlsStream<TcpStream>>);

impl Client {
    async fn connect(to: SocketAddr, forwarded: &[&str]) -> Self {
        let mut request = format!("ws://{to}").into_client_request().unwrap();
        for address in forwarded {
            let headers = request.headers_mut();
            headers.append("X-Forwarded-For", address.parse().unwrap());
        }
        Self(tokio_tungstenite::connect_async(request).await.unwrap().0)
    }

    async fn send(&mut self, message: &ToService) {
        self.0.send(Message::text(message.to_json())).await.unwrap();
    }

    /// The next message, or `None` once the service ended the connection.
    async fn next(&mut self) -> Option<FromService> {
        loop {
            let next = timeout(Duration::from_secs(20), self.0.next()).await;
            match next.expect("the service answers") {
                Some(Ok(Message::Text(text))) => return Some(FromService::parse(&text).unwrap()),
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                _ => return None,
            }
        }
    }
}

fn options() -> Options {
    let here = SocketAddr::from(([127, 0, 0, 1], 0));
    let (stun, limits) = (Some(here), Limits::default());
    Options {
        listen: here,
        stun,
        behind_proxy: false,
        refuse_pages: false,
        limits,
    }
}

async fn start(options: Options) -> SocketAddr {
    let service = Service::bind(options).await.unwrap();
    let address = service.address().unwrap();
    tokio::spawn(service.run());
    address
}

#[tokio::test]
async fn it_introduces_two_peers() {
    let to = start(options()).await;
    let (mut host, mut guest) = (
        Client::connect(to, &[]).await,
        Client::connect(to, &[]).await,
    );
    let Some(FromService::Hello {
        protocol: 1,
        stun: Some(port),
    }) = host.next().await
    else {
        panic!("no hello");
    };
    guest.next().await;
    host.send(&open("4K7P", 1)).await;
    assert_eq!(
        host.next().await,
        Some(FromService::Opened { room: room("4K7P") })
    );
    guest.send(&join("4K7P")).await;
    let Some(FromService::Guest { link, .. }) = host.next().await else {
        panic!("no guest");
    };
    assert_eq!(
        guest.next().await,
        Some(FromService::Joined {
            room: room("4K7P"),
            link
        })
    );
    guest.send(&pass(link, "offer")).await;
    let data = sealed("offer");
    assert_eq!(host.next().await, Some(FromService::Pass { link, data }));
    drop(host);
    assert_eq!(guest.next().await, Some(FromService::Gone { link }));

    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mut request = vec![0, 1, 0, 0, 0x21, 0x12, 0xa4, 0x42];
    request.extend([7; 12]);
    udp.send_to(&request, (to.ip(), port)).await.unwrap();
    let mut answer = [0; 100];
    let received = timeout(Duration::from_secs(20), udp.recv(&mut answer)).await;
    let length = received.expect("the responder answers").unwrap();
    let from = udp.local_addr().unwrap();
    assert_eq!(
        answer[..length],
        signaling::stun::answer(&request, from).unwrap()
    );
}

#[tokio::test]
async fn it_lets_go_of_a_peer_that_sends_too_much() {
    let to = start(options()).await;
    for wrong in [
        Message::text(" ".repeat(MAX_MESSAGE + 1)),
        Message::text("{}"),
        Message::binary(vec![0]),
    ] {
        let mut peer = Client::connect(to, &[]).await;
        peer.next().await;
        peer.0.send(wrong).await.unwrap();
        assert_eq!(peer.next().await, None);
    }
}

#[tokio::test]
async fn it_counts_the_address_the_web_server_adds() {
    let limits = Limits {
        connections_per_address: 1,
        ..Limits::default()
    };
    let to = start(Options {
        behind_proxy: true,
        limits,
        ..options()
    })
    .await;
    // What a peer writes itself comes first, in the same header or in one before.
    let mut first = Client::connect(to, &["192.0.2.9, 192.0.2.1"]).await;
    assert!(first.next().await.is_some());
    let mut second = Client::connect(to, &["192.0.2.8", "192.0.2.1"]).await;
    assert_eq!(second.next().await, None);
    let mut other = Client::connect(to, &["192.0.2.1", "192.0.2.2"]).await;
    assert!(other.next().await.is_some());

    let direct = start(Options {
        limits,
        ..options()
    })
    .await;
    let mut first = Client::connect(direct, &["192.0.2.1"]).await;
    assert!(first.next().await.is_some());
    let request = format!("ws://{direct}").into_client_request().unwrap();
    assert!(
        tokio_tungstenite::connect_async(request).await.is_err(),
        "the header counts nothing"
    );
}

#[tokio::test]
async fn it_refuses_pages_only_where_it_should() {
    for refuse_pages in [false, true] {
        let to = start(Options {
            refuse_pages,
            ..options()
        })
        .await;
        for origin in ["https://cad.example", "null"] {
            let mut request = format!("ws://{to}").into_client_request().unwrap();
            let headers = request.headers_mut();
            headers.insert("Origin", origin.parse().unwrap());
            let answer = tokio_tungstenite::connect_async(request).await;
            assert_eq!(answer.is_err(), refuse_pages, "{origin}: {answer:?}");
        }
        let mut app = Client::connect(to, &[]).await;
        assert!(app.next().await.is_some());
    }
}

#[tokio::test]
async fn an_address_in_use_is_an_error() {
    let first = Service::bind(options()).await.unwrap();
    let listen = first.address().unwrap();
    let Err(error) = Service::bind(Options {
        listen,
        ..options()
    })
    .await
    else {
        panic!("two services on one port");
    };
    assert!(error.to_string().contains(&listen.to_string()));
}

/// Keeps everything any crate logs.
struct Kept(Mutex<String>);

impl log::Log for Kept {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        let mut kept = self.0.lock().unwrap();
        *kept += &format!("{} {}\n", record.target(), record.args());
    }

    fn flush(&self) {}
}

static KEPT: Kept = Kept(Mutex::new(String::new()));

#[tokio::test]
async fn no_log_holds_a_code() {
    log::set_logger(&KEPT).unwrap();
    log::set_max_level(log::LevelFilter::Trace);
    let to = start(options()).await;
    let (mut host, mut guest) = (
        Client::connect(to, &[]).await,
        Client::connect(to, &[]).await,
    );
    host.next().await;
    guest.next().await;
    host.send(&open("4K7P", 0xab)).await;
    host.next().await;
    guest.send(&join("4K7P")).await;
    guest.next().await;
    let Some(FromService::Guest { link, .. }) = host.next().await else {
        panic!("no guest");
    };
    guest.send(&pass(link, "the sealed offer")).await;
    host.next().await;
    guest
        .0
        .send(Message::text("{\"join\":{\"room\":\"4K7P\"},"))
        .await
        .unwrap();
    guest.next().await;
    drop(host);

    let kept = KEPT.0.lock().unwrap();
    assert!(kept.contains("handshake done"), "the log was kept: {kept}");
    for secret in ["4K7P", claim(0xab).as_str(), "the sealed offer"] {
        assert!(!kept.contains(secret), "{secret} in {kept}");
    }
}
