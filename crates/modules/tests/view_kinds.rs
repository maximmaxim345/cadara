//! The view state of each kind against what the view draws.

#[test]
fn a_part_view_keeps_as_many_sections_as_cut_the_view() {
    assert_eq!(
        modeling_module::view_state::CUTTING_SECTIONS,
        scene::clip::MAX_CLIP_PLANES
    );
}
