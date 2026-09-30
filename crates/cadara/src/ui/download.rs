//! Browser downloads of generated files.

use wasm_bindgen::JsCast;

/// Hands `bytes` to the browser as a download named `file_name`.
pub fn offer(file_name: &str, bytes: &[u8]) {
    let result = (|| {
        let array = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
        let blob = web_sys::Blob::new_with_u8_array_sequence(&array)?;
        let url = web_sys::Url::create_object_url_with_blob(&blob)?;
        let document = web_sys::window()
            .and_then(|w| w.document())
            .ok_or("the page has no document")?;
        let link: web_sys::HtmlAnchorElement = document.create_element("a")?.unchecked_into();
        link.set_href(&url);
        link.set_download(file_name);
        link.click();
        web_sys::Url::revoke_object_url(&url)
    })();
    if let Err(e) = result {
        log::error!("Download failed: {e:?}");
    }
}
