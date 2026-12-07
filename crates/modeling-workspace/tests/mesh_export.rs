mod common;

use modeling_workspace::mesh_export::{stl, Refinement, Triangles};

#[test]
fn cube_stl_encloses_its_volume() {
    let triangles = Triangles::of(&common::cube(10.0), Refinement::Medium).unwrap();
    assert_eq!(triangles.vertices.len(), 8, "faces share their corners");
    let bytes = stl(&[triangles]);

    let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
    assert_eq!(count, 12);
    assert_eq!(bytes.len(), 84 + 50 * count);
    let volume: f64 = bytes[84..]
        .as_chunks::<50>()
        .0
        .iter()
        .map(|record| {
            let value = |i: usize| {
                f64::from(f32::from_le_bytes(
                    record[4 * i..4 * i + 4].try_into().unwrap(),
                ))
            };
            let corner =
                |c: usize| nalgebra::Vector3::new(value(c * 3), value(c * 3 + 1), value(c * 3 + 2));
            corner(1).dot(&corner(2).cross(&corner(3))) / 6.0
        })
        .sum();
    assert!((volume - 1000.0).abs() < 1e-3, "volume {volume}");
}
