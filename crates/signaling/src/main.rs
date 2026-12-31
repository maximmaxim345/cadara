//! The program `cadara-signaling` (`docs/signaling.md`).

use signaling::{Limits, Options, Service};
use std::net::SocketAddr;
use std::process::ExitCode;

const HELP: &str = "\
Introduces people who share a Hinagata project to each other.

Usage: cadara-signaling [OPTIONS]

  --listen ADDRESS:PORT  where it takes connections, 127.0.0.1:8900 by default
  --stun ADDRESS:PORT    where it tells people their public address, off by default
  --behind-proxy         takes the address of a person from X-Forwarded-For, for a web
                         server in front of it, which has to set it
  --help                 shows this text

It speaks no TLS. Browsers need it, so put a web server with a certificate in front.
See docs/signaling.md.";

fn options(mut args: impl Iterator<Item = String>) -> Result<Option<Options>, String> {
    let mut options = Options {
        listen: SocketAddr::from(([127, 0, 0, 1], 8900)),
        stun: None,
        behind_proxy: false,
        refuse_pages: false,
        limits: Limits::default(),
    };
    while let Some(arg) = args.next() {
        let mut address = || {
            let text = args.next().unwrap_or_default();
            text.parse()
                .map_err(|_| format!("{arg} needs an address and a port, not \"{text}\"."))
        };
        match arg.as_str() {
            "--listen" => options.listen = address()?,
            "--stun" => options.stun = Some(address()?),
            "--behind-proxy" => options.behind_proxy = true,
            "--help" | "-h" => return Ok(None),
            _ => return Err(format!("There is no option {arg}. See --help.")),
        }
    }
    Ok(Some(options))
}

fn main() -> ExitCode {
    let options = match options(std::env::args().skip(1)) {
        Ok(Some(options)) => options,
        Ok(None) => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    tracing_subscriber::fmt()
        .with_max_level(tracing_subscriber::filter::LevelFilter::INFO)
        .init();
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    let runtime = match runtime.enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("The program can't start: {error}");
            return ExitCode::FAILURE;
        }
    };
    runtime.block_on(async {
        match Service::bind(options).await {
            Ok(service) => {
                if let Ok(address) = service.address() {
                    log::info!("Listening on {address}");
                }
                service.run().await;
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        }
    })
}
