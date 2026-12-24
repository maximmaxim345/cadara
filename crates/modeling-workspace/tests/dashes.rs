use glam::Vec3;
use modeling_workspace::viewport::Segment;

#[test]
fn a_line_is_dashed_with_equal_gaps() {
    let segments = Segment::dashed(&[Vec3::ZERO, Vec3::X * 5.0], 2.0, 1.0);

    let spans: Vec<(f32, f32)> = segments.iter().map(|s| (s.a.x, s.b.x)).collect();
    assert_eq!(spans, [(0.0, 1.0), (2.0, 3.0), (4.0, 5.0)]);
}

#[test]
fn a_line_of_a_huge_sketch_is_solid() {
    for length in [1e9, 1e30, f32::INFINITY] {
        let line = [Vec3::ZERO, Vec3::X * length];

        let segments = Segment::dashed(&line, 2.0, 0.5);

        assert_eq!(segments.len(), 1, "{length:e}");
        assert_eq!(segments[0].b.x, length);
    }
}
