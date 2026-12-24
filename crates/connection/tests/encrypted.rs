//! A service behind TLS. Alone in its file, since it tells the process which certificates to trust.
#![cfg(not(target_arch = "wasm32"))]

mod common;
#[path = "common/front.rs"]
mod front;

use common::{network, Here};
use connection::{ServiceAddress, Socket};
use signaling::FromService;

#[test]
fn only_a_trusted_certificate_leads_to_a_service() {
    let service = Here::start();
    let runtime = tokio::runtime::Builder::new_multi_thread();
    let runtime = { runtime }.worker_threads(1).enable_all().build().unwrap();
    // Two web servers in front of it, of which the system trusts the first.
    let fronts = [(); 2].map(|()| front::start(&runtime, service.at, None));
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let file = folder.join("trusted.pem");
    std::fs::write(&file, &fronts[0].1).unwrap();
    std::env::set_var("SSL_CERT_FILE", &file);

    let (network, bell) = network();
    let reached = fronts.map(|(port, _)| {
        let address = format!("wss://127.0.0.1:{port}");
        let address = ServiceAddress::parse(&address).unwrap();
        let mut socket = Socket::new(&network, &address);
        bell.wait("the service", || match socket.receive() {
            Ok(None) => None,
            Ok(Some(message)) => Some(matches!(message, FromService::Hello { .. })),
            Err(_) => Some(false),
        })
    });
    assert_eq!(reached, [true, false]);
}
