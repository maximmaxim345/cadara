use occara::geom::{Direction, Point};
use occara::hidden_lines::{hidden_lines, KernelLineKind};
use occara::shape::Shape;
use wasm_bindgen_test::wasm_bindgen_test;

#[wasm_bindgen_test(unsupported = test)]
fn a_rod_from_the_side_fills_a_rectangle() {
    wasm_libc::init();
    let axis = Point::origin().plane_axis_with(&Direction::z());
    let rod = Shape::cylinder(&axis, 10.0, 30.0).unwrap();
    let lines = hidden_lines(&rod, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], 0.01).unwrap();
    assert!(lines
        .iter()
        .any(|line| !line.hidden && line.kind == KernelLineKind::Outline));
    let span = |axis: usize| {
        lines
            .iter()
            .filter(|line| !line.hidden)
            .flat_map(|line| line.points.iter().map(|point| point[axis]))
            .fold([f64::MAX, f64::MIN], |[low, high], at| {
                [low.min(at), high.max(at)]
            })
    };
    for ([low, high], expected) in [(span(0), [-10.0, 10.0]), (span(1), [0.0, 30.0])] {
        assert!((low - expected[0]).abs() < 1e-6 && (high - expected[1]).abs() < 1e-6);
    }
}
