//! One triangle stream per unique source, shared by every placement and both ray backends.

use std::borrow::Cow;

use glam::{Affine3A, Quat, Vec3};
use scene::{Geometry, NO_BODY};

use super::bvh::Forest;

pub(super) struct Source<'a> {
    pub(super) id: uuid::Uuid,
    pub(super) positions: &'a [Vec3],
    pub(super) indices: Cow<'a, [u32]>,
    normals: &'a [Vec3],
    bodies: &'a [u32],
    first_body: u32,
}

pub(super) fn sources(geometry: &Geometry) -> (Vec<Source<'_>>, Vec<(usize, Affine3A)>) {
    let mut meshes: Vec<_> = geometry
        .meshes()
        .iter()
        .map(|mesh| Source {
            id: mesh.id(),
            positions: mesh.positions(),
            indices: Cow::Borrowed(mesh.indices()),
            normals: mesh.normals(),
            bodies: mesh.bodies(),
            first_body: 0,
        })
        .collect();
    let instances = geometry
        .occurrences()
        .iter()
        .map(|instance| {
            let run = &instance.world;
            if meshes[instance.mesh].positions.is_empty() && !run.indices.is_empty() {
                // Fall back to the exact world run if a worker source does not decode.
                let first = u32::try_from(run.vertices.start).expect("vertex indices fit in u32");
                let index = meshes.len();
                meshes.push(Source {
                    id: uuid::Uuid::from_u64_pair(instance.key, 0),
                    positions: &geometry.world_positions()[run.vertices.clone()],
                    indices: Cow::Owned(
                        geometry.world_indices()[run.indices.clone()]
                            .iter()
                            .map(|i| i - first)
                            .collect(),
                    ),
                    normals: &geometry.world_normals()[run.vertices.clone()],
                    bodies: &geometry.world_bodies()[run.vertices.clone()],
                    first_body: instance.first_body,
                });
                (index, Affine3A::IDENTITY)
            } else {
                (instance.mesh, instance.transform.as_affine3a())
            }
        })
        .collect();
    (meshes, instances)
}

/// Layouts match Vertex, Triangle and Instance in trace.wgsl.
#[derive(Debug, Default)]
pub(super) struct Packed {
    ids: Vec<uuid::Uuid>,
    first_triangles: Vec<u32>,
    vertices: Vec<[u32; 4]>,
    triangles: Vec<[u32; 4]>,
    instances: Vec<[[u32; 4]; 3]>,
}

impl Packed {
    /// Returns whether the source buffers changed. A moved part only needs new instances.
    pub(super) fn update(&mut self, geometry: &Geometry, forest: Option<&Forest>) -> bool {
        let (meshes, placements) = sources(geometry);
        let changed = self.ids.iter().copied().ne(meshes.iter().map(|m| m.id));
        if changed {
            self.pack(&meshes);
        }
        self.instances.clear();
        for (i, (mesh, placement)) in placements.into_iter().enumerate() {
            let rotation = Quat::from_mat3a(&placement.matrix3).normalize().to_array();
            let position = Vec3::from(placement.translation).extend(0.0).to_array();
            let root = forest.map_or(0, |f| f.roots()[mesh]);
            self.instances.push([
                rotation.map(f32::to_bits),
                position.map(f32::to_bits),
                [
                    self.first_triangles[mesh],
                    geometry.occurrences()[i].first_body,
                    root,
                    0,
                ],
            ]);
        }
        changed
    }

    fn pack(&mut self, meshes: &[Source]) {
        self.ids.clear();
        self.first_triangles.clear();
        self.vertices.clear();
        self.triangles.clear();
        for m in meshes {
            self.ids.push(m.id);
            let start =
                u32::try_from(self.vertices.len()).expect("the vertex buffer fits on the GPU");
            self.first_triangles.push(
                u32::try_from(self.triangles.len()).expect("the index buffer fits on the GPU"),
            );
            for (&p, &n) in m.positions.iter().zip(m.normals) {
                let [x, y, z] = p.to_array().map(f32::to_bits);
                self.vertices.push([x, y, z, pack_normal(n)]);
            }
            for &[a, b, c] in m.indices.as_chunks::<3>().0 {
                let body = m.bodies[a as usize];
                let local = if body == NO_BODY {
                    NO_BODY
                } else {
                    body - m.first_body
                };
                self.triangles
                    .push([start + a, start + b, start + c, local]);
            }
        }
    }

    pub(super) fn buffers<'a>(&'a self, materials: &'a [Material]) -> [&'a [u8]; 4] {
        [
            bytemuck::cast_slice(&self.vertices),
            bytemuck::cast_slice(&self.triangles),
            bytemuck::cast_slice(&self.instances),
            bytemuck::cast_slice(materials),
        ]
    }
}

/// Same octahedral encoding as normals.wgsl.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn pack_normal(n: Vec3) -> u32 {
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

/// Bottom center and diagonal of the shown mesh, including all placed instances.
/// Use the triangles, as the mesh may also contain isolated construction vertices.
pub(super) fn ground(geometry: &Geometry) -> glam::Vec4 {
    let mut low = Vec3::splat(f32::INFINITY);
    let mut high = Vec3::splat(f32::NEG_INFINITY);
    for &index in geometry.world_indices() {
        let p = geometry.world_positions()[index as usize];
        low = low.min(p);
        high = high.max(p);
    }
    let center = low.midpoint(high);
    glam::vec4(center.x, center.y, low.z, low.distance(high))
}

pub(super) type Material = [[f32; 4]; 2];

#[allow(clippy::cast_possible_truncation, reason = "shaders operate in f32")]
pub(super) fn materials(scene: &scene::Scene, default: scene::Look) -> Vec<Material> {
    let pack = |look: scene::Look| {
        let [r, g, b] = look.base_color.map(|x| x as f32);
        [
            [r, g, b, look.base_metalness as f32],
            [look.specular_roughness as f32, 0.0, 0.0, 0.0],
        ]
    };
    // Index zero is the default look, including loose faces.
    std::iter::once(pack(default))
        .chain(
            scene
                .materials
                .iter()
                .map(|m| pack(m.as_ref().map_or(default, |m| m.look))),
        )
        .collect()
}
