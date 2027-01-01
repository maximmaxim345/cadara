#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! The client owns this process. Closing it must never close the desktop window.

#[cfg(not(target_arch = "wasm32"))]
mod server;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("the helper uses a single Tokio runtime");
    let result = runtime.block_on(server::run());
    // A read on the client's stdin can still be blocking when the window disconnects.
    runtime.shutdown_background();
    if result.is_err() {
        // The release checks in ci/ look for the first words.
        eprintln!("Press Share in Hinagata, choose Connect an AI assistant, turn on connections and reconnect.");
        std::process::ExitCode::FAILURE
    } else {
        std::process::ExitCode::SUCCESS
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {}
