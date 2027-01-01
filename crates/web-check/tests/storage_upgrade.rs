//! An older tab can block startup before the editor has a window.
#![cfg(target_arch = "wasm32")]

use cadara_lib::web_harness::WebShell;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test]
async fn a_blocked_upgrade_shows_above_the_loading_canvas_until_the_old_tab_closes() {
    wasm_libc::init();
    let html = serde_json::to_string(include_str!("../../cadara/index.html")).unwrap();
    let setup: js_sys::Promise = js_sys::eval(&format!(
        r"(async () => {{
            const page = new DOMParser().parseFromString({html}, 'text/html');
            document.head.append(page.querySelector('style'));
            const loading = page.getElementById('loading');
            document.body.append(loading);
            const name = 'upgrade-' + crypto.randomUUID();
            const old = await new Promise((resolve, reject) => {{
                const open = indexedDB.open(name, 1);
                open.onsuccess = () => resolve(open.result);
                open.onerror = reject;
            }});
            // Only the test's next open uses the database held at version 1.
            const open = IDBFactory.prototype.open;
            IDBFactory.prototype.open = function(db, version) {{
                IDBFactory.prototype.open = open;
                return open.call(this, name, version);
            }};
            const observer = new MutationObserver(() => {{
                if (!loading.hasAttribute('data-storage-blocked')) return;
                observer.disconnect();
                const progress = document.getElementById('loading-text');
                progress.textContent = 'Starting Hinagata';
                progress.dataset.percent = '99%';
                window.blockedText = loading.innerText.trim();
                old.close();
            }});
            observer.observe(loading, {{attributes: true}});
            setTimeout(() => old.close(), 5000);
        }})()"
    ))
    .unwrap()
    .into();
    wasm_bindgen_futures::JsFuture::from(setup).await.unwrap();
    let _shell = WebShell::start_listening().await;
    assert_eq!(
        js_sys::eval("window.blockedText")
            .unwrap()
            .as_string()
            .as_deref(),
        Some("Close other Hinagata tabs so browser storage can be upgraded.")
    );
    let line = js_sys::eval("document.getElementById('loading').innerText.trim()").unwrap();
    assert_eq!(line.as_string().as_deref(), Some("Starting Hinagata"));
}
