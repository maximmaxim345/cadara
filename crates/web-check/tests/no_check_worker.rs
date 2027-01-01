//! An Interference check on a page where the browser refuses it a worker at once.
#![cfg(target_arch = "wasm32")]

use cadara_lib::web_harness::WebShell;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test]
async fn a_check_whose_worker_is_refused_asks_for_a_reload_once() {
    let refuse = js_sys::Function::new_no_args("throw new Error('refused')");
    for (name, value) in [("cadaraGlue", "data:,".into()), ("Worker", refuse.into())] {
        js_sys::Reflect::set(&js_sys::global(), &name.into(), &value)
            .expect("a page takes globals");
    }
    let mut shell = WebShell::start().await;
    assert_eq!(shell.banner(1).await, None, "nothing asked for a worker");
    let check = workspace_kit::analysis::AWAY
        .get()
        .expect("the shell sets where checks run");
    assert!(check(Vec::new(), Box::new(|_| ())).is_none());
    let said = shell.banner(5).await.expect("the page tells");
    assert!(said.contains("Reload the page"), "{said}");
    shell.close_banner();
    assert!(check(Vec::new(), Box::new(|_| ())).is_none());
    assert_eq!(shell.banner(1).await, None, "told a second time");
}
