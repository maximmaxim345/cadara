//! Who may use the listener that an app of a host has for its local network.
#![cfg(not(target_arch = "wasm32"))]

mod common;

use common::{name, network, person, Bell};
use connection::{GuestEvent, HostEvent, Hosting, Nearby, Network, ServiceState, Stored, Visiting};
use joining::{Code, Host, Via, Way};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Error;

/// A host with its listener. Nobody searches here, so it needs no multicast.
fn host(network: &Network, bell: &Bell) -> (Nearby, Hosting, Code) {
    let nearby = Nearby::new(network).unwrap();
    let host = Host::new(name("Robin"), 1);
    let code = host.code().unwrap().clone();
    let mut host = Hosting::new(
        host,
        network.clone(),
        None,
        Box::new(|_| Stored::Now(Ok(()))),
    );
    host.listen_nearby(Via(1), nearby.address().clone(), nearby.name());
    bell.wait("the listener", || match host.pump(1).as_slice() {
        [] => None,
        [HostEvent::Service {
            state: ServiceState::Reached,
            ..
        }] => Some(()),
        other => panic!("{other:?}"),
    });
    (nearby, host, code)
}

fn guest_reaches(network: &Network, bell: &Bell, nearby: &Nearby, host: &mut Hosting, code: Code) {
    let mut guest = Visiting::new(
        network.clone(),
        Some(nearby.address().clone()),
        None,
        None,
        Way::Code(code),
        person("Alex"),
    );
    let event = bell.wait("the guest", || {
        host.pump(1);
        guest.pump(1).pop()
    });
    assert!(matches!(event, GuestEvent::Waiting { .. }), "{event:?}");
}

/// A page open in a browser of the host's machine comes from the same address as the app itself.
#[test]
fn a_web_page_is_refused_and_an_app_is_not() {
    let (network, bell) = network();
    let (nearby, mut host, code) = host(&network, &bell);
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    runtime.enable_all().build().unwrap().block_on(async {
        // More than the listener takes connections of one address.
        for _ in 0..200 {
            let mut request = nearby.address().as_str().into_client_request().unwrap();
            let headers = request.headers_mut();
            headers.insert("Origin", "https://evil.example".parse().unwrap());
            let answer = tokio_tungstenite::connect_async(request).await;
            let Err(Error::Http(answer)) = answer else {
                panic!("a page may act as an app of this machine: {answer:?}");
            };
            assert_eq!(answer.status(), 403);
        }
    });
    guest_reaches(&network, &bell, &nearby, &mut host, code);
}
