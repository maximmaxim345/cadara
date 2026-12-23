//! History opens in the browser, where Rust's own clock panics.
#![cfg(target_arch = "wasm32")]

use cadara_lib::web_harness::WebShell;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test]
async fn history_opens_in_the_browser() {
    let mut shell = WebShell::start().await;
    shell.new_part();
    shell.open_history();
    assert_eq!(
        shell.selected_change().as_deref(),
        Some("Created Untitled 1")
    );
}
