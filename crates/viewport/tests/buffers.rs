//! How what grows with the model is split over buffers of the graphics card.

use viewport::buffer_pieces;

#[test]
fn items_over_the_limit_of_a_buffer_go_into_several() {
    let strokes = [[0_u8; 44]; 10];
    let sizes = |limit| -> Vec<usize> {
        let pieces = buffer_pieces(&strokes, limit);
        pieces.map(<[_]>::len).collect()
    };
    assert_eq!(sizes(440), [10]);
    assert_eq!(sizes(439), [9, 1]);
    assert_eq!(sizes(150), [3, 3, 3, 1]);
    assert_eq!(sizes(u64::MAX), [10]);
    assert_eq!(buffer_pieces(&strokes[..0], 150).count(), 0);
}
