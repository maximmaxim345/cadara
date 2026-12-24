//! Browser downloads of generated files.

use wasm_bindgen::JsCast;

/// How long a download's file stays readable after its click.
const REVOKE_AFTER_MS: i32 = 60_000;

/// Why the browser started no download.
#[derive(Debug, thiserror::Error)]
#[error("The browser could not start the download.")]
pub struct DownloadError;

/// Hands `bytes` to the browser as a download named `file_name`.
///
/// # Errors
/// Returns [`DownloadError`] when the page can't make the file or its link.
pub fn offer(file_name: &str, bytes: &[u8]) -> Result<(), DownloadError> {
    offer_array(file_name, &js_sys::Uint8Array::from(bytes))
}

/// [`offer`] of `bytes` that never were in this program's memory.
///
/// # Errors
/// Returns [`DownloadError`] when the page can't make the file or its link.
pub fn offer_array(file_name: &str, bytes: &js_sys::Uint8Array) -> Result<(), DownloadError> {
    let result = (|| {
        let array = js_sys::Array::of1(bytes);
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
        // Browsers read the blob after the click returns, a large file for seconds.
        let revoke = wasm_bindgen::closure::Closure::once_into_js(move || {
            let _ = web_sys::Url::revoke_object_url(&url);
        });
        window.set_timeout_with_callback_and_timeout_and_arguments_0(
            revoke.unchecked_ref(),
            REVOKE_AFTER_MS,
        )?;
        Ok::<(), wasm_bindgen::JsValue>(())
    })();
    result.map_err(|e| {
        log::error!("Download failed: {e:?}");
        DownloadError
    })
}
