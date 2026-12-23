//! A screw and its nut turn together with the play asked for, natively and on the web, where the
//! kernel and its numbers run in the browser (`docs/specs/thread.md`, The profile).

use wasm_bindgen_test::wasm_bindgen_test;

#[path = "../../modeling-module/tests/common/mod.rs"]
mod common;
use common::threads::{turned_together, Case};

fn check(diameter: f64, pitch: f64, left_handed: bool) {
    #[cfg(target_arch = "wasm32")]
    wasm_libc::init();
    let case = Case {
        diameter,
        pitch,
        play: 0.15,
        left_handed,
    };
    turned_together(case, 200).expect("the halves fit");
}

#[wasm_bindgen_test(unsupported = test)]
fn an_m6_screw_and_its_nut_fit() {
    check(6.0, 1.0, false);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_left_handed_m10_screw_and_its_nut_fit() {
    check(10.0, 1.5, true);
}
