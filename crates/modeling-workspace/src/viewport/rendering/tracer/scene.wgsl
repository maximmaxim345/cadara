struct Vertex { position: vec3f, normal: u32 }
struct Triangle { indices: vec3u, body: u32 }
struct Instance { rotation: vec4f, translation: vec4f, info: vec4u }
struct Material { base: vec4f, finish: vec4f }
struct Hit { t: f32, instance: u32, primitive: u32, bary: vec2f }

@group(0) @binding(1) var<storage, read> vertices: array<Vertex>;
@group(0) @binding(2) var<storage, read> triangles: array<Triangle>;
@group(0) @binding(3) var<storage, read> instances: array<Instance>;
@group(0) @binding(4) var<storage, read> materials: array<Material>;

fn rotate(q: vec4f, v: vec3f) -> vec3f {
    return v + 2.0 * cross(q.xyz, cross(q.xyz, v) + q.w * v);
}

fn inverse_rotate(q: vec4f, v: vec3f) -> vec3f {
    return rotate(vec4f(-q.xyz, q.w), v);
}
