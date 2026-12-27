//! Picking a file in the browser through a hidden file input.

// JS values are bound to the browser thread, so its futures never need `Send`.
#![allow(clippy::future_not_send)]

use wasm_bindgen::{JsCast, JsValue};

/// Name and bytes of the file the user picks, `None` when they cancel or reading it fails.
pub async fn pick(accept: Option<&str>) -> Option<(String, Vec<u8>)> {
    let (name, bytes) = pick_up_to(u64::MAX, accept).await?;
    Some((name, bytes?))
}

/// Like [`pick`], but a file of more than `most` bytes is not read and gives its name alone.
pub async fn pick_up_to(most: u64, accept: Option<&str>) -> Option<(String, Option<Vec<u8>>)> {
    match try_pick(most, accept).await {
        Ok(picked) => picked,
        Err(e) => {
            log::error!("picking a file failed: {e:?}");
            None
        }
    }
}

#[allow(clippy::cast_precision_loss, reason = "the browser gives sizes as f64")]
async fn try_pick(
    most: u64,
    accept: Option<&str>,
) -> Result<Option<(String, Option<Vec<u8>>)>, JsValue> {
    let document = web_sys::window()
        .and_then(|w| w.document())
        .ok_or("no document")?;
    let body = document.body().ok_or("no body")?;
    let input: web_sys::HtmlInputElement = document.create_element("input")?.dyn_into()?;
    input.set_type("file");
    if let Some(accept) = accept {
        input.set_accept(accept);
    }
    input.set_hidden(true);
    let chosen = js_sys::Promise::new(&mut |resolve, _| {
        input.set_onchange(Some(&resolve));
        input.set_oncancel(Some(&resolve));
    });
    // Browsers only open the picker and report a cancel for an input in the page.
    body.append_child(&input)?;
    input.click();
    let chosen = wasm_bindgen_futures::JsFuture::from(chosen).await;
    input.remove();
    chosen?;
    let Some(file) = input.files().and_then(|files| files.get(0)) else {
        return Ok(None);
    };
    // A wasm32 Vec cannot hold more than isize::MAX bytes, even if the browser can.
    let size = file.size();
    if size > most.min(isize::MAX as u64) as f64 {
        return Ok(Some((file.name(), None)));
    }
    let buffer = wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await?;
    let source = js_sys::Uint8Array::new(&buffer);
    if f64::from(source.length()) != size {
        return Err("the file size changed while reading".into());
    }
    let mut bytes = Vec::new();
    let len = source.length() as usize;
    bytes
        .try_reserve_exact(len)
        .map_err(|_| "not enough memory to read the file")?;
    bytes.resize(len, 0);
    source.copy_to(&mut bytes);
    Ok(Some((file.name(), Some(bytes))))
}
