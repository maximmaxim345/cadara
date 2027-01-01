//! What a Part shows after deleting a parameter that a sketch contradicting itself reads.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::persistent_data::Step;
use modeling_module::ModelingModule;

const UNSOLVED: &str = "The constraints don't solve with these dimension values.";

fn type_dimension(part: &mut WorkspaceHarness, value: &str) {
    part.msg(&format!("dimval:{value}"));
    part.msg("dimcommit");
}

fn retype_parameter(part: &mut WorkspaceHarness, value: &str) {
    part.msg("editparamvalue:w");
    part.msg(&format!("paramexpr:{value}"));
    part.msg("paramcommit");
}

fn delete_parameter(part: &mut WorkspaceHarness) {
    part.msg("delparam:w");
    part.msg("confirmdelparam");
}

/// A triangle with sides of 40, 33.541 and `w` = 39 mm, extruded by `w / 2`.
fn extruded_triangle() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("addparam:w=39 mm");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:line");
    for (x, y) in [(0.0, 0.0), (40.0, 0.0), (15.0, 30.0), (0.0, 0.0)] {
        part.click_sketch(x, y);
    }
    part.msg("done");
    part.msg("constraint:dimension");
    for (side, at, value) in [
        ((20.0, 0.0), (20.0, -10.0), "40"),
        ((7.5, 15.0), (-5.0, 20.0), "33.541"),
        ((27.5, 15.0), (45.0, 20.0), "w"),
    ] {
        part.click_sketch(side.0, side.1);
        part.click_sketch(at.0, at.1);
        type_dimension(&mut part, value);
    }
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:depth=w/2");
    part.msg("accept");
    part
}

/// The errors and warnings of the steps as `dump` lists them.
fn marks(part: &WorkspaceHarness) -> Vec<String> {
    part.dump()
        .into_iter()
        .filter(|l| l.starts_with("debug dump step:"))
        .collect()
}

fn steps(part: &WorkspaceHarness) -> Vec<Step> {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    data.persistent.steps().to_vec()
}

#[test]
fn a_contradicting_sketch_keeps_its_error_when_its_parameter_is_deleted() {
    let mut part = extruded_triangle();
    assert!(marks(&part).is_empty(), "{:?}", marks(&part));
    retype_parameter(&mut part, "200 mm");
    let before = marks(&part);
    assert_eq!(before.len(), 2, "the sketch and the extrude {before:?}");
    assert!(before[0].contains(UNSOLVED), "{before:?}");

    delete_parameter(&mut part);
    assert_eq!(marks(&part), before);
    assert_eq!(steps(&part)[1].expressions, [], "the depth is a number");

    part.reopen();
    assert_eq!(marks(&part), before);

    part.msg("edit:0");
    let conflicts = part
        .dump()
        .iter()
        .filter(|l| l.ends_with("conflict"))
        .count();
    assert_eq!(conflicts, 3, "the open sketch names its three lengths");
    assert!(
        part.ui_text("Distance 200 mm").is_some(),
        "a number, no formula"
    );
    part.msg("dim:2");
    type_dimension(&mut part, "39");
    part.msg("finish");
    assert!(marks(&part).is_empty(), "{:?}", marks(&part));
    assert_eq!(steps(&part)[0].expressions, []);
}

#[test]
fn a_parameter_deleted_beside_the_open_contradicting_sketch_keeps_the_error() {
    let mut part = extruded_triangle();
    retype_parameter(&mut part, "200 mm");
    let before = marks(&part);

    part.msg("edit:0");
    delete_parameter(&mut part);
    part.msg("finish");
    assert_eq!(marks(&part), before);

    part.msg("undo");
    assert_eq!(marks(&part), before);
    assert_eq!(steps(&part)[0].expressions[0].1.text, "w");
}

#[test]
fn a_sound_sketch_keeps_the_value_of_its_deleted_parameter() {
    let mut part = extruded_triangle();
    delete_parameter(&mut part);
    assert!(marks(&part).is_empty(), "{:?}", marks(&part));
    assert!(steps(&part).iter().all(|s| s.expressions.is_empty()));
}

#[test]
fn a_pattern_count_deleted_after_the_length_keeps_the_error() {
    let mut part = extruded_triangle();
    part.msg("addparam:n=3");
    part.msg("edit:0");
    part.msg("spattern:circular");
    part.click_sketch(27.5, 15.0);
    part.msg("spfield:center");
    part.click_sketch(0.0, 0.0);
    part.msg("value:count=n");
    part.msg("accept");
    part.msg("finish");
    assert_eq!(
        steps(&part)[0].expressions.len(),
        2,
        "the length and the count"
    );
    retype_parameter(&mut part, "200 mm");

    delete_parameter(&mut part);
    assert!(marks(&part)[0].contains(UNSOLVED), "{:?}", marks(&part));
    part.msg("delparam:n");
    part.msg("confirmdelparam");
    assert!(marks(&part)[0].contains(UNSOLVED), "{:?}", marks(&part));
}

#[test]
fn a_value_the_other_lengths_contradict_is_refused_once_the_parameter_is_gone() {
    let mut part = extruded_triangle();
    delete_parameter(&mut part);
    let before = steps(&part);
    part.msg("edit:0");
    part.msg("dim:2");
    type_dimension(&mut part, "200");
    assert_eq!(
        part.notice().as_deref(),
        Some("The other constraints can't reach this value")
    );
    part.msg("finish");
    assert_eq!(steps(&part), before);
}

#[test]
fn a_parameter_with_a_value_too_long_for_its_uses_stays_without_a_question() {
    let mut part = extruded_triangle();
    part.msg(&format!("addparam:d=0.{}1 mm", "0".repeat(280)));
    part.msg(&format!("addparam:sum={}", vec!["d"; 16_000].join("+")));
    part.msg("edit:1");
    part.msg("value:depth=10 mm + d");
    part.msg("accept");
    part.take_notices();
    part.msg("delparam:d");
    assert_eq!(
        part.take_notices(),
        ["Couldn't delete “d”. Replacing it with its value would make a formula too long. Simplify the formulas that use it first."]
    );
    assert!(part.ui_text("Delete").is_none(), "nothing is asked");

    part.msg("delparam:w");
    assert!(
        part.ui_text("Delete").is_some(),
        "a value that fits is asked"
    );
}
