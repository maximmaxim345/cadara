//! The 3D print dialog looks at its bodies in pieces, until it closes.
#![cfg(target_arch = "wasm32")]

use cadara_lib::web_harness::WebShell;
use occara::geom::{Point, Vector};
use occara::shape::{AddableToWire, Edge, Wire};
use occara::step::{Content, Product};
use std::sync::Arc;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use workspace_kit::export::{ExportDialog, ExportError, Listed, Solids};

wasm_bindgen_test_configure!(run_in_browser);

/// A rod with many flat sides, which take the page a while.
fn rod() -> Product {
    let corner = |i: u32| {
        let turn = f64::from(i) * std::f64::consts::TAU / 1500.0;
        Point::new(20.0 * turn.cos(), 20.0 * turn.sin(), 0.0)
    };
    let edges: Vec<Edge> = (0..1500)
        .map(|i| Edge::line(&corner(i), &corner((i + 1) % 1500)).unwrap())
        .collect();
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|edge| edge as _).collect();
    let face = Wire::new(&edges).unwrap().face().unwrap();
    let solid = face.extrude(&Vector::new(0.0, 0.0, 10.0)).unwrap();
    Product {
        name: "Rod".into(),
        content: Content::Part(solid, None),
    }
}

/// How often the page took a turn between two pieces of work so far.
fn turns() -> f64 {
    js_sys::eval("window.turns").unwrap().as_f64().unwrap()
}

async fn wait(milliseconds: u32) {
    let wait = js_sys::eval(&format!(
        "new Promise((done) => setTimeout(done, {milliseconds}))"
    ));
    let wait = js_sys::Promise::from(wait.unwrap());
    wasm_bindgen_futures::JsFuture::from(wait).await.unwrap();
}

#[wasm_bindgen_test]
async fn closing_the_dialog_ends_the_look_at_its_bodies() {
    let _shell = WebShell::start().await;
    js_sys::eval(
        "window.turns = 0;
         const timer = window.setTimeout;
         window.setTimeout = (then, time, ...rest) => {
           if (time === 0) window.turns += 1;
           return timer.call(window, then, time, ...rest);
         };",
    )
    .unwrap();
    let project = project::Project::new();
    let view = Arc::new(
        project
            .create_view(&project::ModuleRegistry::default())
            .unwrap(),
    );
    let listed = || {
        vec![Listed {
            id: 0,
            name: "Rod".into(),
            hidden: false,
        }]
    };
    let mut dialog = ExportDialog::print(vec![0], None, std::path::Path::new("/Project"));
    let rod = Solids {
        parts: vec![(0, rod())],
        ..Solids::default()
    };
    dialog.follow(&view, listed, || Ok(rod));
    while turns() < 4.0 {
        wait(1).await;
    }
    dialog.follow(&view, listed, || unreachable!("the document is the same"));
    assert!(
        matches!(
            dialog.plate("Rod", &view, &listed()),
            Err(ExportError::Building)
        ),
        "the look ended too early to tell"
    );
    drop(dialog);
    let ended = turns();
    wait(500).await;
    assert_eq!(turns(), ended, "the look went on");
}
