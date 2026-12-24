//! How the Export dialog of the web takes the end of its worker, which a stand-in plays here.
#![cfg(target_arch = "wasm32")]

use std::cell::{Cell, RefCell};
use wasm_bindgen_test::wasm_bindgen_test;
use workspace_kit::export::{remote, ExportDialog, ExportError, OutlineError, Output, AWAY};

type Landed = Box<dyn FnOnce(Result<js_sys::Uint8Array, ExportError>)>;

thread_local! {
    /// The request the worker serves and what takes its file.
    static SERVES: RefCell<Option<(Vec<u8>, Landed)>> = const { RefCell::new(None) };
    static ENDED: Cell<bool> = const { Cell::new(false) };
}

/// The page's hold on the worker.
struct Worker;

impl Drop for Worker {
    fn drop(&mut self) {
        ENDED.set(true);
    }
}

fn away(request: Vec<u8>, landed: Landed) -> Option<Box<dyn std::any::Any>> {
    SERVES.set(Some((request, landed)));
    ENDED.set(false);
    Some(Box::new(Worker))
}

/// A dialog that has a worker export a cylinder.
fn exporting() -> Option<ExportDialog<u8>> {
    wasm_libc::init();
    AWAY.get_or_init(|| away);
    let base =
        occara::geom::Point::new(0.0, 0.0, 0.0).plane_axis_with(&occara::geom::Direction::z());
    let solid = occara::shape::Shape::cylinder(&base, 2.0, 5.0).unwrap();
    let product = occara::step::Product {
        name: "Rod".into(),
        content: occara::step::Content::Part(solid, None),
    };
    let mut dialog = ExportDialog::new(Vec::new(), Err(OutlineError::NoCurves), None);
    let name = "Rod".into();
    dialog.save(Ok(Output::One { name, product }), None, true);
    assert!(dialog.running() && !ENDED.get());
    Some(dialog)
}

#[wasm_bindgen_test]
fn cancel_ends_the_worker_and_a_file_that_still_comes_goes_nowhere() {
    let mut open = exporting();
    ExportDialog::cancel(&mut open);
    assert!(ENDED.get());
    let (request, landed) = SERVES.take().unwrap();
    landed(remote::serve(&request).map(|file| file.as_slice().into()));
    assert!(ExportDialog::land(&mut open).is_none());
    assert!(open.is_some_and(|dialog| !dialog.running()));
}

#[wasm_bindgen_test]
fn a_request_the_worker_refuses_ends_the_export_with_its_reason() {
    let mut open = exporting();
    let (mut request, landed) = SERVES.take().unwrap();
    request.truncate(request.len() / 2);
    let refused = remote::serve(&request).unwrap_err();
    landed(Err(ExportError::Remote(refused.to_string())));
    let Some(workspace::Request::FileError(error)) = ExportDialog::land(&mut open) else {
        panic!("the export said nothing");
    };
    assert!(error.starts_with("Export failed. "), "{error}");
    assert!(open.is_none() && ENDED.get());
}
