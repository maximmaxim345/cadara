//! Web servers with TLS in front of a service.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::copy_bidirectional;
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Runtime;
use tokio::time::{sleep, timeout};
use tokio_rustls::rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::TlsAcceptor;

/// Starts one in front of `behind`, which goes quiet after `quiet` without closing anything.
/// Returns its port and its certificate, which nobody trusts yet.
pub fn start(runtime: &Runtime, behind: SocketAddr, quiet: Option<Duration>) -> (u16, String) {
    let names = vec!["localhost".to_owned(), "127.0.0.1".to_owned()];
    let own = rcgen::generate_simple_self_signed(names).unwrap();
    let key = PrivatePkcs8KeyDer::from(own.signing_key.serialize_der());
    #[allow(deprecated)]
    let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![own.cert.der().clone()], PrivateKeyDer::Pkcs8(key));
    let tls = TlsAcceptor::from(Arc::new(config.unwrap()));
    let listener = runtime.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
    let port = listener.local_addr().unwrap().port();
    runtime.spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let tls = tls.clone();
            tokio::spawn(async move {
                let Ok(mut stream) = tls.accept(stream).await else {
                    return;
                };
                let mut to = TcpStream::connect(behind).await.unwrap();
                let pass = copy_bidirectional(&mut stream, &mut to);
                if let Some(quiet) = quiet {
                    if timeout(quiet, pass).await.is_err() {
                        sleep(Duration::from_secs(60)).await;
                    }
                } else {
                    let _ = pass.await;
                }
            });
        }
    });
    (port, own.cert.pem())
}
