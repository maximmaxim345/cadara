//! The browser zooms the page by keyboard, though the canvas of the app takes every other key.
#![cfg(target_arch = "wasm32")]

use cadara_lib::web_harness::WebShell;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test]
async fn the_canvas_leaves_the_zoom_keys_to_the_browser() {
    let shell = WebShell::start_listening().await;
    for key in ["+", "=", "-", "_", "0"] {
        let ctrl = shell.canvas_gets(|press| {
            press.set_key(key);
            press.set_ctrl_key(true);
        });
        assert!(!ctrl, "Ctrl and {key} zooms the page");
        let command = shell.canvas_gets(|press| {
            press.set_key(key);
            press.set_meta_key(true);
        });
        assert!(!command, "Cmd and {key} zooms the page");
        assert!(shell.canvas_gets(|press| press.set_key(key)), "{key} types");
    }
    let french = shell.canvas_gets(|press| {
        press.set_key("à");
        press.set_code("Digit0");
        press.set_ctrl_key(true);
    });
    assert!(!french, "the key of the 0 types à on a French keyboard");
}

#[wasm_bindgen_test]
async fn the_canvas_gets_every_other_key() {
    let shell = WebShell::start_listening().await;
    let undo = shell.canvas_gets(|press| {
        press.set_key("z");
        press.set_ctrl_key(true);
    });
    assert!(undo, "Undo is the app's");
    // AltGr comes as Ctrl with Alt, and types } on the key of the 0 of a German keyboard.
    let brace = shell.canvas_gets(|press| {
        press.set_key("}");
        press.set_code("Digit0");
        press.set_ctrl_key(true);
        press.set_alt_key(true);
    });
    assert!(brace, "AltGr types");
}
