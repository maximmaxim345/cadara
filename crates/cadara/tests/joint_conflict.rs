//! A Joint dialog whose joint conflicts with another, and picks it refuses.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::Point;

/// The two boxes of the recovery fixture, the grounded one at X 10 to 50, the free one at X 60
/// to 100, both 25 deep and 10 high.
fn boxes() -> WorkspaceHarness {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/recovery/four-drafts"
    );
    let data = serde_json::from_value(serde_json::json!("f8b3a074-f46e-4b7b-b138-817cc65131fd"))
        .expect("a data id");
    WorkspaceHarness::load(std::path::Path::new(folder), data)
}

/// The free box held 10 mm above the grounded one by Rigid 1.
fn stacked() -> WorkspaceHarness {
    let mut assembly = boxes();
    assembly.msg("boxselect");
    assembly.ui_drag(Point::new(330.0, 90.0), Point::new(1270.0, 790.0));
    assembly.msg("joint");
    assembly.msg("value:offset=10");
    assembly.msg("accept");
    assert!(!assembly.has_dialog(), "Rigid 1 is stored");
    assembly
}

/// The free box held 10 mm above the grounded one by Rigid 1, the Joint dialog open with Rigid 2
/// from the free box's top face to the grounded box's front face, which conflicts with Rigid 1.
fn conflicting() -> WorkspaceHarness {
    let mut assembly = boxes();
    assembly.msg("boxselect");
    assembly.ui_drag(Point::new(330.0, 90.0), Point::new(1270.0, 790.0));
    assembly.msg("joint");
    assembly.msg("value:offset=10");
    assembly.msg("accept");
    assembly.msg("joint");
    assembly.click_world([30.0, 12.0, 20.0]);
    assembly.click_world([30.0, 0.0, 5.0]);
    assert!(
        status(&assembly)
            .iter()
            .any(|line| line.contains("conflicts with Rigid 1")),
        "Rigid 2 conflicts with Rigid 1: {:#?}",
        assembly.dump()
    );
    assembly
}

fn status(assembly: &WorkspaceHarness) -> Vec<String> {
    assembly
        .dump()
        .into_iter()
        .filter(|line| line.starts_with("debug dump status:"))
        .collect()
}

fn accept_blocked(assembly: &WorkspaceHarness) -> bool {
    assembly
        .dump()
        .iter()
        .any(|line| line.starts_with("debug dump accept: blocked=Some("))
}

#[test]
fn a_conflicting_joint_keeps_accept_disabled_while_a_filled_field_picks() {
    let mut assembly = conflicting();
    assert!(accept_blocked(&assembly), "the conflict disables Accept");

    for field in ["second", "first"] {
        assembly.msg(&format!("field:{field}"));

        assert!(
            accept_blocked(&assembly),
            "Accept stays disabled while the {field} field picks: {:#?}",
            assembly.dump()
        );
        assert!(
            status(&assembly)
                .iter()
                .any(|line| line.contains("conflicts with Rigid 1")),
            "the conflict line stays while the {field} field picks"
        );
    }
}

/// Clicks each filled field of the open Joint dialog, which fails with `error`, and checks the
/// failure, the disabled Accept and the stored joint stay.
fn keeps_failing_while_picking(assembly: &mut WorkspaceHarness, error: &str) {
    assert!(accept_blocked(assembly), "the failure disables Accept");
    for field in ["second", "first"] {
        assembly.msg(&format!("field:{field}"));

        assert!(
            accept_blocked(assembly),
            "Accept stays disabled while the {field} field picks: {:#?}",
            assembly.dump()
        );
        assert!(
            status(assembly).iter().any(|line| line.contains(error)),
            "the failure stays while the {field} field picks: {:#?}",
            assembly.dump()
        );
        assembly.msg("accept");
        assert!(assembly.has_dialog(), "Accept stores no failing joint");
    }
}

#[test]
fn editing_a_joint_of_two_grounded_parts_keeps_accept_disabled_while_a_filled_field_picks() {
    let mut assembly = stacked();
    assembly.msg("ground:1");
    assembly.msg("editjoint:0");
    assembly.msg("value:offset=20");

    keeps_failing_while_picking(&mut assembly, "Both parts are grounded");
}

#[test]
fn editing_a_joint_into_a_conflict_keeps_accept_disabled_while_a_filled_field_picks() {
    let mut assembly = stacked();
    assembly.msg("boxselect");
    assembly.ui_drag(Point::new(330.0, 90.0), Point::new(1270.0, 790.0));
    assembly.msg("joint");
    assembly.msg("value:offset=10");
    assembly.msg("accept");
    assert!(!assembly.has_dialog(), "Rigid 2 agrees with Rigid 1");
    assembly.msg("editjoint:1");
    assembly.msg("value:offset=20");

    keeps_failing_while_picking(&mut assembly, "conflicts with Rigid 1");
}

#[test]
fn editing_a_joint_into_a_conflict_keeps_accept_disabled_while_a_slow_build_brings_it_back() {
    let mut assembly = stacked();
    assembly.msg("ground:1");
    assembly.hold_builds();
    assembly.msg("editjoint:0");
    assembly.msg("value:offset=20");
    assembly.land_builds();
    assembly.msg("field:second");
    assembly.msg("parthide:0");
    assembly.land_builds();
    assert!(accept_blocked(&assembly), "the failure stays while picking");

    assembly.msg("escape");

    assert!(
        accept_blocked(&assembly),
        "the build of the stored joint standing in says nothing of the edited one: {:#?}",
        assembly.dump()
    );
    assembly.msg("accept");
    assert!(assembly.has_dialog(), "Accept stores no failing joint");
    assembly.land_builds();
    assert!(accept_blocked(&assembly), "the build with it fails too");
}

#[test]
fn a_conflicting_joint_shows_where_it_would_place_its_part() {
    let mut assembly = conflicting();

    let ghost = assembly
        .view_state()
        .inbox
        .conflict
        .clone()
        .expect("the conflicting joint shows a ghost");
    let (low, high) = ghost.mesh.vertices.iter().fold(
        (glam::Vec3::INFINITY, glam::Vec3::NEG_INFINITY),
        |(low, high), v| (low.min(*v), high.max(*v)),
    );
    // The free box's top face on the grounded box's front face, the box in front of it.
    assert!(
        high.y.abs() < 1e-3 && (low.y + 10.0).abs() < 1e-3,
        "the ghost lies in front of the grounded box: {low} {high}"
    );

    assembly.msg("cancel");
    assert!(
        assembly.view_state().inbox.conflict.is_none(),
        "the ghost leaves with the dialog"
    );
}

#[test]
fn a_second_pick_on_the_only_shown_part_names_why_it_is_refused() {
    let mut assembly = boxes();
    assembly.msg("parthide:0");
    assembly.msg("joint");
    assembly.click_world([80.0, 12.0, 10.0]);
    let _ = assembly.take_notices();

    assembly.click_world([70.0, 5.0, 10.0]);

    assert_eq!(
        assembly.take_notices(),
        vec!["Both snaps would be on Untitled 1 (2). Pick this one on another part.".to_owned()]
    );
    assert!(
        assembly
            .dump()
            .iter()
            .any(|line| line.starts_with("debug dump assembly: field=Some(Second)")),
        "the second field still picks: {:#?}",
        assembly.dump()
    );
}
