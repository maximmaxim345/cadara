//! How the strokes of the sheet are split over buffers of the graphics card.

use drawing_workspace::sheet_view::pieces;

#[test]
fn strokes_over_the_limit_of_a_buffer_go_into_several() {
    let strokes = [[0_u8; 44]; 10];
    let sizes = |limit| -> Vec<usize> { pieces(&strokes, limit).map(<[_]>::len).collect() };
    assert_eq!(sizes(440), [10]);
    assert_eq!(sizes(439), [9, 1]);
    assert_eq!(sizes(150), [3, 3, 3, 1]);
    assert_eq!(sizes(u64::MAX), [10]);
    assert_eq!(pieces(&strokes[..0], 150).count(), 0);
}
