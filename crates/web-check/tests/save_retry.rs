//! A failed browser transaction stays visible until its retry lands.
#![cfg(target_arch = "wasm32")]

use cadara_lib::web_harness::WebShell;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn page_warns() -> bool {
    js_sys::eval("document.documentElement.hasAttribute('data-saving-fails')")
        .unwrap()
        .as_bool()
        .unwrap()
}

async fn wait_until(mut ready: impl FnMut() -> bool) {
    for _ in 0..500 {
        if ready() {
            return;
        }
        let pause: js_sys::Promise = js_sys::eval("new Promise(r => setTimeout(r, 10))")
            .unwrap()
            .into();
        wasm_bindgen_futures::JsFuture::from(pause).await.unwrap();
    }
    panic!("the save did not settle");
}

#[wasm_bindgen_test]
async fn hiding_and_showing_before_the_retry_keeps_the_save_warning() {
    let mut shell = WebShell::start().await;
    shell.new_part();
    shell.visibility_changed();
    wait_until(|| {
        assert!(!shell.poll_save_banner());
        !storage::fs::store().busy()
    })
    .await;
    assert!(!page_warns());

    // Abort the transaction after the last request, the log's guard marker.
    js_sys::eval(
        r"(() => {
            const add = IDBObjectStore.prototype.add;
            IDBObjectStore.prototype.add = function(...args) {
                const request = add.apply(this, args);
                if (String(args[1]).startsWith('replaced ') && String(args[1]).includes('/project.log ')) {
                    IDBObjectStore.prototype.add = add;
                    this.transaction.abort();
                }
                return request;
            };
        })()",
    )
    .unwrap();
    shell.add_part();
    shell.visibility_changed();
    wait_until(|| shell.poll_save_banner()).await;
    assert!(page_warns());
    for _ in 0..2 {
        shell.visibility_changed();
        assert!(shell.poll_save_banner());
        assert!(page_warns());
    }
    wait_until(|| !shell.poll_save_banner() && !storage::fs::store().busy()).await;
    assert!(!page_warns());
}
