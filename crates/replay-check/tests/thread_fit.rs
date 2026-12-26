//! A screw and its nut, and a neck and its lid, turn together with the play asked for, natively and
//! on the web, where the kernel and its numbers run in the browser (`docs/specs/thread.md`, The
//! profile and The ridge of a jar lid).

use wasm_bindgen_test::wasm_bindgen_test;

#[path = "../../modeling-module/tests/common/mod.rs"]
mod common;
use common::threads::{closed_together, turned_together, Case, Lid};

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

#[wasm_bindgen_test(unsupported = test)]
fn a_jar_lid_and_its_neck_fit() {
    #[cfg(target_arch = "wasm32")]
    wasm_libc::init();
    let lid = Lid {
        neck: 45.0,
        pitch: 4.0,
        play: 0.2,
        left_handed: false,
    };
    closed_together(lid, 200).expect("the halves fit");
}
