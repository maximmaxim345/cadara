//! The packing of shading normals, which `normals.wgsl` unpacks on the GPU.

use glam::{Vec2, Vec3};

#[path = "../src/viewport/rendering/normals.rs"]
mod normals;
use normals::pack_normal;

/// Largest angle in radians between a unit normal and its packed and unpacked copy.
const PRECISION: f32 = 1e-4;

/// `unpack_normal` of `normals.wgsl`, with `unpack2x16unorm` taking x from the low 16 bits.
fn unpack_normal(packed: u32) -> Vec3 {
    if packed == 0 {
        return Vec3::ZERO;
    }
    let unorm = |bits: u32| (bits & 0xffff) as f32 / 65535.0;
    let p = Vec2::new(unorm(packed), unorm(packed >> 16)) * 2.0 - 1.0;
    let z = 1.0 - p.x.abs() - p.y.abs();
    let sign = |v: f32| if v >= 0.0 { 1.0 } else { -1.0 };
    let p = if z < 0.0 {
        Vec2::new((1.0 - p.y.abs()) * sign(p.x), (1.0 - p.x.abs()) * sign(p.y))
    } else {
        p
    };
    p.extend(z).normalize()
}

fn assert_round_trip(n: Vec3) {
    let back = unpack_normal(pack_normal(n));
    let angle = n.cross(back).length().atan2(n.dot(back));
    assert!(
        angle <= PRECISION,
        "{n} came back as {back}, {angle} radians off"
    );
}

#[test]
fn normals_pack_to_pinned_values() {
    let cases = [
        // x in the low 16 bits, y in the high ones.
        (Vec3::X, 0x8000_ffff),
        (Vec3::Y, 0xffff_8000),
        (Vec3::Z, 0x8000_8000),
        // The lower hemisphere folds over the diagonals.
        (Vec3::NEG_Z, 0xffff_ffff),
        (Vec3::new(0.2, -0.5, 0.3), 0x4000_9999),
        (Vec3::new(-0.55, 0.15, -0.3), 0xb999_1333),
        // Zero is kept for a vertex without a normal.
        (Vec3::ZERO, 0),
    ];
    for (n, packed) in cases {
        assert_eq!(
            pack_normal(n.normalize_or_zero()),
            packed,
            "{n} packs to {:#010x}, not {packed:#010x}",
            pack_normal(n.normalize_or_zero())
        );
    }
}

#[test]
fn packed_normals_unpack_like_the_shader() {
    assert_eq!(unpack_normal(pack_normal(Vec3::ZERO)), Vec3::ZERO);
    for n in [Vec3::X, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z] {
        assert_round_trip(n);
    }
    // Directions over the whole sphere, every octant and its edges.
    let steps = 48;
    for i in 0..=steps {
        let polar = std::f32::consts::PI * i as f32 / steps as f32;
        for j in 0..2 * steps {
            let azimuth = std::f32::consts::PI * j as f32 / steps as f32;
            let (sin_polar, cos_polar) = polar.sin_cos();
            let (sin_azimuth, cos_azimuth) = azimuth.sin_cos();
            assert_round_trip(Vec3::new(
                sin_polar * cos_azimuth,
                sin_polar * sin_azimuth,
                cos_polar,
            ));
        }
    }
}
