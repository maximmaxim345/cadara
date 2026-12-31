//! A page whose workers do not start says so once and goes on by itself.
#![cfg(target_arch = "wasm32")]

use cadara_lib::web_harness::WebShell;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test]
async fn a_page_whose_workers_do_not_start_asks_for_a_reload_once() {
    // The glue of another version, which fails at this program.
    let glue = "data:text/javascript,export default () => Promise.reject('another version')";
    js_sys::Reflect::set(&js_sys::global(), &"cadaraGlue".into(), &glue.into())
        .expect("a page takes globals");
    let mut shell = WebShell::start().await;
    shell.new_part();
    let said = shell.banner(20).await.expect("the page tells");
    assert!(said.contains("Reload the page"), "{said}");
    assert!(said.contains("Your projects are saved"), "{said}");
    shell.close_banner();
    shell.new_part();
    assert_eq!(shell.banner(3).await, None, "told a second time");
}
