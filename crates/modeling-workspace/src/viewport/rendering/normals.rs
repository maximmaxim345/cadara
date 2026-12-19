//! The encoding of unit normals both renderers share with `normals.wgsl`.

use glam::Vec3;

/// Same octahedral encoding as normals.wgsl.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(super) fn pack_normal(n: Vec3) -> u32 {
    if n == Vec3::ZERO {
        return 0;
    }
    let p = n.truncate() / n.abs().element_sum();
    let xy = if n.z >= 0.0 {
        p
    } else {
        let sign = |x: f32| if x < 0.0 { -1.0 } else { 1.0 };
        glam::vec2((1.0 - p.y.abs()) * sign(p.x), (1.0 - p.x.abs()) * sign(p.y))
    };
    let [x, y] = ((xy * 0.5 + 0.5) * 65535.0)
        .round()
        .to_array()
        .map(|v| v as u32);
    (x | (y << 16)).max(1)
}
