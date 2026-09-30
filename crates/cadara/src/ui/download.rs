//! Browser downloads of generated files.

use wasm_bindgen::JsCast;

/// Hands `bytes` to the browser as a download named `file_name`.
pub fn offer(file_name: &str, bytes: &[u8]) {
    let result = (|| {
        let array = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
        let blob = web_sys::Blob::new_with_u8_array_sequence(&array)?;
        let url = web_sys::Url::create_object_url_with_blob(&blob)?;
        let window = web_sys::window().ok_or("the page has no window")?;
        let document = window.document().ok_or("the page has no document")?;
        let body = document.body().ok_or("the page has no body")?;
        let link: web_sys::HtmlAnchorElement = document.create_element("a")?.unchecked_into();
        link.set_href(&url);
        link.set_download(file_name);
        body.append_child(&link)?;
        link.click();
        link.remove();
        // Some browsers start reading the blob only after the click returns.
        let revoke = wasm_bindgen::closure::Closure::once_into_js(move || {
            let _ = web_sys::Url::revoke_object_url(&url);
        });
        window.set_timeout_with_callback(revoke.unchecked_ref())?;
        Ok::<(), wasm_bindgen::JsValue>(())
    })();
    if let Err(e) = result {
        log::error!("Download failed: {e:?}");
    }
}
