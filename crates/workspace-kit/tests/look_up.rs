//! Which of Views and Parameters folds by itself where the side panels don't fit.
#![cfg(not(target_arch = "wasm32"))]

use workspace_kit::look_up::{LookUp, LookUps};

const BOTH: [LookUp; 2] = [LookUp::Views, LookUp::Parameters];

#[test]
fn both_fold_by_themselves_until_one_is_opened() {
    let mut panels = LookUps::default();
    assert!(BOTH.iter().all(|panel| panels.folds(*panel)));

    panels.open(LookUp::Views);
    assert!(!panels.folds(LookUp::Views));
    assert!(panels.folds(LookUp::Parameters));
}

#[test]
fn opening_one_lets_the_other_fold_again() {
    let mut panels = LookUps::default();
    panels.open(LookUp::Views);
    panels.open(LookUp::Parameters);

    assert!(panels.folds(LookUp::Views));
    assert!(!panels.folds(LookUp::Parameters));
    assert!(BOTH.iter().all(|panel| !panels.folded(*panel)));
}

#[test]
fn a_panel_the_user_folded_stays_folded_until_it_is_opened() {
    let mut panels = LookUps::default();
    panels.open(LookUp::Views);
    panels.fold(LookUp::Views);
    panels.open(LookUp::Parameters);
    assert!(panels.folded(LookUp::Views));

    panels.open(LookUp::Views);
    assert!(!panels.folded(LookUp::Views));
}
