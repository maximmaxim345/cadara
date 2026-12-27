//! Exercise the real picker with a synthetic file, without opening a system dialog.
#![cfg(target_arch = "wasm32")]

use wasm_bindgen::prelude::*;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use workspace_kit::ui::upload::{pick, pick_up_to};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen(inline_js = r"
    let reads;
    export function choose(size) {
        reads = 0;
        document.addEventListener('click', event => {
            event.preventDefault();
            const input = event.target;
            if (size === 0) {
                input.dispatchEvent(new Event('cancel'));
                return;
            }
            const file = new File(['abc'], 'part.cadara');
            Object.defineProperty(file, 'size', { value: size });
            file.arrayBuffer = () => {
                reads++;
                return Blob.prototype.arrayBuffer.call(file);
            };
            Object.defineProperty(input, 'files', { value: [file] });
            input.dispatchEvent(new Event('change'));
        }, { capture: true, once: true });
    }
    export function readCount() { return reads; }
")]
extern "C" {
    fn choose(size: u32);
    #[wasm_bindgen(js_name = readCount)]
    fn read_count() -> u32;
}

#[wasm_bindgen_test]
async fn the_browser_reads_only_files_that_fit() {
    wasm_libc::init();
    choose(3);
    assert_eq!(
        pick_up_to(3, None).await,
        Some(("part.cadara".into(), Some(b"abc".to_vec())))
    );
    assert_eq!(read_count(), 1);
    choose(3);
    assert_eq!(
        pick_up_to(2, None).await,
        Some(("part.cadara".into(), None))
    );
    assert_eq!(read_count(), 0);
    choose(1 << 31);
    assert_eq!(pick(None).await, None);
    assert_eq!(read_count(), 0);
    choose(4);
    assert_eq!(pick(None).await, None, "a short read");
    assert_eq!(read_count(), 1);
    choose(0);
    assert_eq!(pick(None).await, None, "canceled");
    assert_eq!(read_count(), 0);
}
