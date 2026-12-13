use occara::{
    geom::{Direction, Point},
    shape::{Edge, Shape, Wire},
};

/// Half a turn of a circle of `radius` around an axis in its plane, both in the XZ plane.
fn half_turn(center: [f64; 2], radius: f64, axis: [[f64; 2]; 2]) -> Shape {
    let y = Direction::new(0.0, 1.0, 0.0).unwrap();
    let circle = Edge::circle(&Point::new(center[0], 0.0, center[1]), &y, radius).unwrap();
    let [[x0, z0], [x1, z1]] = axis;
    let axis = Point::new(x0, 0.0, z0).axis_with(&Direction::new(x1 - x0, 0.0, z1 - z0).unwrap());
    Wire::new(&[&circle])
        .unwrap()
        .face()
        .unwrap()
        .revolve_op(&axis, std::f64::consts::PI)
        .shape()
        .unwrap()
}

/// Two half turns of a coil spring whose fused ends leave face 2, a planar sliver of 1e-5 mm².
pub fn coil_turn() -> Shape {
    half_turn(
        [-1.766_379_682_521_801_4e-7, 4.799_999_713_897_705],
        1.050_001_201_837_858_4,
        [
            [-7.000_000_953_674_316, -1.087_999_820_709_228_5],
            [7.000_000_476_837_158, 0.895_333_528_518_676_8],
        ],
    )
    .fuse(&half_turn(
        [1.360_000_133_514_404_3, -4.800_000_190_734_863],
        1.049_999_713_897_705,
        [
            [-7.0, 1.280_666_828_155_517_6],
            [6.999_998_092_651_367, -0.702_666_521_072_387_7],
        ],
    ))
    .unwrap()
}
