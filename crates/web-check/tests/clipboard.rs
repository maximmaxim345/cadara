//! Mouse-focused canvas fields use the browser's clipboard events.
#![cfg(target_arch = "wasm32")]

use cadara_lib::web_harness::WebShell;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn dispatch(kind: &str, text: &str) -> String {
    js_sys::eval(&format!(
        r"(() => {{
            const clipboardData = new DataTransfer();
            clipboardData.setData('text/plain', '{text}');
            const event = new ClipboardEvent('{kind}', {{clipboardData, bubbles: true, cancelable: true}});
            document.body.dispatchEvent(event);
            return clipboardData.getData('text/plain');
        }})()"
    ))
    .unwrap()
    .as_string()
    .unwrap()
}

#[wasm_bindgen_test]
async fn copy_cut_and_paste_use_the_mouse_selection() {
    let shell = WebShell::start_listening().await;
    let copy = WebShell::clipboard_field("Bolt", false, || {
        for key in ["c", "x", "v"] {
            assert!(!shell.canvas_gets(|press| {
                press.set_key(key);
                press.set_ctrl_key(true);
            }));
        }
        assert_eq!(dispatch("copy", "old"), "Bolt");
    })
    .await;
    assert!(copy.is_empty());
    let cut = WebShell::clipboard_field("Bolt", false, || {
        assert_eq!(dispatch("cut", "old"), "Bolt");
    })
    .await;
    assert_eq!(cut, [""]);
    let paste = WebShell::clipboard_field("Bolt", false, || {
        dispatch("paste", "Nut");
    })
    .await;
    assert_eq!(paste, ["Nut"]);
    let unchanged = WebShell::clipboard_field("fictional", true, || {
        assert_eq!(dispatch("copy", "old"), "old");
        assert_eq!(dispatch("cut", "old"), "old");
        dispatch("paste", "");
    })
    .await;
    assert!(unchanged.is_empty());
}
