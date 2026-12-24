//! A service behind TLS. Alone in its file, since it tells the process which certificates to trust.
#![cfg(not(target_arch = "wasm32"))]

mod common;

use common::{network, Here, HERE};
use connection::{ServiceAddress, Socket};
use signaling::FromService;
use std::sync::Arc;
use tokio_rustls::rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::TlsAcceptor;

#[test]
fn only_a_trusted_certificate_leads_to_a_service() {
    let service = Here::start();
    let behind = service.at;
    let runtime = tokio::runtime::Builder::new_multi_thread();
    let runtime = { runtime }.worker_threads(1).enable_all().build().unwrap();
    // Two web servers in front of it, of which the system trusts the first.
    let mut trusted = String::new();
    let ports = [true, false].map(|trust| {
        let names = vec!["localhost".to_owned(), "127.0.0.1".to_owned()];
        let own = rcgen::generate_simple_self_signed(names).unwrap();
        if trust {
            trusted = own.cert.pem();
        }
        let key = PrivatePkcs8KeyDer::from(own.signing_key.serialize_der());
        #[allow(deprecated)]
        let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
        let config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![own.cert.der().clone()], PrivateKeyDer::Pkcs8(key));
        let tls = TlsAcceptor::from(Arc::new(config.unwrap()));
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind(HERE))
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        runtime.spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let Ok(mut stream) = tls.accept(stream).await else {
                    continue;
                };
                let mut to = tokio::net::TcpStream::connect(behind).await.unwrap();
                tokio::spawn(async move {
                    let _ = tokio::io::copy_bidirectional(&mut stream, &mut to).await;
                });
            }
        });
        port
    });
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let file = folder.join("trusted.pem");
    std::fs::write(&file, trusted).unwrap();
    std::env::set_var("SSL_CERT_FILE", &file);

    let (network, bell) = network();
    let reached = ports.map(|port| {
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
