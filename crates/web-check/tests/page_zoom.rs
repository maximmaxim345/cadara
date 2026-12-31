//! The browser zooms the page by keyboard, though the canvas of the app takes every other key.
#![cfg(target_arch = "wasm32")]

use cadara_lib::web_harness::WebShell;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test]
async fn the_canvas_leaves_the_zoom_keys_to_the_browser() {
    let shell = WebShell::start().await;
    for key in ["+", "=", "-", "0"] {
        assert!(!shell.canvas_gets_with_ctrl(key), "{key} zooms the page");
    }
    assert!(shell.canvas_gets_with_ctrl("z"), "Undo is the app's");
}
